//! polkit's authentication agent for the shell (ADR 0031), as GNOME Shell
//! and COSMIC are one: registered for the user's display session on the
//! system bus, it hears `BeginAuthentication` and `CancelAuthentication`
//! from polkitd and answers once the user did (`Agent`). The password goes
//! to polkit's helper over its socket (`Helper`), never to polkitd or back
//! to the agent: the helper asks PAM and tells polkitd itself.
//!
//! The other side, for Beize's services: [`check`] asks polkitd whether a
//! caller may do an action (ADR 0035 §7).
//!
//! Without libpolkit-agent-1 (GObject): both protocols are small and
//! stable, as polkit 128 has them (`polkitagentlistener.c`,
//! `polkitagentsession.c`, `polkitagenthelper-pam.c`). Who may call the
//! agent the bus decides, as for libpolkit-agent-1: polkit's bus policy
//! lets only polkitd's user send on the agent's interface.
//!
//! The session: the shell runs in the user's service manager, in no
//! session of its own, and polkitd takes the user's display session for
//! processes like it (`sd_uid_get_display`, polkit's session monitor) – for
//! the shell when it registers and for the apps that ask, the terminal's
//! run0 among them. So the agent registers for that session.

use std::ffi::{c_char, c_int};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::ptr;

use tracing::warn;

use super::bus::{Bus, Event as BusEvent, Incoming, Value, Wait};
use super::{errno, take};

const AUTHORITY: &str = "org.freedesktop.PolicyKit1";
const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY_INTERFACE: &str = "org.freedesktop.PolicyKit1.Authority";
const AGENT_INTERFACE: &str = "org.freedesktop.PolicyKit1.AuthenticationAgent";
/// The agent's object, libpolkit-agent-1's default path.
const AGENT_PATH: &str = "/org/freedesktop/PolicyKit1/AuthenticationAgent";
/// The error a dismissed dialog answers with (polkit's own name for it).
const CANCELLED: &str = "org.freedesktop.PolicyKit1.Error.Cancelled";
/// The helper's socket (polkit-agent-helper.socket, polkit 126 on).
const HELPER: &str = "/run/polkit/agent-helper.socket";
/// A line from the helper longer than this ends the conversation: PAM's
/// messages are at most 512 bytes (`PAM_MAX_MSG_SIZE`), escaped up to four
/// times as long.
const LINE: usize = 4 * 512 + 64;

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_uid_get_display(uid: u32, session: *mut *mut c_char) -> c_int;
    fn sd_pid_get_user_unit(pid: c_int, unit: *mut *mut c_char) -> c_int;
    fn sd_pid_get_unit(pid: c_int, unit: *mut *mut c_char) -> c_int;
}

unsafe extern "C" {
    fn getuid() -> u32;
}

/// Who may allow an action, as polkitd names them; it has turned groups
/// into their users already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Identity {
    User(u32),
    Group(u32),
    /// A kind this agent does not know.
    Other(String),
}

/// An action that waits for the user (`BeginAuthentication`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub action: String,
    /// What the action does, as its service says it ("Authentication is
    /// required to …"), its variables filled in by polkitd.
    pub message: String,
    pub icon: String,
    pub details: Vec<(String, String)>,
    pub cookie: String,
    pub identities: Vec<Identity>,
}

impl Request {
    pub fn detail(&self, key: &str) -> Option<&str> {
        self.details
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// The process the action is for: polkit's `polkit.subject-pid`.
    pub fn subject_pid(&self) -> Option<u32> {
        self.detail("polkit.subject-pid")?.parse().ok()
    }
}

/// What polkitd asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Begin(Request),
    /// The action with this cookie no longer waits: polkitd answers it
    /// itself (the app gave up).
    Cancel(String),
    /// polkitd takes this one as the session's agent.
    Registered,
    /// polkitd ended, and with it all it asked; the next one hears of the
    /// agent once it is there.
    Gone,
}

/// What the agent answers a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The helper told polkitd the user authenticated.
    Done,
    /// The user dismissed the dialog, or it could not ask.
    Cancelled,
}

/// The shell as polkit's agent for its session.
pub struct Agent {
    bus: Bus,
    /// polkitd's calls not answered yet, by their cookie.
    waiting: Vec<(String, Incoming)>,
    session: String,
    /// The registration polkitd has not answered yet.
    registering: Option<u64>,
}

impl Agent {
    /// Registers with polkitd for the user's display session, and with each
    /// that takes its place, as libpolkit-agent-1 does
    /// (`polkitagentlistener.c`, `on_notify_authority_owner`): a new one
    /// knows no agent. Nothing waits for the answer ([`Event::Registered`]).
    pub fn new() -> Result<Agent, String> {
        let mut session = ptr::null_mut();
        // SAFETY: valid out pointer; the result is ours (`take`).
        let r = unsafe { sd_uid_get_display(getuid(), &mut session) };
        if r < 0 {
            return Err(format!("the user's display session: {}", errno(r)));
        }
        // SAFETY: allocated by sd_uid_get_display.
        let session = unsafe { take(session) }.ok_or("no display session")?;
        let mut bus = Bus::system()?;
        bus.export(AGENT_PATH, AGENT_INTERFACE)
            .map_err(|e| format!("the agent's object: {e}"))?;
        bus.add_match(&format!(
            "type='signal',sender='org.freedesktop.DBus',path='/org/freedesktop/DBus',\
             interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{AUTHORITY}'"
        ))
        .map_err(|e| format!("following polkit: {e}"))?;
        let mut agent = Agent {
            bus,
            waiting: Vec::new(),
            session,
            registering: None,
        };
        agent.register()?;
        Ok(agent)
    }

    fn register(&mut self) -> Result<(), String> {
        // English, as Beize's text (ADR 0017); polkitd translates actions'
        // messages into it.
        let locale = std::env::var("LANG").unwrap_or_else(|_| "C.UTF-8".into());
        // RegisterAuthenticationAgent((sa{sv}) subject, s locale, s path),
        // the subject the session; the object path as a string: polkit's
        // interface says `s` (org.freedesktop.PolicyKit1.Authority.xml).
        let subject = Value::Struct(vec![
            Value::str("unix-session"),
            Value::dict(vec![("session-id", Value::str(&self.session))]),
        ]);
        let cookie = self
            .bus
            .call_async(
                (AUTHORITY, AUTHORITY_PATH, AUTHORITY_INTERFACE),
                "RegisterAuthenticationAgent",
                &[subject, Value::str(&locale), Value::str(AGENT_PATH)],
                Wait::Default,
            )
            .map_err(|e| format!("registering: {e}"))?;
        self.registering = Some(cookie);
        Ok(())
    }

    /// polkitd's name has an owner, or none any more. While a registration is
    /// on its way that call brought the owner, which gets it.
    fn owner_changed(&mut self, there: bool) -> Result<Option<Event>, String> {
        if !there {
            self.waiting.clear();
            return Ok(Some(Event::Gone));
        }
        if self.registering.is_none() {
            self.register()?;
        }
        Ok(None)
    }

    /// The session it is the agent of.
    pub fn session(&self) -> &str {
        &self.session
    }

    /// The bus connection, to wait on until it can be read – and written,
    /// while `wants_write`. None once the connection is gone (`process`
    /// then fails).
    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.bus.fd()
    }

    pub fn wants_write(&self) -> bool {
        self.bus.wants_write()
    }

    /// When `process` must run even if nothing arrives.
    pub fn timeout(&self) -> Option<std::time::Duration> {
        self.bus.timeout()
    }

    /// Handles what arrived; what polkitd asked, in order. Fails once the
    /// connection is gone, or if polkitd does not take the agent.
    pub fn process(&mut self) -> Result<Vec<Event>, String> {
        let arrived = self
            .bus
            .process()
            .map_err(|e| format!("the system bus: {e}"))?;
        let mut events = Vec::new();
        for event in arrived {
            let call = match event {
                BusEvent::Call(call) => call,
                BusEvent::Reply { cookie, result } => {
                    if self.registering == Some(cookie) {
                        self.registering = None;
                        result.map_err(|e| format!("registering: {e}"))?;
                        events.push(Event::Registered);
                    }
                    continue;
                }
                BusEvent::Signal(signal) => {
                    if let [_, _, owner] = signal.args.as_slice() {
                        let there = owner.as_str().is_some_and(|o| !o.is_empty());
                        events.extend(self.owner_changed(there)?);
                    }
                    continue;
                }
            };
            match call.member.as_str() {
                "BeginAuthentication" => match begin(&call.args) {
                    Some(request) => {
                        self.waiting.push((request.cookie.clone(), call));
                        events.push(Event::Begin(request));
                    }
                    None => call.fail(
                        "org.freedesktop.DBus.Error.InvalidArgs",
                        "BeginAuthentication not understood",
                    ),
                },
                "CancelAuthentication" => {
                    let cookie = call.args.first().and_then(Value::as_str).map(str::to_owned);
                    call.reply(&[]);
                    events.extend(cookie.map(Event::Cancel));
                }
                _ => call.fail("org.freedesktop.DBus.Error.UnknownMethod", "No such method"),
            }
        }
        Ok(events)
    }

    /// Answers the request with `cookie`, if it still waits.
    pub fn answer(&mut self, cookie: &str, answer: Answer) {
        let Some(i) = self.waiting.iter().position(|(c, _)| c == cookie) else {
            return;
        };
        let (_, call) = self.waiting.swap_remove(i);
        match answer {
            Answer::Done => call.reply(&[]),
            Answer::Cancelled => call.fail(CANCELLED, "The authentication was cancelled"),
        }
    }
}

/// `BeginAuthentication(s action_id, s message, s icon_name, a{ss} details,
/// s cookie, a(sa{sv}) identities)`.
fn begin(args: &[Value]) -> Option<Request> {
    let [action, message, icon, details, cookie, identities] = args else {
        return None;
    };
    let text = |v: &Value| v.as_str().map(str::to_owned);
    let details = details
        .entries()
        .map(|(k, v)| Some((text(k)?, text(v)?)))
        .collect::<Option<Vec<_>>>()?;
    let identities = identities
        .items()
        .iter()
        .map(|identity| {
            let [kind, fields] = identity.items() else {
                return None;
            };
            let kind = kind.as_str()?;
            let id = |key| {
                fields
                    .get(key)
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
            };
            let known = match kind {
                "unix-user" => id("uid").map(Identity::User),
                "unix-group" => id("gid").map(Identity::Group),
                _ => None,
            };
            Some(known.unwrap_or_else(|| Identity::Other(kind.into())))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Request {
        action: text(action)?,
        message: text(message)?,
        icon: text(icon)?,
        details,
        cookie: text(cookie)?,
        identities,
    })
}

/// Whether the process `pidfd` of user `uid` may do `action`, by polkit –
/// how each of Beize's services checks its caller (ADR 0035 §7): asked
/// without waiting, its answer comes as the reply to [`Check::cookie`] on
/// the service's loop. The process goes as its pidfd
/// (`beize_varlink::peer_pidfd`): polkit judges that very process, never
/// one that got its PID later. With `interact`, polkit first asks the agent
/// of the caller's session – the shell's dialog (ADR 0031), as for run0 –,
/// for as long as the person takes: polkitd sets no deadline of its own
/// (`polkitbackendinteractiveauthority.c`, BeginAuthentication with
/// `G_MAXINT`). So a service waits on its caller and polkit together: if
/// the caller goes, the question goes – polkitd cancels it once the
/// service's connection vanishes (its `NameOwnerChanged` handler), and a
/// service that lives on withdraws it itself ([`Check::cancel`]), as
/// libpolkit's `check_authorization` does when its GCancellable fires. polkitd answers for another identity only to root
/// or to the action's owner: each action names its service's user in
/// `org.freedesktop.policykit.owner` (`may_identity_check_authorization`).
pub struct Check {
    cookie: u64,
    /// This check's name for `CancelCheckAuthorization`: unique for the
    /// caller of polkitd, as polkit asks.
    cancellation: String,
    action: String,
}

impl Check {
    pub fn send(
        bus: &mut Bus,
        (pidfd, uid): (BorrowedFd<'_>, u32),
        action: &str,
        interact: bool,
    ) -> Result<Check, String> {
        use std::os::fd::AsRawFd;
        use std::sync::atomic::{AtomicU32, Ordering};
        /// `CheckAuthorizationFlags`: polkit may ask the person.
        const ALLOW_USER_INTERACTION: u32 = 1;
        static CHECKS: AtomicU32 = AtomicU32::new(0);
        let subject = unix_process(pidfd.as_raw_fd(), uid)
            .ok_or_else(|| format!("polkit, {action}: uid {uid} out of range"))?;
        let cancellation = format!(
            "beize-{}-{}",
            std::process::id(),
            CHECKS.fetch_add(1, Ordering::Relaxed)
        );
        let details = Value::Array("{ss}".into(), Vec::new());
        let flags = if interact { ALLOW_USER_INTERACTION } else { 0 };
        let cookie = bus
            .call_async(
                (AUTHORITY, AUTHORITY_PATH, AUTHORITY_INTERFACE),
                "CheckAuthorization",
                &[
                    subject,
                    Value::str(action),
                    details,
                    Value::U32(flags),
                    Value::str(&cancellation),
                ],
                // As long as the person takes; ended by `cancel`, or by the
                // broker if polkitd goes.
                if interact {
                    Wait::Service
                } else {
                    Wait::Default
                },
            )
            .map_err(|e| format!("polkit, {action}: {e}"))?;
        Ok(Check {
            cookie,
            cancellation,
            action: action.to_owned(),
        })
    }

    /// The reply that answers it.
    pub fn cookie(&self) -> u64 {
        self.cookie
    }

    /// Whether the reply allows it.
    pub fn answer(&self, reply: Result<Vec<Value>, crate::bus::Error>) -> Result<bool, String> {
        let action = &self.action;
        let reply = reply.map_err(|e| format!("polkit, {action}: {e}"))?;
        // (bba{ss}): authorized, a challenge, details.
        reply
            .first()
            .map(Value::items)
            .and_then(|result| result.first())
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("polkit, {action}: an odd reply {reply:?}"))
    }

    /// The caller went: polkitd ends the question – its dialog closes – and
    /// answers the check with an error, which no one waits for any more.
    pub fn cancel(&self, bus: &mut Bus) {
        let sent = bus.call_async(
            (AUTHORITY, AUTHORITY_PATH, AUTHORITY_INTERFACE),
            "CancelCheckAuthorization",
            &[Value::str(&self.cancellation)],
            Wait::Default,
        );
        if let Err(e) = sent {
            tracing::warn!("polkit, {}: cancelling: {e}", self.action);
        }
    }
}

/// polkit's subject for the process `pidfd` of user `uid`. polkitd reads
/// the uid only as an `i`, as its own client sends it, and refuses a pidfd
/// without one (`polkitsubject.c`, `polkit_subject_new_for_gvariant_invocation`).
fn unix_process(pidfd: std::os::fd::RawFd, uid: u32) -> Option<Value> {
    Some(Value::Struct(vec![
        Value::str("unix-process"),
        Value::dict(vec![
            ("pidfd", Value::Fd(pidfd)),
            ("uid", Value::I32(i32::try_from(uid).ok()?)),
        ]),
    ]))
}

/// The user's own uid.
pub fn own_uid() -> u32 {
    // SAFETY: always succeeds.
    unsafe { getuid() }
}

/// The unit the process `pid` runs in: in the user's service manager, or, as
/// the apps in Beize's sandbox (ADR 0039 §3), in the system's.
pub fn unit(pid: u32) -> Option<String> {
    let pid = c_int::try_from(pid).ok()?;
    let mut unit = ptr::null_mut();
    // SAFETY: valid out pointers; the result is ours (`take`), and the second
    // call only follows one that gave none.
    let r = unsafe {
        match sd_pid_get_user_unit(pid, &mut unit) {
            0.. => 0,
            _ => sd_pid_get_unit(pid, &mut unit),
        }
    };
    if r < 0 {
        return None;
    }
    // SAFETY: allocated by the one that answered.
    unsafe { take(unit) }
}

/// What the helper said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// PAM asks: `echo` false for a password.
    Ask { prompt: String, echo: bool },
    /// `PAM_ERROR_MSG`.
    Error(String),
    /// `PAM_TEXT_INFO`.
    Info(String),
    /// It ended: authenticated (polkitd heard it from the helper) or not.
    Done(bool),
}

/// One conversation with polkit's helper: one attempt, as
/// libpolkit-agent-1's `PolkitAgentSession`; after a failure the next one
/// starts anew with the same cookie.
pub struct Helper {
    stream: UnixStream,
    read: Vec<u8>,
    ended: bool,
}

impl Helper {
    /// Connects and names the user to authenticate and the cookie; the
    /// helper knows the caller from the socket (`SO_PEERPIDFD`).
    pub fn start(user: &str, cookie: &str) -> io::Result<Helper> {
        let bad = |what| io::Error::new(io::ErrorKind::InvalidInput, what);
        if user.contains(['\n', '\0']) || cookie.contains(['\n', '\0']) {
            return Err(bad("a line break in the user or the cookie"));
        }
        let mut stream = UnixStream::connect(HELPER)?;
        stream.write_all(format!("{user}\n{cookie}\n").as_bytes())?;
        stream.set_nonblocking(true)?;
        Ok(Helper {
            stream,
            read: Vec::new(),
            ended: false,
        })
    }

    /// The socket, to wait on until it can be read.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }

    /// What it said since last asked, in order; `Done` last.
    pub fn read(&mut self) -> Vec<Said> {
        let mut said = Vec::new();
        let mut buffer = [0u8; 1024];
        while !self.ended {
            match self.stream.read(&mut buffer) {
                Ok(0) => {
                    // Closed without its verdict: not authenticated.
                    said.push(Said::Done(false));
                    self.ended = true;
                }
                Ok(n) => {
                    self.read.extend_from_slice(&buffer[..n]);
                    while let Some(end) = self.read.iter().position(|&b| b == b'\n') {
                        let line: Vec<u8> = self.read.drain(..=end).collect();
                        let said_now = parse(&compress(&line[..end]));
                        self.ended = matches!(said_now, Said::Done(_));
                        said.push(said_now);
                        if self.ended {
                            break;
                        }
                    }
                    if self.read.len() > LINE {
                        warn!("polkit's helper: a line of more than {LINE} bytes");
                        said.push(Said::Done(false));
                        self.ended = true;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => {
                    warn!("polkit's helper: {e}");
                    said.push(Said::Done(false));
                    self.ended = true;
                }
            }
        }
        said
    }

    /// Answers what PAM asked: one line. Nothing of it is kept here.
    pub fn answer(&mut self, text: &str) -> io::Result<()> {
        if text.contains(['\n', '\0']) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a line break in the answer",
            ));
        }
        // Small, to a socket that holds far more: written at once, as
        // libpolkit-agent-1 writes it (`polkit_agent_session_response`).
        self.stream.set_nonblocking(false)?;
        let written = self
            .stream
            .write_all(text.as_bytes())
            .and_then(|()| self.stream.write_all(b"\n"));
        self.stream.set_nonblocking(true)?;
        written
    }
}

/// A line of the helper, unescaped as `g_strcompress` does: `\b \f \n \r
/// \t \v`, up to three octal digits, any other character after a backslash
/// as itself; a trailing backslash is dropped. As in C, the text ends at a
/// NUL.
fn compress(line: &[u8]) -> String {
    let mut out = Vec::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        let b = line[i];
        i += 1;
        if b != b'\\' {
            out.push(b);
            continue;
        }
        let Some(&next) = line.get(i) else {
            break;
        };
        i += 1;
        out.push(match next {
            b'0'..=b'7' => {
                let mut value = u32::from(next - b'0');
                let mut digits = 1;
                while digits < 3
                    && let Some(&d @ b'0'..=b'7') = line.get(i)
                {
                    value = value * 8 + u32::from(d - b'0');
                    i += 1;
                    digits += 1;
                }
                value as u8
            }
            b'b' => 0x08,
            b'f' => 0x0c,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'v' => 0x0b,
            other => other,
        });
    }
    if let Some(nul) = out.iter().position(|&b| b == 0) {
        out.truncate(nul);
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One unescaped line, as `io_watch_have_data` reads it.
fn parse(line: &str) -> Said {
    if let Some(prompt) = line.strip_prefix("PAM_PROMPT_ECHO_OFF ") {
        Said::Ask {
            prompt: prompt.to_owned(),
            echo: false,
        }
    } else if let Some(prompt) = line.strip_prefix("PAM_PROMPT_ECHO_ON ") {
        Said::Ask {
            prompt: prompt.to_owned(),
            echo: true,
        }
    } else if let Some(text) = line.strip_prefix("PAM_ERROR_MSG ") {
        Said::Error(text.to_owned())
    } else if let Some(text) = line.strip_prefix("PAM_TEXT_INFO ") {
        Said::Info(text.to_owned())
    } else if line.starts_with("SUCCESS") {
        Said::Done(true)
    } else {
        // FAILURE, and what libpolkit-agent-1 calls an unknown line.
        if !line.starts_with("FAILURE") {
            warn!("polkit's helper: an unknown line");
        }
        Said::Done(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_process_sends_the_uid_as_polkit_reads_it() {
        let Some(Value::Struct(fields)) = unix_process(7, 1000) else {
            panic!("a struct");
        };
        assert_eq!(fields[1].signature(), "a{sv}");
        let Value::Array(_, entries) = &fields[1] else {
            panic!("a dict");
        };
        let uid = entries.iter().find_map(|e| match e {
            Value::Entry(k, v) if matches!(&**k, Value::Str(k) if k == "uid") => Some(v),
            _ => None,
        });
        assert!(matches!(uid.map(|v| &**v), Some(Value::Variant(v)) if **v == Value::I32(1000)));
        // polkit has no uid above i32's: refused here, not sent as -1.
        assert!(unix_process(7, u32::MAX).is_none());
    }

    #[test]
    fn reads_begin_authentication() {
        let identity = |kind: &str, key: &str, id: u32| {
            Value::Struct(vec![
                Value::str(kind),
                Value::dict(vec![(key, Value::U32(id))]),
            ])
        };
        let args = vec![
            Value::str("org.freedesktop.systemd1.manage-units"),
            Value::str("Authentication is required"),
            Value::str(""),
            Value::Array(
                "{ss}".into(),
                vec![Value::Entry(
                    Box::new(Value::str("polkit.subject-pid")),
                    Box::new(Value::str("42")),
                )],
            ),
            Value::str("cookie-1"),
            Value::Array(
                "(sa{sv})".into(),
                vec![
                    identity("unix-user", "uid", 1000),
                    identity("unix-group", "gid", 10),
                    // A user without its uid is a kind not known.
                    identity("unix-user", "name", 7),
                    identity("unix-netgroup", "name", 1),
                ],
            ),
        ];
        let request = begin(&args).unwrap();
        assert_eq!(request.cookie, "cookie-1");
        assert_eq!(request.subject_pid(), Some(42));
        assert_eq!(
            request.identities,
            [
                Identity::User(1000),
                Identity::Group(10),
                Identity::Other("unix-user".into()),
                Identity::Other("unix-netgroup".into()),
            ]
        );
        // One argument short, or one of the wrong type: not understood.
        assert_eq!(begin(&args[..5]), None);
        let mut wrong = args.clone();
        wrong[4] = Value::U32(1);
        assert_eq!(begin(&wrong), None);
    }

    #[test]
    fn unescapes_as_g_strcompress() {
        assert_eq!(compress(br"Password: "), "Password: ");
        assert_eq!(compress(br#"a\nb\tc\\d\"e"#), "a\nb\tc\\d\"e");
        assert_eq!(compress(br"\303\244"), "ä");
        assert_eq!(compress(br"\101BC"), "ABC");
        assert_eq!(compress(br"x\q"), "xq");
        assert_eq!(compress(br"end\"), "end");
        assert_eq!(compress(br"cut\0off"), "cut");
    }

    #[test]
    fn reads_the_helpers_lines() {
        assert_eq!(
            parse("PAM_PROMPT_ECHO_OFF Password: "),
            Said::Ask {
                prompt: "Password: ".into(),
                echo: false
            }
        );
        assert_eq!(
            parse("PAM_PROMPT_ECHO_ON Code: "),
            Said::Ask {
                prompt: "Code: ".into(),
                echo: true
            }
        );
        assert_eq!(parse("PAM_ERROR_MSG locked"), Said::Error("locked".into()));
        assert_eq!(parse("PAM_TEXT_INFO hi"), Said::Info("hi".into()));
        assert_eq!(parse("SUCCESS"), Said::Done(true));
        assert_eq!(parse("FAILURE"), Said::Done(false));
        assert_eq!(parse("what"), Said::Done(false));
    }

    #[test]
    fn a_conversation_ends_with_its_verdict() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        let mut helper = Helper {
            stream: ours,
            read: Vec::new(),
            ended: false,
        };
        let mut other = theirs;
        other.write_all(b"PAM_PROMPT_ECHO_OFF Pass").unwrap();
        assert_eq!(helper.read(), vec![]);
        other.write_all(b"word: \n").unwrap();
        assert_eq!(
            helper.read(),
            vec![Said::Ask {
                prompt: "Password: ".into(),
                echo: false
            }]
        );
        helper.answer("secret").unwrap();
        let mut got = [0u8; 7];
        other.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"secret\n");
        other.write_all(b"FAILURE\n").unwrap();
        drop(other);
        assert_eq!(helper.read(), vec![Said::Done(false)]);
        // Once ended, nothing more.
        assert_eq!(helper.read(), vec![]);
        assert!(helper.answer("a\nb").is_err());
    }
}

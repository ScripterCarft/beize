//! The notifications apps send (`org.freedesktop.Notifications` on the
//! session bus, its specification 1.3; ADR 0040). A model without a surface,
//! as `mpris`: the shell shows them, says which were closed or pressed, and
//! keeps the list.
//!
//! Which app sends is never taken from what it says. The broker names the
//! process at the other end, the service manager its unit, and only the
//! service manager puts a process into a unit: for an app in Beize's sandbox
//! that of its bus (`beize-app-bus-<id>@<uid>`, ADR 0039 §4), for another
//! program that of its app (`app-<id>@…`). The broker is asked again after:
//! the same process still holds the connection, so its number was no other's
//! in between. Until then the app has no answer to its call: a program that
//! ends as soon as it has one is still there to be asked about.
//!
//! What an app says is any app's: one line each, cut, without characters that
//! hide or turn others. Neither title nor text goes to the journal.

use std::collections::{HashMap, VecDeque};
use std::os::fd::BorrowedFd;
use std::time::Duration;

use super::bus::{Bus, Event, Incoming, Value, Wait};

pub const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// Who ends an app when the memory is full, and says which.
const OOMD: &str = "org.freedesktop.oom1";
const FIREWALL: &str = "beize-firewall.service";
const BROKER: (&str, &str, &str) = (
    "org.freedesktop.DBus",
    "/org/freedesktop/DBus",
    "org.freedesktop.DBus",
);
const MANAGER: (&str, &str, &str) = (
    "org.freedesktop.systemd1",
    "/org/freedesktop/systemd1",
    "org.freedesktop.systemd1.Manager",
);
/// What Beize says it can. No markup and no pictures: a program then sends
/// plain text. `x-kde-origin-name`: Chromium sends a web page's address apart
/// from its text. `inline-reply`, KDE's too: a button with this key stands for
/// an answer typed in the notification (Chromium, Telegram); without it an app
/// opens its window instead.
const CAPABILITIES: [&str; 5] = ["actions", "body", REPLY, "persistence", "x-kde-origin-name"];
/// The key of the button that asks for an answer.
pub const REPLY: &str = "inline-reply";

/// Characters kept of a title, a text, an address and a button's label.
const TITLE: usize = 120;
const TEXT: usize = 400;
const ORIGIN: usize = 80;
const LABEL: usize = 40;
/// The buttons of one: more have no room.
const BUTTONS: usize = 2;
/// The senders remembered, and what each may have waiting until it is known.
const SENDERS: usize = 64;
const WAITING: usize = 20;

/// Why one went, as the specification counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Expired = 1,
    Dismissed = 2,
    Closed = 3,
}

/// What an app wants to be shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub text: String,
    /// The web page it is from.
    pub origin: Option<String>,
    /// Its buttons: the key the app knows each by, and its label.
    pub buttons: Vec<(String, String)>,
    /// What the field for an answer says while it is empty (`REPLY`).
    pub reply: String,
    /// A click on it means something to the app.
    pub opens: bool,
    /// Not to be kept once it went.
    pub transient: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// Shown anew, or in place of the one with this number.
    Show {
        id: u32,
        /// The app's id; none for a program that belongs to no app.
        app: Option<String>,
        notice: Notice,
    },
    /// The app takes it back.
    Close(u32),
    /// Pressed, but its app is not there any more.
    Gone(u32),
    /// The computer started without its firewall (ADR 0037).
    NoFirewall,
    /// This app was ended: the memory was full (ADR 0038).
    Full(String),
}

/// Who a connection is.
enum Sender {
    /// Asked for; what it sent meanwhile, not answered yet.
    Asking(Vec<(Incoming, u32, Notice)>),
    Known(Option<String>),
}

/// A question on its way, by what it is for.
enum Asked {
    Name,
    /// The process of this connection.
    Process(String),
    /// The unit of its process, from the system's service manager; from the
    /// person's.
    SystemUnit(String, u32),
    OwnUnit(String, u32),
    /// Still the same process, of the app found.
    Again(String, u32, Option<String>),
    /// Whether the connection is still there, to hear of this.
    There(u32, Did),
    /// The firewall's unit, if it failed.
    Firewall,
}

/// What the person did with a notification.
enum Did {
    /// Pressed the button with this key; with a token to raise a window.
    Press(String, Option<String>),
    Reply(String),
}

pub struct Server {
    bus: Bus,
    system: Bus,
    asked: Vec<(bool, u64, Asked)>,
    senders: VecDeque<(String, Sender)>,
    /// Whose each number is: only that connection may close or replace it.
    owners: HashMap<u32, String>,
    last: u32,
}

impl Server {
    /// On the session bus, under its name; whether the name was free the
    /// journal says. Its numbers go on from `last`, those of the one before
    /// it: what that one showed may still be there.
    pub fn new(last: u32) -> Result<Server, String> {
        /// `DBUS_NAME_FLAG_DO_NOT_QUEUE`.
        const NOT_QUEUED: u32 = 4;
        let mut bus = Bus::session()?;
        bus.export(PATH, NAME)?;
        let mut server = Server {
            bus,
            system: Bus::system()?,
            asked: Vec::new(),
            senders: VecDeque::new(),
            owners: HashMap::new(),
            last,
        };
        let args = [Value::str(NAME), Value::U32(NOT_QUEUED)];
        server.ask(false, BROKER, "RequestName", &args, Asked::Name)?;
        let system = &mut server.system;
        system.match_signal(Some(OOMD), None, None, Some("Killed"))?;
        // It loads once, before the network: its state is known by now.
        let failed = [
            Value::strs(&["failed".to_owned()]),
            Value::strs(&[FIREWALL.to_owned()]),
        ];
        let member = "ListUnitsByPatterns";
        server.ask(true, MANAGER, member, &failed, Asked::Firewall)?;
        Ok(server)
    }

    /// The number given last.
    pub fn last(&self) -> u32 {
        self.last
    }

    /// Its connections, to wait on: until each can be read, and written
    /// while it wants to.
    pub fn fds(&self) -> impl Iterator<Item = (BorrowedFd<'_>, bool)> {
        [&self.bus, &self.system]
            .into_iter()
            .filter_map(|bus| Some((bus.fd()?, bus.wants_write())))
    }

    pub fn timeout(&self) -> Option<Duration> {
        self.bus
            .timeout()
            .into_iter()
            .chain(self.system.timeout())
            .min()
    }

    /// What came. An error: a bus is gone, and the server with it.
    pub fn process(&mut self) -> Result<Vec<News>, String> {
        let mut news = Vec::new();
        for event in self.bus.process()? {
            match event {
                Event::Call(call) => self.called(call, &mut news)?,
                Event::Reply { cookie, result } => {
                    let answer = result.ok().and_then(|v| v.into_iter().next());
                    self.answered(false, cookie, answer, &mut news)?;
                }
                Event::Signal(_) => {}
            }
        }
        for event in self.system.process()? {
            match event {
                Event::Reply { cookie, result } => {
                    let answer = result.ok().and_then(|v| v.into_iter().next());
                    self.answered(true, cookie, answer, &mut news)?;
                }
                Event::Signal(killed) => {
                    let group = killed.args.first().and_then(Value::as_str);
                    news.extend(group.and_then(app_in).map(News::Full));
                }
                Event::Call(_) => {}
            }
        }
        Ok(news)
    }

    /// One went: its app hears why, and its number ends.
    pub fn closed(&mut self, id: u32, why: Reason) {
        let Some(sender) = self.owners.remove(&id) else {
            return;
        };
        let args = [Value::U32(id), Value::U32(why as u32)];
        self.tell(&sender, "NotificationClosed", &args);
    }

    /// Pressed: the button `key`, or with `default` the whole of it. Its app
    /// may raise its window with `token`. If it is gone, [`News::Gone`];
    /// false if nobody is known to have sent it.
    pub fn pressed(&mut self, id: u32, key: &str, token: Option<String>) -> Result<bool, String> {
        self.did(id, Did::Press(key.to_owned(), token))
    }

    /// Answered with `text`; as `pressed`.
    pub fn replied(&mut self, id: u32, text: &str) -> Result<bool, String> {
        self.did(id, Did::Reply(text.to_owned()))
    }

    fn did(&mut self, id: u32, did: Did) -> Result<bool, String> {
        let Some(sender) = self.owners.get(&id).cloned() else {
            return Ok(false);
        };
        let args = [Value::str(&sender)];
        let what = Asked::There(id, did);
        self.ask(false, BROKER, "NameHasOwner", &args, what)?;
        Ok(true)
    }

    fn ask(
        &mut self,
        system: bool,
        to: (&str, &str, &str),
        member: &str,
        args: &[Value],
        what: Asked,
    ) -> Result<(), String> {
        let bus = if system {
            &mut self.system
        } else {
            &mut self.bus
        };
        let cookie = bus.call_async(to, member, args, Wait::Default)?;
        self.asked.push((system, cookie, what));
        Ok(())
    }

    /// A signal to that connection alone: no other app hears of it.
    fn tell(&mut self, sender: &str, member: &str, args: &[Value]) {
        if let Err(e) = self.bus.emit_to(sender, (PATH, NAME, member), args) {
            tracing::warn!("notifications: {member}: {e}");
        }
    }

    fn called(&mut self, call: Incoming, news: &mut Vec<News>) -> Result<(), String> {
        match call.member.as_str() {
            "GetCapabilities" => {
                let can = CAPABILITIES.map(str::to_owned);
                call.reply(&[Value::strs(&can)]);
            }
            "GetServerInformation" => {
                let version = env!("CARGO_PKG_VERSION");
                call.reply(&["Beize", "Beize", version, "1.3"].map(Value::str));
            }
            "CloseNotification" => {
                let id = call.args.first().and_then(Value::as_u64);
                let id = id.and_then(|id| u32::try_from(id).ok()).unwrap_or(0);
                let its = self.owners.get(&id) == Some(&call.sender);
                call.reply(&[]);
                if its {
                    self.not_shown_yet(id);
                    self.closed(id, Reason::Closed);
                    news.push(News::Close(id));
                }
            }
            "Notify" => {
                let Some((replaces, notice)) = notice(&call.args) else {
                    call.fail(
                        "org.freedesktop.DBus.Error.InvalidArgs",
                        "Not a notification",
                    );
                    return Ok(());
                };
                let sender = call.sender.clone();
                let id = if self.owners.get(&replaces) == Some(&sender) {
                    replaces
                } else {
                    self.next()
                };
                self.owners.insert(id, sender);
                self.came(call, id, notice, news)?;
            }
            _ => call.fail("org.freedesktop.DBus.Error.UnknownMethod", "No such method"),
        }
        Ok(())
    }

    /// A number no notification has; 0 is none.
    fn next(&mut self) -> u32 {
        loop {
            self.last = self.last.wrapping_add(1).max(1);
            if !self.owners.contains_key(&self.last) {
                return self.last;
            }
        }
    }

    /// Taken back before its app was known.
    fn not_shown_yet(&mut self, id: u32) {
        for (_, sender) in &mut self.senders {
            if let Sender::Asking(waiting) = sender {
                waiting.retain(|(_, waits, _)| *waits != id);
            }
        }
    }

    fn came(
        &mut self,
        call: Incoming,
        id: u32,
        notice: Notice,
        news: &mut Vec<News>,
    ) -> Result<(), String> {
        let sender = call.sender.clone();
        match self.senders.iter_mut().find(|(name, _)| *name == sender) {
            Some((_, Sender::Known(app))) => {
                call.reply(&[Value::U32(id)]);
                news.push(News::Show {
                    id,
                    app: app.clone(),
                    notice,
                });
            }
            Some((_, Sender::Asking(waiting))) => {
                // One too many has no answer but that it failed.
                if waiting.len() < WAITING {
                    waiting.push((call, id, notice));
                } else {
                    self.owners.remove(&id);
                }
            }
            None => {
                // A name is never another's later: forgotten, it is asked for
                // again. Never one still asked for, whose would be lost.
                if self.senders.len() >= SENDERS
                    && let Some(at) = self
                        .senders
                        .iter()
                        .position(|(_, s)| matches!(s, Sender::Known(_)))
                {
                    self.senders.remove(at);
                }
                let waiting = Sender::Asking(vec![(call, id, notice)]);
                self.senders.push_back((sender.clone(), waiting));
                self.ask_process(sender.clone(), Asked::Process(sender))?;
            }
        }
        Ok(())
    }

    fn ask_process(&mut self, sender: String, what: Asked) -> Result<(), String> {
        let args = [Value::Str(sender)];
        self.ask(false, BROKER, "GetConnectionUnixProcessID", &args, what)
    }

    fn answered(
        &mut self,
        system: bool,
        cookie: u64,
        answer: Option<Value>,
        news: &mut Vec<News>,
    ) -> Result<(), String> {
        let at = self
            .asked
            .iter()
            .position(|(on, c, _)| *on == system && *c == cookie);
        let Some(at) = at else {
            return Ok(());
        };
        let (_, _, what) = self.asked.swap_remove(at);
        let number = answer
            .as_ref()
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok());
        let unit = answer.as_ref().and_then(Value::as_str).and_then(unit_of);
        match what {
            Asked::Name => {
                /// `DBUS_REQUEST_NAME_REPLY_PRIMARY_OWNER`.
                const OURS: u32 = 1;
                if number != Some(OURS) {
                    return Err(format!("{NAME} is another's"));
                }
            }
            Asked::Firewall => {
                if answer.is_some_and(|units| !units.items().is_empty()) {
                    news.push(News::NoFirewall);
                }
            }
            Asked::Process(sender) => match number {
                Some(pid) => {
                    let what = Asked::SystemUnit(sender, pid);
                    self.ask(true, MANAGER, "GetUnitByPID", &[Value::U32(pid)], what)?;
                }
                None => self.known(&sender, None, news),
            },
            Asked::SystemUnit(sender, pid) => match unit.as_deref().and_then(sandboxed) {
                Some(app) => {
                    let what = Asked::Again(sender.clone(), pid, Some(app));
                    self.ask_process(sender, what)?;
                }
                None => {
                    let what = Asked::OwnUnit(sender, pid);
                    self.ask(false, MANAGER, "GetUnitByPID", &[Value::U32(pid)], what)?;
                }
            },
            Asked::OwnUnit(sender, pid) => {
                let app = unit.as_deref().and_then(app_of);
                self.ask_process(sender.clone(), Asked::Again(sender, pid, app))?;
            }
            Asked::Again(sender, pid, app) => {
                let app = app.filter(|_| number == Some(pid));
                self.known(&sender, app, news);
            }
            Asked::There(id, did) => {
                let sender = self.owners.get(&id).cloned();
                let there = answer.as_ref().and_then(Value::as_bool) == Some(true);
                match sender {
                    Some(sender) if there => {
                        let mut tell = |member, what: &str| {
                            self.tell(&sender, member, &[Value::U32(id), Value::str(what)]);
                        };
                        match did {
                            Did::Press(key, token) => {
                                if let Some(token) = token {
                                    tell("ActivationToken", &token);
                                }
                                tell("ActionInvoked", &key);
                            }
                            Did::Reply(text) => tell("NotificationReplied", &text),
                        }
                        self.closed(id, Reason::Dismissed);
                    }
                    _ => {
                        self.owners.remove(&id);
                        news.push(News::Gone(id));
                    }
                }
            }
        }
        Ok(())
    }

    /// `sender` is the app `app`: what waited for that is shown.
    fn known(&mut self, sender: &str, app: Option<String>, news: &mut Vec<News>) {
        let Some((_, state)) = self.senders.iter_mut().find(|(name, _)| name == sender) else {
            return;
        };
        let before = std::mem::replace(state, Sender::Known(app.clone()));
        if let Sender::Asking(waiting) = before {
            for (call, id, notice) in waiting {
                call.reply(&[Value::U32(id)]);
                news.push(News::Show {
                    id,
                    app: app.clone(),
                    notice,
                });
            }
        }
    }
}

/// Has the shell show `title` and `text`, from the program that calls this.
pub fn send(bus: &Bus, title: &str, text: &str) -> Result<(), String> {
    let args = [
        Value::str(""),
        Value::U32(0),
        Value::str(""),
        Value::str(title),
        Value::str(text),
        Value::strs(&[]),
        Value::dict(Vec::new()),
        Value::I32(-1),
    ];
    bus.call(NAME, PATH, NAME, "Notify", &args)?;
    Ok(())
}

/// The arguments of `Notify`: the number it replaces, and what it shows. The
/// app's name and icon, how long it wants to stay and how much it presses are
/// not looked at (ADR 0040 §3).
fn notice(args: &[Value]) -> Option<(u32, Notice)> {
    let [_, replaces, _, title, text, actions, hints, _] = args else {
        return None;
    };
    let mut notice = Notice {
        title: line(title.as_str()?, TITLE),
        text: line(text.as_str()?, TEXT),
        origin: hints
            .get("x-kde-origin-name")
            .and_then(Value::as_str)
            .map(|origin| line(origin, ORIGIN))
            .filter(|origin| !origin.is_empty()),
        reply: hints
            .get("x-kde-reply-placeholder-text")
            .and_then(Value::as_str)
            .map(|says| line(says, LABEL))
            .unwrap_or_default(),
        transient: hints.get("transient").and_then(Value::as_bool) == Some(true),
        ..Notice::default()
    };
    for [key, label] in actions.str_list().as_chunks().0 {
        let label = line(label, LABEL);
        match key.as_str() {
            "default" => notice.opens = true,
            // Chromium adds one to every web page's; it is in its settings.
            "settings" => {}
            _ if label.is_empty() || notice.buttons.len() == BUTTONS => {}
            _ => notice.buttons.push((key.clone(), label)),
        }
    }
    if notice.title.is_empty() {
        notice.title = std::mem::take(&mut notice.text);
    }
    if notice.title.is_empty() {
        return None;
    }
    Some((u32::try_from(replaces.as_u64()?).ok()?, notice))
}

/// `text` in one line of at most `most` characters, its spaces as one, without
/// characters that are not seen or turn the direction of others.
fn line(text: &str, most: usize) -> String {
    let mut line = String::new();
    let mut kept = 0;
    // Looked at no further than a line of nothing but these would go.
    for c in text.chars().take(most * 8) {
        if kept == most {
            break;
        }
        let c = if c.is_control() || c.is_whitespace() {
            if line.is_empty() || line.ends_with(' ') {
                continue;
            }
            ' '
        } else if matches!(c,
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
            | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
        {
            continue;
        } else {
            c
        };
        line.push(c);
        kept += 1;
    }
    line.truncate(line.trim_end().len());
    line
}

/// The unit at a service manager's object `path`, which writes every byte but
/// letters and digits as `_xx`.
fn unit_of(path: &str) -> Option<String> {
    let label = path.strip_prefix("/org/freedesktop/systemd1/unit/")?;
    unescaped(label, "_")
}

/// The app whose sandbox has the bus that is `unit`.
fn sandboxed(unit: &str) -> Option<String> {
    let of_mine = format!("@{}.service", super::polkit::own_uid());
    let id = unit
        .strip_prefix("beize-app-bus-")?
        .strip_suffix(&of_mine)?;
    unescaped(id, "\\x")
}

/// The app started as `unit` (`apps::start`).
fn app_of(unit: &str) -> Option<String> {
    let (id, _) = unit
        .strip_prefix("app-")?
        .strip_suffix(".service")?
        .rsplit_once('@')?;
    unescaped(id, "\\x")
}

/// The app of the person's that ran in the control group `path`: in the
/// person's own service manager, or in its sandbox.
fn app_in(path: &str) -> Option<String> {
    let persons = format!("/user-{}.slice/", super::polkit::own_uid());
    let mut units = path.split_once(&persons)?.1.split('/');
    units.find_map(app_of)
}

/// `text` with each `mark` and the two hex digits after it as their byte.
fn unescaped(text: &str, mark: &str) -> Option<String> {
    let mut parts = text.split(mark);
    let mut bytes = parts.next()?.as_bytes().to_vec();
    for part in parts {
        let (digits, rest) = part.split_at_checked(2)?;
        bytes.push(u8::from_str_radix(digits, 16).ok()?);
        bytes.extend_from_slice(rest.as_bytes());
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(title: &str, text: &str, actions: &[&str], hints: Vec<(&str, Value)>) -> Vec<Value> {
        let actions: Vec<String> = actions.iter().map(|&a| a.to_owned()).collect();
        vec![
            Value::str("Beize"),
            Value::U32(7),
            Value::str("shield"),
            Value::str(title),
            Value::str(text),
            Value::strs(&actions),
            Value::dict(hints),
            Value::I32(0),
        ]
    }

    #[test]
    fn a_notification_is_its_text_its_page_and_two_buttons() {
        let hints = vec![
            ("x-kde-origin-name", Value::str("web.example")),
            ("urgency", Value::Byte(2)),
            ("x-kde-reply-placeholder-text", Value::str("To\nMia")),
        ];
        let actions = [
            "default",
            "",
            "inline-reply",
            "Reply",
            "settings",
            "Settings",
            "1",
            "Mark as Read",
            "2",
            "More",
        ];
        let (replaces, got) = notice(&args("Mia", "Are we\n still on?", &actions, hints)).unwrap();
        assert_eq!(replaces, 7);
        assert_eq!(
            got,
            Notice {
                title: "Mia".into(),
                text: "Are we still on?".into(),
                origin: Some("web.example".into()),
                buttons: vec![
                    (REPLY.into(), "Reply".into()),
                    ("1".into(), "Mark as Read".into())
                ],
                reply: "To Mia".into(),
                opens: true,
                transient: false,
            }
        );
    }

    #[test]
    fn one_without_a_title_has_its_text_as_that_and_an_empty_one_is_none() {
        let (_, got) = notice(&args(" ", "Done", &[], vec![])).unwrap();
        assert_eq!((got.title.as_str(), got.text.as_str()), ("Done", ""));
        assert_eq!(notice(&args("\u{200b}", "\n", &[], vec![])), None);
        assert_eq!(notice(&[Value::str("x")]), None);
    }

    #[test]
    fn a_line_hides_and_turns_nothing_and_ends() {
        assert_eq!(line("a\u{202e}b\u{2066}c\u{200b}\t\r\n d ", 20), "abc d");
        assert_eq!(line(&"x".repeat(1000), 5), "xxxxx");
        assert_eq!(line(&"\u{200b}".repeat(100_000), 5), "");
    }

    #[test]
    fn the_app_is_the_one_of_the_unit_and_only_the_persons() {
        let uid = super::super::polkit::own_uid();
        let path = format!(
            "/org/freedesktop/systemd1/unit/beize_2dapp_2dbus_2dtest_5cx2dapp_40{uid}_2eservice"
        );
        let unit = unit_of(&path).unwrap();
        assert_eq!(sandboxed(&unit).as_deref(), Some("test-app"));
        let other = format!("beize-app-bus-test\\x2dapp@{}.service", uid + 1);
        assert_eq!(sandboxed(&other), None);
        assert_eq!(sandboxed("user@1000.service"), None);
        assert_eq!(
            app_of("app-beize\\x2dterminal@0123456789abcdef.service").as_deref(),
            Some("beize-terminal")
        );
        let group = |uid: u32| {
            format!(
                "/user.slice/user-{uid}.slice/user-{uid}-apps.slice/app-test\\x2dapp@{uid}.service"
            )
        };
        assert_eq!(app_in(&group(uid)).as_deref(), Some("test-app"));
        assert_eq!(app_in(&group(uid + 1)), None);
        // Not started as an app, whatever it is called.
        assert_eq!(app_of("brave@1.service"), None);
        assert_eq!(app_of("app-a\\xzz@1.service"), None);
    }
}

//! logind for the Beize menu (ADR 0028 §3): sleep, restart, shut down and
//! log out, as GNOME asks logind over the system bus
//! (`org.freedesktop.login1`). polkit decides: logind's own rules let the
//! active local session do it without asking (`allow_active`); the shell
//! runs beside the session in the user's service manager, and polkit takes
//! the user's display session for it (`sd_uid_get_display`). logind elects
//! that display when a session starts, not when beize-session makes tty1 a
//! Wayland session (SetType): with an earlier login elsewhere it stays
//! there, and polkit asks for a password – a gap in logind, patch for
//! upstream prepared (`~/upstream/systemd-logind-display`).

use std::ffi::{c_char, c_int};
use std::os::fd::OwnedFd;
use std::ptr;
use std::time::Duration;

use rustix::time::{ClockId, clock_gettime};

use super::bus::{Bus, Event, Value};
use super::{c, class, errno, free, seat, take};

const LOGIN: &str = "org.freedesktop.login1";
const LOGIN_PATH: &str = "/org/freedesktop/login1";
const LOGIN_MANAGER: &str = "org.freedesktop.login1.Manager";
/// beize-login's socket for sessions (beize_login::SESSION_SOCKET).
const BEIZE_LOGIN: &str = "/run/beize-login/session";

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_uid_get_display(uid: u32, session: *mut *mut c_char) -> c_int;
    fn sd_uid_get_sessions(
        uid: u32,
        require_active: c_int,
        sessions: *mut *mut *mut c_char,
    ) -> c_int;
    fn sd_session_get_type(session: *const c_char, kind: *mut *mut c_char) -> c_int;
    fn sd_session_get_state(session: *const c_char, state: *mut *mut c_char) -> c_int;
}

unsafe extern "C" {
    fn getuid() -> u32;
}

/// What the Beize menu asks of the computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Sleep,
    Restart,
    ShutDown,
}

impl Power {
    /// logind's method, and the one that asks whether it may.
    fn methods(self) -> (&'static str, &'static str) {
        match self {
            Power::Sleep => ("Suspend", "CanSuspend"),
            Power::Restart => ("Reboot", "CanReboot"),
            Power::ShutDown => ("PowerOff", "CanPowerOff"),
        }
    }
}

/// `uid`'s session on seat 0 that a desktop runs in: class user, type
/// wayland, not closing – not a console login, not one on its way out (with
/// KillUserProcesses=no logind keeps those, `closing`). Read from what logind
/// keeps in /run, so it answers at once, whether or not logind does.
pub fn desktop_session(uid: u32) -> Option<String> {
    type Get = unsafe extern "C" fn(*const c_char, *mut *mut c_char) -> c_int;
    let text = |session: &str, get: Get| {
        let session = c(session).ok()?;
        let mut value = ptr::null_mut();
        // SAFETY: a NUL-ended id and a valid out pointer; the result is ours.
        let r = unsafe { get(session.as_ptr(), &mut value) };
        // SAFETY: allocated by sd-login, or null.
        (r >= 0).then(|| unsafe { take(value) }).flatten()
    };
    let mut list = ptr::null_mut();
    // SAFETY: a valid out pointer; the list and its strings are ours.
    if unsafe { sd_uid_get_sessions(uid, 0, &mut list) } <= 0 || list.is_null() {
        return None;
    }
    let mut sessions = Vec::new();
    let mut at = list;
    // SAFETY: a list of strings that ends with null, each allocated by
    // sd-login and taken once; then the list itself.
    unsafe {
        while !(*at).is_null() {
            sessions.extend(take(*at));
            at = at.add(1);
        }
        free(list.cast());
    }
    sessions.into_iter().find(|id| {
        seat(id).as_deref() == Ok("seat0")
            && class(id).as_deref() == Ok("user")
            && text(id, sd_session_get_type).as_deref() == Some("wayland")
            && matches!(
                text(id, sd_session_get_state).as_deref(),
                Some("online" | "active")
            )
    })
}

/// Calls `member` of logind's manager on the system bus with `args`.
fn call(member: &str, args: &[Value]) -> Result<Vec<Value>, String> {
    let bus = Bus::system()?;
    Ok(bus.call(LOGIN, LOGIN_PATH, LOGIN_MANAGER, member, args)?)
}

/// Sleeps, restarts or shuts down the computer, without asking for a
/// password (`interactive` false: polkit's rules decide, as for GNOME).
pub fn power(what: Power) -> Result<(), String> {
    call(what.methods().0, &[Value::Bool(false)]).map(drop)
}

/// Whether `what` may be done now: logind's answer – "yes", "challenge"
/// (polkit would ask for a password), "no", "na" (the machine cannot).
pub fn can(what: Power) -> Result<String, String> {
    let reply = call(what.methods().1, &[])?;
    reply
        .first()
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "no answer".into())
}

/// Without logind's delay for sleep: how long until it is asked for again.
const DELAY_AGAIN: Duration = Duration::from_secs(30);

/// `slept` as the password was given, for the session it opens:
/// `beize-login` sets it for `beize-session`, that for the compositor.
pub const SLEPT: &str = "BEIZE_SLEPT";

/// How long the computer slept since it started: the kernel's own count,
/// which no one has to hear. Read a moment apart, its two clocks differ by
/// that moment: the closest of a few readings.
pub fn slept() -> Duration {
    let read = |clock| Duration::try_from(clock_gettime(clock)).unwrap_or_default();
    (0..3)
        .map(|_| {
            let awake = read(ClockId::Monotonic);
            read(ClockId::Boottime).saturating_sub(awake)
        })
        .min()
        .unwrap_or_default()
}

/// Whether the computer slept since `then`, an earlier `slept`. Far below any
/// sleep, far above what lies between two readings.
pub fn slept_since(then: Duration) -> bool {
    slept().saturating_sub(then) > Duration::from_millis(20)
}

/// `slept` as the password for this session was given; now, where no one
/// says so (a session of the console's login).
pub fn slept_at_sign_in() -> Duration {
    std::env::var(SLEPT)
        .ok()
        .and_then(|ns| ns.parse().ok())
        .map_or_else(slept, Duration::from_nanos)
}

/// What logind says to a session that can lock itself.
pub enum Lock {
    /// `loginctl lock-session`.
    Asked,
    /// The computer sleeps once this is dropped, or after logind's
    /// `InhibitDelayMaxSec=`. None: logind gave no delay, and does not wait.
    BeforeSleep(Option<OwnedFd>),
    /// It woke, or did not sleep after all.
    Awake,
    /// The computer goes down once this is dropped, as for `BeforeSleep`.
    GoesDown(Option<OwnedFd>),
    /// It does not go down after all.
    StaysUp,
}

/// Tells `lock` when logind wants `session` locked, until it says no
/// more or the bus is gone: for a thread of its own. Between two sleeps it
/// holds logind's delay if it `delays`, as GNOME's shell does (`Inhibit`):
/// not the greeter, which has nothing to lock, and logind asks polkit for
/// it, which each start would then wait for. logind's `Unlock` is not heard:
/// any program of the user may send it.
///
/// What came before it listened no signal says: a sleep that is on its way
/// then is one it hears of now, and one that is over since `heard` (`slept`)
/// locks. Until 25.12. a session that started as the computer went to sleep was
/// open for whoever woke it. `heard` is `slept` as it last listened, for the
/// next call.
pub fn follow_locks(
    session: &str,
    delays: bool,
    heard: &mut Duration,
    mut lock: impl FnMut(Lock) -> bool,
) -> Result<(), String> {
    let mut bus = Bus::system()?;
    let manager = (LOGIN, LOGIN_PATH, LOGIN_MANAGER);
    let path = bus.call(
        LOGIN,
        LOGIN_PATH,
        LOGIN_MANAGER,
        "GetSession",
        &[Value::str(session)],
    )?;
    let path = path.first().and_then(Value::as_str).ok_or("no path")?;
    let of_session = Some("org.freedesktop.login1.Session");
    bus.match_signal(Some(LOGIN), Some(path), of_session, Some("Lock"))?;
    for prepares in ["PrepareForSleep", "PrepareForShutdown"] {
        bus.match_signal(
            Some(LOGIN),
            Some(LOGIN_PATH),
            Some(LOGIN_MANAGER),
            Some(prepares),
        )?;
    }
    let delay = |bus: &Bus| {
        if !delays {
            return None;
        }
        let args = [
            "sleep:shutdown",
            "Beize",
            "Leaves the screen as it should be",
            "delay",
        ]
        .map(Value::str);
        bus.call_for_fd(manager, "Inhibit", &args)
            .inspect_err(|e| tracing::warn!("sleep and shutdown will not wait for the screen: {e}"))
            .ok()
    };
    let mut held = delay(&bus);
    let mut asleep = goes_to_sleep(&bus)?;
    if asleep {
        if !lock(Lock::BeforeSleep(held.take())) {
            return Ok(());
        }
    } else if slept_since(*heard) && !lock(Lock::Asked) {
        return Ok(());
    }
    loop {
        *heard = slept();
        for event in bus.process()? {
            let Event::Signal(signal) = event else {
                continue;
            };
            let begins = signal.args.first().and_then(Value::as_bool) == Some(true);
            let on = match signal.member.as_str() {
                "Lock" => lock(Lock::Asked),
                "PrepareForSleep" if begins => {
                    asleep = true;
                    lock(Lock::BeforeSleep(held.take()))
                }
                "PrepareForSleep" => {
                    // First the word, then the next delay: logind and
                    // polkit take their time for it, as everything wakes.
                    // Both are there already if the delay asked for again
                    // (below) came before this signal.
                    let on = !std::mem::take(&mut asleep) || lock(Lock::Awake);
                    held = held.take().or_else(|| delay(&bus));
                    on
                }
                "PrepareForShutdown" if begins => lock(Lock::GoesDown(held.take())),
                "PrepareForShutdown" => {
                    let on = lock(Lock::StaysUp);
                    held = delay(&bus);
                    on
                }
                _ => true,
            };
            if !on {
                return Ok(());
            }
        }
        // logind says that a sleep is over also if it failed, but not once it
        // was started again meanwhile: the delay is asked for again, and
        // while it sleeps or shuts down logind gives none (`method_inhibit`).
        bus.wait_at_most((delays && held.is_none()).then_some(DELAY_AGAIN))?;
        if held.is_none() {
            held = delay(&bus);
            if held.is_some() && std::mem::take(&mut asleep) && !lock(Lock::Awake) {
                return Ok(());
            }
        }
    }
}

/// Whether logind is putting the computer to sleep: it said so already.
fn goes_to_sleep(bus: &Bus) -> Result<bool, String> {
    let reply = bus.call(
        LOGIN,
        LOGIN_PATH,
        "org.freedesktop.DBus.Properties",
        "Get",
        &[Value::str(LOGIN_MANAGER), Value::str("PreparingForSleep")],
    )?;
    Ok(reply.first().and_then(|v| v.plain().as_bool()) == Some(true))
}

/// Ends the desktop's session, as macOS' "Log Out": logind stops its
/// processes, the desktop with them. It is the one beize-session put into
/// the desktop's environment (`XDG_SESSION_ID`) – not logind's choice of the
/// user's display, which may be an earlier login elsewhere (a serial
/// console) – else, without it, that display.
pub fn log_out() -> Result<(), String> {
    // With Beize's login, it switches to the greeter first and ends the
    // session once that shows (ADR 0036 §1.4): no console in between. The
    // start without the desktop has none – logind alone, then.
    if let Ok(mut stream) = std::os::unix::net::UnixStream::connect(BEIZE_LOGIN) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        beize_varlink::write_message(
            &mut stream,
            "{\"method\":\"io.beize.Session.Logout\",\"parameters\":{}}",
        )
        .map_err(|e| format!("asking beize-login: {e}"))?;
        let reply = beize_varlink::read_message(&mut stream, 4096)
            .map_err(|e| format!("beize-login's answer: {e}"))?
            .ok_or("beize-login closed the connection")?;
        if !reply.expose().contains("\"error\"") {
            return Ok(());
        }
        // Not the desktop's shell asking (beize-login knows its callers by
        // their cgroup): logind ends the session, as it lets its user.
    }
    let session = match std::env::var("XDG_SESSION_ID") {
        Ok(id) if !id.is_empty() => id,
        _ => {
            let mut session = ptr::null_mut();
            // SAFETY: valid out pointer; the result is ours (`take`).
            let r = unsafe { sd_uid_get_display(getuid(), &mut session) };
            if r < 0 {
                return Err(format!("the desktop's session: {}", errno(r)));
            }
            // SAFETY: allocated by sd_uid_get_display.
            unsafe { take(session) }.ok_or("no desktop session")?
        }
    };
    call("TerminateSession", &[Value::str(&session)]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sleep_is_seen_afterwards() {
        let now = slept();
        assert!(!slept_since(now));
        // Not this machine's, whose clocks may never have slept: one before.
        assert!(!slept_since(now + Duration::from_secs(5)));
        if let Some(before) = now.checked_sub(Duration::from_secs(1)) {
            assert!(slept_since(before));
        }
    }
}

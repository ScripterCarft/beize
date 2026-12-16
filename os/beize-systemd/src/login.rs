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
use std::ptr;

use super::bus::{Bus, Value};
use super::{errno, take};

const LOGIN: &str = "org.freedesktop.login1";
const LOGIN_PATH: &str = "/org/freedesktop/login1";
const LOGIN_MANAGER: &str = "org.freedesktop.login1.Manager";
/// beize-login's socket for sessions (beize_login::SESSION_SOCKET).
const BEIZE_LOGIN: &str = "/run/beize-login/session";

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_uid_get_display(uid: u32, session: *mut *mut c_char) -> c_int;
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
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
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

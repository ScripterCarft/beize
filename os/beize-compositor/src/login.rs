//! The compositor between beize-login and the person (ADR 0036): in the
//! greeter's session it shows the greeter's screen in place of the shell,
//! and in every session it tells the supervisor once its first frame shows
//! – only then does the greeter go, so that the screen never shows the
//! console between the two. The greeter's own shows with its password
//! field, not with a background alone; without a screen connected it says
//! that instead: both are how a start ends well (boot-health).

use std::cell::Cell;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use smithay::reexports::calloop::{LoopHandle, channel};
use tracing::{info, warn};

use crate::state::State;

/// beize-login's socket for compositors (`beize_login::SESSION_SOCKET`).
const SESSION_SOCKET: &str = "/run/beize-login/session";

/// Whether this compositor runs in the greeter's session (logind's class
/// `greeter`), not a person's.
pub fn greeter() -> bool {
    static GREETER: OnceLock<bool> = OnceLock::new();
    *GREETER.get_or_init(|| {
        let Ok(session) = std::env::var("XDG_SESSION_ID") else {
            return false;
        };
        beize_systemd::class(&session).is_ok_and(|class| class == "greeter")
    })
}

/// The unit whose client is trusted as the shell: the greeter's screen in
/// the greeter's session, Beize's shell in every other.
pub fn shell_unit() -> &'static str {
    if greeter() {
        "beize-login-ui.service"
    } else {
        "beize-shell.service"
    }
}

/// Tells `ended` (false: before it was ready) each time a start of the shell
/// failed: systemd knows it also of one that never connected here, and how
/// long one may take is its unit's to say (#40).
pub fn follow_shell(ended: channel::Sender<bool>) {
    let follows = std::thread::Builder::new()
        .name("shell's unit".into())
        .spawn(move || {
            // The greeter needs no bus, and none is started for this.
            while let Err(e) =
                beize_systemd::unit::follow_failed_starts(shell_unit(), !greeter(), || {
                    ended.send(false).is_ok()
                })
            {
                // systemd started itself again (an update), say.
                warn!("the shell's unit is not followed, tried again: {e}");
                std::thread::sleep(crate::lock::BUS_AGAIN);
            }
        });
    if let Err(e) = follows {
        warn!("the shell's unit: {e}");
    }
}

/// The unit whose client is trusted as the lock screen (`lock`).
pub const LOCK_UNIT: &str = "beize-lock.service";

/// The greeter's screen is drawn (`screen_ready`).
static SCREEN_READY: AtomicBool = AtomicBool::new(false);

/// The session's shell – the greeter's screen – is ready; whether that is
/// the greeter's for the first time.
pub fn screen_ready() -> bool {
    !SCREEN_READY.swap(true, Ordering::Relaxed) && greeter()
}

/// Tells beize-login that the first frame shows
/// (`io.beize.Session.Ready`). The greeter's only with its screen: a
/// background without a password field is no way in, and beize-login would
/// take it for one – forget the starts that failed and never give VT 1 to
/// the console's login.
pub fn tell_shown() {
    if greeter() && !SCREEN_READY.load(Ordering::Relaxed) {
        warn!("not told beize-login: the greeter's screen is not ready");
        return;
    }
    tell("Ready", "the screen shows");
}

/// Tells beize-login that this session, not in front, is prepared
/// (`io.beize.Session.Prepared`): its shell is ready – the greeter's with
/// its password field –, so beize-login switches to it now (ADR 0036 §1.4,
/// "erst vorbereiten, dann umschalten").
pub fn tell_prepared() {
    if greeter() && !SCREEN_READY.load(Ordering::Relaxed) {
        warn!("not told beize-login: the greeter's screen is not ready");
        return;
    }
    tell("Prepared", "it is prepared");
}

/// Tells beize-login to switch now: nothing can be prepared behind
/// (`gpu::preparable`), the greeter's screen too comes only once in front.
pub fn tell_prepared_now() {
    tell("Prepared", "it is prepared as far as it can be");
}

/// Tells beize-login that no screen is connected
/// (`io.beize.Session.NoScreen`): the greeter waits for one, and the start
/// is none that failed.
pub fn tell_no_screen() {
    if greeter() {
        tell("NoScreen", "no screen is connected");
    }
}

/// Asks beize-login to unlock this session at the greeter
/// (`io.beize.Session.LockBroken`, ADR 0036 §1.5): it brings the greeter to
/// the front and answers once this account's password was given there; the
/// connection stays open until then. Its answer – or none, beize-login gone
/// or refusing – reaches the event loop as `greeter_unlocked` for the
/// locking `period`.
pub fn ask_greeter_to_unlock(handle: &LoopHandle<'static, State>, period: u64) {
    let (says, said) = channel::channel::<bool>();
    let token = Rc::new(Cell::new(None));
    let own = Rc::clone(&token);
    let heard = handle.insert_source(said, move |event, _, state| match event {
        channel::Event::Msg(unlocked) => state.greeter_unlocked(period, unlocked),
        channel::Event::Closed => {
            if let Some(token) = own.take() {
                crate::sources::remove_later(&state.handle, token);
            }
        }
    });
    match heard {
        Ok(heard) => token.set(Some(heard)),
        Err(e) => {
            warn!("asking the greeter to unlock: {}", e.error);
            return;
        }
    }
    let spawned = std::thread::Builder::new()
        .name("unlock".into())
        .spawn(move || {
            let unlocked = match greeter_unlocks() {
                Ok(()) => true,
                Err(e) => {
                    warn!("the greeter does not unlock: {e}");
                    false
                }
            };
            let _ = says.send(unlocked);
        });
    if let Err(e) = spawned {
        warn!("no thread to ask the greeter to unlock: {e}");
    }
}

/// `LockBroken`, waiting as long as it takes: a person at the greeter.
fn greeter_unlocks() -> std::io::Result<()> {
    let mut stream = UnixStream::connect(SESSION_SOCKET)?;
    stream.write_all(b"{\"method\":\"io.beize.Session.LockBroken\",\"parameters\":{}}\0")?;
    let mut reply = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        if std::io::Read::read(&mut stream, &mut byte)? == 0 {
            return Err(std::io::Error::other("beize-login ended the call"));
        }
        if byte[0] == 0 {
            break;
        }
        if reply.len() >= 4096 {
            return Err(std::io::Error::other("an answer too long"));
        }
        reply.push(byte[0]);
    }
    let reply = String::from_utf8_lossy(&reply);
    if reply.contains("\"error\"") {
        return Err(std::io::Error::other(format!(
            "beize-login refused: {reply}"
        )));
    }
    Ok(())
}

/// Calls `method` on beize-login, on a thread of its own: the frame loop
/// never waits for it. Without beize-login – a desktop started from the
/// console in the start without the desktop's login – there is no one to
/// tell.
fn tell(method: &'static str, what: &'static str) {
    let spawned = std::thread::Builder::new()
        .name("login".into())
        .spawn(move || {
            let mut stream = match UnixStream::connect(SESSION_SOCKET) {
                Ok(stream) => stream,
                Err(e) => {
                    info!("no beize-login to tell that {what} ({e})");
                    return;
                }
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let call =
                format!("{{\"method\":\"io.beize.Session.{method}\",\"parameters\":{{}}}}\0");
            if let Err(e) = stream.write_all(call.as_bytes()) {
                warn!("telling beize-login that {what}: {e}");
                return;
            }
            // Its answer, so that the call is complete before the connection
            // goes; what it says does not matter.
            let mut reply = [0u8; 256];
            let _ = std::io::Read::read(&mut stream, &mut reply);
            info!("told beize-login that {what}");
        });
    if let Err(e) = spawned {
        warn!("no thread to tell beize-login: {e}");
    }
}

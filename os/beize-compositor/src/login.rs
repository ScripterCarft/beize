//! The compositor between beize-login and the person (ADR 0036): in the
//! greeter's session it shows the greeter's screen in place of the shell,
//! and in every session it tells the supervisor once its first frame shows
//! – only then does the greeter go, so that the screen never shows the
//! console between the two.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::sync::OnceLock;
use std::time::Duration;

use tracing::{info, warn};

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

/// Tells beize-login that the first frame shows (`io.beize.Session.Ready`),
/// on a thread of its own: the frame loop never waits for it. Without
/// beize-login – a desktop started from the console in the start without
/// the desktop's login – there is no one to tell.
pub fn tell_shown() {
    let spawned = std::thread::Builder::new().name("login".into()).spawn(|| {
        let mut stream = match UnixStream::connect(SESSION_SOCKET) {
            Ok(stream) => stream,
            Err(e) => {
                info!("no beize-login to tell that the screen shows ({e})");
                return;
            }
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let call = b"{\"method\":\"io.beize.Session.Ready\",\"parameters\":{}}\0";
        if let Err(e) = stream.write_all(call) {
            warn!("telling beize-login that the screen shows: {e}");
            return;
        }
        // Its answer, so that the call is complete before the connection
        // goes; what it says does not matter.
        let mut reply = [0u8; 256];
        let _ = std::io::Read::read(&mut stream, &mut reply);
        info!("told beize-login that the screen shows");
    });
    if let Err(e) = spawned {
        warn!("no thread to tell beize-login: {e}");
    }
}

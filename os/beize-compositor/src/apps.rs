//! The apps the compositor opens itself: a terminal with Ctrl+Alt+T. The
//! desktop starts with none, as macOS' (the dock starts apps). Started in the user's service manager (beize-systemd,
//! `apps`), never as the compositor's children: they would inherit its
//! sandbox (ADR 0027 §9).

/// The terminal (`os/beize-terminal`).
const TERMINAL: &str = "beize-terminal";

/// The lock screen (`lock`), a unit of the session's own: not a child in
/// the compositor's sandbox, and back when it crashes. Restarted: the one
/// of the lock before may still be on its way out.
pub fn start_lock() {
    let unit = crate::login::LOCK_UNIT;
    let spawned = std::thread::Builder::new()
        .name("lock".into())
        .spawn(move || {
            if let Err(e) = beize_systemd::Manager::connect().and_then(|m| m.restart(unit)) {
                tracing::error!("starting {unit}: {e}");
            }
        });
    if let Err(e) = spawned {
        tracing::error!("starting {unit}: {e}");
    }
}

/// Opens a new terminal window.
pub fn open_terminal() {
    beize_systemd::apps::start(TERMINAL, None);
}

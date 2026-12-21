//! The apps the compositor opens itself: a terminal with Ctrl+Alt+T. The
//! desktop starts with none, as macOS' (the dock starts apps). Started in the user's service manager (beize-systemd,
//! `apps`), never as the compositor's children: they would inherit its
//! sandbox (ADR 0027 §9).

/// The terminal (`os/beize-terminal`).
const TERMINAL: &str = "beize-terminal";

/// What to do with the lock screen's unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockScreen {
    /// A new process, also where that of the lock before still leaves.
    Anew,
    /// One, unless it runs or starts already.
    Start,
    Stop,
}

/// The lock screen (`lock`), a unit of the session's own: not a child in
/// the compositor's sandbox, and back when it crashes.
pub fn lock_screen(what: LockScreen) {
    let unit = crate::login::LOCK_UNIT;
    let spawned = std::thread::Builder::new()
        .name("lock".into())
        .spawn(move || {
            let done = beize_systemd::Manager::connect().and_then(|m| match what {
                LockScreen::Anew => m.restart(unit).map(drop),
                LockScreen::Start => m.start(unit).map(drop),
                LockScreen::Stop => m.stop(unit),
            });
            if let Err(e) = done {
                tracing::error!("{unit}, {what:?}: {e}");
            }
        });
    if let Err(e) = spawned {
        tracing::error!("{unit}, {what:?}: {e}");
    }
}

/// Opens a new terminal window.
pub fn open_terminal() {
    beize_systemd::apps::start(TERMINAL, None);
}

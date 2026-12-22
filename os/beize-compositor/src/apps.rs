//! The apps the compositor opens itself: a terminal with Ctrl+Alt+T. The
//! desktop starts with none, as macOS' (the dock starts apps). Started in the user's service manager (beize-systemd,
//! `apps`), never as the compositor's children: they would inherit its
//! sandbox (ADR 0027 §9).

use std::sync::LazyLock;
use std::sync::mpsc::{Sender, channel};

use crate::lock::Do;

/// The terminal (`os/beize-terminal`).
const TERMINAL: &str = "beize-terminal";

/// The lock screen (`lock`), a unit of the session's own: not a child in
/// the compositor's sandbox, and back when it crashes. One thread asks
/// systemd, in order: a stop that overtook the next start would leave the
/// session locked without a lock screen.
pub fn lock_screen(what: Do) {
    static JOBS: LazyLock<Option<Sender<Do>>> = LazyLock::new(|| {
        let (jobs, asked) = channel();
        std::thread::Builder::new()
            .name("lock".into())
            .spawn(move || asked.iter().for_each(ask_systemd))
            .inspect_err(|e| tracing::error!("no thread for the lock screen: {e}"))
            .ok()
            .map(|_| jobs)
    });
    if let Some(jobs) = &*JOBS
        && jobs.send(what).is_err()
    {
        tracing::error!("{what:?}: the lock screen's thread is gone");
    }
}

fn ask_systemd(what: Do) {
    let unit = crate::login::LOCK_UNIT;
    let done = beize_systemd::Manager::connect().and_then(|m| match what {
        Do::Anew => m.restart(unit).map(drop),
        Do::Start => m.start(unit).map(drop),
        Do::Stop => m.stop(unit),
        // Not systemd's (`State::lock_does`).
        Do::AskGreeter(_) => Ok(()),
    });
    if let Err(e) = done {
        tracing::error!("{unit}, {what:?}: {e}");
    }
}

/// Opens a new terminal window.
pub fn open_terminal() {
    beize_systemd::apps::start(TERMINAL, None);
}

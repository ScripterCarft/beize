//! `beize-session` – starts Beize's desktop in a login: the session
//! beize-login opens once the greeter's password was right, or the
//! greeter's own (ADR 0036), and a login on the console in the start
//! without the desktop. It stays in the login session as gnome-session and
//! startplasma do:
//!
//! 1. it tells the user's service manager about the session: its id for
//!    libseat, the session type (libseat passes it on to logind) and the
//!    compositor's socket for the apps the manager starts;
//! 2. it starts `beize-session.target`, which runs
//!    `beize-compositor.service` and binds systemd's
//!    `graphical-session.target` – in the greeter's session (class greeter)
//!    `beize-greeter.target`, the compositor with the greeter's screen;
//! 3. it waits: when the compositor ends, it takes the session's settings
//!    back and returns to the shell; when the login ends (SIGHUP, SIGTERM),
//!    it stops the desktop first.
//!
//! The compositor runs in the user's service manager, not under this
//! process: its own unit, sandbox and journal, as GNOME runs its shell.

use std::path::Path;
use std::process::ExitCode;

use beize_systemd::login::{SLEPT, slept_at_sign_in};
use beize_systemd::{self as systemd, Manager, UNIT, Watcher};

const TARGET: &str = "beize-session.target";
/// What the greeter's session starts instead (ADR 0036 §1.3).
const GREETER_TARGET: &str = "beize-greeter.target";
const COMPOSITOR: &str = "beize-compositor.service";
/// The compositor's socket: a fixed name, as mutter's and KWin's, since
/// each user has one compositor (beize-compositor binds the same).
const WAYLAND_DISPLAY: &str = "wayland-0";

unsafe extern "C" {
    fn getuid() -> u32;
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("beize-session: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    // SAFETY: getuid cannot fail.
    if unsafe { getuid() } == 0 {
        return Err("the desktop runs as a user, never as root: sign in with your account".into());
    }
    systemd::block_login_signals().map_err(at("blocking the login's signals"))?;
    let session = systemd::own_session()
        .map_err(|e| format!("not in a login session ({e}): sign in on the console first"))?;
    systemd::seat(&session).map_err(|e| {
        format!("the session has no seat ({e}): start the desktop at the computer itself")
    })?;
    // The greeter's session gets the greeter, every other the desktop.
    let wanted = match systemd::class(&session) {
        Ok(class) if class == "greeter" => GREETER_TARGET,
        _ => TARGET,
    };
    if wanted == TARGET
        && let Some(home) = std::env::var_os("HOME")
    {
        make_folders(Path::new(&home));
    }
    let manager = Manager::connect().map_err(at("connecting to the user's service manager"))?;
    let target = manager
        .unit_path(wanted)
        .map_err(at("loading the target"))?;
    let state = manager
        .property(&target, UNIT, "ActiveState")
        .map_err(at("the target's state"))?;
    // The compositor too: the target goes down first, and a login meanwhile
    // would have its environment taken back by the old session's end.
    let compositor = manager
        .unit_path(COMPOSITOR)
        .map_err(at("loading the compositor's unit"))?;
    let stopping = manager
        .property(&compositor, UNIT, "ActiveState")
        .map_err(at("the compositor's state"))?;
    if !matches!(state.as_str(), "inactive" | "failed")
        || !matches!(stopping.as_str(), "inactive" | "failed")
    {
        return Err("the desktop already runs, in another login".into());
    }

    // A login starts afresh: the service manager outlives logins (logind
    // keeps it a while, UserStopDelaySec=), and with it the units' start
    // limits – the greeter's screen, the compositor and the shell would
    // count the starts of earlier logins and refuse after a few quick ones
    // (16.12.). What counts is this login's own failures.
    if let Err(e) = manager.reset_failed() {
        eprintln!("beize-session: clearing the earlier logins' failures: {e}");
    }
    let environment = environment(&session);
    manager
        .set_environment(&environment)
        .map_err(at("setting the session's environment"))?;
    // Watched is the compositor, not the target: the target is ordered
    // after it, so on stopping it goes down first, and the compositor last.
    let mut desktop = Desktop {
        target: wanted,
        ..Desktop::default()
    };
    let watched = manager.watch(&compositor, &mut desktop, |manager| {
        manager.start(wanted).map_err(at("starting the target"))
    });
    // The settings belong to this login only.
    let names = environment
        .iter()
        .filter_map(|a| a.split_once('=').map(|(name, _)| name.to_owned()))
        .collect::<Vec<_>>();
    let unset = manager
        .unset_environment(&names)
        .map_err(at("taking the session's environment back"));
    watched?;
    unset?;
    if let Some(e) = desktop.error {
        return Err(e);
    }
    // Asked to stop, it stopped: no failure, however far the desktop had
    // come – the greeter is stopped so once a desktop shows, maybe before
    // its own showed (ADR 0036 §1.4), and a failure there would count
    // towards the console's login taking over.
    if desktop.stopping {
        return Ok(());
    }
    let journal = format!("see `journalctl --user -u {COMPOSITOR}`");
    if !desktop.started {
        // The target never came up – its screen gave up (the greeter's
        // `beize-login-ui`), the shell's start failed – while the
        // compositor may run on: PartOf= stops it only with a target that
        // was active. Left running, the next login would find the desktop
        // there and never start one (16.12.: each new greeter ended after
        // 25 ms). It goes before this login ends.
        manager
            .watch(&compositor, &mut Down, |manager| {
                manager.stop_job(COMPOSITOR)
            })
            .map_err(at("stopping the compositor"))?;
        return Err(format!("the desktop did not start; {journal}"));
    }
    let result = manager
        .property(&compositor, "org.freedesktop.systemd1.Service", "Result")
        .map_err(at("how the compositor ended"))?;
    if result != "success" {
        return Err(format!(
            "the compositor ended with an error ({result}); {journal}"
        ));
    }
    Ok(())
}

/// The folders everyone finds in their home, by the names the file dialog and
/// apps know them by (ADR 0039 §4). One that was removed comes back with the
/// next login, as macOS does not let them go. A failure is no reason not to
/// sign in.
fn make_folders(home: &Path) {
    for name in [
        "Desktop",
        "Documents",
        "Downloads",
        "Pictures",
        "Music",
        "Videos",
    ] {
        match std::fs::create_dir(home.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
                eprintln!("beize-session: the folder {name}: {e}");
            }
            _ => {}
        }
    }
}

/// Names the step that failed.
fn at(what: &str) -> impl Fn(String) -> String + '_ {
    move |e| format!("{what}: {e}")
}

/// What the user's service manager learns of this session.
fn environment(session: &str) -> Vec<String> {
    vec![
        format!("XDG_SESSION_ID={session}"),
        "XDG_SESSION_TYPE=wayland".into(),
        // Which desktop this is, for apps and portals (Desktop Entry
        // Specification, `OnlyShowIn`).
        "XDG_CURRENT_DESKTOP=Beize".into(),
        format!("WAYLAND_DISPLAY={WAYLAND_DISPLAY}"),
        // The compositor locks if the computer slept since the password.
        format!("{SLEPT}={}", slept_at_sign_in().as_nanos()),
    ]
}

/// The desktop's course: the start job of `beize-session.target`, then
/// the compositor's state.
#[derive(Default)]
struct Desktop {
    /// `beize-session.target` or the greeter's.
    target: &'static str,
    /// The start job is done: the compositor is ready.
    started: bool,
    /// The login ends, the desktop is being stopped.
    stopping: bool,
    error: Option<String>,
}

/// Waits for a stop job.
struct Down;

impl Watcher for Down {
    fn started(&mut self, _: &str) -> bool {
        false
    }

    fn changed(&mut self, _: &str) -> bool {
        true
    }

    fn signal(&mut self, _: &Manager) -> bool {
        true
    }
}

impl Watcher for Desktop {
    fn started(&mut self, result: &str) -> bool {
        // canceled (the login ended meanwhile), dependency (the compositor
        // failed), timeout …
        self.started = result == "done";
        self.started
    }

    fn changed(&mut self, state: &str) -> bool {
        // Before the job is done, the compositor may still be inactive (or
        // failed from an earlier login) with its job queued.
        !(self.started && matches!(state, "inactive" | "failed"))
    }

    fn signal(&mut self, manager: &Manager) -> bool {
        if self.stopping {
            return true;
        }
        self.stopping = true;
        match manager.stop(self.target) {
            Ok(()) => true,
            Err(e) => {
                self.error = Some(format!("stopping the desktop: {e}"));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_has_the_folders_and_keeps_what_is_there() {
        let home = std::env::temp_dir().join(format!("beize-session-{}", std::process::id()));
        std::fs::create_dir_all(home.join("Music/mine")).unwrap();
        make_folders(&home);
        make_folders(&home);
        assert_eq!(std::fs::read_dir(&home).unwrap().count(), 6);
        assert!(home.join("Music/mine").is_dir() && home.join("Downloads").is_dir());
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn tells_the_manager_the_session_and_the_socket() {
        assert_eq!(
            environment("3")[..4],
            [
                "XDG_SESSION_ID=3",
                "XDG_SESSION_TYPE=wayland",
                "XDG_CURRENT_DESKTOP=Beize",
                "WAYLAND_DISPLAY=wayland-0"
            ]
        );
    }

    #[test]
    fn ends_when_the_desktop_is_down_and_not_before() {
        let mut desktop = Desktop::default();
        // The target is inactive while its start job waits for the
        // compositor.
        assert!(desktop.changed("inactive"));
        assert!(desktop.started("done"));
        for state in ["active", "deactivating"] {
            assert!(desktop.changed(state), "{state}");
        }
        assert!(!desktop.changed("inactive"));

        let mut failed = Desktop::default();
        assert!(!failed.started("dependency"));
        assert!(!failed.started);
    }
}

//! What the updater does and what waits (ADR 0020), for the menu bar's dot,
//! the Beize menu and About Beize: its status file, followed by inotify, and
//! the check the person asked for.

use std::ffi::CStr;
use std::io::{Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use beize_ui::dialog::Dialog;
use beize_update_client::{self as client, Doing, Refused, STATUS_DIR, Status, error};
use rustix::fs::inotify;
use tracing::{info, warn};

use crate::{clock, menus};

/// When the updater last asked, in About.
const WHEN: &CStr = c"%a %-d %b at %H:%M";
/// So long without an answer from the server is worth a word, in seconds.
const LONG: u64 = 7 * 24 * 60 * 60;

pub struct Updates {
    /// On the status' directory: the updater replaces the file. None without
    /// the updater's socket, which makes it.
    watch: Option<OwnedFd>,
    status: Status,
    /// The check asked for in About: under way, and why the last was refused.
    asked: bool,
    refused: Option<Refused>,
    answer: Arc<Mutex<Option<Result<(), Refused>>>>,
    heard: UnixStream,
    says: Arc<UnixStream>,
}

/// What About Beize says below its title, and its button.
#[derive(Debug, PartialEq, Eq)]
pub struct About {
    pub lines: Vec<String>,
    pub action: &'static str,
    /// Its button waits: a check is under way.
    pub busy: bool,
}

impl Updates {
    pub fn new() -> std::io::Result<Updates> {
        let (heard, says) = UnixStream::pair()?;
        heard.set_nonblocking(true)?;
        let watch = watch()
            .inspect_err(|e| warn!("updates: {STATUS_DIR} is not watched: {e}"))
            .ok();
        let status = Status::read();
        info!("updates: {}", status.to_json());
        refresh();
        Ok(Updates {
            watch,
            status,
            asked: false,
            refused: None,
            answer: Arc::default(),
            heard,
            says: Arc::new(says),
        })
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn fds(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        [
            self.watch.as_ref().map(AsFd::as_fd),
            Some(self.heard.as_fd()),
        ]
        .into_iter()
        .flatten()
    }

    /// Reads what came; whether anything to show changed.
    pub fn changed(&mut self) -> bool {
        let mut changed = false;
        if let Some(watch) = &self.watch {
            let mut buffer = [std::mem::MaybeUninit::uninit(); 4096];
            let mut events = inotify::Reader::new(watch, &mut buffer);
            let mut any = false;
            while events.next().is_ok() {
                any = true;
            }
            if any {
                let status = Status::read();
                changed = status != self.status;
                // The server has answered since.
                if status.checked != self.status.checked {
                    self.refused = None;
                }
                // Not every percent.
                let quiet = matches!(
                    (&status.doing, &self.status.doing),
                    (Doing::Loading { .. }, Doing::Loading { .. })
                );
                self.status = status;
                if changed && !quiet {
                    info!("updates: {}", self.status.to_json());
                }
            }
        }
        let mut told = [0u8; 16];
        if (&self.heard).read(&mut told).is_ok_and(|n| n > 0) {
            let answer = self.answer.lock().ok().and_then(|mut a| a.take());
            self.asked = false;
            self.refused = answer.and_then(Result::err);
            if let Some(Refused(name, reason)) = &self.refused {
                info!("updates: the check said {name}: {reason}");
            }
            changed = true;
        }
        changed
    }

    /// Looks for a newer version now, on a thread of its own: it answers once
    /// that is installed.
    pub fn check(&mut self) {
        if std::mem::replace(&mut self.asked, true) {
            return;
        }
        self.refused = None;
        let (answer, says) = (self.answer.clone(), self.says.clone());
        menus::on_the_side(move || {
            let said = client::ask("Check");
            if let Ok(mut answer) = answer.lock() {
                *answer = Some(said);
            }
            if let Err(e) = (&*says).write_all(&[1]) {
                warn!("telling that the check ended: {e}");
            }
        });
    }

    /// About opens: why a check failed is of the one it was asked for in, and
    /// an updater that ended in the middle still seems to work.
    pub fn opens(&mut self) {
        self.refused = None;
        if self.status.doing != Doing::Nothing {
            refresh();
        }
    }

    /// About was closed: that a version did not start has been read, and why
    /// the last check asked for failed.
    pub fn read(&mut self) {
        self.refused = None;
        if self.status.fell_back.is_some() {
            menus::on_the_side(|| {
                if let Err(Refused(_, reason)) = client::ask("Dismiss") {
                    warn!("updates: {reason}");
                }
            });
        }
    }

    pub fn about(&self) -> About {
        let refused = self.refused.as_ref().map(|Refused(name, _)| *name);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |t| t.as_secs());
        about(&self.status, self.asked, refused, now, |t| {
            clock::at(t, WHEN)
        })
    }
}

/// The version that runs, if it is newer than the one this person had last
/// (kept in the unit's `StateDirectory`): said once, and not at the first
/// sign-in, nor after going back.
pub fn updated() -> Option<String> {
    let version = menus::os_release("IMAGE_VERSION")?;
    let kept = std::path::PathBuf::from(std::env::var_os("STATE_DIRECTORY")?).join("version");
    let last = std::fs::read_to_string(&kept).ok();
    if last.as_ref() != Some(&version)
        && let Err(e) = std::fs::write(&kept, &version)
    {
        // Said now, it would be at every start.
        warn!("updates: {}: {e}", kept.display());
        return None;
    }
    newer(&version, &last?).then_some(version)
}

fn newer(version: &str, last: &str) -> bool {
    let parts = |version: &str| -> Option<Vec<u32>> {
        let numbers = version.trim().split('.').map(|n| n.parse().ok());
        numbers.collect()
    };
    matches!((parts(version), parts(last)), (Some(now), Some(last)) if now > last)
}

/// The status as things are now. Its file is not there before the first
/// request of a start, and the timer's comes minutes later.
fn refresh() {
    menus::on_the_side(|| {
        if let Err(Refused(_, reason)) = client::ask("Refresh") {
            warn!("updates: {reason}");
        }
    });
}

fn watch() -> rustix::io::Result<OwnedFd> {
    use inotify::{CreateFlags, WatchFlags};
    let fd = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?;
    inotify::add_watch(&fd, STATUS_DIR, WatchFlags::MOVED_TO | WatchFlags::ONLYDIR)?;
    Ok(fd)
}

/// What About Beize shows for `status`: one sentence on how things are, one
/// on what follows. `refused` is why a check asked for by hand failed.
fn about(
    status: &Status,
    asked: bool,
    refused: Option<&str>,
    now: u64,
    when: impl Fn(u64) -> Option<String>,
) -> About {
    const CHECK: &str = "Check Now";
    let says = |first: String, then: String| About {
        lines: vec![first, then],
        action: CHECK,
        busy: false,
    };
    let busy = |first: String, then: String| About {
        busy: true,
        ..says(first, then)
    };
    let checked = status
        .checked
        .and_then(when)
        .map(|when| format!("Last checked {when}."));
    // It stays so while a newer one is looked for and fetched.
    if let Some(version) = &status.ready {
        return About {
            action: "Restart…",
            ..says(
                format!("Beize {version} is installed."),
                "It starts the next time you start this computer.".to_owned(),
            )
        };
    }
    match &status.doing {
        Doing::Loading { version, percent } => {
            return busy(
                format!("Downloading Beize {version}…"),
                percent.map_or_else(
                    || "You can keep working.".to_owned(),
                    |percent| format!("{percent} % done"),
                ),
            );
        }
        Doing::Installing { version } => {
            return busy(
                format!("Installing Beize {version}…"),
                "You can keep working.".to_owned(),
            );
        }
        Doing::Checking | Doing::Nothing => {}
    }
    if asked || status.doing == Doing::Checking {
        let first = "Looking for a newer version…".to_owned();
        return busy(first, checked.unwrap_or_default());
    }
    // Whose check runs, or that there is nothing newer, the status says.
    let refused = refused.filter(|kind| ![error::NO_UPDATE, error::BUSY].contains(kind));
    match refused {
        Some(error::UNREACHABLE) => {
            return says(
                "Beize could not reach its server.".to_owned(),
                "Check the network, then try again.".to_owned(),
            );
        }
        Some(error::NOT_YET) => {
            return says(
                "Beize is still making sure that this version runs well.".to_owned(),
                "Try again in a few minutes.".to_owned(),
            );
        }
        _ => {}
    }
    let failure = status.failure.as_ref().map(|failure| failure.kind.as_str());
    match (refused, &status.fell_back, failure) {
        (None, Some(version), _) => says(
            format!(
                "Beize {version} did not start, so this computer went back to the version before."
            ),
            format!(
                "Beize installs the next version by itself. {}",
                checked.unwrap_or_default()
            )
            .trim_end()
            .to_owned(),
        ),
        (Some(kind), ..) | (None, None, Some(kind)) => says(
            "The last update failed. Beize tries again by itself.".to_owned(),
            why(kind).to_owned(),
        ),
        (None, None, None) => match (status.checked, checked) {
            (Some(at), Some(checked)) if now.saturating_sub(at) >= LONG => says(
                "Beize has not reached its server for over a week.".to_owned(),
                checked,
            ),
            (Some(_), checked) => says(
                "Beize is up to date.".to_owned(),
                checked.unwrap_or_default(),
            ),
            (None, _) => says(
                "Beize looks for updates by itself.".to_owned(),
                "It has not reached its server yet.".to_owned(),
            ),
        },
    }
}

/// Why an update failed, in words for everybody; what exactly happened is
/// for the console (`beize-update`).
fn why(kind: &str) -> &'static str {
    match kind {
        error::UNTRUSTED => "What came was not from Beize or damaged, so nothing was installed.",
        error::SERVER_FAULT => "Its server did not answer as it should.",
        error::NOT_ALLOWED => "Only the person at this computer can look for updates.",
        _ => "Nothing was changed. If this happens again, restart this computer.",
    }
}

/// About Beize as a dialog, or `dialog` brought up to date.
pub fn dialog(about: About, dialog: Option<Dialog>, title: String) -> Dialog {
    let mut dialog =
        dialog.unwrap_or_else(|| Dialog::new(title, "", about.action).with_cancel("Close"));
    dialog.set_lines(about.lines);
    dialog.set_action(about.action);
    dialog.set_busy(about.busy);
    dialog
}

#[cfg(test)]
mod tests {
    use super::*;
    use beize_update_client::Failure;

    fn shown(status: &Status, asked: bool, refused: Option<&str>) -> (String, &'static str, bool) {
        let about = about(status, asked, refused, 6, |t| Some(format!("at {t}")));
        (about.lines.join(" "), about.action, about.busy)
    }

    #[test]
    fn only_a_newer_version_is_an_update() {
        assert!(newer("0.5.167", "0.5.99"));
        assert!(newer("0.6", "0.5.167\n"));
        assert!(!newer("0.5.167", "0.5.167"));
        assert!(!newer("0.5.166", "0.5.167"));
        // A file cut short.
        assert!(!newer("0.5.167", ""));
    }

    fn checked() -> Status {
        Status {
            checked: Some(5),
            ..Status::default()
        }
    }

    #[test]
    fn about_says_what_is_and_what_follows() {
        let (says, action, busy) = shown(&Status::default(), false, None);
        assert_eq!(
            says,
            "Beize looks for updates by itself. It has not reached its server yet."
        );
        assert_eq!((action, busy), ("Check Now", false));
        let (says, ..) = shown(&checked(), false, None);
        assert_eq!(says, "Beize is up to date. Last checked at 5.");
        let (says, _, busy) = shown(&checked(), true, None);
        assert!(says.starts_with("Looking for") && busy, "{says}");
        let late = about(&checked(), false, None, 5 + LONG, |t| Some(t.to_string()));
        assert!(late.lines[0].contains("over a week"), "{late:?}");
    }

    #[test]
    fn a_version_that_waits_offers_the_restart() {
        let status = Status {
            ready: Some("0.7".into()),
            doing: Doing::Loading {
                version: "0.8".into(),
                percent: Some(42),
            },
            ..Status::default()
        };
        let (says, action, busy) = shown(&status, true, None);
        assert!(says.starts_with("Beize 0.7 is installed."), "{says}");
        assert_eq!((action, busy), ("Restart…", false));
        // It is being replaced: nothing to restart into.
        let (says, action, busy) = shown(
            &Status {
                doing: Doing::Installing {
                    version: "0.8".into(),
                },
                ..Status::default()
            },
            true,
            None,
        );
        assert!(says.starts_with("Installing Beize 0.8…"), "{says}");
        assert_eq!((action, busy), ("Check Now", true));
    }

    #[test]
    fn a_download_says_how_far_it_is_if_it_knows() {
        for (percent, then) in [(Some(42), "42 % done"), (None, "You can keep working.")] {
            let status = Status {
                doing: Doing::Loading {
                    version: "0.8".into(),
                    percent,
                },
                ..Status::default()
            };
            let (says, _, busy) = shown(&status, false, None);
            assert_eq!(says, format!("Downloading Beize 0.8… {then}"));
            assert!(busy);
        }
    }

    #[test]
    fn what_went_wrong_is_never_called_up_to_date() {
        for refused in error::ALL {
            let (says, ..) = shown(&checked(), false, Some(refused));
            let fine = [error::NO_UPDATE, error::BUSY].contains(&refused);
            assert_eq!(says.contains("up to date"), fine, "{refused}: {says}");
        }
        for kind in error::ALL {
            let status = Status {
                failure: Some(Failure {
                    kind: kind.into(),
                    reason: "/usr/lib/x (exit status: 1)".into(),
                }),
                ..checked()
            };
            let (says, ..) = shown(&status, false, None);
            assert!(says.contains("failed"), "{says}");
            // What happened inside is not for this place.
            assert!(!says.contains("exit status"), "{says}");
        }
        let status = Status {
            fell_back: Some("0.7".into()),
            ..checked()
        };
        let (says, ..) = shown(&status, false, None);
        assert!(says.starts_with("Beize 0.7 did not start"), "{says}");
    }
}

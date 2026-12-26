//! The apps from their vendors that are installed (ADR 0039): the desktop
//! files `beize-appsd` puts in one directory. The dock has a tile for each,
//! from the moment it is installed until it is removed, followed by inotify.

use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use rustix::fs::inotify;
use tracing::warn;

const DIR: &str = "/var/lib/beize/app-share/applications";

pub struct Installed {
    watch: Option<OwnedFd>,
}

impl Installed {
    pub fn new() -> Installed {
        Installed {
            watch: watch()
                .inspect_err(|e| warn!("apps: {DIR} is not watched: {e}"))
                .ok(),
        }
    }

    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.watch.as_ref().map(AsFd::as_fd)
    }

    /// Whether an app came, went or changed since the last time.
    pub fn changed(&self) -> bool {
        let Some(watch) = &self.watch else {
            return false;
        };
        let mut buffer = [std::mem::MaybeUninit::uninit(); 4096];
        let mut events = inotify::Reader::new(watch, &mut buffer);
        let mut any = false;
        while events.next().is_ok() {
            any = true;
        }
        any
    }

    /// Their ids, in a fixed order.
    pub fn apps(&self) -> Vec<String> {
        let mut apps: Vec<String> = std::fs::read_dir(DIR)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".desktop")?.to_owned()))
            .collect();
        apps.sort();
        apps
    }
}

fn watch() -> rustix::io::Result<OwnedFd> {
    use inotify::{CreateFlags, WatchFlags};
    let fd = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?;
    let what = WatchFlags::MOVED_TO | WatchFlags::DELETE | WatchFlags::ONLYDIR;
    inotify::add_watch(&fd, DIR, what)?;
    Ok(fd)
}

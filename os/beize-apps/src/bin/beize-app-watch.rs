//! `beize-app-watch` – writes to the journal which app asked for something
//! that apps do not see (ADR 0039 §3), and shows nobody anything: a question
//! at each would teach people to press yes.
//!
//! In the place of what names this computer an app finds an empty file or
//! directory, the same for all apps (`beize-apps.tmpfiles`). fanotify tells
//! here who opened one. Without this service they are as empty.

use std::collections::{HashMap, HashSet};
use std::ffi::{CString, c_int};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::ExitCode;

use beize_apps::place::HIDDEN;

/// An app that asks for more than this begins to be told again.
const REMEMBERED: usize = 4096;

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_notify(unset_environment: c_int, state: *const std::ffi::c_char) -> c_int;
}

fn main() -> ExitCode {
    match watch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn watch() -> io::Result<()> {
    // SAFETY: two numbers; what comes back is looked at.
    let group = unsafe {
        libc::fanotify_init(
            libc::FAN_CLASS_NOTIF | libc::FAN_CLOEXEC,
            (libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NONBLOCK) as u32,
        )
    };
    if group < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: just opened, and nobody else's.
    let mut group = unsafe { File::from_raw_fd(group) };
    let mut places = HashMap::new();
    mark(&group, Path::new(HIDDEN), &mut places)?;
    // SAFETY: a NUL-terminated string that sd_notify only reads.
    unsafe { sd_notify(1, c"READY=1".as_ptr()) };

    let mut told = HashSet::new();
    let mut buffer = [0; 4096];
    loop {
        let read = group.read(&mut buffer)?;
        for (file, pid) in events(&buffer[..read]) {
            let Some(place) = file
                .and_then(|file| File::from(file).metadata().ok())
                .and_then(|m| places.get(&(m.dev(), m.ino())))
            else {
                continue;
            };
            // It may have ended since, or be no app's: systemd's, or a look
            // of a person's.
            let Some((unit, app)) = app(pid) else {
                continue;
            };
            if told.len() >= REMEMBERED {
                told.clear();
            }
            if told.insert((unit, place.clone())) {
                eprintln!(
                    "{app} ({}) asked for {place}: apps do not see it",
                    comm(pid)
                );
            }
        }
    }
}

/// Watches everything at and below `path`, and remembers what it stands for.
fn mark(group: &File, path: &Path, places: &mut HashMap<(u64, u64), String>) -> io::Result<()> {
    let found = fs::symlink_metadata(path)?;
    let name = CString::new(path.as_os_str().as_bytes())?;
    let what = if found.is_dir() {
        libc::FAN_OPEN | libc::FAN_ONDIR
    } else {
        libc::FAN_OPEN
    };
    // SAFETY: an open group and a NUL-terminated path, both only read.
    let marked = unsafe {
        libc::fanotify_mark(
            group.as_raw_fd(),
            libc::FAN_MARK_ADD,
            what,
            libc::AT_FDCWD,
            name.as_ptr(),
        )
    };
    if marked < 0 {
        let e = io::Error::last_os_error();
        return Err(io::Error::new(e.kind(), format!("{}: {e}", path.display())));
    }
    if let Ok(inside) = path.strip_prefix(HIDDEN) {
        let place = format!("/{}", inside.display());
        places.insert((found.dev(), found.ino()), place);
    }
    if found.is_dir() {
        for entry in fs::read_dir(path)? {
            mark(group, &entry?.path(), places)?;
        }
    }
    Ok(())
}

/// The events in what the kernel gave: the file opened, and by whom.
fn events(mut rest: &[u8]) -> Vec<(Option<OwnedFd>, i32)> {
    const HEAD: usize = size_of::<libc::fanotify_event_metadata>();
    let mut events = Vec::new();
    while rest.len() >= HEAD {
        // SAFETY: as many bytes as the record has are there, and any bytes
        // are one; it need not be aligned.
        let event: libc::fanotify_event_metadata =
            unsafe { std::ptr::read_unaligned(rest.as_ptr().cast()) };
        // SAFETY: the kernel opened it for this process alone; below zero is
        // none (events were lost).
        let file = (event.fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(event.fd) });
        events.push((file, event.pid));
        let Some(next) = rest.get((event.event_len as usize).max(HEAD)..) else {
            break;
        };
        rest = next;
    }
    events
}

/// The unit of the app whose process it is, and the app.
fn app(pid: i32) -> Option<(String, String)> {
    of_app(&fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?)
}

fn of_app(cgroup: &str) -> Option<(String, String)> {
    let unit = cgroup
        .trim_end()
        .split('/')
        .find(|part| part.starts_with("app-") && part.ends_with(".service"))?;
    let (name, _) = unit.strip_prefix("app-")?.rsplit_once('@')?;
    Some((unit.to_owned(), name.replace("\\x2d", "-")))
}

/// The program's name, which it chooses itself: only letters of it.
fn comm(pid: i32) -> String {
    fs::read_to_string(format!("/proc/{pid}/comm"))
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_apps_are_told_of() {
        let app =
            "0::/user.slice/user-1000.slice/user-1000-apps.slice/app-test\\x2dapp@1000.service\n";
        let (unit, name) = of_app(app).unwrap();
        assert_eq!(
            (unit.as_str(), name.as_str()),
            ("app-test\\x2dapp@1000.service", "test-app")
        );
        assert!(of_app("0::/system.slice/beize-apps@3.service\n").is_none());
        assert!(of_app("0::/user.slice/user-1000.slice/session-2.scope\n").is_none());
    }

    #[test]
    fn half_an_event_is_none() {
        assert!(events(&[0; 7]).is_empty());
        assert!(events(&[]).is_empty());
    }
}

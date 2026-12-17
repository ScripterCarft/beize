//! `beize-devicesd` – Beize's device service (ADR 0035 §6.3): how far each
//! sound, Bluetooth, Wi-Fi and display device got (`scan`), over Varlink
//! (`io.beize.Devices`, the library `beize_devices`). One process per
//! connection (beize-devices.socket, Accept=yes): systemd passes the
//! connection as stdin. It runs as a dynamic user without rights; what it
//! reads – `/sys`, `/usr/lib/modules` – anyone may read.
//!
//! `Watch` answers with the chain now; with `more` it follows udev's events
//! for the chain's subsystems and answers again whenever the chain changed,
//! until the caller goes. udev sends its events in the main network
//! namespace only (sd-device's `device-monitor.c`): this service, not the
//! shell, needs that (its unit has no `PrivateNetwork=`).

mod kmod;
mod scan;

use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;

use beize_devices::{Call, MAX_CALL};
use beize_systemd::device::Monitor;
use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::inotify;

use kmod::Modules;

fn main() -> ExitCode {
    let mut stream = beize_varlink::follow::accepted();
    // Listening before reading: nothing that changes in between is missed.
    let monitor = Monitor::new(&scan::SUBSYSTEMS)
        .inspect_err(|e| eprintln!("beize-devicesd: watching udev: {e}"))
        .ok();
    // Without libkmod devices go by their class codes.
    let modules = Modules::new()
        .inspect_err(|e| eprintln!("beize-devicesd: libkmod: {e}"))
        .ok();
    loop {
        let request = match beize_varlink::read_message(&mut stream, MAX_CALL) {
            Ok(Some(request)) => request,
            Ok(None) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("beize-devicesd: {e}");
                return ExitCode::FAILURE;
            }
        };
        let reply = match beize_devices::call(request.expose()) {
            Ok(Call::Watch { more: true, .. }) => {
                return match &monitor {
                    Some(monitor) => follow(&mut stream, monitor, modules.as_ref()),
                    None => {
                        let refused = beize_varlink::error_message(
                            beize_devices::INTERFACE,
                            "CannotWatch",
                            "udev's events do not reach the service",
                        );
                        let _ = beize_varlink::write_message(&mut stream, &refused);
                        ExitCode::FAILURE
                    }
                };
            }
            Ok(Call::Watch { oneway: true, .. }) => continue,
            Ok(Call::Watch { .. }) => beize_devices::reply(&scan::now(modules.as_ref()), false),
            Err(error) => beize_devices::error_reply(error),
        };
        if beize_varlink::write_message(&mut stream, &reply).is_err() {
            return ExitCode::FAILURE;
        }
    }
}

/// Sees udev's queue go empty: its file deleted in /run/udev, as `udevadm
/// settle` sees it (`udevadm-settle.c`). No event of udev's says it – the
/// last event's broadcast comes before. Without it (no /run/udev: no
/// udevd), what starts is seen only by udev's events.
fn queue_watch() -> Option<OwnedFd> {
    let fd = inotify::init(inotify::CreateFlags::CLOEXEC | inotify::CreateFlags::NONBLOCK)
        .inspect_err(|e| eprintln!("beize-devicesd: inotify: {e}"))
        .ok()?;
    let dir = Path::new(scan::UDEV_QUEUE).parent()?;
    inotify::add_watch(&fd, dir, inotify::WatchFlags::DELETE)
        .inspect_err(|e| eprintln!("beize-devicesd: watching {}: {e}", dir.display()))
        .ok()?;
    Some(fd)
}

/// Reads what inotify has: whether udev's queue file went.
fn queue_emptied(fd: &OwnedFd) -> bool {
    let mut buffer = [std::mem::MaybeUninit::uninit(); 1024];
    let mut events = inotify::Reader::new(fd, &mut buffer);
    let name = Path::new(scan::UDEV_QUEUE).file_name();
    let mut emptied = false;
    while let Ok(event) = events.next() {
        emptied |= event
            .file_name()
            .is_some_and(|n| Some(std::ffi::OsStr::from_bytes(n.to_bytes())) == name);
    }
    emptied
}

/// The chain now, then again whenever udev's events changed it, until the
/// caller goes.
fn follow(stream: &mut UnixStream, monitor: &Monitor, modules: Option<&Modules>) -> ExitCode {
    // Before the first scan: a queue emptied in between is not missed.
    let queue = queue_watch();
    let mut chain = scan::now(modules);
    if beize_varlink::write_message(stream, &beize_devices::reply(&chain, true)).is_err() {
        return ExitCode::FAILURE;
    }
    loop {
        let (caller, udev, emptied) = {
            let mut fds = vec![
                PollFd::from_borrowed_fd(stream.as_fd(), PollFlags::IN),
                PollFd::from_borrowed_fd(monitor.fd(), PollFlags::IN),
            ];
            if let Some(queue) = &queue {
                fds.push(PollFd::new(queue, PollFlags::IN));
            }
            match poll(&mut fds, None) {
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => {
                    eprintln!("beize-devicesd: poll: {e}");
                    return ExitCode::FAILURE;
                }
            }
            (
                !fds[0].revents().is_empty(),
                !fds[1].revents().is_empty(),
                fds.get(2).is_some_and(|fd| !fd.revents().is_empty()),
            )
        };
        let emptied = emptied && queue.as_ref().is_some_and(queue_emptied);
        if caller {
            // A subscriber sends nothing more: what comes ends it.
            return match beize_varlink::follow::subscriber_left(stream) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("beize-devicesd: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        // `take` first: udev's events are read whatever else came.
        if (udev && monitor.take()) | emptied {
            let now = scan::now(modules);
            if now != chain {
                chain = now;
                if beize_varlink::write_message(stream, &beize_devices::reply(&chain, true))
                    .is_err()
                {
                    // The caller went while it was written.
                    return ExitCode::SUCCESS;
                }
            }
        }
    }
}

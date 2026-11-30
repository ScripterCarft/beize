//! `beize-devicesd` – Beize's device service (ADR 0035 §6.3): how far each
//! sound, Bluetooth and Wi-Fi device got (`scan`), over Varlink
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

use std::io::{self, Read};
use std::os::fd::{AsFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use beize_devices::{Call, MAX_CALL};
use beize_systemd::device::Monitor;
use rustix::event::{PollFd, PollFlags, poll};

use kmod::Modules;

fn main() -> ExitCode {
    // SAFETY: systemd passes the accepted connection as stdin
    // (StandardInput=socket); nothing else uses fd 0.
    let mut stream = unsafe { UnixStream::from_raw_fd(0) };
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

/// The chain now, then again whenever udev's events changed it, until the
/// caller goes.
fn follow(stream: &mut UnixStream, monitor: &Monitor, modules: Option<&Modules>) -> ExitCode {
    let mut chain = scan::now(modules);
    if beize_varlink::write_message(stream, &beize_devices::reply(&chain, true)).is_err() {
        return ExitCode::FAILURE;
    }
    loop {
        let (caller, udev) = {
            let mut fds = [
                PollFd::from_borrowed_fd(stream.as_fd(), PollFlags::IN),
                PollFd::from_borrowed_fd(monitor.fd(), PollFlags::IN),
            ];
            match poll(&mut fds, None) {
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => {
                    eprintln!("beize-devicesd: poll: {e}");
                    return ExitCode::FAILURE;
                }
            }
            (!fds[0].revents().is_empty(), !fds[1].revents().is_empty())
        };
        if caller {
            // A subscriber sends nothing more: what comes is its going.
            let mut byte = [0u8; 1];
            match stream.read(&mut byte) {
                Ok(0) => return ExitCode::SUCCESS,
                Ok(_) => {
                    eprintln!("beize-devicesd: a call while watching");
                    return ExitCode::FAILURE;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => {
                    eprintln!("beize-devicesd: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
        if udev && monitor.take() {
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

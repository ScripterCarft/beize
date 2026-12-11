//! `beize-brightnessd` – Beize's brightness service (ADR 0035 §5, §6.3):
//! external screens' brightness over DDC/CI (`ddc`) on their connectors'
//! I²C buses (`screens`), over Varlink (`io.beize.Brightness`, the library
//! `beize_brightness`). One process per connection (beize-brightness.socket,
//! Accept=yes): systemd passes the connection as stdin. It runs as the user
//! `beize-brightness`, whose group alone gets the graphics cards' buses
//! (60-beize-brightness.rules), and whom the polkit action names as its
//! owner.
//!
//! Each call is checked with polkit for the calling process, taken from the
//! kernel as its pidfd (`SO_PEERPIDFD`): the person at the computer, nobody
//! over SSH. polkit never asks a question here, so its answer is waited
//! for. A `Set` is answered once the monitor takes the next one.

mod ddc;
mod screens;

use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use beize_brightness::{ACTION, Call, MAX_CALL, Screen};
use beize_systemd::bus::{Bus, Event};
use beize_systemd::device::Monitor;
use beize_systemd::polkit;
use rustix::event::{PollFd, PollFlags, poll};

fn main() -> ExitCode {
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("beize-brightnessd: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Answers the caller's calls until it goes.
fn serve() -> Result<(), String> {
    let mut stream = beize_varlink::follow::accepted();
    // Who called, from the kernel: no caller can claim to be another.
    let who = |e| format!("who called: {e}");
    let pidfd = beize_varlink::peer_pidfd(&stream).map_err(who)?;
    let uid = beize_varlink::peer_uid(&stream).map_err(who)?;
    let mut bus = Bus::system()?;
    while let Some(request) =
        beize_varlink::read_message(&mut stream, MAX_CALL).map_err(|e| e.to_string())?
    {
        let call = match beize_brightness::call(request.expose()) {
            Ok(call) => call,
            Err(error) => {
                write(&mut stream, &beize_brightness::error_reply(error, ""))?;
                continue;
            }
        };
        let answer = match allowed(&mut bus, &pidfd, uid) {
            Err(e) => {
                eprintln!("beize-brightnessd: {e}");
                beize_brightness::error_reply("Failed", &e)
            }
            Ok(false) => {
                eprintln!("beize-brightnessd: uid {uid}: not allowed ({ACTION})");
                let why = format!("{ACTION} is not allowed");
                beize_brightness::error_reply("NotAuthorized", &why)
            }
            Ok(true) => match call {
                Call::Watch { more: true } => return follow(&mut stream),
                Call::Watch { more: false } => beize_brightness::reply(&read(), false),
                Call::Set { screen, value } => set(&screen, value),
            },
        };
        write(&mut stream, &answer)?;
    }
    Ok(())
}

fn write(stream: &mut UnixStream, text: &str) -> Result<(), String> {
    beize_varlink::write_message(stream, text).map_err(|e| e.to_string())
}

/// Whether polkit lets the caller.
fn allowed(bus: &mut Bus, pidfd: &OwnedFd, uid: u32) -> Result<bool, String> {
    let check = polkit::Check::send(bus, (pidfd.as_fd(), uid), ACTION, false)?;
    loop {
        for event in bus.process()? {
            if let Event::Reply { cookie, result } = event
                && cookie == check.cookie()
            {
                return check.answer(result);
            }
        }
        bus.wait()?;
    }
}

/// The screens whose monitors answer.
fn read() -> Vec<Screen> {
    screens::now()
        .into_iter()
        .filter_map(|found| {
            let mut bus = ddc::I2c::open(&found.device)
                .inspect_err(|e| eprintln!("beize-brightnessd: {}: {e}", found.device.display()))
                .ok()?;
            let Some((value, max)) = ddc::brightness(&mut bus) else {
                eprintln!("beize-brightnessd: {} has no DDC/CI brightness", found.name);
                return None;
            };
            Some(Screen {
                name: found.name,
                value,
                max,
            })
        })
        .collect()
}

/// Sets a screen's brightness: the reply.
fn set(screen: &str, value: u16) -> String {
    let Some(found) = screens::now().into_iter().find(|f| f.name == screen) else {
        return beize_brightness::error_reply("NoSuchScreen", "no such screen");
    };
    let done =
        ddc::I2c::open(&found.device).and_then(|mut bus| ddc::set_brightness(&mut bus, value));
    match done {
        Ok(()) => beize_brightness::done_reply(),
        Err(e) => {
            eprintln!("beize-brightnessd: setting {}: {e}", found.name);
            beize_brightness::error_reply("Failed", &e.to_string())
        }
    }
}

/// The screens now, then again whenever one came or went, until the caller
/// goes.
fn follow(stream: &mut UnixStream) -> Result<(), String> {
    // Listening before reading: nothing that changes in between is missed.
    let monitor = Monitor::new(&["drm"])?;
    let mut screens = read();
    write(stream, &beize_brightness::reply(&screens, true))?;
    loop {
        let (caller, udev) = {
            let mut fds = [
                PollFd::from_borrowed_fd(stream.as_fd(), PollFlags::IN),
                PollFd::from_borrowed_fd(monitor.fd(), PollFlags::IN),
            ];
            match poll(&mut fds, None) {
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => return Err(format!("poll: {e}")),
            }
            (!fds[0].revents().is_empty(), !fds[1].revents().is_empty())
        };
        if caller {
            return beize_varlink::follow::subscriber_left(stream);
        }
        if udev && monitor.take() {
            let now = read();
            if now != screens {
                screens = now;
                // Gone while it was written: as good as gone before.
                if write(stream, &beize_brightness::reply(&screens, true)).is_err() {
                    return Ok(());
                }
            }
        }
    }
}

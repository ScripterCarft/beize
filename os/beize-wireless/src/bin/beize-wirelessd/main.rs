//! `beize-wirelessd` – Beize's Wi-Fi service (ADR 0035 §7): the only client
//! of iwd, over Varlink (`io.beize.Wireless`, the library
//! `beize_wireless`). One process per connection (beize-wireless.socket,
//! Accept=yes): systemd passes the connection as stdin. It runs as the user
//! `beize-wireless`, whom Beize's bus policy for iwd alone lets call iwd,
//! and whom the polkit actions name as their owner – polkitd answers it
//! for its callers (`polkit::check`).
//!
//! Each action is checked with polkit for the calling process, taken from
//! the kernel as its pidfd when it connected (`SO_PEERPIDFD`): what the
//! owner's table says (`io.beize.wireless.policy`, `50-beize-wireless.rules`).
//! Forgetting a network or showing its passphrase may ask for an
//! administrator: polkit asks the caller's session's agent – the shell's
//! dialog – and this process waits until the person answered. The journal
//! notes who did what, never a passphrase. Switching a radio goes to the
//! kernel's rfkill, not to iwd or BlueZ (`rfkill`): so it stays across
//! restarts.

mod iwd;
mod profile;
mod rfkill;

use std::os::fd::{AsFd, BorrowedFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use beize_systemd::polkit;
use beize_wireless::{Call, MAX_CALL};
use rustix::event::{PollFd, PollFlags, poll};

use iwd::{Iwd, Refused};

fn main() -> ExitCode {
    // SAFETY: systemd passes the accepted connection as stdin
    // (StandardInput=socket); nothing else uses fd 0.
    let mut stream = unsafe { UnixStream::from_raw_fd(0) };
    // Who called, from the kernel: no caller can claim to be another.
    let caller = match (
        beize_varlink::peer_pidfd(&stream),
        beize_varlink::peer_uid(&stream),
    ) {
        (Ok(pidfd), Ok(uid)) => (pidfd, uid),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("beize-wirelessd: who called: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut iwd = match Iwd::new() {
        Ok(iwd) => iwd,
        Err(e) => {
            eprintln!("beize-wirelessd: {e}");
            let refused = beize_wireless::error_reply("Failed", &e);
            let _ = beize_varlink::write_message(&mut stream, &refused);
            return ExitCode::FAILURE;
        }
    };
    loop {
        let request = match beize_varlink::read_message(&mut stream, MAX_CALL) {
            Ok(Some(request)) => request,
            Ok(None) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("beize-wirelessd: {e}");
                return ExitCode::FAILURE;
            }
        };
        let call = match beize_wireless::call(request.expose()) {
            // A subscription is seeing the networks too: allowed first.
            Ok(call @ Call::Watch { more: true, .. }) => {
                if let Err(refused) = allowed(&iwd, (caller.0.as_fd(), caller.1), &call) {
                    let _ = beize_varlink::write_message(&mut stream, refused.expose());
                    return ExitCode::FAILURE;
                }
                return follow(&mut stream, &mut iwd);
            }
            Ok(Call::Watch { oneway: true, .. }) => continue,
            Ok(call) => call,
            Err(error) => {
                let reply = beize_wireless::error_reply(error, "");
                if beize_varlink::write_message(&mut stream, &reply).is_err() {
                    return ExitCode::FAILURE;
                }
                continue;
            }
        };
        // What the last signals changed, before acting on it.
        if let Err(e) = iwd.process() {
            eprintln!("beize-wirelessd: the system bus: {e}");
            return ExitCode::FAILURE;
        }
        let reply = act(&mut iwd, (caller.0.as_fd(), caller.1), call);
        let written = beize_varlink::write_message(&mut stream, reply.expose());
        if written.is_err() {
            return ExitCode::FAILURE;
        }
    }
}

/// Does `call` if polkit lets `caller` (pidfd, uid): the reply.
fn act(iwd: &mut Iwd, caller: (BorrowedFd<'_>, u32), call: Call) -> beize_varlink::Secret {
    let plain = beize_varlink::Secret::new;
    if let Err(refused) = allowed(iwd, caller, &call) {
        return refused;
    }
    let what = name(&call);
    let done = match &call {
        Call::Watch { .. } => return plain(beize_wireless::reply(&iwd.wifi(), false)),
        Call::Scan => iwd.scan(),
        Call::Connect {
            network,
            passphrase,
        } => iwd.connect(network, passphrase.as_ref()),
        Call::Disconnect => iwd.disconnect(),
        Call::Forget { known } => iwd.forget(known),
        Call::SetRadio { radio, on } => {
            let switched = rfkill::switch(*radio, *on);
            let how = if *on { "on" } else { "off" };
            return match switched {
                Ok(()) => {
                    eprintln!(
                        "beize-wirelessd: uid {}: SetRadio {} {how}",
                        caller.1,
                        radio.name()
                    );
                    plain(beize_wireless::done_reply())
                }
                Err(e) => {
                    eprintln!(
                        "beize-wirelessd: uid {}: SetRadio {} {how} failed: {e}",
                        caller.1,
                        radio.name()
                    );
                    plain(beize_wireless::error_reply("Failed", &e.to_string()))
                }
            };
        }
        Call::ShowPassword { known } => {
            let Some((ssid, security)) = iwd.saved(known) else {
                return plain(refused(Refused::NoSuch("no such saved network")));
            };
            eprintln!(
                "beize-wirelessd: uid {}: ShowPassword of {ssid:?}",
                caller.1
            );
            return match profile::passphrase(&ssid, security) {
                Ok(Some(passphrase)) => beize_wireless::password_reply(passphrase.expose()),
                Ok(None) => plain(beize_wireless::error_reply(
                    "Failed",
                    "the profile keeps no passphrase",
                )),
                Err(e) => {
                    eprintln!("beize-wirelessd: {e}");
                    plain(beize_wireless::error_reply(
                        "Failed",
                        "its profile cannot be read",
                    ))
                }
            };
        }
    };
    match done {
        Ok(()) => {
            eprintln!("beize-wirelessd: uid {}: {what}", caller.1);
            plain(beize_wireless::done_reply())
        }
        Err(r) => {
            let reply = refused(r);
            eprintln!("beize-wirelessd: uid {}: {what} failed: {reply}", caller.1);
            plain(reply)
        }
    }
}

fn refused(r: Refused) -> String {
    match r {
        Refused::NoSuch(why) => beize_wireless::error_reply("NoSuchNetwork", why),
        Refused::Iwd(e) => beize_wireless::error_reply("Failed", &e.to_string()),
        Refused::Bus(e) => beize_wireless::error_reply("Failed", &e),
    }
}

/// The Wi-Fi now, then again whenever something shown changed, until the
/// caller goes.
fn follow(stream: &mut UnixStream, iwd: &mut Iwd) -> ExitCode {
    let mut shown = iwd.wifi();
    if beize_varlink::write_message(stream, &beize_wireless::reply(&shown, true)).is_err() {
        return ExitCode::FAILURE;
    }
    loop {
        let Some(bus) = iwd.fd() else {
            return ExitCode::FAILURE;
        };
        let mut fds = [
            PollFd::new(stream, PollFlags::IN),
            PollFd::new(&bus, PollFlags::IN),
        ];
        if let Err(e) = poll(&mut fds, None)
            && e != rustix::io::Errno::INTR
        {
            eprintln!("beize-wirelessd: {e}");
            return ExitCode::FAILURE;
        }
        // The caller sends nothing more on a subscription: readable means it
        // went.
        if !fds[0].revents().is_empty() {
            return ExitCode::SUCCESS;
        }
        if fds[1].revents().is_empty() {
            continue;
        }
        if let Err(e) = iwd.process() {
            eprintln!("beize-wirelessd: the system bus: {e}");
            return ExitCode::FAILURE;
        }
        let now = iwd.wifi();
        if now != shown {
            shown = now;
            let reply = beize_wireless::reply(&shown, true);
            if beize_varlink::write_message(stream, &reply).is_err() {
                return ExitCode::FAILURE;
            }
        }
    }
}

/// Whether polkit lets `caller` (pidfd, uid) do `call`; else the reply
/// that refuses it.
fn allowed(
    iwd: &Iwd,
    caller: (BorrowedFd<'_>, u32),
    call: &Call,
) -> Result<(), beize_varlink::Secret> {
    let Some((action, interact)) = call.action() else {
        return Ok(());
    };
    let refused = |error: &str, reason: &str| {
        Err(beize_varlink::Secret::new(beize_wireless::error_reply(
            error, reason,
        )))
    };
    match polkit::check(iwd.bus(), caller, action, interact) {
        Ok(true) => Ok(()),
        Ok(false) => {
            eprintln!(
                "beize-wirelessd: uid {}: {} not allowed ({action})",
                caller.1,
                name(call)
            );
            refused("NotAuthorized", &format!("{action} is not allowed"))
        }
        Err(e) => {
            eprintln!("beize-wirelessd: {e}");
            refused("Failed", &e)
        }
    }
}

/// The call's method, for the journal.
fn name(call: &Call) -> &'static str {
    match call {
        Call::Watch { .. } => "Watch",
        Call::Scan => "Scan",
        Call::Connect { .. } => "Connect",
        Call::Disconnect => "Disconnect",
        Call::Forget { .. } => "Forget",
        Call::ShowPassword { .. } => "ShowPassword",
        Call::SetRadio { .. } => "SetRadio",
    }
}

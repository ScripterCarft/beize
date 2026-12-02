//! `beize-wirelessd` – Beize's Wi-Fi service (ADR 0035 §7): the only client
//! of iwd, over Varlink (`io.beize.Wireless`, the library
//! `beize_wireless`). One process per connection (beize-wireless.socket,
//! Accept=yes): systemd passes the connection as stdin. It runs as the user
//! `beize-wireless`, whom Beize's bus policy for iwd alone lets call iwd,
//! and whom the polkit actions name as their owner – polkitd answers it
//! for its callers (`polkit::Check`).
//!
//! Each action is checked with polkit for the calling process, taken from
//! the kernel as its pidfd when it connected (`SO_PEERPIDFD`): what the
//! owner's table says (`io.beize.wireless.policy`, `50-beize-wireless.rules`).
//! Forgetting a network or showing its passphrase may ask for an
//! administrator: polkit asks the caller's session's agent – the shell's
//! dialog. The journal notes who did what, never a passphrase. Switching a
//! radio goes to the kernel's rfkill, not to iwd or BlueZ (`rfkill`): so it
//! stays across restarts.
//!
//! **One loop, nothing blocks** (`Session::turn`): the bus – readable,
//! writable while sd-bus holds a message back, and sd-bus' own deadline,
//! zero while it holds messages it read already (`sd_bus_get_timeout(3)`,
//! as sd-event's integration arms its timer) – and the caller's connection
//! are waited on together. iwd's objects, polkit's answer and iwd's reply
//! to an action all come there. A caller that goes ends what it asked: a
//! question polkit put to the person is withdrawn (`Check::cancel`), and
//! the process ends.

mod iwd;
mod profile;
mod rfkill;

use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use beize_systemd::bus::{Error, Value};
use beize_systemd::polkit;
use beize_varlink::Secret;
use beize_wireless::{Call, MAX_CALL};
use rustix::event::{PollFd, PollFlags, poll};

use iwd::{Iwd, Refused};

fn main() -> ExitCode {
    let mut stream = beize_varlink::follow::accepted();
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
    let iwd = match Iwd::new() {
        Ok(iwd) => iwd,
        Err(e) => {
            eprintln!("beize-wirelessd: {e}");
            let refused = beize_wireless::error_reply("Failed", &e);
            let _ = beize_varlink::write_message(&mut stream, &refused);
            return ExitCode::FAILURE;
        }
    };
    let mut session = Session {
        stream,
        iwd,
        caller,
    };
    match session.serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("beize-wirelessd: {e}");
            ExitCode::FAILURE
        }
    }
}

/// What came of a wait: the thing, or the caller went first.
enum Waited<T> {
    Got(T),
    Gone,
}

/// What one turn of the loop saw.
struct Turn {
    /// The caller sent something.
    readable: bool,
    /// The caller hung up.
    gone: bool,
    /// Replies that are not iwd's own: polkit's, iwd's to an action.
    replies: Vec<iwd::Reply>,
}

/// One caller's connection, iwd, and who called (pidfd, uid).
struct Session {
    stream: UnixStream,
    iwd: Iwd,
    caller: (OwnedFd, u32),
}

impl Session {
    /// Answers the caller's calls until it goes.
    fn serve(&mut self) -> Result<(), String> {
        loop {
            // The next call, the bus handled meanwhile.
            loop {
                let turn = self.turn()?;
                if turn.readable || turn.gone {
                    break;
                }
            }
            let request = match beize_varlink::read_message(&mut self.stream, MAX_CALL) {
                Ok(Some(request)) => request,
                Ok(None) => return Ok(()),
                Err(e) => return Err(e.to_string()),
            };
            let call = match beize_wireless::call(request.expose()) {
                Ok(Call::Watch {
                    oneway: true,
                    more: false,
                }) => continue,
                Ok(call) => call,
                Err(error) => {
                    self.write(&beize_wireless::error_reply(error, ""))?;
                    continue;
                }
            };
            match self.allowed(&call)? {
                Waited::Gone => return Ok(()),
                Waited::Got(Err(refused)) => {
                    self.write(refused.expose())?;
                    continue;
                }
                Waited::Got(Ok(())) => {}
            }
            // What is shown and acted on is iwd's.
            while !self.iwd.ready() {
                if self.turn()?.gone {
                    return Ok(());
                }
            }
            if matches!(call, Call::Watch { more: true, .. }) {
                return self.follow();
            }
            match self.act(call)? {
                Waited::Got(reply) => self.write(reply.expose())?,
                Waited::Gone => return Ok(()),
            }
        }
    }

    fn write(&mut self, text: &str) -> Result<(), String> {
        beize_varlink::write_message(&mut self.stream, text).map_err(|e| e.to_string())
    }

    /// One wait on the caller and the bus, then the bus handled. The
    /// caller's connection wakes it when the caller sends or hangs up; the
    /// bus when it has something, can take what sd-bus holds back, or
    /// sd-bus' deadline passed.
    fn turn(&mut self) -> Result<Turn, String> {
        let due = self.iwd.timeout();
        let wait = due.map(|d| rustix::time::Timespec {
            tv_sec: i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
            tv_nsec: i64::from(d.subsec_nanos()),
        });
        let mut bus_flags = PollFlags::IN;
        if self.iwd.wants_write() {
            bus_flags |= PollFlags::OUT;
        }
        let caller = {
            let Some(bus) = self.iwd.fd() else {
                return Err("the system bus is gone".into());
            };
            let mut fds = [
                PollFd::new(&self.stream, PollFlags::IN | PollFlags::RDHUP),
                PollFd::new(&bus, bus_flags),
            ];
            match poll(&mut fds, wait.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.to_string()),
            }
            fds[0].revents()
        };
        let replies = self
            .iwd
            .process()
            .map_err(|e| format!("the system bus: {e}"))?;
        Ok(Turn {
            readable: caller.contains(PollFlags::IN),
            gone: caller.intersects(PollFlags::HUP | PollFlags::RDHUP | PollFlags::ERR),
            replies,
        })
    }

    /// The reply to `cookie`, the loop turning until it comes – or the
    /// caller goes. One call of this caller's is under way at a time.
    fn reply_to(&mut self, cookie: u64) -> Result<Waited<Result<Vec<Value>, Error>>, String> {
        loop {
            let turn = self.turn()?;
            if let Some((_, reply)) = turn.replies.into_iter().find(|(c, _)| *c == cookie) {
                return Ok(Waited::Got(reply));
            }
            if turn.gone {
                return Ok(Waited::Gone);
            }
        }
    }

    /// Whether polkit lets the caller do `call`; if not, the reply that
    /// refuses it.
    fn allowed(&mut self, call: &Call) -> Result<Waited<Result<(), Secret>>, String> {
        let Some((action, interact)) = call.action() else {
            return Ok(Waited::Got(Ok(())));
        };
        let uid = self.caller.1;
        let refused = |error: &str, reason: &str| {
            Waited::Got(Err(Secret::new(beize_wireless::error_reply(error, reason))))
        };
        let check = match polkit::Check::send(
            self.iwd.bus_mut(),
            (self.caller.0.as_fd(), uid),
            action,
            interact,
        ) {
            Ok(check) => check,
            Err(e) => {
                eprintln!("beize-wirelessd: {e}");
                return Ok(refused("Failed", &e));
            }
        };
        let reply = match self.reply_to(check.cookie())? {
            Waited::Got(reply) => reply,
            Waited::Gone => {
                // Sent as the process ends: the bus is flushed when it
                // closes (`sd_bus_flush_close_unref`).
                check.cancel(self.iwd.bus_mut());
                eprintln!(
                    "beize-wirelessd: uid {uid}: {} withdrawn, the caller went",
                    name(call)
                );
                return Ok(Waited::Gone);
            }
        };
        Ok(match check.answer(reply) {
            Ok(true) => Waited::Got(Ok(())),
            Ok(false) => {
                eprintln!(
                    "beize-wirelessd: uid {uid}: {} not allowed ({action})",
                    name(call)
                );
                refused("NotAuthorized", &format!("{action} is not allowed"))
            }
            Err(e) => {
                eprintln!("beize-wirelessd: {e}");
                refused("Failed", &e)
            }
        })
    }

    /// Does `call`, which polkit allowed: the reply.
    fn act(&mut self, call: Call) -> Result<Waited<Secret>, String> {
        let plain = Secret::new;
        let what = name(&call);
        let uid = self.caller.1;
        let sent = match call {
            Call::Watch { .. } => {
                let wifi = self.iwd.wifi();
                return Ok(Waited::Got(plain(beize_wireless::reply(&wifi, false))));
            }
            Call::Scan => self.iwd.scan(),
            Call::Connect {
                network,
                passphrase,
            } => self.iwd.connect(&network, passphrase),
            Call::Disconnect => self.iwd.disconnect(),
            Call::Forget { known } => self.iwd.forget(&known),
            Call::SetRadio { radio, on } => {
                let how = if on { "on" } else { "off" };
                let switched = rfkill::switch(radio, on);
                let radio = radio.name();
                return Ok(Waited::Got(match switched {
                    Ok(()) => {
                        eprintln!("beize-wirelessd: uid {uid}: SetRadio {radio} {how}");
                        plain(beize_wireless::done_reply())
                    }
                    Err(e) => {
                        eprintln!("beize-wirelessd: uid {uid}: SetRadio {radio} {how} failed: {e}");
                        plain(beize_wireless::error_reply("Failed", &e.to_string()))
                    }
                }));
            }
            Call::ShowPassword { known } => {
                let Some((ssid, security)) = self.iwd.saved(&known) else {
                    return Ok(Waited::Got(plain(refused(Refused::NoSuch(
                        "no such saved network",
                    )))));
                };
                eprintln!("beize-wirelessd: uid {uid}: ShowPassword of {ssid:?}");
                return Ok(Waited::Got(match profile::passphrase(&ssid, security) {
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
                }));
            }
        };
        let cookie = match sent {
            Ok(cookie) => cookie,
            Err(r) => {
                let reply = refused(r);
                eprintln!("beize-wirelessd: uid {uid}: {what} failed: {reply}");
                return Ok(Waited::Got(plain(reply)));
            }
        };
        let result = self.reply_to(cookie)?;
        // A join is over either way: its passphrase goes.
        self.iwd.connected();
        let result = match result {
            Waited::Got(result) => result,
            Waited::Gone => return Ok(Waited::Gone),
        };
        let done = match result {
            // A scan already under way is as good.
            Err(e) if what == "Scan" && e.name == "net.connman.iwd.InProgress" => Ok(()),
            other => other.map(drop).map_err(Refused::Iwd),
        };
        Ok(Waited::Got(match done {
            Ok(()) => {
                eprintln!("beize-wirelessd: uid {uid}: {what}");
                plain(beize_wireless::done_reply())
            }
            Err(r) => {
                let reply = refused(r);
                eprintln!("beize-wirelessd: uid {uid}: {what} failed: {reply}");
                plain(reply)
            }
        }))
    }

    /// The Wi-Fi now, then again whenever something shown changed, until
    /// the caller goes – it sends nothing more on a subscription, so what
    /// comes ends it (`subscriber_left`).
    fn follow(&mut self) -> Result<(), String> {
        let mut shown = self.iwd.wifi();
        self.write(&beize_wireless::reply(&shown, true))?;
        loop {
            let turn = self.turn()?;
            if turn.readable || turn.gone {
                return beize_varlink::follow::subscriber_left(&mut self.stream);
            }
            let now = self.iwd.wifi();
            if now != shown {
                shown = now;
                self.write(&beize_wireless::reply(&shown, true))?;
            }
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

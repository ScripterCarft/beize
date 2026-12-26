//! What Beize's services of one request share (socket activation,
//! `Accept=yes`): reading the request and who asks, polkit's answer, the
//! reply, and downloads. The updater (ADR 0020) and the apps (ADR 0039) are
//! built on it.

pub mod http;

use std::io::Read;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;

use beize_systemd::bus::{Bus, Event};
use beize_systemd::polkit;
use beize_varlink::client::{MAX_MESSAGE, Refused, error};
use beize_varlink::json::{self, Json};

/// Reads at most `max` bytes of `reader`; more is an error.
pub fn read_limited(reader: impl Read, max: u64, what: &str) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    reader
        .take(max + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("reading {what}: {e}"))?;
    if data.len() as u64 > max {
        return Err(format!("{what} is larger than {max} bytes"));
    }
    Ok(data)
}

/// Who asks a service, and the way back.
pub struct Caller {
    pub uid: u32,
    /// The process, for polkit.
    pub pidfd: OwnedFd,
    stream: UnixStream,
}

impl Caller {
    /// Tells how far it is, in bytes, before the reply (`continues`); whether
    /// the caller is still there.
    pub fn progress(&self, bytes: u64) -> bool {
        self.tell(&format!("\"bytes\":{bytes}"))
    }

    /// A reply before the last one, `params` already JSON; whether the caller
    /// is still there.
    pub fn tell(&self, params: &str) -> bool {
        let text = format!("{{\"parameters\":{{{params}}},\"continues\":true}}");
        beize_varlink::write_message(&mut &self.stream, &text).is_ok()
    }
}

/// Serves one connection on stdin (socket activation, Accept=yes): reads
/// one request, answers it with `handle` (method, parameters, caller), and
/// ends.
pub fn serve(
    interface: &str,
    handle: impl FnOnce(&str, json::Object, &Caller) -> Result<String, Refused>,
) -> std::process::ExitCode {
    let mut stream = beize_varlink::follow::accepted();
    let reply = match request(&mut stream, interface) {
        Ok((request, caller)) => {
            let object = request.object();
            let method = beize_varlink::method(object, interface).unwrap_or("");
            // Varlink lets a call without parameters leave them out, as
            // varlinkctl does: then the request has none of their names.
            let params = object.object("parameters").unwrap_or(object);
            match handle(method, params, &caller) {
                Ok(params) => format!("{{\"parameters\":{{{params}}}}}"),
                Err(Refused(name, reason)) => {
                    eprintln!("{method}: {reason}");
                    beize_varlink::error_message(interface, name, &reason)
                }
            }
        }
        Err(reason) => {
            eprintln!("{reason}");
            beize_varlink::error_message(interface, error::FAILED, &reason)
        }
    };
    // Whoever does not wait for the answer misses it; what was asked is done.
    if let Err(e) = beize_varlink::write_message(&mut stream, &reply) {
        eprintln!("the caller did not wait for the answer: {e}");
    }
    std::process::ExitCode::SUCCESS
}

fn request(stream: &mut UnixStream, interface: &str) -> Result<(Json, Caller), String> {
    let who = |e: std::io::Error| format!("who called: {e}");
    let caller = Caller {
        uid: beize_varlink::peer_uid(stream).map_err(who)?,
        pidfd: beize_varlink::peer_pidfd(stream).map_err(who)?,
        stream: stream.try_clone().map_err(who)?,
    };
    let text = beize_varlink::read_message(stream, MAX_MESSAGE)
        .map_err(|e| format!("{interface}: {e}"))?
        .ok_or("the connection ended without a request")?;
    Ok((Json::parse(text.expose(), false)?, caller))
}

/// Whether polkit may ask the person for a password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Never,
    IfNeeded,
}

/// Root, or whom polkit lets do `action`. Its answer is waited for; a
/// question ends with its caller (`polkit::Check`), who has nobody waiting
/// for this process either.
pub fn allowed(caller: &Caller, action: &str, ask: Ask) -> Result<(), Refused> {
    if caller.uid == 0 {
        return Ok(());
    }
    let asked = || -> Result<bool, String> {
        let mut bus = Bus::system()?;
        let who = (caller.pidfd.as_fd(), caller.uid);
        let check = polkit::Check::send(&mut bus, who, action, ask == Ask::IfNeeded)?;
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
    };
    match asked() {
        Ok(true) => Ok(()),
        Ok(false) => Err(Refused(
            error::NOT_ALLOWED,
            format!("{action} is not allowed"),
        )),
        Err(e) => Err(Refused::failed(e)),
    }
}

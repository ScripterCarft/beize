//! The caller's side: one call to a service of Beize's and its answer, or the
//! error it was refused with.

use std::os::unix::net::UnixStream;
use std::time::Duration;

use crate::json::{Json, Object};

/// The errors of Beize's services that bring something – the updater's
/// (ADR 0020), the apps' (ADR 0039) and their fetchers' –, as
/// `<interface>.<name>`.
pub mod error {
    pub const NOT_ALLOWED: &str = "NotAllowed";
    /// The source has nothing newer than what is here.
    pub const NO_UPDATE: &str = "NoUpdate";
    /// Not signed with the key it must be, or not what its list says;
    /// `reason` says what.
    pub const UNTRUSTED: &str = "Untrusted";
    /// No network, or the server does not answer: not a fault of anyone's
    /// here, tried again with the next check.
    pub const UNREACHABLE: &str = "Unreachable";
    /// The server answers, but not as it should – an error of its own, a
    /// certificate that is not its –: also tried again soon, but not silent
    /// when it lasts.
    pub const SERVER_FAULT: &str = "ServerFault";
    /// This start is still on trial, nothing may replace the version before.
    pub const NOT_YET: &str = "NotYet";
    /// Another request of this kind is being worked on.
    pub const BUSY: &str = "Busy";
    /// Anything else; `reason` says what.
    pub const FAILED: &str = "Failed";
    /// The fetcher's: the server gives whole files only.
    pub const NO_RANGES: &str = "NoRanges";
    /// An app that is not installed, or no app at all.
    pub const NO_APP: &str = "NoApp";
    /// It runs already, or still ends.
    pub const RUNNING: &str = "Running";

    pub const ALL: [&str; 11] = [
        NOT_ALLOWED,
        NO_UPDATE,
        UNTRUSTED,
        UNREACHABLE,
        SERVER_FAULT,
        NOT_YET,
        BUSY,
        FAILED,
        NO_RANGES,
        NO_APP,
        RUNNING,
    ];
}

/// Requests carry a few names, replies a version, a list or a reason.
pub const MAX_MESSAGE: usize = 16 * 1024;

/// A refused request: error name and the reason for the person.
#[derive(Debug)]
pub struct Refused(pub &'static str, pub String);

impl Refused {
    pub fn failed(reason: impl Into<String>) -> Self {
        Self(error::FAILED, reason.into())
    }
}

/// One call to a service: the last reply's parameters, or its error.
/// `progress` gets the replies before it (`continues`).
pub fn call(
    socket: &str,
    interface: &str,
    method: &str,
    params: &str,
    progress: impl FnMut(Object),
) -> Result<Json, Refused> {
    call_within(None, socket, interface, method, params, progress)
}

/// As `call`, but each reply has to come within `patience`.
pub fn call_within(
    patience: Option<Duration>,
    socket: &str,
    interface: &str,
    method: &str,
    params: &str,
    mut progress: impl FnMut(Object),
) -> Result<Json, Refused> {
    let mut stream = UnixStream::connect(socket)
        .map_err(|e| Refused::failed(format!("{socket} is not reachable ({e})")))?;
    let broken = |e: std::io::Error| Refused::failed(format!("{interface} failed ({e})"));
    stream.set_read_timeout(patience).map_err(broken)?;
    let request = crate::call_message(interface, method, params);
    crate::write_message(&mut stream, request.expose()).map_err(broken)?;
    loop {
        let reply = crate::read_message(&mut stream, MAX_MESSAGE)
            .map_err(broken)?
            .ok_or_else(|| Refused::failed(format!("{interface} ended the connection")))?;
        let reply = Json::parse(reply.expose(), false).map_err(Refused::failed)?;
        if let Some(name) = reply.object().str("error") {
            return Err(refusal(interface, name, reply.object()));
        }
        if reply.object().bool("continues") != Some(true) {
            return Ok(reply);
        }
        if let Some(params) = reply.object().object("parameters") {
            progress(params);
        }
    }
}

fn refusal(interface: &str, name: &str, reply: Object) -> Refused {
    let reason = reply
        .object("parameters")
        .and_then(|p| p.str("reason"))
        .filter(|reason| !reason.is_empty())
        .unwrap_or(name);
    // Shown on a console and in About Beize, and the fetcher's words are not
    // to be trusted: no escape sequences, nothing endless.
    let reason = reason.chars().filter(|c| !c.is_control()).take(300);
    let reason = reason.collect();
    let known = name
        .strip_prefix(interface)
        .and_then(|e| e.strip_prefix('.'))
        .and_then(|e| error::ALL.into_iter().find(|known| *known == e));
    Refused(known.unwrap_or(error::FAILED), reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    #[test]
    fn a_reason_is_plain_text_of_some_length() {
        let reply = format!(
            "{{\"error\":\"io.x.Failed\",\"parameters\":{{\"reason\":{}}}}}",
            json::string(&format!("a\u{1b}[31mb\n{}", "c".repeat(999)))
        );
        let reply = Json::parse(&reply, false).unwrap();
        let Refused(name, reason) = refusal("io.x", "io.x.Failed", reply.object());
        assert_eq!(name, error::FAILED);
        assert!(reason.starts_with("a[31mbc") && reason.len() == 300);
    }
}

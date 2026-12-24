//! What programs see of the updater (`beize-updated`, ADR 0020): its status,
//! a file anyone may read, and the calls the person at the computer may
//! make. Nothing stays running for it: the updater replaces the file, and
//! whoever shows it reads it again.

use std::fs;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use beize_varlink::json::{self, Json, Object};

/// The updater. `Install` and `Rollback` are root's, the rest is for the
/// person at the computer too (ADR 0020, table).
pub const SOCKET: &str = "/run/beize-update/io.beize.Update";
pub const INTERFACE: &str = "io.beize.Update";
/// The status, replaced as a whole; not there before the first check of a
/// start. Its directory is what to watch.
pub const STATUS_DIR: &str = "/run/beize-update";
pub const STATUS_FILE: &str = "status";

/// Errors of the updater and its fetcher, as `<interface>.<name>`.
pub mod error {
    pub const NOT_ALLOWED: &str = "NotAllowed";
    /// The source has no release newer than what is here.
    pub const NO_UPDATE: &str = "NoUpdate";
    /// The release is not signed with the update key, or not what its list
    /// says; `reason` says what.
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
    /// An update is being installed already.
    pub const BUSY: &str = "Busy";
    /// Anything else; `reason` says what.
    pub const FAILED: &str = "Failed";
    /// The fetcher's: the server gives whole files only.
    pub const NO_RANGES: &str = "NoRanges";

    pub const ALL: [&str; 9] = [
        NOT_ALLOWED,
        NO_UPDATE,
        UNTRUSTED,
        UNREACHABLE,
        SERVER_FAULT,
        NOT_YET,
        BUSY,
        FAILED,
        NO_RANGES,
    ];
}

/// Requests carry a source or ranges, replies a version or a reason.
pub const MAX_MESSAGE: usize = 16 * 1024;

/// What the updater does now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Doing {
    #[default]
    Nothing,
    /// Asks the source.
    Checking,
    /// Fetches a version: how much is done, in percent, if that is known.
    Loading {
        version: String,
        percent: Option<u8>,
    },
    /// Writes it: what waited before is no longer there.
    Installing { version: String },
}

/// Why the last check or update failed: one of `error`, and what the updater
/// says of it, for the console.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub kind: String,
    pub reason: String,
}

/// The updater's status. Written with every request to it; not there before
/// the first of a start, `Refresh`, which who shows it makes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub doing: Doing,
    /// A version is installed and starts with the next start of Beize.
    pub ready: Option<String>,
    /// A version used up its tries: the computer went back to this one. Gone
    /// once the person dismissed it, or a newer one is there.
    pub fell_back: Option<String>,
    /// When a source last answered, in seconds since 1970.
    pub checked: Option<u64>,
    pub failure: Option<Failure>,
    /// It has failed for days: worth a sign, not only a line in About.
    pub failing: bool,
}

impl Status {
    /// The status now; the default before the first check of a start.
    pub fn read() -> Status {
        fs::read_to_string(format!("{STATUS_DIR}/{STATUS_FILE}"))
            .ok()
            .and_then(|text| Status::parse(&text).ok())
            .unwrap_or_default()
    }

    /// Whether the menu bar shows its dot.
    pub fn wants_attention(&self) -> bool {
        self.ready.is_some() || self.fell_back.is_some() || self.failing
    }

    pub fn parse(text: &str) -> Result<Status, String> {
        let json = Json::parse(text, false)?;
        let object = json.object();
        let some = |key: &str| object.str(key).filter(|s| !s.is_empty()).map(str::to_owned);
        let doing = match object.str("doing") {
            Some("checking") => Doing::Checking,
            Some("loading") => Doing::Loading {
                version: some("version").unwrap_or_default(),
                percent: object
                    .unsigned("percent")
                    .and_then(|p| u8::try_from(p.min(100)).ok()),
            },
            Some("installing") => Doing::Installing {
                version: some("version").unwrap_or_default(),
            },
            _ => Doing::Nothing,
        };
        Ok(Status {
            doing,
            ready: some("ready"),
            fell_back: some("fellBack"),
            checked: object.unsigned("checked").filter(|&t| t > 0),
            failure: some("failure").map(|kind| Failure {
                kind,
                reason: some("reason").unwrap_or_default(),
            }),
            failing: object.bool("failing").unwrap_or(false),
        })
    }

    pub fn to_json(&self) -> String {
        let mut fields = Vec::new();
        let mut put = |key: &str, value: String| fields.push(format!("\"{key}\":{value}"));
        match &self.doing {
            Doing::Nothing => put("doing", json::string("nothing")),
            Doing::Checking => put("doing", json::string("checking")),
            Doing::Loading { version, percent } => {
                put("doing", json::string("loading"));
                put("version", json::string(version));
                if let Some(percent) = percent {
                    put("percent", percent.to_string());
                }
            }
            Doing::Installing { version } => {
                put("doing", json::string("installing"));
                put("version", json::string(version));
            }
        }
        if let Some(Failure { kind, reason }) = &self.failure {
            put("failure", json::string(kind));
            put("reason", json::string(reason));
        }
        for (key, value) in [("ready", &self.ready), ("fellBack", &self.fell_back)] {
            if let Some(value) = value {
                put(key, json::string(value));
            }
        }
        if let Some(checked) = self.checked {
            put("checked", checked.to_string());
        }
        put("failing", self.failing.to_string());
        format!("{{{}}}", fields.join(","))
    }
}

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
fn call_within(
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
    let request = beize_varlink::call_message(interface, method, params);
    beize_varlink::write_message(&mut stream, request.expose()).map_err(broken)?;
    loop {
        let reply = beize_varlink::read_message(&mut stream, MAX_MESSAGE)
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

/// Asks the updater without parameters: `Check`, `Refresh`, `Dismiss`. It
/// answers once done, a check only when its update is installed.
pub fn ask(method: &str) -> Result<(), Refused> {
    call(SOCKET, INTERFACE, method, "", |_| ()).map(drop)
}

/// Before a restart that is to start the waiting version: the firmware
/// starts Beize next, whichever system it would choose by itself. If that
/// fails, or does not come, the restart is still what the person asked for.
pub fn come_back() -> Result<(), String> {
    const PATIENCE: Duration = Duration::from_secs(5);
    call_within(Some(PATIENCE), SOCKET, INTERFACE, "Restart", "", |_| ())
        .map(drop)
        .map_err(|Refused(_, reason)| reason)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn a_status_is_read_as_it_was_written() {
        let loading = Status {
            doing: Doing::Loading {
                version: "0.7".into(),
                percent: Some(42),
            },
            ready: Some("0.6.1".into()),
            fell_back: None,
            checked: Some(1_798_127_340),
            failure: Some(Failure {
                kind: error::FAILED.into(),
                reason: "a \"quoted\" reason\n".into(),
            }),
            failing: true,
        };
        for status in [
            Status::default(),
            loading,
            Status {
                doing: Doing::Installing {
                    version: "0.7".into(),
                },
                ..Status::default()
            },
            Status {
                doing: Doing::Checking,
                fell_back: Some("0.7".into()),
                ..Status::default()
            },
        ] {
            assert_eq!(Status::parse(&status.to_json()), Ok(status));
        }
        assert!(Status::parse("").is_err());
    }

    #[test]
    fn only_what_waits_for_the_person_shows_the_dot() {
        let idle = Status::default();
        assert!(!idle.wants_attention());
        let loading = Status {
            doing: Doing::Loading {
                version: "0.7".into(),
                percent: None,
            },
            failure: Some(Failure {
                kind: error::FAILED.into(),
                reason: "no space".into(),
            }),
            ..Status::default()
        };
        assert!(!loading.wants_attention());
        for wants in [
            Status {
                ready: Some("0.7".into()),
                ..Status::default()
            },
            Status {
                fell_back: Some("0.7".into()),
                ..Status::default()
            },
            Status {
                failing: true,
                ..Status::default()
            },
        ] {
            assert!(wants.wants_attention());
        }
    }
}

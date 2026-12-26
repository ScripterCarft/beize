//! What programs see of the updater (`beize-updated`, ADR 0020): its status,
//! a file anyone may read, and the calls the person at the computer may
//! make. Nothing stays running for it: the updater replaces the file, and
//! whoever shows it reads it again.

use std::fs;
use std::time::Duration;

use beize_varlink::client::call_within;
pub use beize_varlink::client::{Refused, call, error};
use beize_varlink::json::{self, Json};

/// The updater. `Install` and `Rollback` are root's, the rest is for the
/// person at the computer too (ADR 0020, table).
pub const SOCKET: &str = "/run/beize-update/io.beize.Update";
pub const INTERFACE: &str = "io.beize.Update";
/// The status, replaced as a whole; not there before the first check of a
/// start. Its directory is what to watch.
pub const STATUS_DIR: &str = "/run/beize-update";
pub const STATUS_FILE: &str = "status";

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

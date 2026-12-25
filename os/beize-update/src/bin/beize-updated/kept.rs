//! What the updater remembers from one start to the next.

use std::fs;
use std::path::Path;

use beize_update::{Refused, error};
use beize_update_client::Failure;
use beize_varlink::json::{self, Json};

const FILE: &str = "/var/lib/beize-update/kept";
/// From when on failures are worth a sign in the menu bar.
const PATIENCE: u64 = 3 * 24 * 60 * 60;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// When a source last answered, in seconds since 1970.
    pub checked: Option<u64>,
    /// Why the last update failed, and since when each did.
    pub failure: Option<Failure>,
    /// When one failed that may have fetched all of it.
    pub tried: Option<u64>,
    pub failing_since: Option<u64>,
    /// The version the owner went back from: none up to it is installed.
    pub left: Option<String>,
    /// The version of which the person knows that it did not start.
    pub dismissed: Option<String>,
}

impl Kept {
    /// What is not there or not readable is not known: it costs a check.
    pub fn read() -> Kept {
        fs::read_to_string(FILE)
            .ok()
            .and_then(|text| Kept::parse(&text).ok())
            .unwrap_or_default()
    }

    fn parse(text: &str) -> Result<Kept, String> {
        let json = Json::parse(text, false)?;
        let object = json.object();
        let text = |key: &str| object.str(key).map(str::to_owned);
        Ok(Kept {
            checked: object.unsigned("checked"),
            failure: text("failure").map(|kind| Failure {
                kind,
                reason: text("reason").unwrap_or_default(),
            }),
            tried: object.unsigned("tried"),
            failing_since: object.unsigned("failingSince"),
            left: text("left"),
            dismissed: text("dismissed"),
        })
    }

    fn to_json(&self) -> String {
        let numbers = [
            ("checked", self.checked),
            ("failingSince", self.failing_since),
            ("tried", self.tried),
        ];
        let failure = self.failure.as_ref();
        let texts = [
            ("failure", failure.map(|f| &f.kind)),
            ("reason", failure.map(|f| &f.reason)),
            ("left", self.left.as_ref()),
            ("dismissed", self.dismissed.as_ref()),
        ];
        let numbers = numbers
            .iter()
            .filter_map(|(key, value)| Some(format!("\"{key}\":{}", (*value)?)));
        let texts = texts
            .iter()
            .filter_map(|(key, value)| Some(format!("\"{key}\":{}", json::string((*value)?))));
        let fields: Vec<_> = numbers.chain(texts).collect();
        format!("{{{}}}", fields.join(","))
    }

    /// Written so that it outlasts a power failure, its new name included:
    /// what follows at once does (the start's default, an EFI variable), and
    /// with `left` forgotten nothing would ever free that default again.
    pub fn write(&self) -> Result<(), String> {
        let new = format!("{FILE}.new");
        fs::write(&new, self.to_json())
            .and_then(|()| fs::File::open(&new)?.sync_all())
            .and_then(|()| fs::rename(&new, FILE))
            .and_then(|()| {
                let dir = Path::new(FILE).parent().unwrap_or(Path::new("/"));
                fs::File::open(dir)?.sync_all()
            })
            .map_err(|e| format!("{FILE}: {e}"))
    }

    /// Whether a source is to be asked: a day after it last answered, or a
    /// release of it failed – it would be fetched again only to fail again –,
    /// and if that lies ahead: the clock was wrong then, or is now.
    pub fn due(&self, now: u64, every: u64) -> bool {
        [self.checked, self.tried]
            .iter()
            .flatten()
            .all(|&then| now < then || now - then >= every)
    }

    pub fn failing(&self, now: u64) -> bool {
        self.failing_since
            .is_some_and(|since| now >= since && now - since >= PATIENCE)
    }

    /// Whether installing `version` takes back that the owner left it: only
    /// root's own request can, a check never brings it. It stays on the disk,
    /// so the update succeeds and writes nothing.
    pub fn takes_back(&self, version: &str) -> bool {
        self.left.as_deref() == Some(version)
    }

    /// How a check or an update went. Without a network, or on trial still,
    /// nothing is learnt.
    pub fn learn(&mut self, now: u64, done: &Result<String, Refused>) {
        match done {
            Ok(_) | Err(Refused(error::NO_UPDATE, _)) => {
                self.checked = Some(now);
                self.failure = None;
                self.failing_since = None;
                self.tried = None;
            }
            Err(Refused(error::UNREACHABLE | error::NOT_YET | error::BUSY, _)) => {}
            Err(Refused(kind, reason)) => {
                self.failure = Some(Failure {
                    kind: (*kind).to_owned(),
                    reason: reason.clone(),
                });
                // A server that is broken has given nothing: soon again.
                if *kind != error::SERVER_FAULT {
                    self.tried = Some(now);
                }
                // A clock set back begins anew.
                self.failing_since = self.failing_since.filter(|&s| s <= now).or(Some(now));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 60 * 60;

    #[test]
    fn what_is_kept_is_read_as_written() {
        let kept = Kept {
            checked: Some(5),
            failure: Some(Failure {
                kind: error::FAILED.into(),
                reason: "a \"reason\"".into(),
            }),
            tried: Some(6),
            failing_since: Some(7),
            left: Some("0.7".into()),
            dismissed: None,
        };
        assert_eq!(Kept::parse(&kept.to_json()), Ok(kept));
        assert_eq!(Kept::parse("{}"), Ok(Kept::default()));
    }

    #[test]
    fn only_the_version_left_is_taken_back() {
        let left = Kept {
            left: Some("0.7".into()),
            ..Kept::default()
        };
        assert!(left.takes_back("0.7"));
        assert!(!left.takes_back("0.6") && !Kept::default().takes_back("0.7"));
    }

    #[test]
    fn a_source_is_asked_once_a_day() {
        let mut kept = Kept::default();
        assert!(kept.due(1000, DAY));
        kept.learn(1000, &Err(Refused(error::NO_UPDATE, "none".into())));
        assert!(!kept.due(1000 + DAY - 1, DAY));
        assert!(kept.due(1000 + DAY, DAY));
        assert!(kept.due(999, DAY), "the clock was wrong");
        // Without a network it is asked again with the next hour.
        let mut offline = Kept::default();
        offline.learn(1000, &Err(Refused(error::UNREACHABLE, "none".into())));
        assert_eq!(offline, Kept::default());
    }

    #[test]
    fn a_failure_shows_after_three_days_and_goes_with_success() {
        let mut kept = Kept::default();
        let failed = Err(Refused::failed("full"));
        kept.learn(DAY, &failed);
        assert!(!kept.failing(DAY));
        kept.learn(2 * DAY, &failed);
        assert_eq!(kept.failing_since, Some(DAY));
        assert!(!kept.failing(4 * DAY - 1));
        assert!(kept.failing(4 * DAY));
        // A failed one is not fetched again with each hour.
        assert!(!kept.due(3 * DAY - 1, DAY));
        assert!(kept.due(3 * DAY, DAY));
        // A broken server shows as well, but is asked again soon.
        let mut server = Kept::default();
        server.learn(DAY, &Err(Refused(error::SERVER_FAULT, "503".into())));
        assert!(server.failing(4 * DAY) && server.due(DAY + 1, DAY));
        kept.learn(4 * DAY, &Ok("0.7".into()));
        assert!(!kept.failing(9 * DAY) && kept.failure.is_none());
    }
}

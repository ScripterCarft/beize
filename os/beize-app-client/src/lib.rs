//! What a person answered when an app asked for something (ADR 0039 §4): the
//! microphone, the camera. The shell asks, `beize-appsd` keeps the answer, a file per
//! person and app that only root writes; no sandbox has it. The shell reads it
//! by itself, so an app that may already hears at once.
//!
//! No file, or none that can be read, is no answer: the person is asked.

use std::fs;
use std::path::{Path, PathBuf};

use beize_systemd::apps::escape;

/// `beize-appsd`, which takes the answers (`Answer` id, right, answer, start).
pub const SOCKET: &str = "/run/beize-apps/io.beize.Apps";
pub const INTERFACE: &str = "io.beize.Apps";

/// A directory per person (its number), a file per app in it.
pub const DIR: &str = "/var/lib/beize/app-answers";
/// Where systemd says which start of a unit runs.
const INVOCATIONS: &str = "/run/systemd/units";

/// What the person is asked about, when an app wants it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Right {
    Microphone,
    Camera,
}

impl Right {
    pub const ALL: [Right; 2] = [Right::Microphone, Right::Camera];

    /// As the app's recipe has it, too.
    pub fn name(self) -> &'static str {
        match self {
            Right::Microphone => "microphone",
            Right::Camera => "camera",
        }
    }

    pub fn named(name: &str) -> Option<Right> {
        Right::ALL.into_iter().find(|r| r.name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Until it is taken back.
    Allow,
    /// Until the app ends.
    Once,
    /// Not asked again.
    Deny,
}

impl Answer {
    pub fn name(self) -> &'static str {
        match self {
            Answer::Allow => "allow",
            Answer::Once => "once",
            Answer::Deny => "deny",
        }
    }

    pub fn named(name: &str) -> Option<Answer> {
        [Answer::Allow, Answer::Once, Answer::Deny]
            .into_iter()
            .find(|a| a.name() == name)
    }

    pub fn allows(self) -> bool {
        self != Answer::Deny
    }
}

/// The unit an app runs in, and the one that is its sound server.
pub fn app_unit(id: &str, uid: u32) -> String {
    format!("app-{}@{uid}.service", escape(id))
}

pub fn sound_unit(id: &str, uid: u32) -> String {
    format!("beize-app-sound-{}@{uid}", escape(id))
}

pub fn file(uid: u32, id: &str) -> PathBuf {
    Path::new(DIR).join(uid.to_string()).join(id)
}

/// Which start of the app runs now, if it does.
pub fn invocation(uid: u32, id: &str) -> Option<String> {
    let link = Path::new(INVOCATIONS).join(format!("invocation:{}", app_unit(id, uid)));
    let invocation = fs::read_link(link).ok()?;
    invocation.to_str().map(str::to_owned)
}

/// What `uid` answered about `right` of the app, if that still holds.
pub fn read(uid: u32, id: &str, right: Right) -> Option<Answer> {
    let text = fs::read_to_string(file(uid, id)).ok()?;
    find(&text, right, invocation(uid, id).as_deref())
}

fn find(text: &str, right: Right, runs: Option<&str>) -> Option<Answer> {
    let rest = text
        .lines()
        .find_map(|l| l.strip_prefix(right.name())?.strip_prefix(' '))?;
    let (name, start) = rest.split_once(' ').unwrap_or((rest, ""));
    match Answer::named(name)? {
        Answer::Once => (runs == Some(start)).then_some(Answer::Once),
        answer => Some(answer),
    }
}

/// The file's text with `answer` about `right` in it; `start` is the app's
/// that runs, for one that holds until it ends.
pub fn with(text: &str, right: Right, answer: Answer, start: &str) -> String {
    let right = right.name();
    let others = text
        .lines()
        .filter(|l| l.split(' ').next() != Some(right) && !l.is_empty());
    let mut lines: Vec<String> = others.map(str::to_owned).collect();
    lines.push(match answer {
        Answer::Once => format!("{right} {} {start}", answer.name()),
        _ => format!("{right} {}", answer.name()),
    });
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_holds_as_long_as_it_says() {
        let text = with("camera deny\n", Right::Microphone, Answer::Once, "a1");
        assert_eq!(text, "camera deny\nmicrophone once a1\n");
        assert_eq!(
            find(&text, Right::Microphone, Some("a1")),
            Some(Answer::Once)
        );
        // Another start of the app, or none.
        assert_eq!(find(&text, Right::Microphone, Some("a2")), None);
        assert_eq!(find(&text, Right::Microphone, None), None);
        assert_eq!(find(&text, Right::Camera, None), Some(Answer::Deny));
        let text = with(&text, Right::Microphone, Answer::Allow, "");
        assert_eq!(text, "camera deny\nmicrophone allow\n");
        assert_eq!(find(&text, Right::Microphone, None), Some(Answer::Allow));
    }

    #[test]
    fn what_cannot_be_read_is_no_answer() {
        for text in [
            "",
            "microphone",
            "microphone ",
            "microphone yes",
            "microphones allow",
            "microphone once",
            "microphone allowed",
            " microphone allow",
        ] {
            assert_eq!(find(text, Right::Microphone, Some("a1")), None, "{text:?}");
        }
        // Nor one without a start for an app that does not run.
        assert_eq!(find("microphone once ", Right::Microphone, None), None);
    }
}

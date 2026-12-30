//! Keys meant for something else. A dialog comes when an app asks, perhaps in
//! the middle of a word: its first Return would give away what nobody chose.
//! So it takes keys only after a pause, and no click right after it came, as
//! browsers do with such questions.

use std::time::{Duration, Instant};

const PAUSE: Duration = Duration::from_millis(500);

/// Until when it takes nothing; none: it does not show yet.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ahead(Option<Instant>);

impl Ahead {
    /// It shows, `now` at the latest.
    pub fn shows(&mut self, now: Instant) {
        self.0.get_or_insert(now + PAUSE);
    }

    /// Whether a key pressed `now` is not for it: who types on goes on
    /// typing for something else.
    pub fn key(&mut self, now: Instant) -> bool {
        let ahead = self.click(now);
        if ahead && self.0.is_some() {
            self.0 = Some(now + PAUSE);
        }
        ahead
    }

    /// Whether a click `now` is not for it.
    pub fn click(&self, now: Instant) -> bool {
        self.0.is_none_or(|until| now < until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_types_on_answers_nothing() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut ahead = Ahead::default();
        assert!(ahead.key(at(0)) && ahead.click(at(0)));
        ahead.shows(at(0));
        // A word and its Return, longer than the pause in all.
        for ms in (100..2000).step_by(200) {
            assert!(ahead.key(at(ms)), "{ms}");
            ahead.shows(at(ms));
        }
        assert!(ahead.click(at(2300)));
        assert!(!ahead.key(at(2500)) && !ahead.key(at(2510)) && !ahead.click(at(2520)));
    }
}

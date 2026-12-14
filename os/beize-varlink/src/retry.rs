//! When to ask a service again that is not there: one rule for every
//! connection of Beize's clients to a service – a Varlink subscription
//! (`follow`), the shell's buses to BlueZ and the media players.
//!
//! A connection that ran a while and ended was stopped (an update, a
//! restart): asked again at once. One that could not be made, or ended
//! soon after it began, failed: asked again after a pause that doubles each
//! time, from a second up to a minute, as systemd restarts a unit. So a
//! service comes once its hardware or its system user does, a broken one
//! costs a call a minute, and one that dies at once cannot run into its
//! socket's trigger limit. Something the person does (the control center
//! opens) asks at once, the pause kept.
//!
//! Whether the service fails ([`Retry::failing`]) is what the person sees:
//! from the first failure until it answers again – not each try between,
//! so nothing flickers while it is asked again.

use std::time::{Duration, Instant};

/// The first pause before asking a service again that failed, and the
/// longest.
const FIRST_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
/// How long a connection runs before its end counts as a stop, not a
/// failure: systemd's `StartLimitIntervalSec`.
const STEADY: Duration = Duration::from_secs(10);

/// The rule for one connection: whether there is one, and when to ask
/// again while there is none.
#[derive(Debug)]
pub struct Retry {
    /// While there is a connection: when it began.
    since: Option<Instant>,
    /// While there is none: when to ask again.
    again_at: Instant,
    /// The pause after the next failure.
    pause: Duration,
    /// It failed, and has not answered since.
    failing: bool,
}

impl Default for Retry {
    fn default() -> Retry {
        Retry::new()
    }
}

impl Retry {
    /// No connection yet: asked at once.
    pub fn new() -> Retry {
        Retry {
            since: None,
            again_at: Instant::now(),
            pause: FIRST_PAUSE,
            failing: false,
        }
    }

    /// Whether the service fails: it could not be asked, or ended as a
    /// failure, and has not answered since ([`answered`](Retry::answered)).
    pub fn failing(&self) -> bool {
        self.failing
    }

    /// The service gave what it is for: it no longer fails.
    pub fn answered(&mut self) {
        self.failing = false;
    }

    /// Whether it is time to ask, with no connection.
    pub fn due(&self) -> bool {
        self.due_at(Instant::now())
    }

    pub(crate) fn due_at(&self, now: Instant) -> bool {
        self.since.is_none() && now >= self.again_at
    }

    /// How long until it asks again, with no connection.
    pub fn timeout(&self) -> Option<Duration> {
        self.timeout_at(Instant::now())
    }

    pub(crate) fn timeout_at(&self, now: Instant) -> Option<Duration> {
        match self.since {
            Some(_) => None,
            None => Some(self.again_at.saturating_duration_since(now)),
        }
    }

    /// The connection was made.
    pub fn began(&mut self) {
        self.began_at(Instant::now());
    }

    pub(crate) fn began_at(&mut self, now: Instant) {
        self.since = Some(now);
    }

    /// Asking failed: asked again after the pause. What the journal says
    /// after why: `; asked again in 2 s`.
    pub fn failed(&mut self) -> String {
        self.failed_at(Instant::now())
    }

    pub(crate) fn failed_at(&mut self, now: Instant) -> String {
        self.since = None;
        self.failing = true;
        self.again_at = now + self.pause;
        let said = format!("; asked again in {} s", self.pause.as_secs());
        self.pause = (self.pause * 2).min(LONGEST_PAUSE);
        said
    }

    /// The connection ended. One that `worked` – it gave what it is for –
    /// and ran a while is asked again at once (Ok: the caller asks, and says
    /// `began` or `failed`); any other is a failure, asked again after the
    /// pause (Err: what the journal says after why).
    pub fn ended(&mut self, worked: bool) -> Result<(), String> {
        self.ended_at(Instant::now(), worked)
    }

    pub(crate) fn ended_at(&mut self, now: Instant, worked: bool) -> Result<(), String> {
        let lived = self.since.map(|since| now.saturating_duration_since(since));
        self.since = None;
        if !worked {
            return Err(format!(", before its first answer{}", self.failed_at(now)));
        }
        if lived.is_none_or(|lived| lived < STEADY) {
            return Err(format!(", soon after it answered{}", self.failed_at(now)));
        }
        self.pause = FIRST_PAUSE;
        self.again_at = now;
        Ok(())
    }

    /// Something the person did may have brought the service: with no
    /// connection, asked at once; the pause stays as it was.
    pub fn ask_now(&mut self) {
        if self.since.is_none() {
            self.again_at = self.again_at.min(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_grow_and_a_steady_end_asks_at_once() {
        let mut retry = Retry::new();
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        assert!(retry.due_at(at(0)) && !retry.failing());
        assert_eq!(retry.failed_at(at(0)), "; asked again in 1 s");
        assert!(retry.failing());
        assert!(!retry.due_at(at(0)) && retry.due_at(at(1)));
        assert_eq!(retry.failed_at(at(1)), "; asked again in 2 s");
        assert_eq!(retry.timeout_at(at(2)), Some(Duration::from_secs(1)));
        retry.began_at(at(3));
        assert!(!retry.due_at(at(3)) && retry.timeout_at(at(3)).is_none());
        // Asked, not yet answered: it still fails, nothing flickers.
        assert!(retry.failing());
        retry.answered();
        assert!(!retry.failing());
        // Ran 10 s: a stop, asked again at once, the pause from a second.
        assert_eq!(retry.ended_at(at(13), true), Ok(()));
        assert!(retry.due_at(at(13)) && !retry.failing());
        retry.began_at(at(13));
        // Died soon after it answered: a failure.
        assert_eq!(
            retry.ended_at(at(14), true),
            Err(", soon after it answered; asked again in 1 s".into())
        );
        assert!(retry.failing());
        retry.began_at(at(15));
        assert_eq!(
            retry.ended_at(at(15), false),
            Err(", before its first answer; asked again in 2 s".into())
        );
        let mut pauses = Vec::new();
        let mut now = 17;
        for _ in 0..6 {
            let said = retry.failed_at(at(now));
            let pause: u64 = said
                .rsplit(' ')
                .nth(1)
                .and_then(|p| p.parse().ok())
                .unwrap_or(0);
            pauses.push(pause);
            now += pause;
        }
        assert_eq!(pauses, [4, 8, 16, 32, 60, 60]);
        // The person: at once, the pause kept.
        retry.ask_now();
        assert_eq!(retry.timeout_at(at(now)), Some(Duration::ZERO));
        assert_eq!(retry.failed_at(at(now)), "; asked again in 60 s");
    }
}

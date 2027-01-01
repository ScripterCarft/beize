//! How an app's icon and the dot below it move in the dock (the owner, 1.1.2027,
//! on a prototype). A dot says one thing at a time: small and quiet, the app
//! runs; larger and blue, a window of it waits for the person. An app started
//! here hops once like a ball, and where it comes down its dot appears and
//! pulses until its window is there.

use std::f64::consts::TAU;
use std::time::Duration;

use beize_ui::{Motion, Spring};

/// The dot of an app that runs, and of one that waits, in points.
pub const RUNS: f64 = 5.0;
pub const WAITS: f64 = 8.0;
/// How much of the ink the dot of a running app has.
const QUIET: f64 = 0.6;

/// A ball's flight, and the small one after it, both with the same gravity. As high
/// as the dock has room above the icon.
const HIGH: f64 = 16.0;
const FLIES: f64 = 0.44;
const AGAIN_HIGH: f64 = 2.5;
const AGAIN_FLIES: f64 = 0.17;

/// The dot pulses so slowly, between these sizes and strengths.
const PULSE: f64 = 1.3;
const PULSE_SIZE: (f64, f64) = (RUNS, RUNS + 2.0);
const PULSE_SHOWS: (f64, f64) = (0.2, 0.9);
/// An app that shows no window after so long has none.
const LOADS_AT_MOST: Duration = Duration::from_secs(30);

/// Held down the icon gives way by so much.
const PRESSED: f64 = 0.06;

/// Springs: the dot grows with a little too much, and all else settles without.
const POPS: Spring = Spring::new(0.3, 0.45);
const SETTLES: Spring = Spring::new(0.3, 0.0);
const GIVES: Spring = Spring::new(0.15, 0.0);

/// How high the icon is `t` seconds after the start, in points.
fn hop(t: f64) -> f64 {
    let ball = |t: f64, high: f64, flies: f64| {
        let along = t / flies;
        if (0.0..1.0).contains(&along) {
            4.0 * high * along * (1.0 - along)
        } else {
            0.0
        }
    };
    ball(t, HIGH, FLIES) + ball(t - FLIES, AGAIN_HIGH, AGAIN_FLIES)
}

/// The dot `t` seconds after the icon came down: its size and how much of it shows.
fn pulse(t: f64) -> (f64, f64) {
    let full = 0.5 + 0.5 * (t / PULSE * TAU).cos();
    let between = |(from, to): (f64, f64)| from + (to - from) * full;
    (between(PULSE_SIZE), between(PULSE_SHOWS))
}

/// What the dot of an app says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Says {
    #[default]
    Nothing,
    Runs,
    Waits,
}

/// An app's icon and dot as they are at one time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// How far up the icon is, in points, and how large, of its size.
    pub up: f32,
    pub large: f32,
    /// The dot's size in points, how much of it shows, and how blue it is, 0 to 1.
    pub dot: f32,
    pub shows: f32,
    pub blue: f32,
}

pub struct Moves {
    says: Says,
    /// When it was started here: while it hops, and until its window is there.
    hops: Option<Duration>,
    /// Its window was there before it came down: the dot waits for that.
    lands: bool,
    loads: Option<Duration>,
    size: Motion,
    shows: Motion,
    blue: Motion,
    gives: Motion,
    /// All of it so many times slower, to be looked at.
    slower: f64,
}

impl Moves {
    /// At rest: an app that is there as the dock appears.
    pub fn new(says: Says, slower: f64) -> Moves {
        let (size, shows, blue) = Moves::rest(says);
        Moves {
            says,
            hops: None,
            lands: false,
            loads: None,
            size: Motion::new(size, 0.02),
            shows: Motion::new(shows, 0.002),
            blue: Motion::new(blue, 0.002),
            gives: Motion::new(0.0, 0.0005),
            slower,
        }
    }

    fn rest(says: Says) -> (f64, f64, f64) {
        match says {
            Says::Nothing => (RUNS, 0.0, 0.0),
            Says::Runs => (RUNS, QUIET, 0.0),
            Says::Waits => (WAITS, 1.0, 1.0),
        }
    }

    fn spring(&self, spring: Spring) -> Spring {
        Spring::new(spring.duration * self.slower, spring.bounce)
    }

    fn since(&self, start: Duration, now: Duration) -> f64 {
        now.saturating_sub(start).as_secs_f64() / self.slower
    }

    /// It was started here: it hops, and loads until it says something.
    pub fn starts(&mut self, now: Duration) {
        if self.says == Says::Nothing && self.loads.is_none() {
            self.hops = Some(now);
            self.loads = Some(now);
        }
    }

    /// What its dot says from `now` on; the dot goes there from how it is.
    pub fn says(&mut self, says: Says, now: Duration) {
        if self.says == says {
            return;
        }
        self.look(now);
        self.says = says;
        self.loads = None;
        self.lands = self
            .hops
            .is_some_and(|start| self.since(start, now) < FLIES);
        if !self.lands {
            self.settle(now);
        }
    }

    fn settle(&mut self, now: Duration) {
        let (size, shows, blue) = Moves::rest(self.says);
        let grows = if size > self.size.target() {
            POPS
        } else {
            SETTLES
        };
        let (grows, settles) = (self.spring(grows), self.spring(SETTLES));
        self.size.to(size, grows, now);
        self.shows.to(shows, settles, now);
        self.blue.to(blue, settles, now);
    }

    /// The button is held down on it, or not any more.
    pub fn pressed(&mut self, pressed: bool, now: Duration) {
        let to = if pressed { PRESSED } else { 0.0 };
        if self.gives.target() != to {
            self.gives.to(to, self.spring(GIVES), now);
        }
    }

    pub fn look(&mut self, now: Duration) -> Look {
        let up = match self.hops {
            Some(start) => {
                let t = self.since(start, now);
                if self.lands && t >= FLIES {
                    self.lands = false;
                    let (size, shows) = pulse(0.0);
                    self.size.jump(size);
                    self.shows.jump(shows);
                    self.settle(now);
                }
                if t >= FLIES + AGAIN_FLIES {
                    self.hops = None;
                }
                hop(t)
            }
            None => 0.0,
        };
        if let Some(start) = self.loads {
            let landed = self.since(start, now) - FLIES;
            if now >= start + LOADS_AT_MOST {
                self.loads = None;
                self.settle(now);
            } else if landed >= 0.0 {
                let (size, shows) = pulse(landed);
                self.size.jump(size);
                self.shows.jump(shows);
            }
        }
        Look {
            up: up as f32,
            large: (1.0 - self.gives.at(now)) as f32,
            dot: self.size.at(now).max(0.0) as f32,
            shows: self.shows.at(now).clamp(0.0, 1.0) as f32,
            blue: self.blue.at(now).clamp(0.0, 1.0) as f32,
        }
    }

    /// Whether its next frame shows something new, though nobody did anything.
    pub fn moving(&self) -> bool {
        self.hops.is_some()
            || self.loads.is_some()
            || [&self.size, &self.shows, &self.blue, &self.gives]
                .into_iter()
                .any(|m| m.moving())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn it_flies_like_a_ball_and_once_more_a_little() {
        let heights: Vec<f64> = (0..700).map(|ms| hop(f64::from(ms) / 1000.0)).collect();
        let top = heights.iter().copied().fold(0.0, f64::max);
        assert!((top - HIGH).abs() < 0.01 && (hop(FLIES / 2.0) - HIGH).abs() < 1e-9);
        // As long down as up, and not below its place.
        assert!((hop(0.1) - hop(FLIES - 0.1)).abs() < 1e-9);
        assert!(heights.iter().all(|h| *h >= 0.0));
        let again = &heights[(FLIES * 1000.0) as usize..];
        assert!(again.iter().all(|h| *h <= AGAIN_HIGH) && again.iter().any(|h| *h > 2.4));
        // The same gravity: it is one ball.
        let gravity = |high: f64, flies: f64| 8.0 * high / flies.powi(2);
        let ratio = gravity(HIGH, FLIES) / gravity(AGAIN_HIGH, AGAIN_FLIES);
        assert!((0.9..1.1).contains(&ratio), "{ratio}");
        assert!(hop(FLIES + AGAIN_FLIES) < 1e-9);
    }

    #[test]
    fn the_dot_appears_where_it_comes_down_and_pulses_until_the_window_is_there() {
        let mut app = Moves::new(Says::Nothing, 1.0);
        assert!(!app.moving());
        app.starts(at(1000));
        assert_eq!(app.look(at(1439)).shows, 0.0);
        let landed = app.look(at(1440));
        assert!(landed.shows > 0.89 && landed.dot > 6.9 && landed.blue == 0.0);
        let later: Vec<Look> = (0..300).map(|i| app.look(at(1440 + 10 * i))).collect();
        assert!(later.iter().any(|l| l.shows < 0.21 && l.dot < 5.1));
        assert!(later.iter().all(|l| l.shows > 0.19 && l.dot <= 7.01));
        assert!(app.moving());
        // Its window is there: from where the dot is to its rest, without a jump.
        let before = app.look(at(5000));
        app.says(Says::Runs, at(5000));
        let after = app.look(at(5001));
        assert!((before.dot - after.dot).abs() < 0.1 && (before.shows - after.shows).abs() < 0.05);
        let rest = app.look(at(7000));
        assert_eq!((rest.dot, rest.shows, rest.blue), (5.0, 0.6, 0.0));
        assert!(!app.moving());
    }

    #[test]
    fn a_quick_window_does_not_cut_the_hop_short() {
        let mut app = Moves::new(Says::Nothing, 1.0);
        app.starts(at(0));
        app.says(Says::Runs, at(100));
        let up = app.look(at(220)).up;
        assert!((f64::from(up) - HIGH).abs() < 0.01, "{up}");
        // Nor does the dot come before the icon is down.
        assert_eq!(app.look(at(439)).shows, 0.0);
        assert!(app.look(at(441)).shows > 0.85);
        assert_eq!(app.look(at(700)).up, 0.0);
        let rest = app.look(at(3000));
        assert_eq!((rest.dot, rest.shows), (5.0, 0.6));
        assert!(!app.moving());
    }

    #[test]
    fn one_that_waits_grows_and_gets_blue_and_both_go_again() {
        let mut app = Moves::new(Says::Runs, 1.0);
        app.says(Says::Waits, at(0));
        let sizes: Vec<f32> = (0..100).map(|i| app.look(at(10 * i)).dot).collect();
        // A little too large on its way.
        assert!(sizes.iter().any(|s| *s > 8.1) && sizes.iter().all(|s| *s < 8.8));
        let rest = app.look(at(2000));
        assert_eq!((rest.dot, rest.shows, rest.blue), (8.0, 1.0, 1.0));
        app.says(Says::Runs, at(2000));
        assert!((0..100).all(|i| app.look(at(2000 + 10 * i)).dot > 4.99));
        assert_eq!(app.look(at(4000)).blue, 0.0);
    }

    #[test]
    fn one_that_never_shows_a_window_pulses_not_for_ever_and_one_that_runs_hops_not() {
        let mut app = Moves::new(Says::Nothing, 1.0);
        app.starts(at(0));
        app.look(at(29_999));
        assert!(app.moving());
        app.look(at(30_000));
        assert_eq!(app.look(at(32_000)).shows, 0.0);
        assert!(!app.moving());
        // Once more it may be tried.
        app.starts(at(33_000));
        assert!(app.moving());
        let mut runs = Moves::new(Says::Runs, 1.0);
        runs.starts(at(0));
        assert!(!runs.moving());
    }

    #[test]
    fn held_down_it_gives_way() {
        let mut app = Moves::new(Says::Runs, 1.0);
        app.pressed(true, at(0));
        assert!((app.look(at(1000)).large - 0.94).abs() < 1e-3);
        app.pressed(false, at(1000));
        assert_eq!(app.look(at(2000)).large, 1.0);
        assert!(!app.moving());
    }
}

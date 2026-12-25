//! Pairing a device anew, from forgetting its old key to a new pairing: the
//! state without the bus, so that the tests can play BlueZ' messages in
//! every order.
//!
//! The device takes part: headphones come by themselves once they hear
//! their computer, with the key Beize has just forgotten or pairing on
//! their own. The two pairings then meet on one link and end each other,
//! and which error BlueZ answers is a matter of milliseconds (19.12.: all
//! of `AuthenticationFailed`, `AuthenticationCanceled` and an object gone
//! before the call reached it). None of them is the device refusing, so
//! Beize tries again, after a pause that leaves the device's own pairing
//! the time to end. Only the user, BlueZ' deadline or the last try ends it.

use std::time::{Duration, Instant};

use super::model::Device;

/// How often the device is asked to pair before it counts as refusing.
const TRIES: u8 = 3;
/// Between two tries.
const PAUSE: Duration = Duration::from_secs(1);

/// How long an open list searches for the device before Beize gives up: it is
/// switched off, away, or does not let itself be paired. Long enough to open
/// the case and hold its button; the row said "Pairing…" for ever.
const SEARCH: Duration = Duration::from_secs(45);

/// How long after a pairing a lost connection is made again.
const FRESH: Duration = Duration::from_secs(10);

/// A device just paired, which should stay connected. Where the device's
/// own pairing met Beize's, its bluetoothd still ends the link two seconds
/// after its own failed (`device.c`, `device_request_disconnect`), though
/// the pairing since came through: paired, and not connected (19.12.).
/// Beize's own no longer does (`recipes/patches/bluez/0008`), another
/// computer's may.
/// Connected once more then; a second loss is the device's will.
pub(super) struct Fresh {
    pub(super) path: String,
    until: Instant,
}

impl Fresh {
    pub(super) fn new(path: &str, now: Instant) -> Fresh {
        Fresh {
            path: path.to_owned(),
            until: now + FRESH,
        }
    }

    /// Whether it is still this soon after the pairing of `path`.
    pub(super) fn is(&self, path: &str, now: Instant) -> bool {
        self.path == path && now < self.until
    }

    /// Whether to connect it again: its link went, and nothing is under way.
    pub(super) fn lost(&self, device: Option<&Device>, now: Instant) -> bool {
        device
            .is_some_and(|d| self.is(&d.path, now) && d.paired && !d.connected && d.doing.is_none())
    }
}

/// What to do now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// Pair it.
    Pair,
    /// It is paired, by itself: trust it, and connect it unless it is.
    Done,
    /// It is not found.
    GiveUp,
}

/// A device to pair anew.
pub(super) struct Anew {
    pub(super) path: String,
    /// BlueZ has forgotten the device, its object went: one there now is
    /// new, and if it is paired, it paired by itself.
    forgotten: bool,
    /// Pair is on its way.
    pairing: bool,
    failed: u8,
    /// The user said no to its question.
    declined: bool,
    not_before: Option<Instant>,
    /// Since when an open list searches for it.
    searching: Option<Instant>,
}

impl Anew {
    /// `path` is being forgotten (`Adapter1.RemoveDevice`).
    pub(super) fn new(path: &str) -> Anew {
        Anew {
            path: path.to_owned(),
            forgotten: false,
            pairing: false,
            failed: 0,
            declined: false,
            not_before: None,
            searching: None,
        }
    }

    /// The device as BlueZ has it now, None while it has none; `browsing`:
    /// a list is open, its search finds the device.
    pub(super) fn look(
        &mut self,
        device: Option<&Device>,
        browsing: bool,
        now: Instant,
    ) -> Option<Next> {
        let Some(device) = device else {
            // Not at RemoveDevice's answer: for a device still connected
            // BlueZ answers first and removes it then.
            self.forgotten = true;
            if !browsing {
                self.searching = None;
                return None;
            }
            let since = *self.searching.get_or_insert(now);
            return (now.saturating_duration_since(since) >= SEARCH).then_some(Next::GiveUp);
        };
        self.searching = None;
        if !self.forgotten || self.pairing || device.doing.is_some() {
            return None;
        }
        if device.paired {
            return Some(Next::Done);
        }
        if !browsing || self.not_before.is_some_and(|at| now < at) {
            return None;
        }
        self.pairing = true;
        Some(Next::Pair)
    }

    /// Pair failed with `error`, BlueZ' name for it; whether the device is
    /// still to be paired.
    pub(super) fn failed(&mut self, error: &str, now: Instant) -> bool {
        self.pairing = false;
        if self.declined {
            return false;
        }
        match error {
            // BlueZ dropped the device after the pairing before: it goes
            // (the signal may come after this answer) and is found again.
            "org.freedesktop.DBus.Error.UnknownObject"
            | "org.freedesktop.DBus.Error.UnknownMethod" => {
                self.forgotten = false;
                true
            }
            // `device.c`, `new_authentication_return`: the link or the
            // pairing on it ended, or the device's own is under way.
            "org.bluez.Error.AuthenticationFailed"
            | "org.bluez.Error.AuthenticationCanceled"
            | "org.bluez.Error.AuthenticationRejected"
            | "org.bluez.Error.ConnectionAttemptFailed"
            | "org.bluez.Error.InProgress" => {
                self.failed += 1;
                self.not_before = Some(now + PAUSE);
                self.failed < TRIES
            }
            _ => false,
        }
    }

    /// The user declined or dismissed the question of `device`.
    pub(super) fn declined(&mut self, device: &str) {
        self.declined |= self.path == device;
    }

    /// When to look again though BlueZ says nothing.
    pub(super) fn timeout(&self, now: Instant) -> Option<Duration> {
        let pause = self.not_before.filter(|_| !self.pairing);
        [pause, self.searching.map(|since| since + SEARCH)]
            .into_iter()
            .flatten()
            .map(|at| at.saturating_duration_since(now))
            .filter(|left| !left.is_zero())
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PODS: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF";

    /// What BlueZ may say, and time passing.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Said {
        Gone,
        Found,
        /// The device's own pairing, or Beize's, came through.
        Paired,
        /// Pair's answer.
        Failed(&'static str),
        Later,
    }

    const FAILED: Said = Said::Failed("org.bluez.Error.AuthenticationFailed");
    const CANCELED: Said = Said::Failed("org.bluez.Error.AuthenticationCanceled");
    const NO_OBJECT: Said = Said::Failed("org.freedesktop.DBus.Error.UnknownObject");

    /// BlueZ' side of the story, as `Bluez` has it.
    struct Play {
        anew: Option<Anew>,
        device: Option<Device>,
        now: Instant,
        /// Pair calls sent and answered.
        pairs: usize,
        answered: usize,
        /// Ended paired or, if false, given up.
        ended: Option<bool>,
    }

    fn device(paired: bool) -> Device {
        Device {
            path: PODS.into(),
            adapter: "/org/bluez/hci0".into(),
            alias: "AirPods".into(),
            named: true,
            icon: None,
            paired,
            connected: paired,
            resolved: false,
            battery: None,
            doing: None,
        }
    }

    #[test]
    fn connects_again_only_soon_after_the_pairing() {
        let now = Instant::now();
        let fresh = Fresh::new(PODS, now);
        let mut pods = device(true);
        assert!(!fresh.lost(Some(&pods), now), "it is connected");
        pods.connected = false;
        assert!(fresh.lost(Some(&pods), now + Duration::from_secs(2)));
        assert!(!fresh.lost(Some(&pods), now + FRESH), "long after");
        assert!(!fresh.lost(None, now), "gone");
        pods.doing = Some(super::super::model::Doing::Connecting);
        assert!(!fresh.lost(Some(&pods), now), "under way");
        pods.doing = None;
        pods.path = "/org/bluez/hci0/dev_other".into();
        assert!(!fresh.lost(Some(&pods), now), "another device");
    }

    impl Play {
        fn new() -> Play {
            Play {
                anew: Some(Anew::new(PODS)),
                device: Some(device(true)),
                now: Instant::now(),
                pairs: 0,
                answered: 0,
                ended: None,
            }
        }

        fn waits(&self) -> bool {
            self.pairs > self.answered
        }

        /// What BlueZ can say now: no answer without a call.
        fn can(&self, said: Said) -> bool {
            match said {
                Said::Gone | Said::Paired => self.device.is_some(),
                Said::Found => self.device.is_none(),
                Said::Failed(_) => self.waits(),
                Said::Later => true,
            }
        }

        fn say(&mut self, said: Said) {
            match said {
                Said::Gone => self.device = None,
                Said::Found => self.device = Some(device(false)),
                Said::Paired => {
                    if let Some(d) = &mut self.device {
                        d.paired = true;
                    }
                    // `Bluez::paired`: the signal ends the call.
                    if self.waits() {
                        self.answered += 1;
                        self.anew = None;
                        self.ended = Some(true);
                    }
                }
                Said::Failed(error) => {
                    self.answered += 1;
                    if let Some(anew) = &mut self.anew
                        && !anew.failed(error, self.now)
                    {
                        self.anew = None;
                        self.ended = Some(false);
                    }
                }
                Said::Later => self.now += PAUSE,
            }
            if let Some(anew) = &mut self.anew {
                match anew.look(self.device.as_ref(), true, self.now) {
                    Some(Next::Pair) => {
                        assert!(!self.waits(), "two Pair at once");
                        assert!(self.device.as_ref().is_some_and(|d| !d.paired));
                        self.pairs += 1;
                    }
                    Some(Next::Done) => {
                        assert!(self.device.as_ref().is_some_and(|d| d.paired));
                        self.anew = None;
                        self.ended = Some(true);
                    }
                    // Only after a search that long (its own test).
                    Some(Next::GiveUp) | None => {}
                }
            }
        }
    }

    /// Plays `said`; whether it ended paired, given up, or goes on.
    fn play(said: &[Said]) -> (Option<bool>, usize) {
        let mut play = Play::new();
        for &s in said {
            assert!(play.can(s), "{s:?} cannot come in {said:?}");
            play.say(s);
        }
        (play.ended, play.pairs)
    }

    /// The three orders of 19.12. that ended in "Couldn't Pair" or a
    /// stranger in the list.
    #[test]
    fn what_bluez_said_when_the_two_pairings_met() {
        use Said::*;
        // Canceled, then the device's own pairing came through.
        assert_eq!(play(&[Gone, Found, CANCELED, Paired]), (Some(true), 1));
        // Failed; the next Pair found no object, which went and came again.
        assert_eq!(
            play(&[
                Gone, Found, FAILED, Later, NO_OBJECT, Gone, Found, Later, Paired
            ]),
            (Some(true), 3)
        );
        // The object's going came before that answer.
        assert_eq!(
            play(&[Gone, Found, FAILED, Later, Gone, NO_OBJECT, Found, Paired]),
            (Some(true), 3)
        );
        // RemoveDevice of a device still paired: not taken for a new one.
        assert_eq!(play(&[Later]), (None, 0));
    }

    /// Every order of what BlueZ may say, nine messages deep: one Pair at a
    /// time, never of a device gone or paired (`Play::say`); given up only
    /// after TRIES refusals; a device that stays paired ends it paired.
    #[test]
    fn every_order_ends_paired_or_refused() {
        fn go(said: &mut Vec<Said>, depth: usize, seen: &mut usize) {
            let mut played = Play::new();
            for &s in said.iter() {
                played.say(s);
            }
            *seen += 1;
            let refused = said
                .iter()
                .filter(|s| matches!(**s, FAILED | CANCELED))
                .count();
            match played.ended {
                Some(true) => return,
                Some(false) => {
                    assert!(refused >= usize::from(TRIES), "gave up early: {said:?}");
                    return;
                }
                None => {}
            }
            // Whatever happened: found and paired by itself, it is done.
            let mut then = said.clone();
            for s in [Said::Gone, Said::Found, Said::Paired] {
                if played.can(s) {
                    played.say(s);
                    then.push(s);
                }
            }
            assert_eq!(played.ended, Some(true), "stuck after {then:?}");
            if depth == 0 {
                return;
            }
            let mut at = Play::new();
            for &s in said.iter() {
                at.say(s);
            }
            for s in [
                Said::Gone,
                Said::Found,
                Said::Paired,
                FAILED,
                CANCELED,
                NO_OBJECT,
                Said::Later,
            ] {
                if at.can(s) {
                    said.push(s);
                    go(said, depth - 1, seen);
                    said.pop();
                }
            }
        }
        let mut seen = 0;
        go(&mut Vec::new(), 9, &mut seen);
        assert!(seen > 1000, "only {seen} orders");
    }

    #[test]
    fn a_device_that_does_not_come_is_given_up() {
        let now = Instant::now();
        let at = |s| now + Duration::from_secs(s);
        let mut anew = Anew::new(PODS);
        assert_eq!(anew.look(None, true, now), None);
        assert_eq!(anew.timeout(at(5)), Some(Duration::from_secs(40)));
        // Closed and opened again, the list searches anew.
        assert_eq!(anew.look(None, false, at(44)), None);
        assert_eq!(anew.look(None, true, at(50)), None);
        assert_eq!(anew.look(None, true, at(94)), None);
        assert_eq!(anew.look(None, true, at(95)), Some(Next::GiveUp));
        assert_eq!(
            anew.look(Some(&device(false)), true, at(96)),
            Some(Next::Pair)
        );
    }

    #[test]
    fn a_no_of_the_user_ends_it() {
        let now = Instant::now();
        let mut anew = Anew::new(PODS);
        assert_eq!(anew.look(None, true, now), None);
        assert_eq!(anew.look(Some(&device(false)), true, now), Some(Next::Pair));
        anew.declined("/org/bluez/hci0/dev_11_22_33_44_55_66");
        assert!(anew.failed("org.bluez.Error.AuthenticationFailed", now));
        anew.declined(PODS);
        assert!(!anew.failed("org.bluez.Error.AuthenticationFailed", now));
    }

    #[test]
    fn it_pairs_only_for_an_open_list_and_after_the_pause() {
        let now = Instant::now();
        let found = device(false);
        let mut anew = Anew::new(PODS);
        anew.look(None, false, now);
        assert_eq!(anew.look(Some(&found), false, now), None);
        assert_eq!(anew.look(Some(&found), true, now), Some(Next::Pair));
        assert_eq!(anew.timeout(now), None);
        assert!(anew.failed("org.bluez.Error.AuthenticationFailed", now));
        assert_eq!(anew.look(Some(&found), true, now), None);
        assert_eq!(anew.timeout(now), Some(PAUSE));
        assert_eq!(anew.look(Some(&found), true, now + PAUSE), Some(Next::Pair));
        // BlueZ' own deadline is the user's silence: not again.
        assert!(!anew.failed("org.bluez.Error.AuthenticationTimeout", now));
    }
}

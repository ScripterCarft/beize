//! The screen's brightness in the control center (ADR 0035 §5):
//! `beize-brightness` – which alone reaches the monitor, over DDC/CI – on
//! the shell's loop.
//!
//! The service says from the start whether the screen can be set, and again
//! when one comes or goes: so the control center has the slider or has it
//! not before it opens. The level it reads anew each time it opens: a
//! monitor does not say when its own buttons change it.
//!
//! A monitor takes a new level only every 50 ms. So one is on its way at a
//! time, and the newest waits until the service answered – an event, no
//! timer –; the slider follows the finger, not the answer.

use std::fmt;
use std::os::fd::BorrowedFd;

use beize_brightness::{Call, Connection, Screen, Watch};
use tracing::{info, warn};

/// What a call under way asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Level,
    Set,
}

pub struct Brightness {
    /// The service's subscription; none without the service.
    watch: Option<Watch>,
    /// The screen and its level as shown; none that can be set.
    screen: Option<Screen>,
    /// The control center is open, and its connection for calls.
    open: bool,
    line: Option<Connection>,
    asked: Option<Asked>,
    /// The newest level, waiting for the call under way.
    next: Option<u16>,
}

impl fmt::Display for Brightness {
    /// For the journal and the tests: `DP-1 75 %`, or `none`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.screen, self.level()) {
            (Some(screen), Some(level)) => {
                write!(f, "{} {:.0} %", screen.name, level * 100.0)
            }
            _ => f.write_str("none"),
        }
    }
}

impl Brightness {
    pub fn new() -> Brightness {
        Brightness {
            watch: beize_brightness::watch()
                .inspect_err(|e| warn!("the brightness service: {e}"))
                .ok(),
            screen: None,
            open: false,
            line: None,
            asked: None,
            next: None,
        }
    }

    /// The connections to wait on until readable.
    pub fn fds(&self) -> Vec<BorrowedFd<'_>> {
        let watch = self.watch.as_ref().and_then(Watch::fd);
        let line = self.line.as_ref().map(Connection::fd);
        [watch, line].into_iter().flatten().collect()
    }

    /// The level, 0 to 1; none if no screen can be set.
    pub fn level(&self) -> Option<f32> {
        let screen = self.screen.as_ref()?;
        Some((f32::from(screen.value) / f32::from(screen.max)).clamp(0.0, 1.0))
    }

    /// What the service said, if one of its connections was ready: whether
    /// what the control center shows changed.
    pub fn handle(&mut self, ready: bool) -> bool {
        if !ready {
            return false;
        }
        let before = self.screen.clone();
        let first = self.watch.as_ref().is_some_and(|w| !w.delivered());
        self.watched();
        self.answered();
        let delivered = self.watch.as_ref().is_some_and(Watch::delivered);
        let changed = self.screen != before;
        if changed || (first && delivered) {
            info!("brightness: {self}");
        }
        changed
    }

    /// The subscription's news. One the service ended is asked again if it
    /// had worked (`beize_varlink::follow`); one that never answered is
    /// broken (the journal says why), and there is no slider.
    fn watched(&mut self) {
        let Some(watch) = &mut self.watch else {
            return;
        };
        match watch.take() {
            Ok(Some(screens)) => self.screen = screens.into_iter().next(),
            Ok(None) => {}
            Err(e) => {
                warn!("the brightness service: {e}");
                if watch.fd().is_none() {
                    self.watch = None;
                }
                self.screen = None;
            }
        }
    }

    /// The answer to the call under way, then the next.
    fn answered(&mut self) {
        let Some(line) = &mut self.line else {
            return;
        };
        let asked = self.asked;
        let mut failed = false;
        match line.take() {
            Ok(None) => return,
            Ok(Some(Ok(screens))) => {
                // The finger is newer than what the monitor said.
                if self.asked == Some(Asked::Level) && self.next.is_none() {
                    self.screen = screens.into_iter().next();
                }
            }
            Ok(Some(Err(e))) => {
                warn!("the brightness service: {e}");
                self.next = None;
                failed = true;
            }
            Err(e) => {
                warn!("the brightness service: {e}");
                self.line = None;
                self.next = None;
                failed = true;
            }
        }
        self.asked = None;
        // The slider showed what was asked: what the monitor has instead.
        if failed && asked == Some(Asked::Set) && self.open {
            self.send(Asked::Level, &Call::Watch { more: false });
        }
        self.go_on();
    }

    /// With nothing under way: sends the level that waits; once none does
    /// and the control center is closed, the connection goes.
    fn go_on(&mut self) {
        if self.asked.is_some() {
            return;
        }
        if let (Some(value), Some(screen)) = (self.next.take(), &self.screen) {
            let call = Call::Set {
                screen: screen.name.clone(),
                value,
            };
            self.send(Asked::Set, &call);
        } else if !self.open {
            self.line = None;
        }
    }

    fn send(&mut self, what: Asked, call: &Call) {
        let sent = match &mut self.line {
            Some(line) => line.call(call),
            None => Connection::new(call).map(|line| self.line = Some(line)),
        };
        match sent {
            Ok(()) => self.asked = Some(what),
            Err(e) => {
                warn!("the brightness service: {e}");
                self.line = None;
            }
        }
    }

    /// The control center opened or closed: opened, the level is read anew.
    pub fn browse(&mut self, open: bool) {
        self.open = open;
        // A subscription that ended for good (the service failed to come
        // back) is asked again as it opens: perhaps it is there now.
        if open && self.watch.is_none() {
            self.watch = beize_brightness::watch()
                .inspect_err(|e| warn!("the brightness service: {e}"))
                .ok();
        }
        if open && self.watch.is_some() && self.asked.is_none() {
            self.send(Asked::Level, &Call::Watch { more: false });
        }
        self.go_on();
    }

    /// Sets the level, 0 to 1; whether it is another.
    pub fn set(&mut self, level: f32) -> bool {
        let Some(screen) = &mut self.screen else {
            return false;
        };
        let value = (level.clamp(0.0, 1.0) * f32::from(screen.max)).round() as u16;
        if value == screen.value {
            return false;
        }
        screen.value = value;
        self.next = Some(value);
        self.go_on();
        true
    }
}

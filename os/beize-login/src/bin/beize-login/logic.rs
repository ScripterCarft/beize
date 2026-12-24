//! What the supervisor decides: who is in front, what starts and what ends
//! (the rules in the program's own doc, ADR 0036 §1).
//!
//! It keeps one goal – the greeter, or someone's desktop – and works
//! towards it after everything it hears (`settle`): start what is wanted,
//! switch to it once it is prepared, end what is behind it once it shows.
//! What it hears is late by its nature: a compositor's word may arrive after
//! the next thing happened. So a word only ever changes what is known, and
//! never decides by itself what comes to the front.
//!
//! It touches nothing itself – what it sees of the computer and does to it
//! goes through `System` –, so its test walks every order in which people
//! sign in and out and desktops come, crash and go (`walk`), in no time and
//! without a screen.

use std::time::Duration;

use crate::vt;

/// The computer, as the logic sees it.
pub trait System {
    /// Someone who waits for an answer: a connection.
    type Caller;
    /// Follows a session's unit for as long as it is kept.
    type Following;

    /// The uid of a person's account.
    fn person(&self, name: &str) -> Option<u32>;
    /// The VT in front; none where the console does not say.
    fn front(&self) -> Option<u32>;
    /// Brings `vt` to the front.
    fn activate(&mut self, vt: u32);
    /// Out of graphics mode: a VT left in it with no one in control could
    /// not be left again.
    fn back_to_text(&mut self, vt: u32);

    /// The start's light (`beize-splash`) runs: it is on a VT of its own from
    /// now on, in front, and its end is heard (`splash_gone`).
    fn splash_to_front(&mut self) -> bool;
    /// Ends it; what it shows stays on the screen.
    fn stop_splash(&mut self);

    fn greeter_running(&self) -> bool;
    /// Starts it on its VT, which is in graphics mode from now on.
    fn start_greeter(&mut self);
    fn stop_greeter(&mut self);
    /// What counts towards the greeter's start limit is a greeter that
    /// never shows, not signing out often, nor one that went on purpose
    /// (every start counts, the supervisor's own too).
    fn forget_greeter_starts(&mut self);
    /// The console's login on the greeter's VT; it ends this program.
    fn start_console_login(&mut self);

    /// Starts a session on a VT that is free and not in `taken`. `slept`:
    /// how long the computer had slept as its password was given; the
    /// session starts locked if it slept since.
    fn start_session(
        &mut self,
        name: &str,
        slept: Duration,
        taken: &[u32],
    ) -> Result<Unit<Self>, String>;
    /// Ends the desktop session `uid` has at logind, if there is one that
    /// is not ending already.
    fn end_session(&mut self, uid: u32);
    /// Keeps where a session is over a restart; `None` once it ended.
    fn keep(&mut self, unit: &str, phase: Option<Phase>);

    fn answer(&mut self, caller: Self::Caller, answer: Result<(), &str>);
    /// Holds every GPU that has a master by now.
    fn hold_gpus(&mut self);
    /// The start ended well: something shows, or could with a screen.
    fn started(&mut self);
    /// What shows, for `systemctl status`.
    fn status(&mut self, text: &str);
    /// Into the journal.
    fn say(&mut self, text: &str);
}

/// A session's unit that was started.
pub struct Unit<S: System + ?Sized> {
    pub unit: String,
    pub vt: u32,
    pub following: S::Following,
}

/// Where a session's desktop is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Phase {
    /// Its desktop has not shown yet.
    Starting,
    Shown,
    /// Logging out: ended once something else shows in front.
    Ending,
}

/// What a compositor said about itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct Desktop {
    /// It can come to the front: it will show at once.
    prepared: bool,
    /// It shows, since it was last brought to the front.
    shows: bool,
}

/// A session this supervisor opened (or found, after a restart).
pub struct Session<S: System> {
    name: String,
    uid: u32,
    pub unit: String,
    vt: u32,
    phase: Phase,
    desktop: Desktop,
    /// `beize-login-auth`s waiting until the desktop shows.
    waiting: Vec<S::Caller>,
    /// Its compositor, whose lock screen keeps failing: it hears once the
    /// account signed in at the greeter (`lock_broken`).
    unlocking: Option<S::Caller>,
    pub following: S::Following,
}

/// A sign-in of an account whose session is still logging out: opened once
/// that one ended.
struct Pending<C> {
    name: String,
    uid: u32,
    slept: Duration,
    waiting: C,
}

/// Who is to be in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Goal {
    Greeter,
    /// The desktop of this uid's session, which is in `sessions`.
    Session(u32),
}

/// The start's light, in front on a VT of its own until what comes after it is
/// prepared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Splash {
    Runs,
    /// Told to end: it lets go of the GPU, which the next one takes then.
    Ends,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct Greeter {
    /// It was last told to run, not to stop.
    on: bool,
    desktop: Desktop,
    /// It has no screen to show on.
    no_screen: bool,
}

pub struct Login<S: System> {
    goal: Goal,
    sessions: Vec<Session<S>>,
    pending: Vec<Pending<S::Caller>>,
    greeter: Greeter,
    greeter_uid: u32,
    /// Gone for good once it ended.
    splash: Option<Splash>,
    /// A GPU may still start: the greeter waits for it, never taking the
    /// firmware's picture while the GPU's driver comes (as GDM,
    /// `udev_is_settled`).
    gpus_start: bool,
    pub system: S,
}

impl<S: System> Login<S> {
    pub fn new(system: S, greeter_uid: u32) -> Self {
        Login {
            goal: Goal::Greeter,
            sessions: Vec::new(),
            pending: Vec::new(),
            greeter: Greeter::default(),
            greeter_uid,
            splash: None,
            gpus_start: true,
            system,
        }
    }

    pub fn sessions(&self) -> &[Session<S>] {
        &self.sessions
    }

    /// A session that was there before a (re)start, where it was.
    pub fn found(&mut self, name: String, uid: u32, unit: Unit<S>, phase: Phase) {
        self.system.say(&format!(
            "{name}'s session is there ({}, {phase:?})",
            unit.unit
        ));
        self.sessions.push(Session {
            name,
            uid,
            unit: unit.unit,
            vt: unit.vt,
            phase,
            // Whether it said so already is not known: rather a moment of
            // a dark screen than waiting for a word that never comes.
            desktop: Desktop {
                prepared: true,
                shows: false,
            },
            waiting: Vec::new(),
            unlocking: None,
            following: unit.following,
        });
    }

    /// After a (re)start, once every session was `found`: what is in front
    /// stays there. Behind the greeter a desktop that starts still comes.
    pub fn begin(&mut self) {
        // With no one signed in it may be the computer's start.
        if self.sessions.is_empty() && self.system.splash_to_front() {
            self.system
                .say("the start's light goes on until the greeter is prepared");
            self.splash = Some(Splash::Runs);
        } else {
            // A compositor has each GPU in use: holding it now opens no master.
            self.system.hold_gpus();
        }
        let front = self.system.front();
        self.greeter.on = self.system.greeter_running();
        // As for the sessions: what it said before is not known.
        self.greeter.desktop = Desktop {
            prepared: self.greeter.on,
            shows: self.greeter.on && front == Some(vt::GREETER),
        };
        let staying = self
            .sessions
            .iter_mut()
            .filter(|s| s.phase != Phase::Ending && s.vt != 0)
            .max_by_key(|s| (front == Some(s.vt), s.phase == Phase::Starting));
        if let Some(session) = staying
            && (front == Some(session.vt) || session.phase == Phase::Starting)
        {
            session.desktop.shows = session.phase == Phase::Shown;
            self.goal = Goal::Session(session.uid);
        }
        self.settle();
    }

    /// Opens `name`'s session – or switches to it if it is there, waits for
    /// it if it starts, opens it after if it is logging out; `waiting`
    /// hears once its desktop shows.
    pub fn open_session(&mut self, name: &str, slept: Duration, waiting: S::Caller) {
        let Some(uid) = self.system.person(name) else {
            return self.failed(waiting, &format!("{name} is no person's account"));
        };
        if let Some(session) = self.sessions.iter_mut().find(|s| s.uid == uid) {
            match session.phase {
                Phase::Ending => {
                    self.system.say(&format!(
                        "{name} signs in once the session before has ended"
                    ));
                    self.pending.push(Pending {
                        name: name.to_owned(),
                        uid,
                        slept,
                        waiting,
                    });
                    return;
                }
                Phase::Starting => {}
                // Signed in already: back to that desktop, as macOS does.
                Phase::Shown => {
                    self.system.say(&format!("back to {name}'s session"));
                    // Locked with a lock screen that keeps failing: it may
                    // unlock now, before it is in front again.
                    if let Some(unlocking) = session.unlocking.take() {
                        self.system.say(&format!("{name}'s session unlocks"));
                        self.system.answer(unlocking, Ok(()));
                    }
                }
            }
            session.waiting.push(waiting);
        } else {
            let taken: Vec<u32> = self.sessions.iter().map(|s| s.vt).collect();
            let started = match self.system.start_session(name, slept, &taken) {
                Ok(started) => started,
                Err(e) => return self.failed(waiting, &e),
            };
            self.system.say(&format!(
                "{name}'s session starts on VT {} ({})",
                started.vt, started.unit
            ));
            self.sessions.push(Session {
                name: name.to_owned(),
                uid,
                unit: started.unit,
                vt: started.vt,
                phase: Phase::Starting,
                desktop: Desktop::default(),
                waiting: vec![waiting],
                unlocking: None,
                following: started.following,
            });
        }
        self.goal = Goal::Session(uid);
        self.settle();
    }

    /// `uid`'s compositor is prepared behind what is in front (ADR 0036
    /// §1.4, "erst vorbereiten, dann umschalten").
    pub fn prepared(&mut self, uid: u32) {
        if uid == self.greeter_uid {
            if !self.greeter_speaks() {
                return;
            }
            self.system.say("the greeter is prepared");
            self.greeter.desktop.prepared = true;
        } else if let Some(session) = self.sessions.iter_mut().find(|s| s.uid == uid) {
            self.system
                .say(&format!("{}'s desktop is prepared", session.name));
            session.desktop.prepared = true;
        }
        self.settle();
    }

    /// `uid`'s compositor shows – if it is still in front.
    pub fn ready(&mut self, uid: u32) {
        self.system.hold_gpus();
        let front = self.system.front();
        if uid == self.greeter_uid {
            if !self.greeter_speaks() {
                return;
            }
            self.system.say("the greeter shows");
            self.greeter.desktop = Desktop {
                prepared: true,
                shows: true,
            };
            self.greeter.no_screen = false;
            self.system.forget_greeter_starts();
        } else if let Some(session) = self.sessions.iter_mut().find(|s| s.uid == uid) {
            let shows = front == Some(session.vt);
            if shows && !session.desktop.shows {
                self.system
                    .say(&format!("{}'s desktop shows", session.name));
            }
            session.desktop = Desktop {
                prepared: true,
                shows,
            };
            if session.phase == Phase::Starting {
                session.phase = Phase::Shown;
                self.system.keep(&session.unit, Some(Phase::Shown));
            }
        }
        self.settle();
    }

    /// `uid`'s compositor has no screen to show on: the greeter waits for
    /// one, as prepared as it gets.
    pub fn no_screen(&mut self, uid: u32) {
        if uid == self.greeter_uid && self.greeter_speaks() {
            self.system
                .say("no screen is connected: the greeter waits for one");
            self.greeter.no_screen = true;
            self.greeter.desktop.prepared = true;
            self.settle();
        }
    }

    /// `uid` logs out: switch first, end after (ADR 0036 §1.4).
    pub fn log_out(&mut self, uid: u32) {
        let Some(session) = self.sessions.iter_mut().find(|s| s.uid == uid) else {
            // Not a session of ours (a console login): logind ends it.
            self.system.end_session(uid);
            return;
        };
        if session.phase == Phase::Ending {
            self.system
                .say(&format!("{} logs out already", session.name));
            return;
        }
        self.system.say(&format!("{} logs out", session.name));
        session.phase = Phase::Ending;
        self.system.keep(&session.unit, Some(Phase::Ending));
        for waiting in session.waiting.drain(..) {
            self.system.answer(waiting, Err("the session logged out"));
        }
        self.leave(uid);
    }

    /// `uid`'s lock screen keeps failing (ADR 0036 §1.5, "Rückweg"): the
    /// greeter comes to the front, and once the account signs in there with
    /// its password, its compositor hears that it may unlock and the
    /// desktop is switched back to, as any session signed in already is
    /// (`open_session`). Signing in is unlocking: the same password, the same
    /// PAM and the same limit on guessing.
    pub fn lock_broken(&mut self, uid: u32, compositor: S::Caller) {
        let Some(session) = self
            .sessions
            .iter_mut()
            .find(|s| s.uid == uid && s.phase != Phase::Ending)
        else {
            // Nothing to unlock.
            return;
        };
        self.system.say(&format!(
            "{}'s lock screen keeps failing: the greeter unlocks",
            session.name
        ));
        if session.waiting.is_empty() {
            session.unlocking = Some(compositor);
            self.leave(uid);
        } else {
            // Its account signed in just now, before this was heard.
            self.system
                .say(&format!("{}'s session unlocks", session.name));
            self.system.answer(compositor, Ok(()));
        }
    }

    /// The greeter's unit changed: one that stopped for whatever reason is
    /// started again if it is wanted (`settle`).
    pub fn greeter_changed(&mut self) {
        if !self.system.greeter_running() {
            self.greeter = Greeter::default();
        }
        self.settle();
    }

    /// Whether a word of the greeter's is one of the greeter that runs, not
    /// the last one of a greeter that was stopped.
    fn greeter_speaks(&mut self) -> bool {
        let runs = self.system.greeter_running();
        self.greeter.on |= runs;
        runs
    }

    /// A session's unit has ended.
    pub fn session_ended(&mut self, unit: &str) {
        let Some(at) = self.sessions.iter().position(|s| s.unit == unit) else {
            return;
        };
        let session = self.sessions.remove(at);
        self.system.keep(&session.unit, None);
        let why = if session.phase == Phase::Starting {
            self.system.say(&format!(
                "{}'s session ended before it showed",
                session.name
            ));
            if session.vt != 0 {
                self.system.back_to_text(session.vt);
            }
            "the desktop did not start"
        } else {
            self.system
                .say(&format!("{}'s session ended", session.name));
            "the session ended"
        };
        for waiting in session.waiting {
            self.system.answer(waiting, Err(why));
        }
        self.leave(session.uid);
        // Who signed in meanwhile gets the new session now.
        let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|p| p.uid == session.uid);
        self.pending = later;
        for pending in now {
            self.open_session(&pending.name, pending.slept, pending.waiting);
        }
    }

    /// The start's light has ended: told to, or by itself – the console has
    /// something to say, or it found no screen.
    pub fn splash_gone(&mut self) {
        if self.splash.take().is_some() {
            self.settle();
        }
    }

    /// No GPU starts any more: the greeter may come.
    pub fn gpus_settled(&mut self) {
        self.gpus_start = false;
        self.settle();
    }

    /// The greeter cannot start (systemd gave up on it): the console's
    /// login takes its VT in text mode, as in the start without the
    /// desktop. It conflicts with this unit, which stops; sessions keep
    /// running, and a desktop in front stays in front. Whoever is logging
    /// out is ended now.
    pub fn greeter_failed(&mut self) {
        self.system
            .say("the greeter cannot start; the console's login takes VT 1");
        self.system.status("the greeter cannot start");
        if self.splash == Some(Splash::Runs) {
            self.splash = Some(Splash::Ends);
            self.system.stop_splash();
        }
        let front = self.system.front();
        for session in &self.sessions {
            if session.phase == Phase::Ending {
                self.system.end_session(session.uid);
            }
        }
        self.system.back_to_text(vt::GREETER);
        if !self
            .sessions
            .iter()
            .any(|s| s.phase == Phase::Shown && front == Some(s.vt))
        {
            self.system.activate(vt::GREETER);
        }
        self.system.start_console_login();
    }

    /// `uid`'s desktop is not to be in front any more.
    fn leave(&mut self, uid: u32) {
        if self.goal == Goal::Session(uid) {
            self.goal = Goal::Greeter;
        }
        self.settle();
    }

    /// Does what the goal still needs, by what is known now. Everything it
    /// waits for comes as a word or an end, after which it is asked again.
    fn settle(&mut self) {
        let front = self.system.front();
        // Who left the front shows no more: it says so when it is back.
        self.greeter.desktop.shows &= front == Some(vt::GREETER);
        for session in &mut self.sessions {
            session.desktop.shows &= front == Some(session.vt);
        }
        let front_lives = if self.splash.is_some() {
            true
        } else if front == Some(vt::GREETER) {
            self.greeter.on
        } else {
            self.sessions.iter().any(|s| front == Some(s.vt))
        };

        let (vt, desktop, text) = match self.goal {
            Goal::Greeter if self.gpus_start => return self.system.status("a GPU starts"),
            Goal::Greeter => {
                if !self.greeter.on {
                    self.greeter = Greeter {
                        on: true,
                        ..Greeter::default()
                    };
                    self.system.start_greeter();
                }
                let text = if self.greeter.no_screen {
                    "no screen is connected"
                } else if self.greeter.desktop.shows {
                    "the greeter shows"
                } else if front != Some(vt::GREETER) && front_lives {
                    "the greeter prepares"
                } else {
                    "the greeter starts"
                };
                (vt::GREETER, self.greeter.desktop, text.to_owned())
            }
            Goal::Session(uid) => {
                let Some(session) = self.sessions.iter_mut().find(|s| s.uid == uid) else {
                    return;
                };
                let does = if session.desktop.shows {
                    for waiting in session.waiting.drain(..) {
                        self.system.answer(waiting, Ok(()));
                    }
                    "shows"
                } else {
                    "starts"
                };
                let text = format!("{}'s desktop {does}", session.name);
                (session.vt, session.desktop, text)
            }
        };
        self.system.status(&text);
        if desktop.shows || self.greeter.no_screen {
            self.system.started();
        }

        // The start's light lets go of the GPU first, its last picture stays;
        // `splash_gone` comes back here.
        if self.splash.is_some() {
            if desktop.prepared && self.splash == Some(Splash::Runs) {
                self.splash = Some(Splash::Ends);
                self.system.stop_splash();
            }
            return;
        }
        // To the front once it is prepared; at once if nothing lives there,
        // whose VT may show the console.
        if front != Some(vt) && (desktop.prepared || !front_lives) {
            self.system.activate(vt);
        }
        // What is behind it goes once it shows.
        if desktop.shows {
            if self.goal != Goal::Greeter && self.greeter.on {
                self.greeter = Greeter::default();
                self.system.stop_greeter();
            }
            for session in &self.sessions {
                if session.phase == Phase::Ending {
                    self.system.end_session(session.uid);
                }
            }
        }
    }

    /// Tells `beize-login-auth` the session did not open.
    fn failed(&mut self, waiting: S::Caller, reason: &str) {
        self.system.say(reason);
        self.system.answer(waiting, Err(reason));
    }
}

#[cfg(test)]
mod walk;

//! Walks every order in which locking, unlocking, crashes, the lock screen's
//! dialog, systemd's jobs and the greeter's answer can follow each other,
//! what a program said still unread while the next thing happens.
//!
//! In each state: only a lock screen of this locking has the keyboard, and
//! only its word unlocks. Wherever nothing is on its way any more: locked,
//! one lock screen lives and has the keyboard, its dialog before its cover;
//! unlocked, none is left.

use std::collections::{HashSet, VecDeque};

use super::*;

/// So much happens in one walk, beside what follows from it (six took 20 s
/// and found no more: a million states, 22.12.).
const EVENTS: u8 = 5;
/// A second lock screen in a row asks the greeter.
const FAILURES: u32 = 1;

type Surface = (u8, Part);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    Cover,
    Dialog,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Says {
    Keyboard(Part),
    Gone(Part),
    Unlock,
}

/// A process of the lock screen.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Process {
    id: u8,
    alive: bool,
    connected: bool,
    accepted: bool,
    cover: bool,
    dialog: bool,
    /// The password was right: it asks for nothing more.
    done: bool,
    says: VecDeque<Says>,
    /// The locking it connected in.
    period: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct World {
    lock: Lock<Surface, u8>,
    processes: Vec<Process>,
    /// Connections not yet taken, in order.
    waiting: VecDeque<u8>,
    /// What systemd is asked, in order.
    jobs: VecDeque<Do>,
    /// systemd starts it again after a crash.
    restarts: bool,
    /// The greeter shows for this locking.
    greeter: Option<u64>,
    next: u8,
    events: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    // On their way.
    Job,
    Restart,
    Connect(u8),
    Cover(u8),
    Accept,
    Read(u8),
    Passed,
    // Happens, or not.
    Lock,
    /// `systemctl start`, by hand.
    ByHand,
    Password(u8),
    OpenDialog(u8),
    CloseDialog(u8),
    Crash(u8),
    Greeter(bool),
}

impl World {
    fn new() -> World {
        World {
            lock: Lock::new(FAILURES),
            processes: Vec::new(),
            waiting: VecDeque::new(),
            jobs: VecDeque::new(),
            restarts: false,
            greeter: None,
            next: 0,
            events: 0,
        }
    }

    fn on_its_way(&self) -> Vec<Step> {
        let mut steps = Vec::new();
        if !self.jobs.is_empty() {
            steps.push(Step::Job);
        }
        if self.restarts {
            steps.push(Step::Restart);
        }
        if !self.waiting.is_empty() {
            steps.push(Step::Accept);
        }
        for p in &self.processes {
            if p.alive && !p.connected {
                steps.push(Step::Connect(p.id));
            }
            if p.alive && p.connected && !p.cover {
                steps.push(Step::Cover(p.id));
            }
            if p.accepted && !p.says.is_empty() {
                steps.push(Step::Read(p.id));
            }
        }
        if self.lock.clone().passed().is_some() {
            steps.push(Step::Passed);
        }
        steps
    }

    fn may_happen(&self) -> Vec<Step> {
        if self.events == EVENTS {
            return Vec::new();
        }
        let mut steps = vec![Step::Lock, Step::ByHand];
        for p in self.processes.iter().filter(|p| p.alive) {
            steps.push(Step::Crash(p.id));
            if p.accepted && p.cover && !p.done {
                steps.push(if p.dialog {
                    Step::CloseDialog(p.id)
                } else {
                    Step::OpenDialog(p.id)
                });
                steps.push(Step::Password(p.id));
            }
        }
        if self.greeter.is_some() {
            steps.extend([Step::Greeter(true), Step::Greeter(false)]);
        }
        steps
    }

    fn process(&mut self, id: u8) -> &mut Process {
        self.processes.iter_mut().find(|p| p.id == id).unwrap()
    }

    fn start(&mut self) {
        self.processes.push(Process {
            id: self.next,
            alive: true,
            connected: false,
            accepted: false,
            cover: false,
            dialog: false,
            done: false,
            says: VecDeque::new(),
            period: 0,
        });
        self.next += 1;
    }

    /// Dead: what it said is still read, then its surfaces go.
    fn end(&mut self, id: u8) {
        let p = self.process(id);
        p.alive = false;
        if p.cover {
            p.says.push_back(Says::Gone(Part::Cover));
        }
        if p.dialog {
            p.says.push_back(Says::Gone(Part::Dialog));
        }
    }

    fn todo(&mut self, what: Option<Do>) {
        match what {
            Some(Do::AskGreeter(period)) => self.greeter = Some(period),
            Some(job) => self.jobs.push_back(job),
            None => {}
        }
    }

    fn after(&self, step: Step) -> World {
        let mut w = self.clone();
        if !w.on_its_way().contains(&step) {
            w.events += 1;
        }
        match step {
            Step::Job => {
                let job = w.jobs.pop_front().unwrap();
                let running = w.processes.iter().find(|p| p.alive).map(|p| p.id);
                if job == Do::Start && (running.is_some() || w.restarts) {
                    return w;
                }
                w.restarts = false;
                if let Some(id) = running {
                    w.end(id);
                }
                if job != Do::Stop {
                    w.start();
                }
            }
            Step::Restart => {
                w.restarts = false;
                w.start();
            }
            Step::Connect(id) => {
                w.process(id).connected = true;
                w.waiting.push_back(id);
            }
            Step::Cover(id) => {
                let p = w.process(id);
                p.cover = true;
                p.says.push_back(Says::Keyboard(Part::Cover));
            }
            Step::Accept => {
                let id = w.waiting.pop_front().unwrap();
                let what = w.lock.connected(id);
                let period = w.lock.period();
                let p = w.process(id);
                (p.accepted, p.period) = (true, period);
                w.todo(what);
            }
            Step::Read(id) => match w.process(id).says.pop_front().unwrap() {
                Says::Keyboard(part) => w.lock.takes_keyboard(&id, (id, part)),
                Says::Gone(part) => drop(w.lock.gone(&(id, part))),
                Says::Unlock => {
                    let (period, now) = (w.process(id).period, w.lock.period());
                    if w.lock.unlock(&id) {
                        assert_eq!(period, now, "a lock screen before unlocked: {self:#?}");
                    }
                }
            },
            Step::Passed => {
                let what = w.lock.passed();
                w.todo(what);
            }
            Step::Lock => {
                let what = w.lock.lock();
                w.todo(what);
            }
            Step::ByHand => w.jobs.push_back(Do::Start),
            Step::Password(id) => {
                let p = w.process(id);
                p.done = true;
                p.says.push_back(Says::Unlock);
            }
            Step::OpenDialog(id) => {
                let p = w.process(id);
                p.dialog = true;
                p.says.push_back(Says::Keyboard(Part::Dialog));
            }
            Step::CloseDialog(id) => {
                let p = w.process(id);
                p.dialog = false;
                p.says.push_back(Says::Gone(Part::Dialog));
            }
            Step::Crash(id) => {
                w.restarts = true;
                w.end(id);
            }
            Step::Greeter(unlocked) => {
                let period = w.greeter.take().unwrap();
                w.lock.greeter_said(period, unlocked);
            }
        }
        // Dead and read to its end: nothing is left of it.
        w.processes
            .retain(|p| p.alive || !p.says.is_empty() || (p.connected && !p.accepted));
        w
    }

    /// What is wrong with it.
    fn fault(&self) -> Option<&'static str> {
        let keyboard = self.lock.locked().then(|| self.lock.keyboard()).flatten();
        if let Some((id, _)) = keyboard
            && let Some(p) = self.processes.iter().find(|p| p.id == *id)
            && p.period != self.lock.period()
        {
            return Some("a lock screen of the locking before has the keyboard");
        }
        if !self.on_its_way().is_empty() {
            return None;
        }
        let alive: Vec<&Process> = self.processes.iter().filter(|p| p.alive).collect();
        if !self.lock.locked() {
            return (!alive.is_empty()).then_some("unlocked, a lock screen is left");
        }
        let [screen] = alive[..] else {
            return Some("locked without a lock screen");
        };
        let part = if screen.dialog {
            Part::Dialog
        } else {
            Part::Cover
        };
        (keyboard != Some(&(screen.id, part))).then_some("the keyboard is not where it belongs")
    }
}

#[test]
fn every_order_leaves_one_lock_screen_with_the_keyboard_or_none() {
    let mut seen = HashSet::from([World::new()]);
    let mut open = VecDeque::from([(World::new(), Vec::new())]);
    while let Some((world, way)) = open.pop_front() {
        if let Some(fault) = world.fault() {
            panic!("{fault} after {way:?}: {world:#?}");
        }
        for step in world.on_its_way().into_iter().chain(world.may_happen()) {
            let next = world.after(step);
            if seen.insert(next.clone()) {
                let mut way = way.clone();
                way.push(step);
                open.push_back((next, way));
            }
        }
    }
    assert!(seen.len() > 10_000, "only {} states", seen.len());
    println!("{} states", seen.len());
}

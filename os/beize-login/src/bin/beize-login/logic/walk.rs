//! Walks every state the logic can get into with two people at one screen:
//! signing in and out, desktops and the greeter coming, crashing and going,
//! lock screens that fail, the supervisor restarted – in every order, the
//! compositors' words and systemd's still on their way while the next thing
//! happens. Nothing here is timed: what may come first, comes first once.
//!
//! In each state: no one sees a dead screen unless something crashed; and
//! wherever nothing is on its way any more, the greeter or a desktop that
//! is alive shows, everyone who asked has an answer, and the logic knows
//! what there is.

use std::collections::HashMap;

use super::*;

const GREETER_UID: u32 = 60;
/// So much happens at most while something is still on its way.
const AT_ONCE: usize = 3;
const PEOPLE: [(&str, u32); 2] = [("anna", 1001), ("ben", 1002)];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Caller {
    /// The greeter, for the person signing in.
    SignIn,
    /// The compositor of a desktop whose lock screen keeps failing.
    Compositor(u32),
}

/// A compositor: it says once that it is prepared, when it is not in front,
/// and that it shows, each time it came to the front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct Compositor {
    prepared: bool,
    shows: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Desktop {
    uid: u32,
    vt: u32,
    compositor: Compositor,
    /// logind is ending it.
    closing: bool,
    /// Its lock screen fails: nothing to unlock it with but the greeter.
    broken: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Word {
    Prepared(u32),
    Ready(u32),
    LogOut(u32),
    LockBroken(u32),
}

/// What happens next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    // On its way: happens unless something else does first.
    GpusSettle,
    SystemdStopsSplash,
    HearsOfSplash,
    SystemdStartsGreeter,
    SystemdStopsGreeter,
    GreeterReports,
    DesktopReports(u32),
    SessionEnds(u32),
    HearsCompositor,
    HearsSystemd,
    HearsOfGreeter,
    // Someone's doing, or an accident.
    SignsIn(usize),
    LogsOut(u32),
    LockBreaks(u32),
    DesktopCrashes(u32),
    GreeterCrashes,
    SplashCrashes,
    SupervisorRestarts,
}

/// The start's light.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Light {
    Runs,
    Stops,
    /// Ended as told: its last picture is on the screen.
    Left,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct World {
    front: u32,
    light: Light,
    /// The supervisor has not heard yet that it ended.
    light_changed: bool,
    greeter: Option<Compositor>,
    greeter_wanted: bool,
    greeter_stops: bool,
    /// systemd does what it is told only later: a greeter told to stop
    /// still counts as running.
    systemd_is_slow: bool,
    desktops: Vec<Desktop>,
    kept: Vec<(u32, Phase)>,
    /// On their way to the supervisor.
    words: Vec<Word>,
    ended: Vec<u32>,
    greeter_changed: bool,
    /// People at the greeter waiting for their desktop.
    waiting: usize,
    /// Something crashed since the screen last was as it should be.
    crashed: bool,
    /// How much happened since nothing was on its way.
    at_once: usize,
}

fn unit_of(uid: u32) -> String {
    format!("session-{uid}")
}

fn uid_of(unit: &str) -> u32 {
    unit.rsplit('-').next().unwrap().parse().unwrap()
}

impl System for World {
    type Caller = Caller;
    type Following = ();

    fn person(&self, name: &str) -> Option<u32> {
        PEOPLE.iter().find(|(n, _)| *n == name).map(|(_, uid)| *uid)
    }
    fn front(&self) -> Option<u32> {
        Some(self.front)
    }
    fn activate(&mut self, vt: u32) {
        if vt != self.front {
            for desktop in &mut self.desktops {
                desktop.compositor.shows = false;
            }
            if let Some(greeter) = &mut self.greeter {
                greeter.shows = false;
            }
            self.front = vt;
        }
    }
    fn back_to_text(&mut self, _: u32) {}

    fn splash_to_front(&mut self) -> bool {
        let runs = matches!(self.light, Light::Runs | Light::Stops);
        if runs {
            self.front = vt::SPLASH;
        }
        runs
    }
    fn stop_splash(&mut self) {
        if self.light == Light::Runs {
            self.light = Light::Stops;
        }
    }

    fn greeter_running(&self) -> bool {
        // Crashed, systemd brings it back.
        self.greeter_wanted && !self.greeter_stops || self.systemd_is_slow && self.greeter.is_some()
    }
    fn start_greeter(&mut self) {
        self.greeter_wanted = true;
    }
    fn stop_greeter(&mut self) {
        self.greeter_wanted = false;
        self.greeter_stops = self.greeter.is_some();
    }
    fn forget_greeter_starts(&mut self) {}
    fn start_console_login(&mut self) {}

    fn start_session(
        &mut self,
        name: &str,
        _: Duration,
        taken: &[u32],
    ) -> Result<Unit<Self>, String> {
        let uid = self.person(name).unwrap();
        assert!(
            self.desktops.iter().all(|d| d.uid != uid),
            "a second session for {name}"
        );
        let vt = (vt::GREETER + 1..)
            .find(|vt| !taken.contains(vt) && self.desktops.iter().all(|d| d.vt != *vt))
            .unwrap();
        self.desktops.push(Desktop {
            uid,
            vt,
            compositor: Compositor::default(),
            closing: false,
            broken: false,
        });
        Ok(Unit {
            unit: unit_of(uid),
            vt,
            following: (),
        })
    }
    fn end_session(&mut self, uid: u32) {
        if let Some(desktop) = self.desktop(uid) {
            desktop.closing = true;
        }
    }
    fn keep(&mut self, unit: &str, phase: Option<Phase>) {
        let uid = uid_of(unit);
        self.kept.retain(|(u, _)| *u != uid);
        self.kept.extend(phase.map(|phase| (uid, phase)));
        self.kept.sort_by_key(|(uid, _)| *uid);
    }

    fn answer(&mut self, caller: Caller, _: Result<(), &str>) {
        match caller {
            Caller::SignIn => self.waiting -= 1,
            Caller::Compositor(uid) => {
                if let Some(desktop) = self.desktop(uid) {
                    desktop.broken = false;
                }
            }
        }
    }
    fn hold_gpus(&mut self) {}
    fn started(&mut self) {}
    fn status(&mut self, _: &str) {}
    fn say(&mut self, _: &str) {}
}

impl World {
    fn desktop(&mut self, uid: u32) -> Option<&mut Desktop> {
        self.desktops.iter_mut().find(|d| d.uid == uid)
    }

    /// Something alive is in front, drawn or about to be.
    fn front_lives(&self) -> bool {
        if self.front == vt::SPLASH {
            return self.light != Light::None;
        }
        let compositor = if self.front == vt::GREETER {
            self.greeter
        } else {
            self.desktops
                .iter()
                .find(|d| d.vt == self.front)
                .map(|d| d.compositor)
        };
        compositor.is_some_and(|c| c.prepared || c.shows)
    }

    fn report(compositor: &mut Compositor, uid: u32, in_front: bool) -> Option<Word> {
        if in_front && !compositor.shows {
            compositor.shows = true;
            // In front, it never has to prepare behind another.
            compositor.prepared = true;
            Some(Word::Ready(uid))
        } else if !in_front && !compositor.prepared {
            compositor.prepared = true;
            Some(Word::Prepared(uid))
        } else {
            None
        }
    }

    fn dies(&mut self, uid: u32) {
        self.desktops.retain(|d| d.uid != uid);
        self.ended.push(uid);
    }
}

struct State {
    login: Login<World>,
    came_from: Option<(usize, Step)>,
}

impl State {
    fn copy(&self) -> Login<World> {
        let l = &self.login;
        Login {
            sessions: l
                .sessions
                .iter()
                .map(|s| Session {
                    name: s.name.clone(),
                    unit: s.unit.clone(),
                    waiting: s.waiting.clone(),
                    ..*s
                })
                .collect(),
            pending: l
                .pending
                .iter()
                .map(|p| Pending {
                    name: p.name.clone(),
                    ..*p
                })
                .collect(),
            system: l.system.clone(),
            ..*l
        }
    }
}

fn key(l: &Login<World>) -> String {
    let sessions: Vec<_> = l
        .sessions
        .iter()
        .map(|s| (s.uid, s.vt, s.phase, s.desktop, &s.waiting, s.unlocking))
        .collect();
    let pending: Vec<_> = l.pending.iter().map(|p| p.uid).collect();
    format!(
        "{:?} {sessions:?} {pending:?} {:?} {:?} {} {:?}",
        l.goal, l.greeter, l.splash, l.gpus_start, l.system
    )
}

/// What is on its way.
fn on_its_way(l: &Login<World>) -> Vec<Step> {
    let w = &l.system;
    let mut steps = Vec::new();
    if l.gpus_start {
        steps.push(Step::GpusSettle);
    }
    if w.light == Light::Stops {
        steps.push(Step::SystemdStopsSplash);
    }
    if w.light_changed {
        steps.push(Step::HearsOfSplash);
    }
    if w.greeter_stops {
        steps.push(Step::SystemdStopsGreeter);
    } else if w.greeter.is_none() && w.greeter_wanted {
        steps.push(Step::SystemdStartsGreeter);
    }
    if let Some(mut greeter) = w.greeter
        && World::report(&mut greeter, GREETER_UID, w.front == vt::GREETER).is_some()
    {
        steps.push(Step::GreeterReports);
    }
    for desktop in &w.desktops {
        if World::report(
            &mut desktop.compositor.clone(),
            desktop.uid,
            w.front == desktop.vt,
        )
        .is_some()
        {
            steps.push(Step::DesktopReports(desktop.uid));
        }
        if desktop.closing {
            steps.push(Step::SessionEnds(desktop.uid));
        }
    }
    if !w.words.is_empty() {
        steps.push(Step::HearsCompositor);
    }
    if !w.ended.is_empty() {
        steps.push(Step::HearsSystemd);
    }
    if w.greeter_changed {
        steps.push(Step::HearsOfGreeter);
    }
    steps
}

/// What someone may do, or go wrong.
fn may_happen(l: &Login<World>) -> Vec<Step> {
    let w = &l.system;
    let mut steps = Vec::new();
    if w.at_once == AT_ONCE {
        return steps;
    }
    if w.front == vt::GREETER && w.greeter.is_some_and(|g| g.shows) && w.waiting == 0 {
        steps.extend((0..PEOPLE.len()).map(Step::SignsIn));
    }
    for desktop in &w.desktops {
        let said = |word| w.words.contains(&word);
        if desktop.compositor.shows && !desktop.broken && !said(Word::LogOut(desktop.uid)) {
            steps.push(Step::LogsOut(desktop.uid));
            steps.push(Step::LockBreaks(desktop.uid));
        }
        steps.push(Step::DesktopCrashes(desktop.uid));
    }
    if w.greeter.is_some() {
        steps.push(Step::GreeterCrashes);
    }
    if w.light == Light::Runs {
        steps.push(Step::SplashCrashes);
    }
    steps.push(Step::SupervisorRestarts);
    steps
}

fn take(mut l: Login<World>, step: Step) -> Login<World> {
    match step {
        Step::GpusSettle => l.gpus_settled(),
        Step::SystemdStopsSplash => {
            l.system.light = Light::Left;
            l.system.light_changed = true;
        }
        Step::SplashCrashes => {
            l.system.crashed = true;
            l.system.light = Light::None;
            l.system.light_changed = true;
        }
        Step::HearsOfSplash => {
            l.system.light_changed = false;
            l.splash_gone();
        }
        Step::SystemdStartsGreeter => l.system.greeter = Some(Compositor::default()),
        Step::SystemdStopsGreeter => {
            l.system.greeter = None;
            l.system.greeter_stops = false;
            l.system.greeter_changed = true;
        }
        Step::HearsOfGreeter => {
            l.system.greeter_changed = false;
            l.greeter_changed();
        }
        Step::GreeterReports => {
            let in_front = l.system.front == vt::GREETER;
            let greeter = l.system.greeter.as_mut().unwrap();
            let word = World::report(greeter, GREETER_UID, in_front);
            l.system.words.extend(word);
        }
        Step::DesktopReports(uid) => {
            let front = l.system.front;
            let desktop = l.system.desktop(uid).unwrap();
            let word = World::report(&mut desktop.compositor, uid, front == desktop.vt);
            l.system.words.extend(word);
        }
        Step::SessionEnds(uid) => l.system.dies(uid),
        Step::HearsCompositor => match l.system.words.remove(0) {
            Word::Prepared(uid) => l.prepared(uid),
            Word::Ready(uid) => l.ready(uid),
            Word::LogOut(uid) => l.log_out(uid),
            Word::LockBroken(uid) => l.lock_broken(uid, Caller::Compositor(uid)),
        },
        Step::HearsSystemd => {
            let uid = l.system.ended.remove(0);
            l.session_ended(&unit_of(uid));
        }
        Step::SignsIn(who) => {
            l.system.waiting += 1;
            l.open_session(PEOPLE[who].0, Duration::ZERO, Caller::SignIn);
        }
        Step::LogsOut(uid) => l.system.words.push(Word::LogOut(uid)),
        Step::LockBreaks(uid) => {
            l.system.desktop(uid).unwrap().broken = true;
            l.system.words.push(Word::LockBroken(uid));
        }
        Step::DesktopCrashes(uid) => {
            l.system.crashed = true;
            l.system.dies(uid);
        }
        Step::GreeterCrashes => {
            l.system.crashed = true;
            l.system.greeter = None;
            l.system.greeter_stops = false;
            l.system.greeter_changed = true;
        }
        Step::SupervisorRestarts => l = restarted(l.system),
    }
    l
}

/// As `adopt` finds it: the sessions by their units and marks. Who waited
/// for an answer lost the connection; a compositor asks again.
fn restarted(mut world: World) -> Login<World> {
    // A crash, too: what it had heard, it asks for by looking.
    world.crashed = true;
    world.greeter_changed = false;
    world.light_changed = false;
    world.waiting = 0;
    world.ended.clear();
    let there: Vec<u32> = world.desktops.iter().map(|d| d.uid).collect();
    world.kept.retain(|(uid, _)| there.contains(uid));
    let desktops = world.desktops.clone();
    for desktop in desktops.iter().filter(|d| d.broken) {
        let again = Word::LockBroken(desktop.uid);
        if !world.words.contains(&again) {
            world.words.push(again);
        }
    }
    let kept = world.kept.clone();
    let mut login = Login::new(world, GREETER_UID);
    for desktop in desktops {
        let kept = kept.iter().find(|(uid, _)| *uid == desktop.uid);
        let phase = match kept {
            _ if desktop.closing => Phase::Ending,
            Some((_, phase)) => *phase,
            None => Phase::Starting,
        };
        let (name, uid) = PEOPLE.iter().find(|(_, u)| *u == desktop.uid).unwrap();
        let unit = Unit {
            unit: unit_of(*uid),
            vt: desktop.vt,
            following: (),
        };
        login.found((*name).to_owned(), *uid, unit, phase);
    }
    login.begin();
    login
}

/// What is wrong in this state.
fn wrong(l: &Login<World>, quiet: bool) -> Option<&'static str> {
    let w = &l.system;
    if !w.crashed && !w.front_lives() {
        return Some("a dead screen, and nothing had crashed");
    }
    if !quiet {
        return None;
    }
    if !w.front_lives() {
        return Some("a dead screen, for good");
    }
    if w.waiting > 0 {
        return Some("someone signing in waits for ever");
    }
    let front = w.desktops.iter().find(|d| d.vt == w.front);
    if front.is_some_and(|d| d.broken) {
        return Some("a desktop no one can unlock stays in front");
    }
    if front.is_some() && w.greeter.is_some() {
        return Some("the greeter runs on behind a desktop");
    }
    if l.greeter.desktop.shows != front.is_none() {
        return Some("the supervisor is wrong about the greeter");
    }
    if l.sessions.len() != w.desktops.len() {
        return Some("the supervisor is wrong about the sessions");
    }
    if l.sessions.iter().any(|s| s.phase == Phase::Ending) {
        return Some("someone signed out, and the session stays");
    }
    if l.sessions
        .iter()
        .any(|s| s.phase == Phase::Starting && !w.desktops.iter().any(|d| d.vt == s.vt))
    {
        return Some("a session that never starts");
    }
    None
}

#[test]
fn every_order_ends_with_a_living_screen() {
    walk(false, Light::None);
}

/// The computer's start: never a dead screen between the light and the
/// greeter.
#[test]
fn and_so_from_the_starts_light_on() {
    walk(false, Light::Runs);
}

#[test]
fn and_so_with_a_slow_systemd() {
    walk(true, Light::None);
}

fn walk(systemd_is_slow: bool, light: Light) {
    let start = Login::new(
        World {
            front: vt::GREETER,
            light,
            light_changed: false,
            greeter: None,
            greeter_wanted: false,
            greeter_stops: false,
            systemd_is_slow,
            desktops: Vec::new(),
            kept: Vec::new(),
            words: Vec::new(),
            ended: Vec::new(),
            greeter_changed: false,
            waiting: 0,
            // The computer starts: nothing is there yet but the light.
            crashed: light == Light::None,
            at_once: 0,
        },
        GREETER_UID,
    );
    let mut start = start;
    start.begin();
    let mut seen = HashMap::from([(key(&start), 0)]);
    let mut states = vec![State {
        login: start,
        came_from: None,
    }];
    let mut faults: HashMap<&str, usize> = HashMap::new();
    let mut at = 0;
    while at < states.len() {
        let ways = on_its_way(&states[at].login);
        if let Some(fault) = wrong(&states[at].login, ways.is_empty()) {
            // The first of its kind has the shortest way there.
            faults.entry(fault).or_insert(at);
            at += 1;
            continue;
        }
        if ways.is_empty() {
            let system = &mut states[at].login.system;
            (system.crashed, system.at_once) = (false, 0);
        }
        let happens = may_happen(&states[at].login);
        for (step, more) in ways
            .iter()
            .map(|way| (*way, 0))
            .chain(happens.into_iter().map(|step| (step, 1)))
        {
            let mut login = states[at].copy();
            login.system.at_once += more;
            let login = take(login, step);
            let next = states.len();
            seen.entry(key(&login)).or_insert_with(|| {
                states.push(State {
                    login,
                    came_from: Some((at, step)),
                });
                next
            });
        }
        at += 1;
    }
    let mut told = String::new();
    for (fault, at) in faults {
        let mut way = Vec::new();
        let mut state = at;
        while let Some((before, step)) = states[state].came_from {
            way.push(format!("{step:?}"));
            state = before;
        }
        way.reverse();
        told += &format!(
            "\n{fault}:\n  {}\n  {}\n",
            way.join(", "),
            key(&states[at].login)
        );
    }
    println!("{} states", states.len());
    assert!(told.is_empty(), "{told}");
}

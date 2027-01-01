//! An app wants to hear the microphone or to film, and the person is asked (ADR
//! 0039 §4). WirePlumber says which stream wants to (`sound::wishes`) and gives it
//! nothing until the answer; `beize-appsd` keeps the answers, which are
//! read here from its files, so an app that may already waits for nothing.
//!
//! One question at a time, for an app and one right, not for a stream: its answer
//! is for all that wait for that. It goes when nobody waits any more, and while the screen is
//! locked: a click meant for something else is not to answer it. Escape is "not
//! now": what waits ends, and the next time the app wants to it asks again –
//! but an app that wears the person down with it, only once it was opened anew
//! or they let it in the dock's menu.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::os::fd::BorrowedFd;
use std::path::PathBuf;
use std::time::Duration;

use beize_app_client::{self as client, Answer, Right};
use beize_systemd::polkit;
use beize_ui::dialog::{self, Badge, Dialog, Symbol};
use beize_ui::{App, AppIcon, Appearance, Events, IconFiles, Overlay, Place, WindowId};
use tracing::{info, warn};

use crate::answers::{About, Answers};
use crate::apps;
use crate::sound::{Open, Sound, Whose, Wish};

/// What it is about, and how much of its square that takes, in points.
fn image(right: Right) -> (&'static str, u32) {
    match right {
        Right::Microphone => ("/usr/share/beize/images/microphone.png", 36),
        Right::Camera => ("/usr/share/beize/images/camera.png", 56),
    }
}

/// An app is not asked about a right any more in this start once it has so much
/// against it: three times "not now", or six questions it took back itself.
const ENOUGH: u32 = 6;
const NOT_NOW: u32 = 2;
const TAKEN_BACK: u32 = 1;

const ANSWERS: [(&str, Answer); 3] = [
    ("Allow", Answer::Allow),
    ("Allow Once", Answer::Once),
    ("Don\u{2019}t Allow", Answer::Deny),
];

/// An app, and what of the person's it has.
pub type Use = (String, Right);

/// Which apps hear or film, as it is shown.
#[derive(Default)]
pub struct InUse {
    uses: BTreeMap<Use, Shown>,
    /// Until then it is a capsule, to be noticed; then a dot, not to be in the way
    /// for a whole call (the owner, 31.12.).
    wide: Duration,
}

struct Shown {
    /// It has it now.
    has: bool,
    /// Shown until then even if it has not: a recording of a moment is seen, too.
    until: Duration,
}

impl InUse {
    /// So long at least one is shown.
    const LEAST: Duration = Duration::from_secs(3);
    /// So long it is a capsule after something new began.
    const WIDE: Duration = Duration::from_secs(5);

    /// `has` have it `now`; whether that changes what is shown. As long as it is
    /// not `known` who has it, those stay that were shown.
    pub fn turn(&mut self, now: Duration, has: &BTreeSet<Use>, known: bool) -> bool {
        let before: Vec<Use> = self.uses.keys().cloned().collect();
        let until = now + Self::LEAST;
        for (what, shown) in &mut self.uses {
            let has = has.contains(what);
            if !known || has && !shown.has {
                shown.until = until;
            }
            shown.has = has;
        }
        for what in has {
            self.uses.entry(what.clone()).or_insert_with(|| {
                self.wide = now + Self::WIDE;
                Shown { has: true, until }
            });
        }
        self.uses.retain(|_, shown| shown.has || now < shown.until);
        !self.uses.keys().eq(&before)
    }

    /// The person stopped it: it goes as soon as it has ended.
    pub fn stopped(&mut self, what: &Use) {
        if let Some(shown) = self.uses.get_mut(what) {
            shown.until = Duration::ZERO;
        }
    }

    /// How long until one goes that is only still shown, or the capsule is a dot.
    pub fn timeout(&self, now: Duration) -> Option<Duration> {
        let ended = self.uses.values().filter(|shown| !shown.has);
        let ended = ended.map(|shown| shown.until.saturating_sub(now));
        ended.chain(self.wide(now).then(|| self.wide - now)).min()
    }

    /// Whether it is a capsule still, not a dot.
    pub fn wide(&self, now: Duration) -> bool {
        !self.uses.is_empty() && now < self.wide
    }

    pub fn is_empty(&self) -> bool {
        self.uses.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Use> {
        self.uses.keys()
    }

    pub fn any(&self, right: Right) -> bool {
        self.iter().any(|(_, r)| *r == right)
    }
}

/// What apps want though the person said no, which they are told: the app shows
/// nothing but a black picture, and who forgot the no looks for the reason for long.
#[derive(Default)]
struct Refused {
    /// Until when nothing is said about it, and whether it was said.
    quiet: HashMap<About, (Duration, bool)>,
    tell: Vec<About>,
}

impl Refused {
    /// An app that goes on trying is told about once: again only after it left off
    /// for so long.
    const AGAIN: Duration = Duration::from_secs(600);
    /// A page that tries again by itself right after the no is no news.
    const ANSWERED: Duration = Duration::from_secs(5);

    fn answered(&mut self, now: Duration, about: About) {
        self.quiet.insert(about, (now + Self::ANSWERED, false));
    }

    fn wants(&mut self, now: Duration, about: About) {
        let quiet = self.quiet.entry(about.clone()).or_default();
        let tell = now >= quiet.0;
        if tell || quiet.1 {
            *quiet = (now + Self::AGAIN, true);
        }
        if tell {
            self.tell.push(about);
        }
    }
}

struct Stream {
    wish: Wish,
    app: String,
    /// Which start of the app it is of.
    start: Option<String>,
    /// The person has not answered.
    waits: bool,
    /// It hears or films: it was let, and is still there. A no does not change
    /// it: that it ended is true once WirePlumber says so.
    has: bool,
}

struct Asking {
    app: String,
    start: Option<String>,
    window: WindowId,
    dialog: Dialog,
    redraw: bool,
    right: Right,
}

impl Asking {
    fn is_about(&self, stream: &Stream) -> bool {
        stream.wish.right == self.right && stream.app == self.app && stream.start == self.start
    }
}

pub struct Questions {
    answers: Answers,
    /// By PipeWire's number.
    streams: BTreeMap<u32, Stream>,
    asking: Option<Asking>,
    /// What each start of an app has against it, for a right (`ENOUGH`).
    against: HashMap<(String, Right), u32>,
    refused: Refused,
    /// When this turn is.
    now: Duration,
}

impl Questions {
    pub fn new() -> Questions {
        Questions {
            answers: Answers::new(),
            streams: BTreeMap::new(),
            asking: None,
            against: HashMap::new(),
            refused: Refused::default(),
            now: Duration::ZERO,
        }
    }

    /// Ready when an answer could not be kept (`take_lost`).
    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.answers.fd()
    }

    pub fn installed(&self, apps: &[String]) {
        self.answers.installed(apps);
    }

    /// Whose answer holds only until the person signs out.
    pub fn take_lost(&mut self) -> Vec<About> {
        self.answers.take_lost()
    }

    /// What the person is to be told that their no is the reason for, once each.
    pub fn take_refused(&mut self) -> Vec<About> {
        std::mem::take(&mut self.refused.tell)
    }

    pub fn window(&self) -> Option<WindowId> {
        self.asking.as_ref().map(|a| a.window)
    }

    /// One turn: what wants to record or film now, and what the person did.
    pub fn handle(
        &mut self,
        now: Duration,
        app: &mut App,
        sound: &mut Sound,
        installed: impl FnOnce() -> Vec<String>,
        events: Option<Events>,
    ) {
        self.now = now;
        if let Some(open) = sound.take_wishes() {
            self.wishes(&open, sound, installed);
        }
        if let Some(events) = events {
            self.input(app, sound, &events);
        }
        if let Some(asking) = &self.asking {
            let right = asking.right.name();
            if !self.streams.values().any(|s| s.waits && asking.is_about(s)) {
                info!("{right}: {} waits no more", asking.app);
                let (start, right) = (asking.start.clone(), asking.right);
                self.count(start, right, TAKEN_BACK);
                self.close(app);
            } else if app.locked() {
                info!("{right}: {} is asked about once unlocked", asking.app);
                self.close(app);
            }
        }
    }

    /// Something waits that the person was not asked about yet.
    pub fn wait(&self) -> bool {
        self.asking.is_none() && self.streams.values().any(|s| s.waits)
    }

    /// Asks about what waits, if nothing is asked already. Until then it hears and sees
    /// nothing.
    pub fn ask_next(
        &mut self,
        app: &mut App,
        sound: &mut Sound,
        names: &mut dyn FnMut(&str) -> apps::App,
    ) {
        if self.asking.is_none()
            && let Some(waits) = self.streams.values().find(|s| s.waits)
        {
            let (id, start, right) = (waits.app.clone(), waits.start.clone(), waits.wish.right);
            if let Err(e) = self.ask(app, &id, start, right, names) {
                // It ends, and asks the next time.
                warn!("{}: asking for {id}: {e}", right.name());
                self.answer_streams(sound, &id, right, false);
            }
        }
    }

    fn count(&mut self, start: Option<String>, right: Right, points: u32) {
        if let Some(start) = start {
            *self.against.entry((start, right)).or_default() += points;
        }
    }

    fn enough(&self, start: Option<String>, right: Right) -> bool {
        start
            .and_then(|start| self.against.get(&(start, right)))
            .is_some_and(|points| *points >= ENOUGH)
    }

    fn wishes(&mut self, open: &Open, sound: &mut Sound, installed: impl FnOnce() -> Vec<String>) {
        self.streams
            .retain(|number, s| open.get(number) == Some(&s.wish));
        let new: Vec<_> = open
            .iter()
            .filter(|(number, _)| !self.streams.contains_key(number))
            .collect();
        if new.is_empty() {
            return;
        }
        let installed = installed();
        for (&number, wish) in new {
            let right = wish.right;
            let id = match &wish.whose {
                Whose::App(app) => installed.iter().find(|id| *id == app),
                // Its server's unit, which only root makes, says which app it is.
                Whose::Server(pid) => {
                    let unit = polkit::unit(*pid);
                    installed.iter().find(|id| {
                        let server = client::sound_unit(id, self.answers.uid());
                        unit.as_ref() == Some(&format!("{server}.service"))
                    })
                }
            };
            let Some(id) = id else {
                warn!("{}: {:?} is no app", right.name(), wish.whose);
                sound.answer_wish(number, wish, false);
                continue;
            };
            let start = self.answers.start(id);
            let may = match self.answers.of(id, right) {
                Some(answer) => Some(answer.allows()),
                None => self.enough(start.clone(), right).then_some(false),
            };
            info!("{}: {id} wants to have it: {may:?}", right.name());
            if let Some(may) = may {
                sound.answer_wish(number, wish, may);
                // Not one that only asked too often: to that nobody said no.
                if self.answers.of(id, right) == Some(Answer::Deny) {
                    self.refused.wants(self.now, (id.clone(), right));
                }
            }
            let stream = Stream {
                wish: wish.clone(),
                app: id.clone(),
                start,
                waits: may.is_none(),
                has: may == Some(true),
            };
            self.streams.insert(number, stream);
        }
    }

    /// Which apps hear the microphone or film now, for the menu bar. Not by
    /// their word: WirePlumber links no stream of an app that is not in here, and
    /// takes it out once the stream is gone. One that the shell before this one let
    /// has it, too, though its answer may not have been kept.
    pub fn in_use(&self, sound: &Sound) -> BTreeSet<Use> {
        let having = self
            .streams
            .iter()
            .filter(|(number, s)| s.has || sound.wishes().has(**number, &s.wish));
        having.map(|(_, s)| (s.app.clone(), s.wish.right)).collect()
    }

    /// What the app was asked about and whether it may, for the dock's menu.
    pub fn rights(&self, id: &str) -> Vec<(Right, bool)> {
        let may = |right| match self.answers.of(id, right) {
            Some(answer) => Some(answer.allows()),
            None => self.enough(self.answers.start(id), right).then_some(false),
        };
        let rights = Right::ALL.into_iter();
        rights.filter_map(|r| Some((r, may(r)?))).collect()
    }

    /// The person says in the dock's menu whether the app may: at once for all
    /// of it that has it or wants to, and from then on.
    pub fn set(&mut self, now: Duration, sound: &mut Sound, id: &str, right: Right, may: bool) {
        self.now = now;
        let answer = if may { Answer::Allow } else { Answer::Deny };
        self.answered(sound, id, right, answer, None);
    }

    fn answered(
        &mut self,
        sound: &mut Sound,
        id: &str,
        right: Right,
        answer: Answer,
        start: Option<&str>,
    ) {
        info!("{}: {id}: {}", right.name(), answer.name());
        self.refused.answered(self.now, (id.to_owned(), right));
        // Another start of the app is none of this "once": it asks anew.
        let once = answer == Answer::Once;
        for (&number, stream) in self.streams.iter_mut() {
            let its = stream.app == id && stream.wish.right == right;
            if its && (!once || stream.start.as_deref() == start) {
                stream.waits = false;
                stream.has |= answer.allows();
                sound.answer_wish(number, &stream.wish, answer.allows());
            }
        }
        if !once || start.is_some() {
            self.answers.say(id, right, answer, start.unwrap_or(""));
        }
    }

    fn answer_streams(&mut self, sound: &mut Sound, id: &str, right: Right, allow: bool) {
        let its = |s: &Stream| s.app == id && s.wish.right == right;
        for (&number, stream) in self.streams.iter_mut().filter(|(_, s)| its(s)) {
            stream.waits = false;
            stream.has |= allow;
            sound.answer_wish(number, &stream.wish, allow);
        }
    }

    fn ask(
        &mut self,
        app: &mut App,
        id: &str,
        start: Option<String>,
        right: Right,
        names: &mut dyn FnMut(&str) -> apps::App,
    ) -> Result<(), String> {
        let known = names(id);
        let name = if known.name.is_empty() {
            id
        } else {
            &known.name
        };
        let badge = AppIcon::of(id)
            .map(Badge::Own)
            .or_else(|| known.icon.clone().map(Badge::File));
        let (image, wide) = image(right);
        let dialog = Dialog::choice(
            name,
            format!("{name} wants to use your {}.", right.name()),
            ANSWERS.map(|(label, _)| label.to_owned()),
        )
        .with_small(format!("\u{201c}Once\u{201d} ends when you close {name}."))
        .with_symbol(Symbol {
            image: IconFiles::one(PathBuf::from(image)),
            wide,
            badge,
        });
        let overlay = Overlay {
            namespace: "question",
            size: dialog.size(app.text()),
            keyboard: true,
            at: Place::Centre,
        };
        let window = app.overlay(&overlay).map_err(|e| e.to_string())?;
        app.mark_dialog(window);
        info!("{}: asking for {id}", right.name());
        self.asking = Some(Asking {
            app: id.to_owned(),
            start,
            window,
            dialog,
            redraw: false,
            right,
        });
        Ok(())
    }

    fn input(&mut self, app: &mut App, sound: &mut Sound, events: &Events) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        asking.redraw |= events.configured;
        let size = app.size(asking.window);
        let mut answer = events.closed.then_some(None);
        for input in &events.input {
            match asking.dialog.input(input, size) {
                dialog::Outcome::Changed => asking.redraw = true,
                dialog::Outcome::Chosen(i) => answer = Some(ANSWERS.get(i).map(|(_, a)| *a)),
                dialog::Outcome::Cancelled => answer = Some(None),
                _ => {}
            }
            if answer.is_some() {
                break;
            }
        }
        let Some(answer) = answer else {
            return;
        };
        let (id, start, right) = (asking.app.clone(), asking.start.clone(), asking.right);
        self.close(app);
        match answer {
            Some(answer) => self.answered(sound, &id, right, answer, start.as_deref()),
            None => {
                info!("{}: {id}: not now", right.name());
                self.refused.answered(self.now, (id.clone(), right));
                self.answer_streams(sound, &id, right, false);
                self.count(start, right, NOT_NOW);
            }
        }
    }

    fn close(&mut self, app: &mut App) {
        if let Some(asking) = self.asking.take() {
            app.close(asking.window);
        }
    }

    /// The question drawn, if it waits to be.
    pub fn draw(&mut self, app: &mut App, appearance: Appearance) -> Result<(), String> {
        let Some(asking) = &mut self.asking else {
            return Ok(());
        };
        if !(asking.redraw && app.ready(asking.window)) {
            return Ok(());
        }
        asking.redraw = false;
        let size = app.size(asking.window);
        app.set_glass(asking.window, Some(Dialog::glass(size)));
        let scene = asking.dialog.draw(app.text(), size, appearance);
        app.draw(asking.window, &scene).map_err(|e| e.to_string())
    }

    pub fn appearance_changed(&mut self) {
        if let Some(asking) = &mut self.asking {
            asking.redraw = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_told_no_is_told_about_once_however_often_it_tries() {
        let at = Duration::from_secs;
        let about = || ("brave".to_owned(), Right::Camera);
        let mut refused = Refused::default();
        let mut told = |now: u64, answered: bool| {
            if answered {
                refused.answered(at(now), about());
            } else {
                refused.wants(at(now), about());
            }
            std::mem::take(&mut refused.tell).len()
        };
        // Right after the no the page tries again by itself; then the person does.
        assert_eq!(told(0, true), 0);
        assert_eq!(told(1, false), 0);
        assert_eq!(told(6, false), 1);
        // Every five minutes, for hours.
        for i in 1..50 {
            assert_eq!(told(6 + 300 * i, false), 0);
        }
        // The next call, the day after.
        assert_eq!(told(100_000, false), 1);
        // From before the shell started: nothing was said yet.
        refused.wants(at(0), ("other".to_owned(), Right::Camera));
        assert_eq!(refused.tell.len(), 1);
    }

    #[test]
    fn who_heard_for_a_moment_is_shown_and_who_hears_never_goes() {
        let at = Duration::from_millis;
        let none = BTreeSet::new();
        let hears = BTreeSet::from([("brave".to_owned(), Right::Microphone)]);
        let mut shown = InUse::default();
        assert!(shown.turn(at(0), &hears, true) && shown.any(Right::Microphone));
        // Ended at once: shown for a while all the same, and longer once it hears again.
        assert!(!shown.turn(at(50), &none, true));
        assert_eq!(shown.timeout(at(50)), Some(at(2950)));
        assert!(shown.wide(at(4999)) && !shown.wide(at(5000)));
        assert!(!shown.turn(at(1000), &hears, true));
        assert!(!shown.turn(at(1050), &none, true));
        assert!(!shown.turn(at(3999), &none, true));
        assert!(shown.turn(at(4000), &none, true) && shown.is_empty());
        assert!(!shown.wide(at(4000)));
        // It heard long enough to be seen: gone as it ends.
        shown.turn(at(5000), &hears, true);
        assert_eq!(shown.timeout(at(9000)), Some(at(1000)));
        assert!(!shown.turn(at(60_000), &hears, true));
        assert_eq!(shown.timeout(at(60_000)), None);
        assert!(shown.turn(at(60_010), &none, true));
        // The person stopped it: no longer than it takes to end.
        shown.turn(at(61_000), &hears, true);
        shown.stopped(&("brave".to_owned(), Right::Microphone));
        assert!(!shown.turn(at(61_010), &hears, true));
        assert!(shown.turn(at(61_020), &none, true));
        // PipeWire cannot be heard: nobody knows that it ended.
        shown.turn(at(70_000), &hears, true);
        assert!(!shown.turn(at(80_000), &none, false));
        assert!(!shown.turn(at(82_999), &none, true));
        assert!(shown.turn(at(83_000), &none, true));
    }
}

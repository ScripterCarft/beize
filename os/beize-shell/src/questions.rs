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
use crate::in_use::Use;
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

/// Whether an app may, if the person need not be asked: what they `said`, how long ago
/// they `stopped` it, whether this stream `has` it from before, and whether it was asked
/// about `enough`.
fn decided(
    said: Option<Answer>,
    stopped: Option<Duration>,
    has: bool,
    enough: bool,
) -> Option<bool> {
    match (said, stopped) {
        (Some(Answer::Deny), _) => Some(false),
        // One that was let before the stop, and did not hear of it; and a page that tries
        // again by itself right after.
        (_, Some(ago)) if has || ago < Refused::ANSWERED => Some(false),
        (Some(said), None) => Some(said.allows()),
        _ => enough.then_some(false),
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
    /// What each start of an app has against it, for a right (`ENOUGH`, `counted`).
    against: HashMap<(String, Right), u32>,
    refused: Refused,
    /// What the person stopped, and when: it is asked about anew, whatever they had said,
    /// until they answer or open the app. Not by its start: an app starts itself anew
    /// with a link.
    stopped: HashMap<About, Duration>,
    /// What the person let since it was last asked for (`take_allowed`).
    allowed: Vec<About>,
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
            stopped: HashMap::new(),
            allowed: Vec::new(),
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

    /// What the person has just let, once each.
    pub fn take_allowed(&mut self) -> Vec<About> {
        std::mem::take(&mut self.allowed)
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
        self.end_stopped(sound);
        if let Some(events) = events {
            self.input(app, sound, &events);
        }
        if let Some(asking) = &self.asking {
            let right = asking.right.name();
            if !self.streams.values().any(|s| s.waits && asking.is_about(s)) {
                info!("{right}: {} waits no more", asking.app);
                let (id, start) = (asking.app.clone(), asking.start.clone());
                self.count(&id, start, asking.right, TAKEN_BACK);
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

    /// What the questions are counted by: the app's start, as the next is the person's;
    /// after a stop the app itself, which may have started itself anew to ask again.
    fn counted(&self, id: &str, start: Option<String>, right: Right) -> Option<(String, Right)> {
        let stopped = self.stopped.contains_key(&(id.to_owned(), right));
        let by = if stopped { Some(id.to_owned()) } else { start };
        by.map(|by| (by, right))
    }

    fn count(&mut self, id: &str, start: Option<String>, right: Right, points: u32) {
        if let Some(by) = self.counted(id, start, right) {
            *self.against.entry(by).or_default() += points;
        }
    }

    fn enough(&self, id: &str, start: Option<String>, right: Right) -> bool {
        self.counted(id, start, right)
            .and_then(|by| self.against.get(&by))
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
            let has = sound.wishes().has(number, wish);
            let may = self.may(id, start.as_ref(), right, has);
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

    /// Whether the app may, if the person need not be asked; `has` says that this stream
    /// was let already.
    fn may(&self, id: &str, start: Option<&String>, right: Right, has: bool) -> Option<bool> {
        let stopped = self.stopped.get(&(id.to_owned(), right));
        decided(
            self.answers.of(id, right),
            stopped.map(|at| self.now.saturating_sub(*at)),
            has,
            self.enough(id, start.cloned(), right),
        )
    }

    /// The person stopped it for now: what has it ends. It is no no for ever: if the app
    /// wants to again, they are asked, whatever they had said.
    pub fn stop(&mut self, now: Duration, sound: &mut Sound, id: &str, right: Right) {
        self.now = now;
        info!("{}: {id}: stopped", right.name());
        // Even without a stream now: one may come back, or nobody hears PipeWire.
        self.stopped.insert((id.to_owned(), right), now);
        self.against.remove(&(id.to_owned(), right));
        self.answer_streams(sound, id, right, false);
    }

    /// The person opens the app: what they had said holds again. Not for another window of
    /// one that runs.
    pub fn opened(&mut self, id: &str) {
        if self.answers.start(id).is_none() {
            self.stopped.retain(|(app, _), _| app != id);
        }
    }

    /// Streams let before a stop that did not reach them: heard of late, they wait for an
    /// answer, and go on meanwhile. They end.
    fn end_stopped(&mut self, sound: &mut Sound) {
        for (&number, stream) in &mut self.streams {
            let about = (stream.app.clone(), stream.wish.right);
            if stream.waits
                && self.stopped.contains_key(&about)
                && sound.wishes().has(number, &stream.wish)
            {
                stream.waits = false;
                sound.answer_wish(number, &stream.wish, false);
            }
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
            Some(answer) => {
                let stopped = self.stopped.contains_key(&(id.to_owned(), right));
                let silent = stopped && self.enough(id, self.answers.start(id), right);
                Some(answer.allows() && !silent)
            }
            None => self
                .enough(id, self.answers.start(id), right)
                .then_some(false),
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
        self.stopped.remove(&(id.to_owned(), right));
        if answer.allows() {
            self.allowed.push((id.to_owned(), right));
            // What the app had against it is forgiven.
            let its = self.streams.values().filter(|s| s.app == id);
            let starts = its.filter_map(|s| s.start.clone());
            for start in starts.chain(self.answers.start(id)).chain([id.to_owned()]) {
                self.against.remove(&(start, right));
            }
        }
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
                self.count(&id, start, right, NOT_NOW);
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
    fn a_stopped_app_gets_no_new_questions_by_starting_itself_anew() {
        let camera = Right::Camera;
        let start = |n: u32| Some(format!("start{n}"));
        let mut questions = Questions::new();
        // Never answered: each start, which is the person's, has its own.
        questions.count("brave", start(1), camera, ENOUGH);
        assert!(questions.enough("brave", start(1), camera));
        assert!(!questions.enough("brave", start(2), camera));
        // Stopped: all its starts together, and only for what was stopped.
        let stopped = ("brave".to_owned(), camera);
        questions.stopped.insert(stopped, Duration::ZERO);
        for n in 3..6 {
            assert!(!questions.enough("brave", start(n), camera));
            questions.count("brave", start(n), camera, NOT_NOW);
        }
        assert!(questions.enough("brave", start(7), camera));
        assert!(!questions.enough("brave", start(7), Right::Microphone));
        // The person opens it: it does not run, so it starts.
        questions.opened("brave");
        assert!(!questions.enough("brave", start(8), camera));
    }

    #[test]
    fn what_was_stopped_is_asked_about_whatever_was_said() {
        let ago = |secs| Some(Duration::from_secs(secs));
        for said in [Some(Answer::Allow), Some(Answer::Once)] {
            assert_eq!(decided(said, None, false, false), Some(true));
            // By itself right after, then a question, and none once it was enough.
            assert_eq!(decided(said, ago(4), false, false), Some(false));
            assert_eq!(decided(said, ago(5), false, false), None);
            assert_eq!(decided(said, ago(5), false, true), Some(false));
            // It was let, and the stop did not reach it: it ends, and is not asked about
            // while it goes on.
            assert_eq!(decided(said, ago(60), true, false), Some(false));
        }
        assert_eq!(decided(None, None, false, false), None);
        assert_eq!(decided(None, None, false, true), Some(false));
        let deny = Some(Answer::Deny);
        assert_eq!(decided(deny, None, false, false), Some(false));
        assert_eq!(decided(deny, ago(60), false, false), Some(false));
    }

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
}

//! An app wants to hear the microphone, and the person is asked (ADR 0039
//! §4). WirePlumber says which stream wants to (`sound::wishes`) and lets it
//! hear silence until the answer; `beize-appsd` keeps the answers, which are
//! read here from its files, so an app that may already waits for nothing.
//!
//! One question at a time, for an app and not for a stream: its answer is for
//! all that wait. It goes when nobody waits any more, and while the screen is
//! locked: a click meant for something else is not to answer it. Escape is "not
//! now": what waits ends, and the next time the app wants to it asks again –
//! but an app that wears the person down with it, only once it was opened anew
//! or they let it in the dock's menu.

use std::collections::{BTreeMap, HashMap};
use std::os::fd::BorrowedFd;
use std::path::PathBuf;

use beize_app_client::{self as client, Answer};
use beize_systemd::polkit;
use beize_ui::dialog::{self, Badge, Dialog, Symbol};
use beize_ui::{App, AppIcon, Appearance, Events, IconFiles, Overlay, WindowId};
use tracing::{info, warn};

use crate::answers::Answers;
use crate::apps;
use crate::sound::{Open, Sound, Wish};

const IMAGE: &str = "/usr/share/beize/images/microphone.png";
/// How much of its square the microphone takes, in points.
const IMAGE_WIDE: u32 = 36;
/// An app is not asked about any more in this start once it has so much
/// against it: three times "not now", or six questions it took back itself.
const ENOUGH: u32 = 6;
const NOT_NOW: u32 = 2;
const TAKEN_BACK: u32 = 1;

const ANSWERS: [(&str, Answer); 3] = [
    ("Allow", Answer::Allow),
    ("Allow Once", Answer::Once),
    ("Don\u{2019}t Allow", Answer::Deny),
];

struct Stream {
    wish: Wish,
    app: String,
    /// Which start of the app it is of.
    start: Option<String>,
    /// The person has not answered.
    waits: bool,
}

struct Asking {
    app: String,
    start: Option<String>,
    window: WindowId,
    dialog: Dialog,
    redraw: bool,
}

pub struct Questions {
    answers: Answers,
    /// By PipeWire's number.
    streams: BTreeMap<u32, Stream>,
    asking: Option<Asking>,
    /// What each start of an app has against it (`ENOUGH`).
    against: HashMap<String, u32>,
}

impl Questions {
    pub fn new() -> Questions {
        Questions {
            answers: Answers::new(),
            streams: BTreeMap::new(),
            asking: None,
            against: HashMap::new(),
        }
    }

    /// Ready when an answer could not be kept (`take_lost`).
    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.answers.fd()
    }

    pub fn installed(&self, apps: &[String]) {
        self.answers.installed(apps);
    }

    /// The apps whose answer holds only until the person signs out.
    pub fn take_lost(&mut self) -> Vec<String> {
        self.answers.take_lost()
    }

    pub fn window(&self) -> Option<WindowId> {
        self.asking.as_ref().map(|a| a.window)
    }

    /// One turn: what wants to record now, and what the person did.
    pub fn handle(
        &mut self,
        app: &mut App,
        sound: &mut Sound,
        installed: impl FnOnce() -> Vec<String>,
        events: Option<Events>,
        names: &mut dyn FnMut(&str) -> apps::App,
    ) {
        if let Some(open) = sound.take_wishes() {
            self.wishes(&open, sound, installed);
        }
        if let Some(events) = events {
            self.input(app, sound, &events);
        }
        if let Some(asking) = &self.asking {
            if !self.waits(&asking.app, asking.start.as_deref()) {
                info!("microphone: {} waits no more", asking.app);
                let start = asking.start.clone();
                self.count(start, TAKEN_BACK);
                self.close(app);
            } else if app.locked() {
                info!("microphone: {} is asked about once unlocked", asking.app);
                self.close(app);
            }
        }
        if self.asking.is_none()
            && !app.locked()
            && let Some(waits) = self.streams.values().find(|s| s.waits)
        {
            let (id, start) = (waits.app.clone(), waits.start.clone());
            if let Err(e) = self.ask(app, &id, start, names) {
                // It ends, and asks the next time.
                warn!("microphone: asking for {id}: {e}");
                self.answer_streams(sound, &id, false);
            }
        }
    }

    fn waits(&self, id: &str, start: Option<&str>) -> bool {
        self.streams
            .values()
            .any(|s| s.waits && s.app == id && s.start.as_deref() == start)
    }

    fn count(&mut self, start: Option<String>, points: u32) {
        if let Some(start) = start {
            *self.against.entry(start).or_default() += points;
        }
    }

    fn enough(&self, start: Option<&str>) -> bool {
        start
            .and_then(|start| self.against.get(start))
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
            // Its server's unit, which only root makes, says which app it is.
            let unit = polkit::unit(wish.pid);
            let id = installed.iter().find(|id| {
                let server = format!("{}.service", client::sound_unit(id, self.answers.uid()));
                unit.as_ref() == Some(&server)
            });
            let Some(id) = id else {
                warn!("microphone: {unit:?} is no app's sound");
                sound.answer_wish(number, wish.serial, false);
                continue;
            };
            let start = self.answers.start(id);
            let may = match self.answers.of(id) {
                Some(answer) => Some(answer.allows()),
                None => self.enough(start.as_deref()).then_some(false),
            };
            info!("microphone: {id} wants to hear it: {may:?}");
            if let Some(may) = may {
                sound.answer_wish(number, wish.serial, may);
            }
            let stream = Stream {
                wish: wish.clone(),
                app: id.clone(),
                start,
                waits: may.is_none(),
            };
            self.streams.insert(number, stream);
        }
    }

    /// Whether the app may hear it, for the dock's menu; none where the person
    /// was never asked.
    pub fn hears(&self, id: &str) -> Option<bool> {
        match self.answers.of(id) {
            Some(answer) => Some(answer.allows()),
            None => self
                .enough(self.answers.start(id).as_deref())
                .then_some(false),
        }
    }

    /// The person says in the dock's menu whether the app may: at once for all
    /// of it that records or wants to, and from then on.
    pub fn set(&mut self, sound: &mut Sound, id: &str, may: bool) {
        let answer = if may { Answer::Allow } else { Answer::Deny };
        self.answered(sound, id, answer, None);
    }

    fn answered(&mut self, sound: &mut Sound, id: &str, answer: Answer, start: Option<&str>) {
        info!("microphone: {id}: {}", answer.name());
        // Another start of the app is none of this "once": it asks anew.
        let once = answer == Answer::Once;
        for (&number, stream) in self.streams.iter_mut() {
            if stream.app == id && (!once || stream.start.as_deref() == start) {
                stream.waits = false;
                sound.answer_wish(number, stream.wish.serial, answer.allows());
            }
        }
        if !once || start.is_some() {
            self.answers.say(id, answer, start.unwrap_or(""));
        }
    }

    fn answer_streams(&mut self, sound: &mut Sound, id: &str, allow: bool) {
        for (&number, stream) in self.streams.iter_mut().filter(|(_, s)| s.app == id) {
            stream.waits = false;
            sound.answer_wish(number, stream.wish.serial, allow);
        }
    }

    fn ask(
        &mut self,
        app: &mut App,
        id: &str,
        start: Option<String>,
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
        let dialog = Dialog::choice(
            name,
            format!("{name} wants to use your microphone."),
            ANSWERS.map(|(label, _)| label.to_owned()),
        )
        .with_small(format!("\u{201c}Once\u{201d} ends when you close {name}."))
        .with_symbol(Symbol {
            image: IconFiles::one(PathBuf::from(IMAGE)),
            wide: IMAGE_WIDE,
            badge,
        });
        let overlay = Overlay {
            namespace: "question",
            size: dialog.size(app.text()),
            keyboard: true,
            right: None,
        };
        let window = app.overlay(&overlay).map_err(|e| e.to_string())?;
        app.mark_dialog(window);
        info!("microphone: asking for {id}");
        self.asking = Some(Asking {
            app: id.to_owned(),
            start,
            window,
            dialog,
            redraw: false,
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
        let (id, start) = (asking.app.clone(), asking.start.clone());
        self.close(app);
        match answer {
            Some(answer) => self.answered(sound, &id, answer, start.as_deref()),
            None => {
                info!("microphone: {id}: not now");
                self.answer_streams(sound, &id, false);
                self.count(start, NOT_NOW);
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

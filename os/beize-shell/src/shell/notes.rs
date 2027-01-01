//! The shell's notifications, as one turn handles them (ADR 0040): what the
//! apps send (`beize_systemd::notify`), those on the screen for a moment at
//! the top right, below the clock, and the list the clock opens. How they
//! look: `notifications`.
//!
//! One window holds those on the screen; it is there only as long as one is.
//! Each comes, makes room and goes by itself. The time of each runs from its
//! first frame on the screen.
//!
//! Locked, none shows and its time stands still; the lock screen says from
//! which apps some came.
//!
//! The journal: which app, never the title or the text.

use beize_app_client::Right;
use beize_systemd::notify::{News, Notice, REPLY, Reason, Server};
use beize_ui::DOUBLE_CLICK;
use beize_ui::field::{Edit, Field};
use beize_ui::input::Key;
use beize_varlink::retry::Retry;

use super::*;
use crate::notifications::{
    self as cards, Icon, Id, List, Note, Own, Shows, Stack, Waiting, Words,
};
use crate::paste::Paste;
use crate::sheet::{Hit, Sheet, Touched};

/// How long one stays, and as fast as they come, go and make room (ADR 0032).
const STAYS: std::time::Duration = std::time::Duration::from_secs(5);
const COMES: f64 = 0.2;
const GOES: f64 = 0.15;
const MOVES: f64 = 0.25;
/// The list below the clock opens, and scrolls: as the lock screen's.
const OPENS: f64 = 0.35;
const SCROLLS: f64 = 0.3;
/// Let go by the fingers, it goes on for as far as it went in this long, in
/// seconds, slower and slower; and comes back this fast where it cannot.
const RUNS_OUT: f64 = 0.2;
const COMES_BACK: f64 = 0.4;
/// The fingers' speed is that of about so long; after this it has stopped.
const LATELY: f64 = 0.04;
const RESTED: std::time::Duration = std::time::Duration::from_millis(60);
/// As one comes, it lands from this far above.
const RISE: f32 = 8.0;
/// "Beize was updated" waits until the desktop has come: nothing slides in
/// while the background behind it still moves.
const SETTLED: std::time::Duration = std::time::Duration::from_secs(2);
/// On the screen at once, each of another app.
const AT_ONCE: usize = 3;
/// Their window: room for as many of the highest, one with its buttons, below
/// the level's display.
const SIZE: (u32, u32) = ((cards::OUT + cards::WIDTH) as u32, 560);

struct Banner {
    note: Note,
    words: Words,
    y: Motion,
    shows: Motion,
    /// How far its buttons are open: under the pointer.
    opens: Motion,
    /// The window's frames when it came, and until when it stays, once it was
    /// seen.
    came: u32,
    until: Option<std::time::Duration>,
    goes: bool,
}

impl Banner {
    /// Its card, and all of it with its buttons, as it is at `now`.
    fn rects(&mut self, now: std::time::Duration) -> (Rect, Rect) {
        let shows = self.shows.at(now) as f32;
        let card = Rect {
            x: cards::OUT,
            y: self.y.at(now) as f32 - (1.0 - shows) * RISE,
            w: cards::WIDTH,
            h: self.words.height,
        };
        let opens = self.opens.at(now) as f32;
        let whole = Rect {
            h: card.h + cards::BUTTONS * opens,
            ..card
        };
        (card, whole)
    }
}

/// What of a banner is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Cross,
    Button(usize),
    Field,
    Card,
}

/// An answer that is typed into a notification, in the list or on the screen.
struct Reply {
    id: Id,
    field: Field,
    listed: bool,
    paste: Option<Paste>,
}

/// A press an app is to hear of, once the token to raise its window is made.
struct Pressed {
    id: u32,
    app: Option<String>,
    key: String,
    asked: bool,
}

/// Two fingers on the touchpad that scroll the list: where to, in points, and
/// how fast, per second.
struct Fingers {
    at: f64,
    speed: f64,
    when: std::time::Duration,
}

impl Fingers {
    fn go(&mut self, by: f64, now: std::time::Duration) {
        let took = now.saturating_sub(self.when).as_secs_f64().max(1e-3);
        let new = 1.0 - (-took / LATELY).exp();
        self.speed += (by / took - self.speed) * new;
        self.at += by;
        self.when = now;
    }

    /// As they leave it.
    fn speed(&self, now: std::time::Duration) -> f64 {
        if now.saturating_sub(self.when) < RESTED {
            self.speed
        } else {
            0.0
        }
    }
}

/// The spring that takes a list at `speed` over the `far` left to its rest: it
/// slows down evenly and does not go past it (critically damped, that is
/// `omega` = speed / way).
fn runs(speed: f64, far: f64) -> f64 {
    let fastest = std::f64::consts::TAU / COMES_BACK;
    let omega = if speed * far > 0.0 {
        (speed / far).clamp(1.0 / RUNS_OUT, fastest)
    } else {
        fastest
    };
    std::f64::consts::TAU / omega
}

pub(super) struct Notes {
    server: Option<Server>,
    retry: Retry,
    /// The number the server gave last, for the next one.
    last: u32,
    list: List,
    /// Do Not Disturb: nothing comes on the screen.
    pub(super) quiet: bool,
    window: Option<WindowId>,
    banners: Vec<Banner>,
    /// Lower while the level shows (`hud`).
    top: f32,
    pointer: Option<(f64, f64)>,
    held: Option<(Id, Part)>,
    redraw: bool,
    places: String,
    pressed: Vec<Pressed>,
    reply: Option<Reply>,
    /// Those on the screen have the keyboard: one is answered.
    keyboard: bool,
    /// Beize's own that stay, gone from the screen while something is open in
    /// their place: they come back after it.
    back: Vec<Id>,
    /// Come while the screen is locked, and what the lock screen says of it.
    behind: Vec<Id>,
    lock_notes: String,
    /// The update that waits; the one that did not start, once said.
    waiting: Waiting,
    fell_back: Option<String>,
    /// The version this computer was updated to, until that is said.
    updated: Option<String>,
    /// The list below the clock while it is open: which of its stacks have
    /// no cover, since when, and which is to have none as it opens.
    sheet: Option<Sheet>,
    opened: Vec<Stack>,
    opened_at: std::time::Duration,
    opens: Option<Stack>,
    /// How far it is scrolled, in points, and the fingers that do; of a
    /// wheel, less than a notch.
    scrolled: Motion,
    fingers: Option<Fingers>,
    notch: f64,
    over: Option<Hit>,
    sheet_held: Option<Hit>,
    sheet_places: String,
    /// How far it has opened.
    comes: Motion,
}

impl Notes {
    pub(super) fn new() -> Notes {
        Notes {
            server: None,
            retry: Retry::new(),
            last: 0,
            list: List::default(),
            quiet: false,
            window: None,
            banners: Vec::new(),
            top: cards::GAP,
            pointer: None,
            held: None,
            redraw: false,
            places: String::new(),
            pressed: Vec::new(),
            reply: None,
            keyboard: false,
            back: Vec::new(),
            behind: Vec::new(),
            lock_notes: String::new(),
            waiting: Waiting::default(),
            fell_back: None,
            updated: updates::updated(),
            sheet: None,
            opened: Vec::new(),
            opened_at: std::time::Duration::ZERO,
            opens: None,
            scrolled: Motion::new(0.0, 0.4),
            fingers: None,
            notch: 0.0,
            over: None,
            sheet_held: None,
            sheet_places: String::new(),
            comes: Motion::new(1.0, 0.004),
        }
    }

    pub(super) fn appearance_changed(&mut self) {
        self.redraw = true;
    }

    pub(super) fn window(&self) -> Option<WindowId> {
        self.window
    }

    pub(super) fn fds(&self) -> Vec<(BorrowedFd<'_>, bool)> {
        let paste = self.reply.iter().filter_map(|r| r.paste.as_ref());
        let paste = paste.map(|paste| (paste.fd(), false));
        self.server
            .iter()
            .flat_map(Server::fds)
            .chain(paste)
            .collect()
    }

    /// When it must be looked at even if nothing arrives.
    pub(super) fn timeout(&self, now: std::time::Duration) -> Option<std::time::Duration> {
        let bus = match &self.server {
            Some(server) => server.timeout(),
            None => self.retry.timeout(),
        };
        let updated = self.updated.as_ref();
        let updated = updated.map(|_| SETTLED.saturating_sub(now));
        bus.into_iter()
            .chain(self.next_goes(now))
            .chain(updated)
            .min()
    }

    /// How long until the next on the screen has been there long enough.
    fn next_goes(&self, now: std::time::Duration) -> Option<std::time::Duration> {
        let banners = self.banners.iter().filter_map(|b| b.until);
        banners.min().map(|until| until.saturating_sub(now))
    }

    /// What the apps sent, if `ready` or due (as `Media::handle`).
    fn news(&mut self, ready: bool) -> Vec<News> {
        let Some(server) = &mut self.server else {
            if self.retry.due() {
                match Server::new(self.last) {
                    Ok(server) => {
                        self.server = Some(server);
                        self.retry.began();
                    }
                    Err(e) => warn!("notifications: {e}{}", self.retry.failed()),
                }
            }
            return Vec::new();
        };
        if !ready && !server.timeout().is_some_and(|t| t.is_zero()) {
            return Vec::new();
        }
        let news = server.process();
        self.last = server.last();
        news.unwrap_or_else(|e| {
            match self.retry.ended(true) {
                Ok(()) => warn!("notifications: {e}; asked again"),
                Err(pause) => warn!("notifications: {e}{pause}"),
            }
            self.server = None;
            Vec::new()
        })
    }

    /// `id` is gone: its app hears why.
    fn closed(&mut self, id: Id, why: Reason) {
        if let (Id::App(id), Some(server)) = (id, &mut self.server) {
            server.closed(id, why);
        }
    }

    /// The banner that is answered.
    fn answered(&self) -> Option<Id> {
        let reply = self.reply.as_ref().filter(|r| !r.listed);
        reply.map(|r| r.id)
    }

    /// The banner under the pointer, and what of it.
    fn under(&mut self, now: std::time::Duration) -> Option<(Id, Part)> {
        let at = self.pointer?;
        let answered = self.answered();
        let banners = self.banners.iter_mut().filter(|b| !b.goes);
        for banner in banners {
            let (card, whole) = banner.rects(now);
            if button::holds(cards::cross(card, false), at) {
                return Some((banner.note.id, Part::Cross));
            }
            if !button::holds(whole, at) {
                continue;
            }
            if answered == Some(banner.note.id) {
                let on = button::holds(cards::field_at(card), at);
                return Some((banner.note.id, if on { Part::Field } else { Part::Card }));
            }
            let labels = banner.note.notice.buttons.len();
            let on = cards::buttons(card, labels)
                .iter()
                .position(|r| banner.opens.target() > 0.0 && button::holds(*r, at));
            return Some((banner.note.id, on.map_or(Part::Card, Part::Button)));
        }
        None
    }

    /// What is open at `now` and what has been there long enough, with
    /// whether it is not to be kept: the time of each runs from its first
    /// frame, `frames` being those of the window so far, and not while the
    /// screen is `locked`.
    fn time_goes(
        &mut self,
        now: std::time::Duration,
        frames: u32,
        locked: bool,
        spring: Spring,
    ) -> Vec<(Id, bool)> {
        let over = self.under(now).map(|(id, _)| id);
        let answered = self.answered();
        let mut ended = Vec::new();
        for banner in self.banners.iter_mut().filter(|b| !b.goes) {
            // One that is answered stays as if under the pointer.
            let here = over == Some(banner.note.id) || answered == Some(banner.note.id);
            let open = if here && !banner.note.notice.buttons.is_empty() {
                1.0
            } else {
                0.0
            };
            if banner.opens.target() != open {
                banner.opens.to(open, spring, now);
                self.redraw = true;
            }
            // Behind the lock screen a frame comes now and then too.
            if locked {
                banner.until = None;
                continue;
            }
            let seen = frames > banner.came;
            if !banner.note.stays && seen && (banner.until.is_none() || here) {
                banner.until = Some(now + STAYS);
            }
            if banner.until.is_some_and(|until| now >= until) {
                ended.push((banner.note.id, banner.note.notice.transient));
            }
        }
        ended
    }

    /// Which one on the screen goes as `note` comes: of an app only one is
    /// there, and of more than `AT_ONCE` the oldest that may go makes room.
    fn gives_way(&self, note: &Note) -> Option<Id> {
        let answered = self.answered();
        let app = |other: &Note| {
            answered != Some(other.id)
                && matches!((note.id, other.id), (Id::App(_), Id::App(_)))
                && other.app == note.app
        };
        let mut here = self.banners.iter().filter(|b| !b.goes);
        if let Some(same) = here.clone().find(|b| app(&b.note)) {
            return Some(same.note.id);
        }
        if here.clone().count() < AT_ONCE {
            return None;
        }
        let may = |b: &&Banner| !b.note.stays && answered != Some(b.note.id);
        let oldest = here.clone().rev().find(may);
        oldest.or(here.next_back()).map(|b| b.note.id)
    }

    /// Where each belongs, the newest above.
    fn arrange(&mut self, now: std::time::Duration, spring: Spring) {
        let mut y = self.top;
        for banner in self.banners.iter_mut().filter(|b| !b.goes) {
            let to = f64::from(y);
            if banner.shows.target() == 0.0 {
                banner.y.jump(to);
            } else if banner.y.target() != to {
                banner.y.to(to, spring, now);
                self.redraw = true;
            }
            y += banner.words.height + cards::BUTTONS * banner.opens.target() as f32 + cards::GAP;
        }
    }
}

impl Shell {
    /// What the person said about the app could not be kept.
    pub(super) fn answer_lost(&mut self, app: String, right: Right) {
        self.note_about(app, |app, name, icon, at| {
            cards::answer_lost(app, right, name, icon, at)
        });
    }

    /// The app wanted to hear or film, and the person had said no.
    pub(super) fn was_refused(&mut self, app: String, right: Right) {
        self.note_about(app, |app, name, icon, at| {
            cards::was_refused(app, right, name, icon, at)
        });
    }

    /// The person allows it now: that it may not is no longer said.
    pub(super) fn is_allowed(&mut self, app: String, right: Right) {
        let known = names(&mut self.known, &app);
        let icon = Icon::of(Some(&app), known.icon);
        let id = cards::was_refused(app, right, &known.name, icon, 0).id;
        if self.notes.list.take(id).is_some() {
            info!("{}: that it is refused is no longer said", right.name());
            self.banner_goes(id);
            self.sheet_changed();
        }
    }

    /// The app wanted to read what was copied, and may not by itself.
    pub(super) fn paste_needs_keys(&mut self, app: String) {
        info!("{app} is told to paste with the keys");
        self.note_about(app, cards::paste_needs_keys);
    }

    fn note_about(&mut self, app: String, note: impl FnOnce(String, &str, Icon, u64) -> Note) {
        let known = names(&mut self.known, &app);
        let icon = Icon::of(Some(&app), known.icon);
        self.note(note(app, &known.name, icon, clock::seconds()));
    }

    /// What came, what the pointer does on those on the screen, and whose
    /// time is over.
    pub(super) fn notes_turn(&mut self, turn: &Turn) {
        let ready = turn.notes_at.iter().any(|at| turn.ready.contains(at));
        for news in self.notes.news(ready) {
            match news {
                News::Show { id, app, notice } => self.note_came(id, app, notice),
                News::Close(id) => {
                    self.notes.list.take(Id::App(id));
                    self.banner_goes(Id::App(id));
                    self.sheet_changed();
                }
                News::NoFirewall => self.note(Own::Firewall.note("", clock::seconds())),
                News::Full(app) => self.note_about(app, cards::full_memory),
                // Pressed, but its app is gone: started, or brought forward.
                News::Gone(id) => {
                    if let Some(at) = self.notes.pressed.iter().position(|p| p.id == id)
                        && let Some(app) = self.notes.pressed.swap_remove(at).app
                    {
                        self.bring(&app);
                    }
                }
            }
        }
        self.updates_noted();
        self.reply_turn(ready);
        if let Some(events) = &turn.notes {
            self.notes.redraw |= events.configured;
            for input in &events.input {
                self.banner_input(input);
            }
        }
        // In the place where the control center and the list open.
        let taken = self
            .open
            .is_some_and(|(o, _)| matches!(o, Open::ControlCenter | Open::Notifications));
        if !taken {
            for id in std::mem::take(&mut self.notes.back) {
                let note = self.notes.list.of(&[id]).next().cloned();
                if let Some(note) = note {
                    self.banner(note);
                }
            }
        }
        if taken && self.notes.window.is_some() {
            let stay = self
                .notes
                .banners
                .iter()
                .filter(|b| b.note.stays && !b.goes);
            self.notes.back.extend(stay.map(|b| b.note.id));
            if let Some(window) = self.notes.window.take() {
                self.app.mark_fades(window, false);
                self.app.close(window);
            }
            self.notes.banners.clear();
            self.notes.pointer = None;
            self.notes.reply.take_if(|r| !r.listed);
        }
        self.banners_move();
        self.lock_notes();
    }

    /// The lock screen shows from which apps something came behind it.
    fn lock_notes(&mut self) {
        if !self.app.locked() {
            let behind = std::mem::take(&mut self.notes.behind);
            if let Some(app) = self.app.take_lock_note_opened() {
                self.behind_opens(&app, &behind);
            }
        }
        let behind = self.notes.list.of(&self.notes.behind);
        let came = cards::lock_notes(behind.map(Note::lock_name));
        if came != self.notes.lock_notes {
            self.app.set_lock_notes(&came);
            self.notes.lock_notes = came;
        }
    }

    /// Unlocked for what came from `app` (`Note::lock_name`), one of those
    /// `behind` the lock screen: one that means something to its app opens as
    /// if pressed. Several, and what would go unread by that, show in the list.
    fn behind_opens(&mut self, app: &str, behind: &[Id]) {
        let of_it = self.notes.list.of(behind);
        let of_it = of_it.filter(|note| note.lock_name() == app);
        let of_it: Vec<&Note> = of_it.collect();
        info!("unlocked for {} from {app}", of_it.len());
        match of_it[..] {
            // Forgotten by a shell that started anew meanwhile.
            [] if !matches!(app, "beize" | "-") => self.bring(app),
            [
                Note {
                    id: id @ Id::App(_),
                    notice,
                    ..
                },
            ] if notice.opens => {
                let id = *id;
                self.banner_goes(id);
                self.press(id, None, self.bar);
            }
            _ => {
                self.notes.opens = of_it.first().and_then(|newest| newest.stack());
                self.open_next(self.buttons.clock_opens());
            }
        }
    }

    /// An update that waits for days, one that runs now, and one that did not
    /// start.
    fn updates_noted(&mut self) {
        let now = clock::seconds();
        if self.since.elapsed() >= SETTLED
            && let Some(version) = self.notes.updated.take()
        {
            self.note(Own::Updated.note(&version, now));
        }
        let status = self.updates.status();
        let waits = self.notes.waiting.due(status.ready.as_deref(), now);
        let fell_back = status.fell_back.clone();
        let new = fell_back != self.notes.fell_back;
        if let Some(version) = waits {
            self.note(Own::Update.note(&version, now));
        }
        if new {
            self.notes.fell_back.clone_from(&fell_back);
            match fell_back {
                Some(version) => self.note(Own::FellBack.note(&version, now)),
                // Read in About Beize.
                None => {
                    self.notes.list.take(Id::Own(Own::FellBack));
                    self.banner_goes(Id::Own(Own::FellBack));
                    self.sheet_changed();
                }
            }
        }
    }

    /// The pointer's place and the time decide what is open and what stays.
    fn banners_move(&mut self) {
        if self.notes.banners.is_empty() {
            return;
        }
        let now = self.since.elapsed();
        let top = if self.hud.is_some() {
            cards::GAP + control_center::Hud::size().1 as f32
        } else {
            cards::GAP
        };
        self.notes.top = top;
        let frames = self.notes.window.map_or(0, |id| self.app.frames(id).1);
        let spring = Spring::new(MOVES * self.slower, 0.0);
        let ended = self.notes.time_goes(now, frames, self.app.locked(), spring);
        for (id, transient) in ended {
            self.banner_goes(id);
            if transient {
                self.notes.list.take(id);
                self.notes.closed(id, Reason::Expired);
            }
        }
        self.notes.arrange(now, spring);
        // Those faded out leave, the window with the last.
        self.notes.banners.retain_mut(|b| {
            b.shows.at(now);
            !b.goes || b.shows.moving()
        });
        if self.notes.banners.is_empty()
            && let Some(window) = self.notes.window.take()
        {
            info!("no notification on the screen");
            self.app.mark_fades(window, false);
            self.app.close(window);
            self.notes.pointer = None;
            self.notes.places.clear();
        }
    }

    fn banner_goes(&mut self, id: Id) {
        let now = self.since.elapsed();
        let spring = Spring::new(GOES * self.slower, 0.0);
        let banners = self.notes.banners.iter_mut();
        for banner in banners.filter(|b| b.note.id == id && !b.goes) {
            banner.goes = true;
            banner.until = None;
            banner.shows.to(0.0, spring, now);
            self.notes.redraw = true;
        }
    }

    /// An app's notification: into the list, and on the screen unless it is
    /// quiet, a window fills it, or the list is open.
    fn note_came(&mut self, id: u32, app: Option<String>, notice: Notice) {
        let known = app.as_deref().map(|id| names(&mut self.known, id));
        let name = known.as_ref().map(|k| k.name.clone());
        let icon = Icon::of(app.as_deref(), known.and_then(|k| k.icon));
        self.note(Note {
            id: Id::App(id),
            app,
            // As on the lock screen.
            name: name.unwrap_or_else(|| "Another App".to_owned()),
            icon,
            quiet: false,
            notice,
            at: clock::seconds(),
            stays: false,
        });
    }

    pub(super) fn note(&mut self, mut note: Note) {
        note.quiet = self.notes.quiet;
        let fills = self.app.menu_bar_covered();
        let taken = self
            .open
            .is_some_and(|(o, _)| matches!(o, Open::ControlCenter | Open::Notifications));
        let why = match (self.notes.quiet, fills, taken) {
            (true, ..) => Some("do not disturb"),
            (_, true, _) => Some("a window fills the screen"),
            (.., true) => Some("in its place something is open"),
            _ => None,
        };
        let from = match note.id {
            Id::App(id) => format!("{id} from {}", note.app.as_deref().unwrap_or("no app")),
            Id::Own(own) => format!("{own:?} from Beize"),
        };
        match why {
            None => info!("notification {from}: shown"),
            Some(why) => info!("notification {from}: listed, {why}"),
        }
        if note.stays && taken && !self.notes.quiet && !fills {
            self.notes.back.push(note.id);
        }
        for gone in self.notes.list.add(note.clone()) {
            self.banner_goes(gone);
            self.notes.closed(gone, Reason::Expired);
        }
        if self.app.locked() && !self.notes.quiet {
            // Each once, however often it is sent anew, and none that is gone.
            let list = &self.notes.list;
            let behind = &mut self.notes.behind;
            behind.retain(|id| *id != note.id && list.of(&[*id]).next().is_some());
            behind.push(note.id);
        }
        if why.is_none() {
            self.banner(note);
        }
        self.sheet_changed();
    }

    fn banner(&mut self, note: Note) {
        let now = self.since.elapsed();
        if self.notes.window.is_none() {
            let overlay = Overlay {
                namespace: "notifications",
                size: SIZE,
                keyboard: false,
                at: Place::BelowPanels(bar::MARGIN as u32),
            };
            match self.app.overlay(&overlay) {
                Ok(id) => {
                    self.app.set_input(id, Some(&[]));
                    self.notes.window = Some(id);
                }
                Err(e) => {
                    warn!("a notification: {e}");
                    return;
                }
            }
        }
        let came = self.notes.window.map_or(0, |id| self.app.frames(id).1);
        let words = cards::words(self.app.text(), &note, Some(clock::seconds()));
        self.notes.redraw = true;
        // The same one again: in its place, its time anew.
        let here = self.notes.banners.iter_mut();
        if let Some(banner) = here.into_iter().find(|b| b.note.id == note.id && !b.goes) {
            (banner.words, banner.came, banner.until) = (words, came, None);
            banner.note = note;
            return;
        }
        if let Some(id) = self.notes.gives_way(&note) {
            self.banner_goes(id);
        }
        let mut shows = Motion::new(0.0, 0.002);
        let banner = Banner {
            note,
            words,
            y: Motion::new(0.0, 0.1),
            shows,
            opens: Motion::new(0.0, 0.002),
            came,
            until: None,
            goes: false,
        };
        self.notes.banners.insert(0, banner);
        self.notes
            .arrange(now, Spring::new(MOVES * self.slower, 0.0));
        shows.to(1.0, Spring::new(COMES * self.slower, 0.0), now);
        self.notes.banners[0].shows = shows;
    }

    fn banner_input(&mut self, input: &Input) {
        let pointer = match input {
            Input::Pointer(pointer) => pointer,
            Input::Key(key) => {
                self.reply_key(key);
                return;
            }
            Input::Focus(on) => {
                self.notes.keyboard = *on;
                self.notes.redraw = true;
                // What was typed stays for another press on it.
                if !on
                    && self
                        .notes
                        .reply
                        .as_ref()
                        .is_some_and(|r| r.field.is_empty())
                {
                    self.reply_ends();
                }
                return;
            }
        };
        let now = self.since.elapsed();
        match *pointer {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                self.notes.pointer = Some((x, y));
                self.notes.redraw = true;
            }
            Pointer::Leave => {
                self.notes.pointer = None;
                self.notes.held = None;
                self.notes.redraw = true;
            }
            Pointer::Button {
                button: Button::Left,
                pressed: true,
            } => {
                self.notes.held = self.notes.under(now);
                self.notes.redraw = true;
            }
            Pointer::Button {
                button: Button::Left,
                pressed: false,
            } => {
                let held = self.notes.held.take();
                self.notes.redraw = true;
                let Some((id, part)) = held.filter(|h| self.notes.under(now) == Some(*h)) else {
                    return;
                };
                let window = self.notes.window;
                match part {
                    Part::Field => return,
                    Part::Button(i) if self.asks_reply(id, i) => {
                        self.reply_begins(id, false);
                        return;
                    }
                    _ => self.banner_goes(id),
                }
                match (part, window) {
                    (Part::Cross | Part::Field, _) | (_, None) => self.dismiss(&[id]),
                    (Part::Button(i), Some(window)) => self.press(id, Some(i), window),
                    (Part::Card, Some(window)) => self.press(id, None, window),
                }
            }
            _ => {}
        }
    }

    /// Taken away unread.
    fn dismiss(&mut self, ids: &[Id]) {
        for &id in ids {
            info!("notification dismissed");
            self.notes.list.take(id);
            self.banner_goes(id);
            self.notes.closed(id, Reason::Dismissed);
        }
        self.sheet_changed();
    }

    /// Whether the button `i` of `id` asks for an answer.
    fn asks_reply(&self, id: Id, i: usize) -> bool {
        let note = self.notes.list.of(&[id]).next();
        note.and_then(|note| note.notice.buttons.get(i))
            .is_some_and(|(key, _)| key == REPLY)
    }

    /// An answer is typed into `id`, in the list or on the screen.
    fn reply_begins(&mut self, id: Id, listed: bool) {
        let Some(note) = self.notes.list.of(&[id]).next() else {
            return;
        };
        let says = match note.notice.reply.as_str() {
            "" => "Reply",
            says => says,
        };
        let field = Field::plain(says);
        // Another of the same may come meanwhile: no cover goes over it.
        let stack = note.stack().filter(|s| !self.notes.opened.contains(s));
        self.notes.reply = Some(Reply {
            id,
            field,
            listed,
            paste: None,
        });
        info!("notification: an answer begins");
        if listed {
            self.notes.opened.extend(stack);
            self.sheet_buttons(Some(id));
            if let Some(sheet) = &mut self.notes.sheet {
                sheet.typing = true;
            }
            self.notes.sheet_places.clear();
            self.redraw_open = true;
        } else if let Some(window) = self.notes.window {
            self.app.take_keyboard(window, true);
            self.notes.redraw = true;
        }
    }

    /// No answer is typed any more: sent, or let be.
    fn reply_ends(&mut self) {
        let Some(reply) = self.notes.reply.take() else {
            return;
        };
        if !reply.listed {
            if let Some(window) = self.notes.window {
                self.app.take_keyboard(window, false);
            }
            self.notes.redraw = true;
            return;
        }
        if let Some(sheet) = &mut self.notes.sheet {
            sheet.typing = false;
        }
        self.notes.sheet_places.clear();
        self.sheet_buttons(None);
        self.redraw_open = true;
    }

    /// What was pasted into an answer; and one whose notification is gone ends.
    fn reply_turn(&mut self, ready: bool) {
        let Some(reply) = &mut self.notes.reply else {
            return;
        };
        if ready && let Some(pasted) = reply.paste.as_mut().and_then(Paste::receive) {
            reply.paste = None;
            reply.field.paste(&pasted);
            self.notes.redraw = true;
            self.redraw_open |= reply.listed;
        }
        let id = reply.id;
        if self.notes.list.of(&[id]).next().is_none() {
            self.reply_ends();
        }
    }

    /// A key into the answer; false if none is typed.
    fn reply_key(&mut self, key: &Key) -> bool {
        use beize_ui::Keysym;
        let Some(reply) = &mut self.notes.reply else {
            return false;
        };
        match key.sym {
            _ if key.state == KeyState::Released => {}
            Keysym::Escape => self.reply_ends(),
            Keysym::Return | Keysym::KP_Enter if key.state == KeyState::Pressed => {
                self.reply_goes();
            }
            _ => match reply.field.key(key) {
                Edit::None => {}
                Edit::Changed => {
                    self.notes.redraw = true;
                    self.redraw_open |= reply.listed;
                }
                Edit::Paste => reply.paste = Paste::ask(&mut self.app),
            },
        }
        true
    }

    /// The answer goes to its app, and the notification with it, as if
    /// pressed.
    fn reply_goes(&mut self) {
        let Some(reply) = &self.notes.reply else {
            return;
        };
        let (id, text) = (reply.id, reply.field.text().trim().to_owned());
        let Id::App(number) = id else {
            return;
        };
        if text.is_empty() {
            return;
        }
        self.reply_ends();
        self.banner_goes(id);
        let Some(note) = self.notes.list.take(id) else {
            return;
        };
        self.sheet_changed();
        info!("notification {number}: answered");
        self.notes.pressed.push(Pressed {
            id: number,
            app: note.app,
            key: REPLY.to_owned(),
            asked: false,
        });
        let told = match &mut self.notes.server {
            Some(server) => server.replied(number, &text),
            None => Ok(false),
        };
        self.told(number, told);
    }

    /// The button `i` of `id` pressed, or all of it, on `window`: the app
    /// hears it, with a token to raise its window. One that would not know
    /// what a click means is brought forward.
    fn press(&mut self, id: Id, i: Option<usize>, window: WindowId) {
        let Some(note) = self.notes.list.take(id) else {
            return;
        };
        self.sheet_changed();
        let key = i
            .and_then(|i| note.notice.buttons.get(i))
            .map(|(key, _)| key.clone());
        let number = match id {
            Id::App(number) => number,
            Id::Own(own) => {
                info!(
                    "notification {own:?}: {} pressed",
                    key.as_deref().unwrap_or("it")
                );
                match key.as_deref() {
                    Some(cards::RESTART) => self.confirm(Command::Power(Power::Restart), false),
                    None if matches!(
                        own,
                        Own::Memory(_) | Own::Answer(_) | Own::Refused(_) | Own::Paste(_)
                    ) =>
                    {
                        if let Some(app) = &note.app {
                            self.bring(app);
                        }
                    }
                    None if own != Own::Firewall => self.show_about(true),
                    _ => {}
                }
                return;
            }
        };
        let what = if key.is_some() { "a button" } else { "it" };
        info!("notification {number}: {what} pressed");
        let key = match key {
            Some(key) => key,
            None if note.notice.opens => "default".to_owned(),
            None => {
                self.notes.closed(id, Reason::Dismissed);
                if let Some(app) = &note.app {
                    self.bring(app);
                }
                return;
            }
        };
        let app = note.app.clone().unwrap_or_default();
        let asked = self.app.ask_activation_token(window, &app);
        self.notes.pressed.push(Pressed {
            id: number,
            app: note.app,
            key,
            asked,
        });
        if !asked {
            self.press_goes(number, None);
        }
    }

    /// A token was made for `app`: whether it was for a press on one of its
    /// notifications.
    pub(super) fn token_for_note(&mut self, app: &str, token: &str) -> bool {
        let of_it = |p: &&mut Pressed| p.asked && p.app.as_deref().unwrap_or("") == app;
        let Some(press) = self.notes.pressed.iter_mut().find(of_it) else {
            return false;
        };
        press.asked = false;
        let id = press.id;
        self.press_goes(id, Some(token.to_owned()));
        true
    }

    fn press_goes(&mut self, id: u32, token: Option<String>) {
        let Some(at) = self.notes.pressed.iter().position(|p| p.id == id) else {
            return;
        };
        let told = match &mut self.notes.server {
            Some(server) => server.pressed(id, &self.notes.pressed[at].key, token),
            None => Ok(false),
        };
        self.told(id, told);
    }

    /// Whether the app of `id`, one of those pressed, hears of it.
    fn told(&mut self, id: u32, told: Result<bool, String>) {
        let told = told.unwrap_or_else(|e| {
            warn!("notifications: {e}");
            false
        });
        // Its sender is not known any more, as after the bus went.
        if !told {
            let at = self.notes.pressed.iter().position(|p| p.id == id);
            if let Some(app) = at.and_then(|at| self.notes.pressed.remove(at).app) {
                self.bring(&app);
            }
            return;
        }
        // Kept for an app that is gone; the last few are enough.
        const KEPT: usize = 16;
        let over = self.notes.pressed.len().saturating_sub(KEPT);
        self.notes.pressed.drain(..over);
    }

    /// The app's windows to the front, or the app started.
    fn bring(&mut self, app: &str) {
        let windows: Vec<_> = self
            .app
            .desktop_windows()
            .into_iter()
            .filter(|w| w.app_id == app)
            .collect();
        match windows.first() {
            Some(window) => self.app.activate_desktop_window(window.id),
            None => beize_systemd::apps::start(app, None),
        }
    }

    pub(super) fn draw_notes(&mut self) -> Result<(), String> {
        let Some(window) = self.notes.window else {
            return Ok(());
        };
        if !self.notes.redraw || !self.app.ready(window) {
            return Ok(());
        }
        let now = self.since.elapsed();
        let appearance = self.appearance;
        let over = self.notes.under(now);
        let held = self.notes.held.filter(|h| over == Some(*h));
        let reply = self.notes.reply.as_ref().filter(|r| !r.listed);
        let mut scene = Scene::new();
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w: SIZE.0 as f32,
            h: SIZE.1 as f32,
        });
        let (mut shapes, mut input, mut places) = (Vec::new(), Vec::new(), Vec::new());
        let mut moving = false;
        // Those that go below the others.
        let banners = &mut self.notes.banners;
        let (goes, stays): (Vec<_>, Vec<_>) = banners.iter_mut().partition(|b| b.goes);
        for banner in goes.into_iter().chain(stays) {
            let (card, whole) = banner.rects(now);
            let shows = banner.shows.at(now) as f32;
            let opens = banner.opens.at(now) as f32;
            moving |= banner.shows.moving() || banner.opens.moving() || banner.y.moving();
            let id = banner.note.id;
            let here = over.is_some_and(|(o, _)| o == id);
            let mut shape = GlassShape::new(whole, tokens::RADIUS_SURFACE, true);
            shape.opacity = shows;
            shapes.push(shape);
            let start = scene.len();
            let how = Shows {
                held: match held {
                    Some((of, Part::Button(i))) if of == id => Some(i),
                    _ => None,
                },
                field: reply
                    .filter(|r| r.id == id)
                    .map(|r| (&r.field, self.notes.keyboard)),
                buttons: opens,
                cross: if here { 1.0 } else { 0.0 },
                cover: false,
            };
            let words = &mut banner.words;
            words.keep_up(self.app.text(), &banner.note, clock::seconds());
            let what = (&banner.note, &banner.words);
            cards::card(&mut scene, self.app.text(), what, card, how, appearance);
            scene.fade_since(start, shows);
            if banner.goes {
                continue;
            }
            input.push(whole);
            input.push(cards::cross(card, false));
            let middle =
                |r: Rect| format!("{},{}", (r.x + r.w / 2.0) as i32, (r.y + r.h / 2.0) as i32);
            let labels = match reply {
                Some(reply) if reply.id == id => 1,
                _ => banner.note.notice.buttons.len(),
            };
            let buttons = cards::buttons(card, labels).into_iter().map(middle);
            let buttons: Vec<String> = buttons.collect();
            places.push(format!(
                "{} {} {} [{}]",
                banner.note.app.as_deref().unwrap_or("-"),
                middle(card),
                middle(cards::cross(card, false)),
                buttons.join(" ")
            ));
        }
        self.app.set_glass(
            window,
            Some(Glass {
                shapes,
                density: Density::Dense,
                shadow: beize_ui::Shadow::Resting,
                smoke: None,
            }),
        );
        self.app.set_input(window, Some(&input));
        self.app.draw(window, &scene).map_err(|e| e.to_string())?;
        self.notes.redraw = moving;
        // Where to press, for the tests, once at rest.
        let places = places.join(" | ");
        if !moving && places != self.notes.places {
            info!("notifications in {}: {places}", SIZE.0);
            self.notes.places = places;
        }
        Ok(())
    }

    /// Do Not Disturb, on or off: off, what came meanwhile lies with its app's.
    pub(super) fn set_quiet(&mut self, quiet: bool) {
        info!("do not disturb {quiet}");
        self.notes.quiet = quiet;
        self.redraw_bar = true;
        if !quiet {
            self.notes.list.heard();
            self.notes.opened.retain(|stack| *stack != Stack::Quiet);
            self.sheet_changed();
        }
    }

    /// The clock opens the list, with every stack behind its cover but the one
    /// it opens for: as high as there is room.
    pub(super) fn sheet_opens(&mut self) -> (u32, u32) {
        self.notes.opened = self.notes.opens.clone().into_iter().collect();
        self.notes.scrolled.jump(0.0);
        self.notes.fingers = None;
        self.notes.notch = 0.0;
        (self.notes.over, self.notes.sheet_held) = (None, None);
        self.notes.sheet_places.clear();
        let (spring, now) = (Spring::new(OPENS * self.slower, 0.0), self.since.elapsed());
        self.notes.comes.jump(0.0);
        self.notes.comes.to(1.0, spring, now);
        // Laid out once the room is known (`sheet_fits`).
        if let Some(sheet) = &mut self.notes.sheet {
            sheet.closed();
        }
        self.notes.reply = None;
        ((cards::OUT + cards::WIDTH) as u32, Popup::ROOM)
    }

    /// The list laid out in `height`, the screen's room for it.
    fn sheet_fits(&mut self, height: u32) {
        let sheet = self.lay_sheet(height);
        let scrolled = self.notes.scrolled.target().min(sheet.scrolls());
        // The stack it opens for is seen.
        let stack = self.notes.opens.take();
        let to = stack.map_or(scrolled, |stack| sheet.shows(&stack));
        self.notes.scrolled.jump(to);
        self.notes.sheet = Some(sheet);
    }

    fn lay_sheet(&mut self, height: u32) -> Sheet {
        let text = self.app.text();
        Sheet::new(
            |note: &Note, time| cards::words(text, note, time),
            &self.notes.list,
            &self.notes.opened,
            height,
            self.notes.sheet.as_ref(),
            clock::seconds(),
        )
    }

    /// The list or what of it is behind a cover changed: while it is open, its
    /// cards go to their new places.
    pub(super) fn sheet_changed(&mut self) {
        if !matches!(self.open, Some((Open::Notifications, _))) {
            // Its words are cut as it comes: many at once would hold up the
            // list as it opens.
            self.notes.sheet = Some(self.lay_sheet(0));
            return;
        }
        self.redraw_open = true;
        let height = match &self.notes.sheet {
            Some(sheet) if sheet.size.1 > 0 => sheet.size.1,
            _ => return,
        };
        let mut sheet = self.lay_sheet(height);
        let Some(mut before) = self.notes.sheet.take() else {
            return;
        };
        let (spring, now) = (Spring::new(MOVES * self.slower, 0.0), self.since.elapsed());
        let scrolled = &mut self.notes.scrolled;
        let from = scrolled.at(now);
        before.stand(from, now);
        let (value, target) = (
            sheet.follows(&before, from),
            sheet.follows(&before, scrolled.target()),
        );
        scrolled.carry(value, target, now);
        if target > sheet.scrolls() {
            scrolled.to(sheet.scrolls(), spring, now);
        }
        if let Some(fingers) = &mut self.notes.fingers {
            fingers.at += value - from;
        }
        sheet.stand(value, now);
        sheet.glides(&before, spring, now);
        self.notes.sheet = Some(sheet);
    }

    /// The buttons of `id` open, any others close.
    fn sheet_buttons(&mut self, id: Option<Id>) {
        let (spring, now) = (Spring::new(MOVES * self.slower, 0.0), self.since.elapsed());
        // Those of one that is answered stay.
        let id = self.notes.reply.as_ref().map(|r| r.id).or(id);
        if let Some(sheet) = &mut self.notes.sheet
            && sheet.open() != id
        {
            sheet.opens(id, &mut self.notes.scrolled, spring, now);
            self.redraw_open = true;
        }
    }

    /// The list goes `by` cards on: several notches of a wheel are one
    /// motion.
    fn sheet_scrolls(&mut self, by: isize) {
        self.sheet_buttons(None);
        let Some(sheet) = &self.notes.sheet else {
            return;
        };
        let from = self.notes.scrolled.target();
        let to = sheet.rest(from, by).min(sheet.scrolls());
        if to != from {
            let spring = Spring::new(SCROLLS * self.slower, 0.0);
            self.notes.scrolled.to(to, spring, self.since.elapsed());
            self.redraw_open = true;
        }
    }

    /// Two fingers on the touchpad went `by` points on: the list with them.
    fn sheet_follows(&mut self, by: f64) {
        self.sheet_buttons(None);
        let now = self.since.elapsed();
        let from = self.notes.scrolled.at(now);
        let fingers = self.notes.fingers.get_or_insert(Fingers {
            at: from,
            speed: 0.0,
            when: now,
        });
        fingers.go(by, now);
        if let Some(sheet) = &self.notes.sheet {
            self.notes.scrolled.jump(sheet.pulled(fingers.at));
            self.redraw_open = true;
        }
    }

    /// The fingers left it: it runs out, and rests with a whole card first.
    fn sheet_let_go(&mut self) {
        let (Some(fingers), Some(sheet)) = (self.notes.fingers.take(), &self.notes.sheet) else {
            return;
        };
        let now = self.since.elapsed();
        let from = self.notes.scrolled.at(now);
        let speed = fingers.speed(now);
        let to = sheet.rest(from + speed * RUNS_OUT, 0).min(sheet.scrolls());
        // Pulled past an end it comes back, however fast it went.
        let speed = if (0.0..=sheet.scrolls()).contains(&from) {
            speed
        } else {
            0.0
        };
        self.notes.scrolled.kick(speed, Spring::SMOOTH, now);
        let spring = Spring::new(runs(speed, to - from) * self.slower, 0.0);
        self.notes.scrolled.to(to, spring, now);
        self.redraw_open = true;
    }

    /// What of the open list the pointer is on.
    fn sheet_under(&self) -> Option<Hit> {
        self.notes.sheet.as_ref()?.hit(self.on_menu?)
    }

    fn sheet_scrolling(&self) -> bool {
        self.notes.fingers.is_some() || self.notes.scrolled.moving()
    }

    /// The pointer, the wheel and the keys in the open list; whether it is
    /// to close.
    pub(super) fn sheet_input(&mut self, input: &Input, popup: WindowId) -> bool {
        if let Input::Key(key) = input {
            // The first Escape is the answer's.
            return !self.reply_key(key)
                && key.sym == beize_ui::Keysym::Escape
                && key.state != KeyState::Released;
        }
        let Input::Pointer(pointer) = input else {
            return false;
        };
        match *pointer {
            Pointer::Enter(..) | Pointer::Motion(..) if !self.sheet_scrolling() => {
                // Between two cards those of the last stay open.
                match self.sheet_under() {
                    Some(Hit::Card(id) | Hit::Button(id, _) | Hit::Field(id) | Hit::Cross(id)) => {
                        self.sheet_buttons(Some(id));
                    }
                    Some(_) => self.sheet_buttons(None),
                    None => {}
                }
            }
            Pointer::Leave => {
                self.notes.sheet_held = None;
                self.sheet_buttons(None);
            }
            Pointer::Button {
                button: Button::Left,
                pressed,
            } => return self.sheet_pressed(pressed, popup),
            Pointer::Scroll { steps_y, .. } if steps_y != 0.0 => {
                self.notes.fingers = None;
                self.notes.notch += steps_y;
                let whole = self.notes.notch.trunc();
                self.notes.notch -= whole;
                if whole != 0.0 {
                    self.sheet_scrolls(whole as isize);
                }
            }
            Pointer::Scroll { x: 0.0, y: 0.0, .. } => self.sheet_let_go(),
            Pointer::Scroll { y, .. } => self.sheet_follows(y),
            _ => {}
        }
        let over = self.sheet_under();
        self.redraw_open |= over != self.notes.over;
        false
    }

    /// The left button went down or up in the open list; whether that closes
    /// it.
    fn sheet_pressed(&mut self, pressed: bool, popup: WindowId) -> bool {
        self.redraw_open = true;
        let under = self.sheet_under();
        if !pressed {
            let held = self.notes.sheet_held.take();
            if let Some(Hit::Button(id, i)) = held.filter(|_| held == under) {
                if self.asks_reply(id, i) {
                    self.reply_begins(id, true);
                    return false;
                }
                self.press(id, Some(i), popup);
                // Beize's own open a dialog in front.
                return matches!(id, Id::Own(_));
            }
            return false;
        }
        // The second click of a double one on a cover.
        if self.since.elapsed() < self.notes.opened_at + DOUBLE_CLICK {
            return false;
        }
        match under {
            Some(Hit::ClearAll) => {
                info!("notifications cleared");
                for note in self.notes.list.take_all() {
                    self.notes.closed(note.id, Reason::Dismissed);
                }
                self.sheet_changed();
            }
            Some(Hit::Waiting) => self.sheet_scrolls(1),
            Some(Hit::Cross(id)) => {
                let ids = self.notes.sheet.as_ref().map(|s| s.with(id));
                self.dismiss(&ids.unwrap_or_default());
            }
            Some(Hit::Cover(id)) => {
                let stack = self.notes.sheet.as_ref().and_then(|s| s.behind(id));
                self.notes.opened.extend(stack);
                self.notes.opened_at = self.since.elapsed();
                self.sheet_changed();
            }
            Some(hit @ (Hit::Less(id) | Hit::ClearStack(id))) => {
                let stack = self.notes.sheet.as_ref().and_then(|s| s.stack(id));
                let Some((stack, ids)) = stack else {
                    return false;
                };
                if self.notes.reply.as_ref().is_some_and(|r| r.listed) {
                    self.reply_ends();
                }
                self.notes.opened.retain(|open| *open != stack);
                // The cover comes where the button was: the second click of a
                // double one is not for it.
                self.notes.opened_at = self.since.elapsed();
                if hit == Hit::Less(id) {
                    self.sheet_changed();
                } else {
                    self.dismiss(&ids);
                }
            }
            Some(Hit::Card(id)) => {
                self.press(id, None, popup);
                return true;
            }
            button @ Some(Hit::Button(..)) => self.notes.sheet_held = button,
            Some(Hit::Field(_)) => {}
            None => {
                let sheet = self.notes.sheet.as_ref();
                return sheet
                    .zip(self.on_menu)
                    .is_some_and(|(sheet, at)| sheet.size.1 > 0 && sheet.below(at));
            }
        }
        false
    }

    /// The list in `height`, the screen's room for it.
    pub(super) fn draw_sheet(&mut self, height: u32) -> Option<(Glass, Scene)> {
        let laid = self.notes.sheet.as_ref();
        if laid.is_none_or(|sheet| sheet.size.1 != height) {
            self.sheet_fits(height);
        }
        let now = self.since.elapsed();
        let scrolled = self.notes.scrolled.at(now);
        let sheet = self.notes.sheet.as_mut()?;
        sheet.stand(scrolled, now);
        sheet.keep_up(self.app.text(), clock::seconds());
        // The cards go by below a pointer that stands still.
        self.notes.over = self.sheet_under().filter(|_| !self.sheet_scrolling());
        let open = self.notes.comes.at(now) as f32;
        let moving = self.sheet_scrolling();
        let sheet = self.notes.sheet.as_mut()?;
        sheet.hovers(self.notes.over, Spring::new(GOES * self.slower, 0.0), now);
        let sheet = self.notes.sheet.as_ref()?;
        let reply = self.notes.reply.as_ref();
        let touched = Touched {
            over: self.notes.over,
            held: self
                .notes
                .sheet_held
                .filter(|h| self.notes.over == Some(*h)),
            field: reply.map(|reply| &reply.field),
        };
        let scene = sheet.draw(self.app.text(), touched, open, self.appearance);
        let moving = moving || self.notes.comes.moving() || sheet.moving();
        if !moving {
            let places = sheet.places();
            if places != self.notes.sheet_places {
                info!("notification list in {places}");
                self.notes.sheet_places = places;
            }
        }
        // Not for fingers that rest on it.
        self.redraw_open |=
            self.notes.scrolled.moving() || self.notes.comes.moving() || sheet.moving();
        Some((sheet.glass(open), scene))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64) -> std::time::Duration {
        std::time::Duration::from_millis(ms)
    }

    #[test]
    fn fingers_let_go_as_fast_as_they_went() {
        let mut fingers = Fingers {
            at: 0.0,
            speed: 0.0,
            when: at(0),
        };
        for i in 1..=40 {
            fingers.go(8.0, at(i * 8));
        }
        assert_eq!(fingers.at, 320.0);
        assert!((fingers.speed(at(322)) - 1000.0).abs() < 20.0);
        // They rested before they left.
        assert_eq!(fingers.speed(at(420)), 0.0);
    }

    /// One of an app's, come before the window's second frame, at its rest.
    fn banner(id: u32, y: f64) -> Banner {
        let mut note = cards::tests::note(id, "mail", None);
        note.notice.buttons = vec![("inline-reply".to_owned(), "Reply".to_owned())];
        Banner {
            note,
            words: Words::high(60.0),
            y: Motion::new(y, 0.1),
            shows: Motion::new(1.0, 0.002),
            opens: Motion::new(0.0, 0.002),
            came: 1,
            until: None,
            goes: false,
        }
    }

    /// Two on the screen, the second far below the first.
    fn two() -> Notes {
        let mut notes = Notes::new();
        notes.banners = vec![banner(1, 0.0), banner(2, 300.0)];
        notes
    }

    /// Those that go at `ms`, of the window's `frames`.
    fn go(notes: &mut Notes, ms: u64, frames: u32, locked: bool) -> Vec<Id> {
        let ended = notes.time_goes(at(ms), frames, locked, Spring::SMOOTH);
        ended.into_iter().map(|(id, _)| id).collect()
    }

    const ONE: Id = Id::App(1);
    const TWO: Id = Id::App(2);
    /// On the first card, on the second, and beside both.
    const ON_ONE: Option<(f64, f64)> = Some((100.0, 30.0));
    const ON_TWO: Option<(f64, f64)> = Some((100.0, 330.0));
    const BESIDE: Option<(f64, f64)> = Some((100.0, 200.0));

    #[test]
    fn one_goes_five_seconds_after_it_was_seen() {
        let mut notes = two();
        // However long its first frame takes, no time goes before it.
        assert_eq!(go(&mut notes, 60_000, 1, false), []);
        assert_eq!(go(&mut notes, 60_100, 2, false), []);
        assert_eq!(notes.next_goes(at(60_100)), Some(STAYS));
        assert_eq!(go(&mut notes, 65_099, 300, false), []);
        assert_eq!(go(&mut notes, 65_100, 300, false), [ONE, TWO]);
    }

    #[test]
    fn under_the_pointer_one_stays_and_then_as_long_as_a_new_one() {
        let mut notes = two();
        go(&mut notes, 0, 2, false);
        for (pointer, stays) in [(ON_ONE, ONE), (ON_TWO, TWO)] {
            let mut notes = two();
            go(&mut notes, 0, 2, false);
            notes.pointer = pointer;
            go(&mut notes, 4_999, 300, false);
            let goes = if stays == ONE { TWO } else { ONE };
            assert_eq!(go(&mut notes, 5_000, 300, false), [goes]);
            notes.banners.retain(|b| b.note.id == stays);
            // The shell looks again when it must, and a minute on it is there.
            let mut now = 5_000;
            while now < 65_000 {
                assert_eq!(go(&mut notes, now, 300, false), [], "{now}");
                let wait = notes.next_goes(at(now)).unwrap();
                assert!(!wait.is_zero(), "{now}");
                now += wait.as_millis() as u64;
            }
            assert_eq!(go(&mut notes, now, 300, false), []);
            notes.pointer = BESIDE;
            assert_eq!(go(&mut notes, now + 4_999, 300, false), []);
            assert_eq!(go(&mut notes, now + 5_000, 300, false), [stays]);
        }
    }

    #[test]
    fn one_that_is_answered_stays_wherever_the_pointer_is() {
        let mut notes = two();
        go(&mut notes, 0, 2, false);
        notes.reply = Some(Reply {
            id: TWO,
            field: Field::plain(""),
            listed: false,
            paste: None,
        });
        notes.pointer = BESIDE;
        go(&mut notes, 4_000, 300, false);
        assert_eq!(go(&mut notes, 5_000, 300, false), [ONE]);
        notes.banners.remove(0);
        assert_eq!(go(&mut notes, 8_000, 300, false), []);
        // Answered in the list, the one on the screen is as any other.
        notes.reply.as_mut().unwrap().listed = true;
        assert_eq!(go(&mut notes, 12_999, 300, false), []);
        assert_eq!(go(&mut notes, 13_000, 300, false), [TWO]);
    }

    #[test]
    fn locked_no_time_goes() {
        let mut notes = two();
        go(&mut notes, 0, 2, false);
        assert_eq!(go(&mut notes, 4_000, 100, true), []);
        assert_eq!(go(&mut notes, 3_600_000, 900, true), []);
        assert_eq!(notes.next_goes(at(3_600_000)), None);
        // Seen again, each has all of its time.
        assert_eq!(go(&mut notes, 3_600_001, 901, false), []);
        assert_eq!(go(&mut notes, 3_605_000, 950, false), []);
        assert_eq!(go(&mut notes, 3_605_001, 950, false), [ONE, TWO]);
    }

    #[test]
    fn what_stays_until_it_is_closed_has_no_time() {
        let mut notes = two();
        notes.banners[0].note.stays = true;
        go(&mut notes, 0, 2, false);
        assert_eq!(go(&mut notes, 3_600_000, 900, false), [TWO]);
    }

    /// The shell sleeps until then: too late, and the older one stays as
    /// long as the newer.
    #[test]
    fn the_shell_looks_again_when_the_first_of_them_goes() {
        let mut notes = two();
        // The newer one has its first frame two seconds after the other.
        notes.banners[0].came = 10;
        go(&mut notes, 0, 2, false);
        go(&mut notes, 2_000, 11, false);
        assert_eq!(notes.next_goes(at(3_000)), Some(at(2_000)));
        assert_eq!(go(&mut notes, 5_000, 300, false), [TWO]);
        notes.banners.remove(1);
        assert_eq!(notes.next_goes(at(5_000)), Some(at(2_000)));
    }

    /// The window has room for three (`SIZE`).
    #[test]
    fn the_oldest_of_three_makes_room_and_an_app_has_one() {
        // The newest first, as they lie.
        let shown = |ids: &[u32]| {
            let mut notes = Notes::new();
            notes.banners = ids.iter().map(|&id| banner(id, 0.0)).collect();
            for banner in &mut notes.banners {
                banner.note.app = Some(format!("{:?}", banner.note.id));
            }
            notes
        };
        let new = cards::tests::note(9, "new", None);
        assert_eq!(shown(&[]).gives_way(&new), None);
        assert_eq!(shown(&[2, 1]).gives_way(&new), None);
        assert_eq!(shown(&[3, 2, 1]).gives_way(&new), Some(ONE));
        // One that goes already takes no room.
        let mut notes = shown(&[3, 2, 1]);
        notes.banners[1].goes = true;
        assert_eq!(notes.gives_way(&new), None);
        // Not one that stays, unless they all do.
        let mut notes = shown(&[3, 2, 1]);
        notes.banners[2].note.stays = true;
        assert_eq!(notes.gives_way(&new), Some(TWO));
        for banner in &mut notes.banners {
            banner.note.stays = true;
        }
        assert_eq!(notes.gives_way(&new), Some(ONE));
        // Not one that is answered.
        let mut notes = shown(&[3, 2, 1]);
        notes.reply = Some(Reply {
            id: ONE,
            field: Field::plain(""),
            listed: false,
            paste: None,
        });
        assert_eq!(notes.gives_way(&new), Some(TWO));
        // The same app's, however few there are.
        let mut notes = shown(&[2, 1]);
        notes.banners[0].note.app = new.app.clone();
        assert_eq!(notes.gives_way(&new), Some(TWO));
    }

    #[test]
    fn it_runs_out_without_going_past_its_rest() {
        for (speed, far) in [
            (1000.0, 200.0),
            (4000.0, 60.0),
            (-900.0, -150.0),
            (0.0, 40.0),
        ] {
            let mut scrolled = Motion::new(0.0, 0.01);
            scrolled.kick(speed, Spring::SMOOTH, at(0));
            scrolled.to(far, Spring::new(runs(speed, far), 0.0), at(0));
            let mut most: f64 = 0.0;
            for ms in 0..4000 {
                most = most.max(scrolled.at(at(ms)) / far);
            }
            assert_eq!(scrolled.at(at(4000)), far);
            // An end that comes too soon gives a little.
            let over = (most - 1.0) * far.abs();
            assert!(
                over < if far == 60.0 { 80.0 } else { 0.5 },
                "{speed} {far}: {over}"
            );
        }
    }
}

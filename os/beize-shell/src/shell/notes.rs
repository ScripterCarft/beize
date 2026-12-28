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

use beize_systemd::notify::{News, Notice, Reason, Server};
use beize_varlink::retry::Retry;

use super::*;
use crate::notifications::{self as cards, Hit, Icon, Id, List, Note, Own, Sheet, Shows, Waiting};

/// How long one stays, and as fast as they come, go and make room (ADR 0032).
const STAYS: std::time::Duration = std::time::Duration::from_secs(5);
const COMES: f64 = 0.2;
const GOES: f64 = 0.15;
const MOVES: f64 = 0.25;
/// The list below the clock opens.
const OPENS: f64 = 0.35;
/// As one comes, it lands from this far above.
const RISE: f32 = 8.0;
/// On the screen at once, each of another app.
const AT_ONCE: usize = 3;
/// Their window: room for as many of the highest, one with its buttons, below
/// the level's display.
const SIZE: (u32, u32) = ((cards::OUT + cards::WIDTH) as u32, 560);

struct Banner {
    note: Note,
    /// Without its buttons.
    height: f32,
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
            h: self.height,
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
    Card,
}

/// A press an app is to hear of, once the token to raise its window is made.
struct Pressed {
    id: u32,
    app: Option<String>,
    key: String,
    asked: bool,
}

pub(super) struct Notes {
    server: Option<Server>,
    retry: Retry,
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
    /// Come while the screen is locked, and what the lock screen says of it.
    behind: Vec<Id>,
    lock_notes: String,
    /// The update that waits; the one that did not start, once said.
    waiting: Waiting,
    fell_back: Option<String>,
    /// The list below the clock while it is open: which of its stacks is,
    /// and how many the wheel went past.
    pub(super) sheet: Option<Sheet>,
    opened: Option<Id>,
    first: usize,
    /// Scrolled so far, in stacks, less than one.
    scrolled: f64,
    over: Option<Hit>,
    /// How far it has opened.
    comes: Motion,
}

impl Notes {
    pub(super) fn new() -> Notes {
        Notes {
            server: None,
            retry: Retry::new(),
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
            behind: Vec::new(),
            lock_notes: String::new(),
            waiting: Waiting::default(),
            fell_back: None,
            sheet: None,
            opened: None,
            first: 0,
            scrolled: 0.0,
            over: None,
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
        self.server.iter().flat_map(Server::fds).collect()
    }

    /// When it must be looked at even if nothing arrives.
    pub(super) fn timeout(&self, now: std::time::Duration) -> Option<std::time::Duration> {
        let bus = match &self.server {
            Some(server) => server.timeout(),
            None => self.retry.timeout(),
        };
        let banners = self.banners.iter().filter_map(|b| b.until);
        let banner = banners.min().map(|until| until.saturating_sub(now));
        bus.into_iter().chain(banner).min()
    }

    /// What the apps sent, if `ready` or due (as `Media::handle`).
    fn news(&mut self, ready: bool) -> Vec<News> {
        let Some(server) = &mut self.server else {
            if self.retry.due() {
                match Server::new() {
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
        server.process().unwrap_or_else(|e| {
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

    /// The banner under the pointer, and what of it.
    fn under(&mut self, now: std::time::Duration) -> Option<(Id, Part)> {
        let at = self.pointer?;
        let banners = self.banners.iter_mut().filter(|b| !b.goes);
        for banner in banners {
            let (card, whole) = banner.rects(now);
            if button::holds(cards::cross(card), at) {
                return Some((banner.note.id, Part::Cross));
            }
            if !button::holds(whole, at) {
                continue;
            }
            let labels = banner.note.notice.buttons.len();
            let on = cards::buttons(card, labels)
                .iter()
                .position(|r| banner.opens.target() > 0.0 && button::holds(*r, at));
            return Some((banner.note.id, on.map_or(Part::Card, Part::Button)));
        }
        None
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
            y += banner.height + cards::BUTTONS * banner.opens.target() as f32 + cards::GAP;
        }
    }
}

impl Shell {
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
                News::Full(app) => {
                    let known = names(&mut self.known, &app);
                    let icon = Icon::of(Some(&app), known.icon);
                    let now = clock::seconds();
                    self.note(cards::full_memory(app, &known.name, icon, now));
                }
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
        if taken && self.notes.window.is_some() {
            for id in self.banner_ids() {
                self.banner_goes(id);
            }
            if let Some(window) = self.notes.window.take() {
                self.app.mark_fades(window, false);
                self.app.close(window);
            }
            self.notes.banners.clear();
            self.notes.pointer = None;
        }
        self.banners_move();
        self.lock_notes();
    }

    /// The lock screen shows from which apps something came behind it.
    fn lock_notes(&mut self) {
        if !self.app.locked() {
            self.notes.behind.clear();
        }
        let behind = self.notes.list.of(&self.notes.behind);
        let came = cards::lock_notes(behind.map(|note| match (note.id, &note.app) {
            (Id::Own(_), _) => "beize",
            (_, app) => app.as_deref().unwrap_or("-"),
        }));
        if came != self.notes.lock_notes {
            self.app.set_lock_notes(&came);
            self.notes.lock_notes = came;
        }
    }

    /// An update that waits for days, and one that did not start.
    fn updates_noted(&mut self) {
        let now = clock::seconds();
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

    fn banner_ids(&self) -> Vec<Id> {
        let here = self.notes.banners.iter().filter(|b| !b.goes);
        here.map(|b| b.note.id).collect()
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
        let over = self.notes.under(now).map(|(id, _)| id);
        let spring = Spring::new(MOVES * self.slower, 0.0);
        let locked = self.app.locked();
        let mut ended = Vec::new();
        for banner in self.notes.banners.iter_mut().filter(|b| !b.goes) {
            let here = over == Some(banner.note.id);
            let open = if here && !banner.note.notice.buttons.is_empty() {
                1.0
            } else {
                0.0
            };
            if banner.opens.target() != open {
                banner.opens.to(open, spring, now);
                self.notes.redraw = true;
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
        let icon = Icon::of(app.as_deref(), known.and_then(|k| k.icon));
        self.note(Note {
            id: Id::App(id),
            app,
            icon,
            notice,
            at: clock::seconds(),
            stays: false,
        });
    }

    pub(super) fn note(&mut self, note: Note) {
        let fills = self.active.as_ref().is_some_and(|w| w.fullscreen);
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
        if self.app.locked() && !self.notes.quiet {
            self.notes.behind.push(note.id);
        }
        for gone in self.notes.list.add(note.clone()) {
            self.banner_goes(gone);
            self.notes.closed(gone, Reason::Expired);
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
                right: Some(bar::MARGIN as u32),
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
        let height = cards::height(self.app.text(), &note);
        self.notes.redraw = true;
        // The same one again: in its place, its time anew.
        let here = self.notes.banners.iter_mut();
        if let Some(banner) = here.into_iter().find(|b| b.note.id == note.id && !b.goes) {
            (banner.height, banner.came, banner.until) = (height, came, None);
            banner.note = note;
            return;
        }
        // One of an app; the oldest that may go makes room.
        let app = |other: &Note| {
            matches!((note.id, other.id), (Id::App(_), Id::App(_))) && other.app == note.app
        };
        let mut here = self.notes.banners.iter().filter(|b| !b.goes);
        let mut gives_way = here.clone().find(|b| app(&b.note)).map(|b| b.note.id);
        if gives_way.is_none() && here.clone().count() >= AT_ONCE {
            let oldest = here.clone().rev().find(|b| !b.note.stays);
            gives_way = oldest.or(here.next_back()).map(|b| b.note.id);
        }
        if let Some(id) = gives_way {
            self.banner_goes(id);
        }
        let mut shows = Motion::new(0.0, 0.002);
        let banner = Banner {
            note,
            height,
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
        let Input::Pointer(pointer) = input else {
            return;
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
                self.banner_goes(id);
                match (part, window) {
                    (Part::Cross, _) | (_, None) => self.dismiss(id),
                    (Part::Button(i), Some(window)) => self.press(id, Some(i), window),
                    (Part::Card, Some(window)) => self.press(id, None, window),
                }
            }
            _ => {}
        }
    }

    /// Taken away unread.
    fn dismiss(&mut self, id: Id) {
        info!("notification dismissed");
        self.notes.list.take(id);
        self.banner_goes(id);
        self.notes.closed(id, Reason::Dismissed);
        self.sheet_changed();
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
                    None if own == Own::Memory => {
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
        let press = self.notes.pressed.iter().find(|p| p.id == id);
        if let (Some(press), Some(server)) = (press, &mut self.notes.server)
            && let Err(e) = server.pressed(id, &press.key, token)
        {
            warn!("notifications: {e}");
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
                buttons: opens,
                cross: if here { 1.0 } else { 0.0 },
            };
            let what = (&banner.note, 0, clock::seconds());
            cards::card(&mut scene, self.app.text(), what, card, how, appearance);
            scene.fade_since(start, shows);
            if banner.goes {
                continue;
            }
            input.push(whole);
            input.push(cards::cross(card));
            let middle =
                |r: Rect| format!("{},{}", (r.x + r.w / 2.0) as i32, (r.y + r.h / 2.0) as i32);
            let labels = banner.note.notice.buttons.len();
            let buttons = cards::buttons(card, labels).into_iter().map(middle);
            let buttons: Vec<String> = buttons.collect();
            places.push(format!(
                "{} {} {} [{}]",
                banner.note.app.as_deref().unwrap_or("-"),
                middle(card),
                middle(cards::cross(card)),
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

    /// The list as it is now, laid out for the clock to open.
    pub(super) fn sheet_opens(&mut self) -> (u32, u32) {
        self.notes.opened = None;
        self.notes.first = 0;
        self.notes.scrolled = 0.0;
        self.notes.over = None;
        let (spring, now) = (Spring::new(OPENS * self.slower, 0.0), self.since.elapsed());
        self.notes.comes.jump(0.0);
        self.notes.comes.to(1.0, spring, now);
        self.lay_sheet()
    }

    fn lay_sheet(&mut self) -> (u32, u32) {
        let (opened, first) = (self.notes.opened, self.notes.first);
        let sheet = Sheet::new(self.app.text(), &self.notes.list, opened, first);
        info!("notification list in {}", sheet.places());
        self.notes.first = sheet.first;
        let size = sheet.size;
        self.notes.sheet = Some(sheet);
        size
    }

    /// The list changed: laid out anew while it is open.
    pub(super) fn sheet_changed(&mut self) {
        let Some((Open::Notifications, id)) = self.open else {
            return;
        };
        let before = self.notes.sheet.as_ref().map(|s| s.size);
        let size = self.lay_sheet();
        if before != Some(size) {
            let (_, anchor, align) = self.buttons.clock_opens();
            let popup = Popup {
                anchor,
                size,
                align,
                above: false,
            };
            if !self.app.move_popup(id, &popup) {
                self.close_menu();
                return;
            }
        }
        let input = self.notes.sheet.as_ref().map(Sheet::input);
        self.app.set_input(id, input.as_deref());
        self.redraw_open = true;
    }

    /// The pointer, the wheel and the keys in the open list; whether it is
    /// to close.
    pub(super) fn sheet_input(&mut self, input: &Input, popup: WindowId) -> bool {
        if let Input::Key(key) = input {
            return key.sym == beize_ui::Keysym::Escape && key.state != KeyState::Released;
        }
        let hit = |shell: &Shell| {
            let sheet = shell.notes.sheet.as_ref()?;
            sheet.hit(shell.on_menu?)
        };
        let Input::Pointer(pointer) = input else {
            return false;
        };
        match *pointer {
            Pointer::Button {
                button: Button::Left,
                pressed: true,
            } => match hit(self) {
                Some(Hit::ClearAll) => {
                    info!("notifications cleared");
                    for note in self.notes.list.take_all() {
                        self.notes.closed(note.id, Reason::Dismissed);
                    }
                    self.sheet_changed();
                }
                Some(Hit::More) => {
                    self.notes.first += 1;
                    self.sheet_changed();
                }
                Some(Hit::Cross(id)) => {
                    for id in self.notes.sheet.as_ref().map_or(vec![id], |s| s.with(id)) {
                        self.dismiss(id);
                    }
                }
                Some(Hit::Card(id, true)) => {
                    self.notes.opened = Some(id);
                    self.sheet_changed();
                }
                Some(Hit::Card(id, false)) => {
                    self.press(id, None, popup);
                    return true;
                }
                None => {}
            },
            Pointer::Scroll { y, steps_y, .. } => {
                // A notch is one; on a touchpad, as far as a card is high.
                const PIXELS: f64 = 90.0;
                let by = if steps_y == 0.0 { y / PIXELS } else { steps_y };
                self.notes.scrolled += by;
                let whole = self.notes.scrolled.trunc();
                self.notes.scrolled -= whole;
                let first = self.notes.first.saturating_add_signed(whole as isize);
                if first != self.notes.first {
                    self.notes.first = first;
                    self.sheet_changed();
                }
            }
            _ => {}
        }
        let over = hit(self);
        if over != self.notes.over {
            self.notes.over = over;
            self.redraw_open = true;
        }
        false
    }

    pub(super) fn draw_sheet(&mut self) -> Option<(Glass, Scene)> {
        let sheet = self.notes.sheet.as_ref()?;
        let open = self.notes.comes.at(self.since.elapsed()) as f32;
        let now = (clock::seconds(), open);
        let scene = sheet.draw(self.app.text(), self.notes.over, now, self.appearance);
        self.redraw_open |= self.notes.comes.moving();
        Some((sheet.glass(open), scene))
    }
}

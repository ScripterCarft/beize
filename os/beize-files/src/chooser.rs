//! The large dialog: the person's files, to choose one, several, or a folder
//! (ADR 0039 §4). Its parts are Beize UI's (`browse`, `button`, `field`); here
//! is what they mean, and where they lie, as the owner approved it on
//! pictures (28.12.2026).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use beize_ui::browse::{
    Item, Mode, Outcome, Picture, Place as Row, SIDEBAR_WIDTH, Section, Sidebar, View,
};
use beize_ui::button::{self, Kind, Look};
use beize_ui::dialog::Dialog;
use beize_ui::field::{Edit, Field};
use beize_ui::input::{Button, Pointer};
use beize_ui::menu::{Entry as MenuEntry, Mark, fitted};
use beize_ui::{
    App, Appearance, Color, CursorShape, Events, Family, Input, Key, KeyState, Keysym, Over, Rect,
    Scene, Style, Text, WindowId, tokens,
};
use tracing::info;

use crate::app::Asker;
use crate::folder::{self, Entry, Home, PLACES};
use crate::popup::{Open as Popup, Said};
use crate::request::Filter;
use crate::work::{Done, Ticket, Tickets, Work};
use crate::{dates, pictures};
use beize_ui::ahead::Ahead;

pub const SIZE: (u32, u32) = (920, 608);
const EDGE: f32 = 20.0;
/// What lies above the folders; the window moves by it.
const HEAD: f32 = 66.0;
const ICON: u32 = 32;
const ICON_Y: f32 = 18.0;
const TITLE_X: f32 = 64.0;
const SEARCH: Rect = Rect {
    x: 680.0,
    y: 18.0,
    w: 220.0,
    h: 32.0,
};
const SEARCH_SYMBOL: u32 = 16;
const SEARCH_INSET: f32 = 12.0;
const SEARCH_TEXT: f32 = 34.0;
const CARD: Rect = Rect {
    x: EDGE + SIDEBAR_WIDTH + 16.0,
    y: HEAD,
    w: 920.0 - 2.0 * EDGE - SIDEBAR_WIDTH - 16.0,
    h: 473.0,
};
const CARD_HEAD: f32 = 44.0;
const SIDEBAR: Rect = Rect {
    x: EDGE,
    y: HEAD,
    w: SIDEBAR_WIDTH,
    h: CARD.h,
};
const VIEW: Rect = Rect {
    y: CARD.y + CARD_HEAD,
    h: CARD.h - CARD_HEAD,
    ..CARD
};
const FOOT: f32 = 553.0;
const BUTTON: f32 = 112.0;
const NOTE_GAP: f32 = 16.0;
/// Pictures kept, some screens of them: a folder of thousands scrolled
/// through would fill the memory.
const KEPT: usize = 120;
/// A folder read within this comes in one step with its heading; one that
/// takes longer shows as empty until then.
const AT_ONCE: Duration = Duration::from_millis(100);

/// How long the app has a folder: the same words on the button and in its
/// menu.
const UNTIL: &str = "Until it closes";
const ALWAYS: &str = "Always";

/// What it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Purpose {
    Files {
        several: bool,
    },
    /// A folder the app may use from then on.
    Folder,
    /// Where to save, so many files.
    Place {
        files: usize,
    },
}

/// What came of it.
pub enum Verdict {
    Cancelled,
    /// These; a folder for good, or until the app closes.
    Chosen {
        paths: Vec<PathBuf>,
        keep: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    Recents,
    Folder(PathBuf),
}

/// What a press or the keys can be on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Search,
    Sidebar,
    Back,
    Forward,
    List,
    Grid,
    View,
    Menu,
    Cancel,
    Action,
}

/// Tab goes through these.
const ORDER: [Target; 6] = [
    Target::Search,
    Target::Sidebar,
    Target::View,
    Target::Menu,
    Target::Cancel,
    Target::Action,
];

pub struct Chooser {
    pub window: WindowId,
    purpose: Purpose,
    asker: Asker,
    home: Home,
    filters: Vec<Filter>,
    filter: usize,
    keep: bool,
    /// The places at the side, in the sidebar's order.
    places: Vec<Place>,
    sidebar: Sidebar,
    view: View,
    search: Field,
    /// The places been to, and which of them shows.
    been: Vec<Place>,
    at: usize,
    entries: Vec<Entry>,
    /// Since when a folder is read, until it has its files.
    reading: Option<Instant>,
    ahead: Ahead,
    tickets: Tickets,
    ticket: Ticket,
    /// The items whose picture is read.
    photos: BTreeSet<usize>,
    menu: Option<Popup>,
    /// How wide the button with the menu is, as last drawn, and where.
    menu_button: Option<Rect>,
    pointer: Option<(f64, f64)>,
    held: Option<Target>,
    focus: Target,
    /// The keys were used to go from part to part: it shows where they are.
    keys: bool,
    redraw: bool,
}

impl Chooser {
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        app: &mut App,
        work: &Work,
        home: &Home,
        (asker, over): (&Asker, Over<'_>),
        purpose: Purpose,
        (filters, filter): (&[Filter], usize),
        folder: Option<&Path>,
        as_pictures: bool,
    ) -> Result<Chooser, String> {
        let title = title(&purpose, asker, as_pictures);
        let window = app
            .dialog(&title, "beize-files", SIZE, over)
            .map_err(|e| e.to_string())?;
        let (sections, places) = sides(home);
        let mode = if as_pictures { Mode::Grid } else { Mode::List };
        let several = purpose == Purpose::Files { several: true };
        let first = folder
            .and_then(|f| home.begins(f))
            .or_else(|| home.place(if as_pictures { "Pictures" } else { "Documents" }))
            .map_or(Place::Recents, Place::Folder);
        let tickets = Tickets::default();
        let ticket = tickets.next();
        info!("the dialog: {title}");
        let mut chooser = Chooser {
            window,
            purpose,
            asker: asker.clone(),
            home: home.clone(),
            filters: filters.to_vec(),
            filter,
            keep: false,
            places,
            sidebar: Sidebar::new(sections),
            view: View::new(mode, several),
            search: Field::plain("Search"),
            been: vec![first],
            at: 0,
            entries: Vec::new(),
            reading: None,
            ahead: Ahead::default(),
            tickets,
            ticket,
            photos: BTreeSet::new(),
            menu: None,
            menu_button: None,
            pointer: None,
            held: None,
            focus: Target::View,
            keys: false,
            redraw: false,
        };
        chooser.load(work);
        Ok(chooser)
    }

    pub fn close(&mut self, app: &mut App) {
        if let Some(menu) = self.menu.take() {
            app.close(menu.id);
        }
        app.close(self.window);
    }

    pub fn owns(&self, id: WindowId) -> bool {
        self.window == id || self.menu.as_ref().is_some_and(|m| m.id == id)
    }

    /// Which filter is chosen.
    pub fn filter(&self) -> usize {
        self.filter
    }

    /// Whether files are to be chosen, not a folder.
    fn files(&self) -> bool {
        matches!(self.purpose, Purpose::Files { .. })
    }

    fn searching(&self) -> bool {
        !self.search.text().trim().is_empty()
    }

    /// Shows what the search finds, or the place one is at.
    fn load(&mut self, work: &Work) {
        self.ticket = self.tickets.next();
        let home = self.home.clone();
        let folders = !self.files();
        let filter = self.filters.get(self.filter).cloned();
        let wanted = move |entry: &Entry| match entry.folder {
            true => true,
            false => !folders && filter.as_ref().is_none_or(|f| f.takes(&entry.name)),
        };
        let place = self.been[self.at].clone();
        let here = if self.searching() { None } else { Some(&place) };
        self.sidebar
            .choose(here.and_then(|here| self.places.iter().position(|p| p == here)));
        if self.searching() {
            // What shows stays until there is something else.
            let text = self.search.text().to_owned();
            work.find(
                self.ticket.clone(),
                Box::new(move |stop| (home.search(&text, wanted, stop), "Nothing found.")),
            );
            return;
        }
        match place {
            Place::Folder(folder) => {
                self.show(Vec::new(), "");
                self.reading = Some(Instant::now());
                work.find(
                    self.ticket.clone(),
                    Box::new(move |stop| {
                        let all = home.read(&folder, stop);
                        let empty = if all.is_empty() {
                            "This folder is empty."
                        } else {
                            "There is nothing to choose here."
                        };
                        (all.into_iter().filter(wanted).collect(), empty)
                    }),
                );
            }
            Place::Recents => {
                self.show(Vec::new(), "");
                work.find(
                    self.ticket.clone(),
                    Box::new(move |stop| {
                        let empty = "No files yet.";
                        if !folders {
                            return (home.recent(wanted, stop), empty);
                        }
                        // The folders the files that came last lie in.
                        let mut found: Vec<Entry> = Vec::new();
                        for file in home.recent(|_| true, stop) {
                            let folder = file.path.parent().and_then(|p| home.entry_at(p));
                            if let Some(folder) = folder
                                && !found.iter().any(|f| f.path == folder.path)
                            {
                                found.push(folder);
                            }
                        }
                        (found, empty)
                    }),
                );
            }
        }
    }

    fn show(&mut self, entries: Vec<Entry>, empty: &str) {
        let now = SystemTime::now();
        let items = entries.iter().map(|entry| Item {
            name: entry.name.clone(),
            picture: if entry.folder {
                Picture::Folder
            } else {
                Picture::Symbol(folder::kind(&entry.name).1)
            },
            modified: dates::shown(entry.modified, now),
            size: if entry.folder {
                "–".to_owned()
            } else {
                folder::size(entry.size)
            },
            enabled: entry.allowed,
        });
        self.reading = None;
        self.view.set_items(items.collect(), empty);
        self.entries = entries;
        self.photos.clear();
        self.redraw = true;
    }

    /// Whether what is `done` was for it.
    pub fn done(&mut self, done: Done, work: &Work) -> Option<Done> {
        match done {
            Done::Found {
                ticket,
                entries,
                empty,
            } if ticket == self.ticket.number() => {
                info!("the dialog found {}", entries.len());
                self.show(entries, empty);
                None
            }
            Done::Photo { ticket, at, photo } if ticket == self.ticket.number() => {
                let symbol = self
                    .entries
                    .get(at)
                    .map_or("image", |e| folder::kind(&e.name).1);
                self.view
                    .set_picture(at, Picture::Photo(symbol, Arc::new(photo)));
                self.photos.insert(at);
                self.let_go(work);
                self.redraw = true;
                None
            }
            other => Some(other),
        }
    }

    /// The pictures furthest from what is in sight go once there are many.
    fn let_go(&mut self, work: &Work) {
        let sight = self.view.in_sight(VIEW);
        while self.photos.len() > KEPT {
            let (Some(&first), Some(&last)) = (self.photos.first(), self.photos.last()) else {
                return;
            };
            let before = sight.start.saturating_sub(first);
            let after = last.saturating_sub(sight.end);
            let far = if before > after { first } else { last };
            self.photos.remove(&far);
            if let Some(entry) = self.entries.get(far) {
                let symbol = folder::kind(&entry.name).1;
                self.view.set_picture(far, Picture::Symbol(symbol));
            }
            work.forget(&self.ticket, far);
        }
    }

    /// Asks for the pictures in sight.
    fn read_pictures(&self, work: &Work) {
        if self.view.mode() != Mode::Grid {
            return;
        }
        let missing = self.view.in_sight(VIEW).filter_map(|i| {
            let entry = self.entries.get(i)?;
            let picture = entry.allowed
                && !entry.folder
                && !self.photos.contains(&i)
                && pictures::shows(folder::kind(&entry.name).0);
            picture.then(|| (i, entry.path.clone()))
        });
        work.read(&self.ticket, missing.collect());
    }

    fn go(&mut self, place: Place, work: &Work) {
        if self.searching() {
            self.search.clear();
        } else if self.been[self.at] == place {
            return;
        }
        if self.been[self.at] != place {
            self.been.truncate(self.at + 1);
            self.been.push(place);
            self.at += 1;
        }
        self.load(work);
    }

    /// Back or forward among the places been to.
    fn step(&mut self, back: bool, work: &Work) {
        if self.searching() {
            self.search.clear();
        } else if back && self.at > 0 {
            self.at -= 1;
        } else if !back && self.at + 1 < self.been.len() {
            self.at += 1;
        } else {
            return;
        }
        self.load(work);
    }

    /// To the folder this one lies in.
    fn up(&mut self, work: &Work) {
        if let Place::Folder(folder) = &self.been[self.at]
            && let Some(above) = folder.parent().filter(|above| self.home.holds(above))
        {
            self.go(Place::Folder(above.to_owned()), work);
        }
    }

    /// The one chosen, if it is one.
    fn single(&self) -> Option<&Entry> {
        match self.view.chosen()[..] {
            [i] => self.entries.get(i),
            _ => None,
        }
    }

    /// The files chosen.
    fn chosen_files(&self) -> Vec<&Entry> {
        let chosen = self.view.chosen().into_iter();
        chosen
            .filter_map(|i| self.entries.get(i))
            .filter(|e| !e.folder)
            .collect()
    }

    /// The folder the action would take: the chosen one, else the one that
    /// shows.
    fn folder(&self) -> Option<PathBuf> {
        let folder = match (self.single(), &self.been[self.at]) {
            (Some(entry), _) => entry.path.clone(),
            (None, Place::Folder(folder)) if !self.searching() => folder.clone(),
            _ => return None,
        };
        let may = if self.purpose == Purpose::Folder {
            self.home.may_give(&folder)
        } else {
            self.home.is_itself(&folder) || folder == self.home.path()
        };
        may.then_some(folder)
    }

    fn can_act(&self) -> bool {
        if self.files() {
            self.single().is_some_and(|e| e.folder) || !self.chosen_files().is_empty()
        } else {
            self.folder().is_some()
        }
    }

    fn act(&mut self, work: &Work) -> Option<Verdict> {
        let keep = self.keep;
        if !self.files() {
            let paths = vec![self.folder()?];
            return Some(Verdict::Chosen { paths, keep });
        }
        if let Some(folder) = self.single().filter(|e| e.folder) {
            let place = Place::Folder(folder.path.clone());
            self.go(place, work);
            return None;
        }
        // Whatever became of it since it was read.
        let files = self.chosen_files().into_iter();
        let paths: Vec<PathBuf> = files
            .map(|e| e.path.clone())
            .filter(|path| self.home.is_itself(path))
            .collect();
        if paths.is_empty() {
            self.load(work);
            return None;
        }
        Some(Verdict::Chosen { paths, keep })
    }

    /// The menu's button, if there is something to choose with it.
    fn has_menu(&self) -> bool {
        match self.purpose {
            Purpose::Files { .. } => self.filters.len() > 1,
            Purpose::Folder => self.asker.closed_in,
            Purpose::Place { .. } => false,
        }
    }

    fn open_menu(&mut self, app: &mut App) {
        let Some(anchor) = self.menu_button else {
            return;
        };
        let entries: Vec<(String, bool)> = if self.files() {
            let filters = self.filters.iter().enumerate();
            filters
                .map(|(i, f)| (f.name.clone(), i == self.filter))
                .collect()
        } else {
            vec![
                (UNTIL.to_owned(), !self.keep),
                (ALWAYS.to_owned(), self.keep),
            ]
        };
        let entries = entries.into_iter().map(|(title, on)| {
            let entry = MenuEntry::item(title);
            if on { entry.mark(Mark::Check) } else { entry }
        });
        self.menu = Popup::new(app, self.window, anchor, true, entries.collect());
    }

    fn menu_said(&mut self, app: &mut App, events: &Events, work: &Work) {
        let Some(menu) = &mut self.menu else {
            return;
        };
        let said = menu.input(app, events);
        if events.configured {
            info!("the dialog's menu: {}", menu.places(app));
        }
        if matches!(said, Said::Nothing) {
            return;
        }
        app.close(menu.id);
        self.menu = None;
        self.redraw = true;
        if let Said::Chosen(i) = said {
            if !self.files() {
                self.keep = i == 1;
            } else if i != self.filter && i < self.filters.len() {
                self.filter = i;
                self.load(work);
            }
        }
    }

    fn rect(&self, target: Target) -> Option<Rect> {
        let side = button::SYMBOL_SIDE;
        let in_head = |x: f32| {
            Some(Rect {
                x,
                y: CARD.y + (CARD_HEAD - side) / 2.0,
                w: side,
                h: side,
            })
        };
        let in_foot = |x: f32| {
            Some(Rect {
                x,
                y: FOOT,
                w: BUTTON,
                h: button::HEIGHT,
            })
        };
        let right = SIZE.0 as f32 - EDGE;
        match target {
            Target::Search => Some(SEARCH),
            Target::Sidebar => Some(SIDEBAR),
            Target::Back => in_head(CARD.x + 8.0),
            Target::Forward => in_head(CARD.x + 40.0),
            Target::List => in_head(CARD.x + CARD.w - 8.0 - 2.0 * side - 4.0),
            Target::Grid => in_head(CARD.x + CARD.w - 8.0 - side),
            Target::View => Some(VIEW),
            Target::Menu => self.menu_button,
            Target::Cancel => in_foot(right - 2.0 * BUTTON - button::SPACE),
            Target::Action => in_foot(right - BUTTON),
        }
    }

    fn target(&self) -> Option<Target> {
        use Target::*;
        let at = self.pointer?;
        [
            Search, Sidebar, Back, Forward, List, Grid, View, Menu, Cancel, Action,
        ]
        .into_iter()
        .find(|t| self.rect(*t).is_some_and(|rect| button::holds(rect, at)))
    }

    /// A button pressed and let go, or chosen by the keys.
    fn press(&mut self, app: &mut App, target: Target, work: &Work) -> Option<Verdict> {
        match target {
            Target::Back => self.step(true, work),
            Target::Forward => self.step(false, work),
            Target::List => self.view.set_mode(Mode::List, VIEW),
            Target::Grid => self.view.set_mode(Mode::Grid, VIEW),
            Target::Menu => self.open_menu(app),
            Target::Cancel => return Some(Verdict::Cancelled),
            Target::Action if self.can_act() => return self.act(work),
            _ => {}
        }
        None
    }

    fn follow(&mut self, outcome: Outcome, work: &Work) -> Option<Verdict> {
        self.redraw |= outcome != Outcome::None;
        let Outcome::Opened(i) = outcome else {
            return None;
        };
        let entry = self.entries.get(i)?;
        if entry.folder {
            let place = Place::Folder(entry.path.clone());
            self.go(place, work);
            return None;
        }
        self.act(work)
    }

    /// What happened to the window `id` of it: its answer, or whether the
    /// clipboard is asked for.
    pub fn handle(
        &mut self,
        app: &mut App,
        id: WindowId,
        events: Events,
        work: &Work,
        paste: &mut bool,
    ) -> Option<Verdict> {
        if id != self.window {
            self.menu_said(app, &events, work);
            return None;
        }
        self.redraw |= events.configured;
        if events.closed {
            return Some(Verdict::Cancelled);
        }
        let now = Instant::now();
        for input in &events.input {
            let ahead = match input {
                Input::Key(key) if key.sym != Keysym::Escape => {
                    key.state != KeyState::Released && self.ahead.key(now)
                }
                Input::Pointer(Pointer::Button { pressed: true, .. }) => self.ahead.click(now),
                _ => false,
            };
            if ahead {
                continue;
            }
            let verdict = match input {
                Input::Pointer(pointer) => self.pointer(app, input, pointer, work),
                Input::Key(key) => self.key(app, input, key, work, paste),
                _ => None,
            };
            if verdict.is_some() {
                return verdict;
            }
        }
        None
    }

    fn pointer(
        &mut self,
        app: &mut App,
        input: &Input,
        pointer: &Pointer,
        work: &Work,
    ) -> Option<Verdict> {
        match pointer {
            &Pointer::Enter(x, y) | &Pointer::Motion(x, y) => {
                self.pointer = Some((x, y));
                if self.held == Some(Target::Search) {
                    let edit = self
                        .search
                        .point(app.text(), SEARCH, SEARCH_TEXT, x as f32, true);
                    self.redraw |= edit == Edit::Changed;
                }
                let over = self.target() == Some(Target::Search);
                let shape = if over {
                    CursorShape::Text
                } else {
                    CursorShape::Default
                };
                app.set_cursor(self.window, shape);
            }
            Pointer::Leave => self.pointer = None,
            Pointer::Button {
                button: Button::Left,
                pressed: true,
            } => {
                // A press beside the open menu closes it and does no more.
                if let Some(menu) = self.menu.take() {
                    app.close(menu.id);
                    return None;
                }
                let target = self.target();
                match target {
                    Some(Target::Search) => {
                        if let Some((x, _)) = self.pointer {
                            self.search
                                .point(app.text(), SEARCH, SEARCH_TEXT, x as f32, false);
                        }
                        self.focus = Target::Search;
                    }
                    Some(Target::Sidebar) => self.focus = Target::Sidebar,
                    Some(Target::View) => self.focus = Target::View,
                    // It opens at the press, as every menu.
                    Some(Target::Menu) => self.open_menu(app),
                    None if self.pointer.is_some_and(|(_, y)| y < f64::from(HEAD)) => {
                        app.start_move(self.window);
                    }
                    _ => {}
                }
                self.keys = false;
                self.held = target;
                self.redraw = true;
            }
            Pointer::Button {
                button: Button::Left,
                pressed: false,
            } => {
                let held = self.held.take();
                self.redraw |= held.is_some();
                if held.is_some() && held == self.target() && held != Some(Target::Menu) {
                    let pressed = held.and_then(|target| self.press(app, target, work));
                    if pressed.is_some() {
                        return pressed;
                    }
                }
            }
            _ => {}
        }
        if self.sidebar.input(input, SIDEBAR, false) == Outcome::Chosen {
            self.show_side(work);
        }
        let outcome = self.view.input(input, app.modifiers(), VIEW, false);
        self.follow(outcome, work)
    }

    /// To the place the sidebar has chosen.
    fn show_side(&mut self, work: &Work) {
        if let Some(place) = self.sidebar.chosen().and_then(|i| self.places.get(i)) {
            self.go(place.clone(), work);
            self.redraw = true;
        }
    }

    fn key(
        &mut self,
        app: &mut App,
        input: &Input,
        key: &Key,
        work: &Work,
        paste: &mut bool,
    ) -> Option<Verdict> {
        if key.state == KeyState::Released {
            return None;
        }
        // Held, a key goes on through the list; it answers nothing.
        let once = key.state == KeyState::Pressed;
        let (ctrl, alt) = (key.mods.ctrl, key.mods.alt);
        let list = self.focus == Target::View && self.view.mode() == Mode::List;
        self.redraw = true;
        match key.sym {
            Keysym::Escape if once => {
                if !self.searching() {
                    return Some(Verdict::Cancelled);
                }
                self.search.clear();
                self.load(work);
                self.focus = Target::View;
            }
            Keysym::Tab | Keysym::ISO_Left_Tab => {
                let back = key.mods.shift || key.sym == Keysym::ISO_Left_Tab;
                self.turn(back);
            }
            Keysym::Return | Keysym::KP_Enter if once => {
                let target = match self.focus {
                    on @ (Target::Menu | Target::Cancel) => on,
                    // A whole folder is given when it was chosen or its
                    // button was gone to, not because it shows.
                    Target::View | Target::Sidebar | Target::Search
                        if self.purpose == Purpose::Folder && self.single().is_none() =>
                    {
                        return None;
                    }
                    _ => Target::Action,
                };
                return self.press(app, target, work);
            }
            Keysym::space
                if once && matches!(self.focus, Target::Menu | Target::Cancel | Target::Action) =>
            {
                return self.press(app, self.focus, work);
            }
            Keysym::f | Keysym::F if ctrl => {
                self.focus = Target::Search;
                let text = self.search.text().to_owned();
                self.search.set_text(&text, text.len());
            }
            Keysym::Left if alt => self.step(true, work),
            Keysym::Right if alt => self.step(false, work),
            Keysym::Up if alt => self.up(work),
            // Into a folder and out of it by the keys alone, which Return
            // does not where a folder is what is chosen.
            Keysym::Left if list => self.up(work),
            Keysym::Down if alt => self.into(work),
            Keysym::Right if list => self.into(work),
            Keysym::Down if self.focus == Target::Search => {
                self.focus = Target::View;
                self.view.input(input, key.mods, VIEW, true);
            }
            _ => match self.focus {
                Target::Search => match self.search.key(key) {
                    Edit::Changed => self.load(work),
                    Edit::Paste => *paste = true,
                    Edit::None => {}
                },
                Target::Sidebar => {
                    if self.sidebar.input(input, SIDEBAR, true) == Outcome::Chosen {
                        self.show_side(work);
                    }
                }
                Target::View => {
                    let outcome = self.view.input(input, key.mods, VIEW, true);
                    return self.follow(outcome, work);
                }
                _ => {}
            },
        }
        None
    }

    fn into(&mut self, work: &Work) {
        if let Some(folder) = self.single().filter(|e| e.folder && e.allowed) {
            let place = Place::Folder(folder.path.clone());
            self.go(place, work);
        }
    }

    /// The keys to the next part, or the one before.
    fn turn(&mut self, back: bool) {
        let there = |target: Target| match target {
            Target::Menu => self.has_menu(),
            Target::Action => self.can_act(),
            _ => true,
        };
        let n = ORDER.len();
        let at = ORDER.iter().position(|t| *t == self.focus).unwrap_or(0);
        let next = (1..=n)
            .map(|by| ORDER[(at + if back { n - by } else { by }) % n])
            .find(|t| there(*t));
        self.focus = next.unwrap_or(self.focus);
        self.keys = true;
    }

    pub fn paste(&mut self, text: &str, work: &Work) {
        if self.focus == Target::Search && self.search.paste(text) == Edit::Changed {
            self.redraw = true;
            self.load(work);
        }
    }

    /// What the bottom says of what is chosen.
    fn note(&self) -> String {
        let app = &self.asker.name;
        match &self.purpose {
            Purpose::Files { .. } if !self.asker.closed_in => String::new(),
            Purpose::Files { .. } => {
                let files = self.chosen_files();
                let photo = |e: &&Entry| {
                    let mime = folder::kind(&e.name).0;
                    mime.is_some_and(|mime| mime.starts_with("image/"))
                };
                let what = if !files.is_empty() && files.iter().all(photo) {
                    "pictures"
                } else {
                    "files"
                };
                match files.len() {
                    0 | 1 => format!("{app} gets only the file you choose."),
                    n => format!("{app} gets only these {n} {what}."),
                }
            }
            Purpose::Folder if !self.asker.closed_in => String::new(),
            Purpose::Folder => match self.folder() {
                Some(folder) => format!("Can read and change all of “{}”", named(&folder)),
                None => "Choose a folder.".to_owned(),
            },
            Purpose::Place { .. } => match self.folder() {
                Some(folder) => format!("Saves into “{}”", self.name_of(&folder)),
                None => String::new(),
            },
        }
    }

    fn name_of(&self, folder: &Path) -> String {
        if folder == self.home.path() {
            "Home".to_owned()
        } else {
            named(folder)
        }
    }

    /// What stands above the folder's files.
    fn heading(&self) -> String {
        if self.searching() {
            return "Search".to_owned();
        }
        match &self.been[self.at] {
            Place::Recents => "Recents".to_owned(),
            Place::Folder(folder) => self.name_of(folder),
        }
    }

    /// How long it waits for its folder at most before it draws without.
    pub fn wait(&self) -> Option<Duration> {
        AT_ONCE
            .checked_sub(self.reading?.elapsed())
            .filter(|left| !left.is_zero())
    }

    pub fn draw(
        &mut self,
        app: &mut App,
        appearance: Appearance,
        work: &Work,
        again: bool,
    ) -> Result<(), String> {
        if let Some(menu) = &mut self.menu {
            menu.draw(app, appearance, again)?;
        }
        self.redraw |= again;
        if !self.redraw || self.wait().is_some() || !app.ready(self.window) {
            return Ok(());
        }
        self.redraw = false;
        self.ahead.shows(Instant::now());
        self.read_pictures(work);
        app.set_glass(self.window, Some(Dialog::glass(SIZE)));
        let scene = self.scene(app.text(), appearance);
        app.draw(self.window, &scene).map_err(|e| e.to_string())
    }

    fn scene(&mut self, text: &mut Text, appearance: Appearance) -> Scene {
        let palette = tokens::palette(appearance);
        let mut scene = Scene::new();
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w: SIZE.0 as f32,
            h: SIZE.1 as f32,
        });
        let bold = style(tokens::TEXT, tokens::SEMIBOLD, palette.ink);
        self.asker.draw(&mut scene, EDGE, ICON_Y, ICON);
        let title = title(&self.purpose, &self.asker, self.view_of_pictures());
        let title_x = if self.asker.icon.is_some() {
            TITLE_X
        } else {
            EDGE + 8.0
        };
        let title = fitted(text, &title, &bold, SEARCH.x - EDGE - title_x);
        line(
            &mut scene,
            text,
            &title,
            &bold,
            title_x,
            ICON_Y + ICON as f32 / 2.0,
        );
        // The search.
        if self.focus == Target::Search {
            button::focus(&mut scene, SEARCH, SEARCH.h / 2.0);
        }
        scene.rounded(SEARCH, SEARCH.h / 2.0, palette.fill);
        scene.symbol(
            "magnifying-glass",
            SEARCH.x + SEARCH_INSET,
            SEARCH.y + (SEARCH.h - SEARCH_SYMBOL as f32) / 2.0,
            SEARCH_SYMBOL,
            palette.ink_secondary,
        );
        let caret = (self.focus == Target::Search).then_some(palette.accent);
        self.search.content(
            &mut scene,
            text,
            SEARCH,
            SEARCH_TEXT,
            appearance,
            caret,
            false,
            None,
        );
        let focused = self.keys && self.focus == Target::Sidebar;
        self.sidebar
            .draw(&mut scene, text, SIDEBAR, focused, appearance);
        // The card with the files.
        scene.rounded(CARD, tokens::RADIUS_ELEMENT, palette.field);
        scene.ring(CARD, tokens::RADIUS_ELEMENT, 1.0, palette.field_rim);
        scene.fill(
            Rect {
                y: VIEW.y - 1.0,
                h: 1.0,
                ..CARD
            },
            palette.line,
        );
        let list = self.view.mode() == Mode::List;
        let back = self.at > 0 || self.searching();
        let forward = self.at + 1 < self.been.len() && !self.searching();
        for (target, symbol, chosen, enabled) in [
            (Target::Back, "caret-left-bold", false, back),
            (Target::Forward, "caret-right-bold", false, forward),
            (Target::List, "list", list, true),
            (Target::Grid, "squares-four", !list, true),
        ] {
            if let Some(rect) = self.rect(target) {
                button::symbol(&mut scene, rect, symbol, chosen, enabled, appearance);
            }
        }
        let heading = fitted(text, &self.heading(), &bold, 440.0);
        line(
            &mut scene,
            text,
            &heading,
            &bold,
            CARD.x + 78.0,
            CARD.y + CARD_HEAD / 2.0,
        );
        self.view.draw(&mut scene, text, VIEW, appearance);
        if self.keys && self.focus == Target::View {
            button::focus(&mut scene, CARD, tokens::RADIUS_ELEMENT);
        }
        self.foot(&mut scene, text, appearance);
        scene
    }

    /// Whether pictures were asked for: the title says so.
    fn view_of_pictures(&self) -> bool {
        self.filters
            .get(self.filter)
            .is_some_and(|f| f.name == "Pictures")
    }

    fn foot(&mut self, scene: &mut Scene, text: &mut Text, appearance: Appearance) {
        let palette = tokens::palette(appearance);
        let middle = FOOT + button::HEIGHT / 2.0;
        let small = style(tokens::TEXT_SMALL, tokens::REGULAR, palette.ink_secondary);
        let plain = style(tokens::TEXT, tokens::REGULAR, palette.ink);
        let end = SIZE.0 as f32 - EDGE - 2.0 * BUTTON - 2.0 * button::SPACE;
        let note = self.note();
        let label = if self.files() {
            self.filters.get(self.filter).map(|f| f.name.clone())
        } else {
            Some(if self.keep { ALWAYS } else { UNTIL }.to_owned())
        };
        let label = label.filter(|_| self.has_menu());
        let width = label
            .as_ref()
            .map_or(0.0, |label| button::chooser_width(text, label).min(220.0));
        let menu = |x: f32| Rect {
            x,
            y: FOOT,
            w: width,
            h: button::HEIGHT,
        };
        // The filter stands before what is said, how long a folder is given
        // for after it: it ends the sentence.
        self.menu_button = None;
        if self.files() {
            let mut x = EDGE + 8.0;
            if label.is_some() {
                self.menu_button = Some(menu(EDGE));
                x = EDGE + width + NOTE_GAP;
            }
            let note = fitted(text, &note, &small, end - x);
            line(scene, text, &note, &small, x, middle);
        } else {
            let x = EDGE + 8.0;
            let note = fitted(text, &note, &plain, end - x - width - button::SPACE);
            let after = line(scene, text, &note, &plain, x, middle);
            if label.is_some() && self.folder().is_some() {
                self.menu_button = Some(menu((after + button::SPACE).round()));
            }
        }
        let look = |target: Target, can: bool| match can {
            false => Look::Waiting,
            true if self.held == Some(target) => Look::Held,
            true => Look::Rest,
        };
        if let (Some(rect), Some(label)) = (self.menu_button, &label) {
            let look = look(Target::Menu, true);
            button::chooser(scene, text, rect, label, None, look, appearance);
        }
        let action = match self.purpose {
            Purpose::Files { .. } => "Open",
            Purpose::Folder => "Allow",
            Purpose::Place { files: 0 } => "Choose",
            Purpose::Place { .. } => "Save",
        };
        for (target, label, kind, can) in [
            (Target::Cancel, "Cancel", Kind::Neutral, true),
            (Target::Action, action, Kind::Action, self.can_act()),
        ] {
            if let Some(rect) = self.rect(target) {
                button::push(
                    scene,
                    text,
                    rect,
                    label,
                    kind,
                    look(target, can),
                    appearance,
                );
            }
        }
        if self.keys
            && matches!(self.focus, Target::Menu | Target::Cancel | Target::Action)
            && let Some(rect) = self.rect(self.focus)
        {
            button::focus(scene, rect, rect.h / 2.0);
        }
    }
}

fn title(purpose: &Purpose, asker: &Asker, pictures: bool) -> String {
    let (what, by) = match purpose {
        Purpose::Files { several } => {
            let what = match (several, pictures) {
                (true, true) => "Choose pictures",
                (false, true) => "Choose a picture",
                (true, false) => "Choose files",
                (false, false) => "Choose a file",
            };
            (what.to_owned(), "for")
        }
        Purpose::Folder => ("Choose a folder".to_owned(), "for"),
        Purpose::Place { files: 0 } => ("Choose where to save".to_owned(), ""),
        Purpose::Place { files: 1 } => ("Save a file".to_owned(), "from"),
        Purpose::Place { files } => (format!("Save {files} files"), "from"),
    };
    if asker.name.is_empty() || by.is_empty() {
        what
    } else {
        format!("{what} {by} {}", asker.name)
    }
}

/// The sidebar's sections, and the places they stand for.
fn sides(home: &Home) -> (Vec<Section>, Vec<Place>) {
    let row = |symbol, name: &str| Row {
        symbol,
        name: name.to_owned(),
    };
    let mut rows = Vec::new();
    let mut places = vec![Place::Recents];
    for (name, symbol) in PLACES {
        if let Some(path) = home.place(name) {
            rows.push(row(symbol, name));
            places.push(Place::Folder(path));
        }
    }
    // Only for who keeps more there: nobody else needs to know it.
    if home.has_more() {
        rows.push(row("house", "Home"));
        places.push(Place::Folder(home.path().to_owned()));
    }
    let sections = vec![
        Section {
            title: None,
            places: vec![row("clock", "Recents")],
        },
        Section {
            title: Some("Your files".to_owned()),
            places: rows,
        },
    ];
    (sections, places)
}

/// A folder's name, as it shows.
pub fn named(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    beize_ui::text::title_line(&name.to_string_lossy())
}

pub fn style(size: f32, weight: f32, color: Color) -> Style {
    Style {
        family: Family::Sans,
        size,
        weight,
        color,
    }
}

/// `what` on one line around the height `middle`; where it ends.
pub fn line(
    scene: &mut Scene,
    text: &mut Text,
    what: &str,
    style: &Style,
    x: f32,
    middle: f32,
) -> f32 {
    let layout = text.layout(what, style, None);
    scene.text(&layout, x, (middle - layout.height() / 2.0).round());
    x + layout.width()
}

//! `beize-login-ui` – Beize's greeter screen (ADR 0036 §1.3), in the
//! greeter's session in place of the shell: macOS' login window as it
//! looks since 14 – the date and a large time at the top, the account at
//! the bottom, over the desktop's background, which the compositor draws
//! behind it (`look`). A cover over the whole screen (`App::cover`) with
//! the keyboard.
//!
//! The password field comes when it is wanted: with a click, with Space or
//! Return, or with the first character, which is already in it. Escape puts
//! it away. The password goes to `beize-login-auth` over the greeter's
//! socket and nowhere else (`talk`). Wrong, the field shakes, turns red for
//! a moment and empties.
//!
//! The accounts are the persons' (`beize_login::is_person`'s range);
//! the first in the list is asked for, the left and right arrow or a click
//! choose another. Their pictures and backgrounds come with the store of
//! accounts (ADR 0036 §1.3, step 4 of its build).
//!
//! After three wrong passwords a line offers the recovery key instead, with
//! a click or Tab: the field then asks for it, for a new password and for
//! that again (ADR 0036 §8).
//!
//! The power button opens a menu with Restart and Shut Down, done without
//! asking – nobody is signed in to lose anything. logind decides (polkit:
//! the active local session may); with someone else signed in it would ask
//! for a password, which the greeter does not, and says so.
//!
//! `beize-login-ui lock` is the lock screen (ADR 0036 §1.5): the same screen
//! in a person's session, for their own account; its power button's
//! Restart… and Shut Down… ask first, for the session's apps end with
//! them. It asks `beize-login-auth` on the socket for everyone and tells the
//! compositor when the password was right, which locked before this came
//! and stays locked without it.

mod accounts;
mod keyboard;
mod look;
mod talk;
mod time;

use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use beize_systemd::desktop;
use beize_systemd::login::{self, Power};
use beize_systemd::network;
use beize_ui::card::Icon;
use beize_ui::dialog::{self, Dialog};
use beize_ui::field::{Edit, Field};
use beize_ui::input::{Button, Input, KeyState, Keysym, Pointer};
use beize_ui::menu::{Entry, Menu, Outcome};
use beize_ui::{
    Align, App, Events, Glass, IconFiles, Motion, Overlay, Place, Popup, Rect, Spring, Watch,
    WindowId,
};
use beize_update_client::Status;
use tracing::{info, warn};
use zeroize::Zeroizing;

use talk::{Heard, Talk};

/// The power button's menu.
const POWER: [(Power, &str, &str); 2] = [
    (Power::Restart, "arrow-clockwise", "Restart"),
    (Power::ShutDown, "power", "Shut Down"),
];

/// So many wrong passwords, one after another, and the recovery key is
/// offered.
const FORGOTTEN: u32 = 3;

/// The list of what came, to another card.
const SCROLL: Spring = Spring::new(0.3, 0.0);

/// How the field comes and goes (ADR 0032).
const OPEN: Spring = Spring::new(0.25, 0.0);
/// The shake of a wrong password, the authorization dialog's: how fast and
/// how far in points.
const SHAKE: Spring = Spring::new(0.15, 0.7);
const SHAKE_REACH: f64 = 10.0;
/// How its red goes.
const CALM: Spring = Spring::new(0.9, 0.0);
/// Below this an opacity or a size is no longer seen to move.
const UNSEEN: f64 = 0.002;

fn main() -> ExitCode {
    beize_ui::log::init("BEIZE_LOGIN_UI_LOG");
    let lock = std::env::args_os().nth(1).is_some_and(|a| a == "lock");
    match run(lock) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// What the shell said came (`beize_shell_v1.lock_notes`): each app's name and
/// icon from its desktop file, as the shell has them.
fn came(said: &str) -> Vec<look::Came> {
    let lines = said.lines().filter_map(|line| line.split_once(' '));
    let came = lines.filter_map(|(many, id)| {
        let many = many.parse().ok().filter(|m| *m > 0)?;
        let (name, icon) = match id {
            "beize" => ("Beize".to_owned(), Icon::of(None, None)),
            "-" => ("Another App".to_owned(), Icon::of(None, None)),
            id => {
                let entry = desktop::find(id)
                    .map(|(_, entry)| entry)
                    .unwrap_or_default();
                let files = entry.icon.and_then(|i| IconFiles::new(desktop::icon(&i)));
                let name = entry.name.unwrap_or_else(|| id.to_owned());
                (name, Icon::of(Some(id), files))
            }
        };
        Some(look::Came {
            id: id.to_owned(),
            name,
            icon,
            many,
        })
    });
    came.collect()
}

/// What the screen shows.
struct Greeter {
    /// The lock screen, not the greeter.
    lock: bool,
    accounts: Vec<accounts::Account>,
    chosen: usize,
    field: Field,
    /// Why the last attempt did not work, below the field.
    note: Option<String>,
    /// Wrong passwords for this account, one after another, and whether its
    /// new password is being set with the recovery key.
    tries: u32,
    recovering: bool,
    /// PAM decides: the field takes nothing.
    waiting: bool,
    /// The sign that it goes on.
    busy: Busy,
    /// The password was right: the greeter stands as it is until the desktop
    /// takes the screen, and with it this picture (the compositor's
    /// `take_over`).
    opening: bool,
    /// Unlocked: the lock screen goes.
    done: bool,
    talk: Talk,
    /// From which apps something came while it is locked, as the shell said it
    /// and as it is shown.
    came_said: String,
    came: Vec<look::Came>,
    /// How far their list is scrolled, in cards, and whether it moved; of a
    /// wheel, less than a notch.
    scrolled: Motion,
    notch: f64,
    scrolling: bool,
    /// The one that was pressed: the shell opens it once unlocked.
    wanted: Option<String>,
    /// Where they lie is to be said, for the tests.
    came_new: bool,
    redraw: bool,
    /// Where the pointer is, and the size drawn last: what a click hits.
    pointer: Option<(f32, f32)>,
    size: (f32, f32),
    /// The glass set last.
    glass: Option<Glass>,
    /// The field is wanted, and how far it is there; how red it is and how
    /// far aside; how far the note is there. On `since`'s clock.
    asked: bool,
    open: Motion,
    wrong: Motion,
    aside: Motion,
    noted: Motion,
    since: Instant,
    /// The power button's menu, while it shows.
    menu: Option<(WindowId, Menu)>,
    redraw_menu: bool,
    /// Locked, what the menu chose asks first (`confirm`).
    asking: Option<(WindowId, Dialog, Power)>,
    redraw_asking: bool,
    /// Caps Lock as last drawn.
    caps_lock: bool,
    /// The compositor was asked to show the cover.
    here: bool,
    keyboard: String,
    network: network::Watch,
    online: bool,
    /// What logind refused, told by the thread that asked it (`power`): a
    /// byte on the second's end is read from the first.
    refused: (UnixStream, Arc<UnixStream>),
}

fn refused() -> std::io::Result<(UnixStream, Arc<UnixStream>)> {
    let (heard, says) = UnixStream::pair()?;
    heard.set_nonblocking(true)?;
    Ok((heard, Arc::new(says)))
}

fn run(lock: bool) -> Result<(), String> {
    let who = if lock { "lock" } else { "greeter" };
    let mut app = App::connect().map_err(|e| e.to_string())?;
    // As the shell's: the compositor shows the screen once this one is
    // drawn (ADR 0028 §6), in one piece.
    app.watch_desktop().map_err(|e| e.to_string())?;
    let window = app.cover(who).map_err(|e| e.to_string())?;
    let accounts = if lock {
        accounts::own()
    } else {
        accounts::persons()
    };
    if accounts.is_empty() {
        warn!("no person's account: nothing to sign in to");
    }
    info!("{who}: {} accounts", accounts.len());
    if let Some(first) = accounts.first() {
        info!("{who}: asks for {}", first.name);
    }
    let mut greeter = Greeter {
        lock,
        accounts,
        chosen: 0,
        field: Field::password(),
        note: None,
        tries: 0,
        recovering: false,
        waiting: false,
        busy: Busy::default(),
        opening: false,
        done: false,
        talk: if lock {
            Talk::unlocking()
        } else {
            Talk::default()
        },
        came_said: String::new(),
        came: Vec::new(),
        scrolled: Motion::new(0.0, 0.004),
        notch: 0.0,
        scrolling: false,
        wanted: None,
        came_new: false,
        redraw: false,
        pointer: None,
        size: (0.0, 0.0),
        glass: None,
        asked: false,
        open: Motion::new(0.0, UNSEEN),
        wrong: Motion::new(0.0, UNSEEN),
        aside: Motion::new(0.0, 0.25),
        noted: Motion::new(0.0, UNSEEN),
        since: Instant::now(),
        menu: None,
        redraw_menu: false,
        asking: None,
        redraw_asking: false,
        caps_lock: false,
        here: false,
        keyboard: keyboard::short(),
        network: network::Watch::new(),
        online: false,
        refused: refused().map_err(|e| format!("a pipe of its own: {e}"))?,
    };
    let mut shown = false;
    let mut watchdog = beize_ui::watchdog::Watchdog::new();
    let minutes = beize_ui::Minutes::new().map_err(|e| format!("the minute's timer: {e}"))?;
    loop {
        // What is ready is named by its place in the list.
        let (files, answer) = greeter.network.fds();
        let talk = greeter.talk.fd();
        let (minute, refused) = (Some(minutes.fd()), Some(greeter.refused.0.as_fd()));
        let all = [files, answer, talk, minute, refused];
        let places = all.map(|fd| fd.is_some());
        let watches: Vec<Watch<'_>> = all.into_iter().flatten().map(Watch::Read).collect();
        let now = greeter.since.elapsed();
        // Not twice: what is to be drawn waits for the compositor.
        let turns = greeter.busy.due(greeter.waiting, now);
        let turns = turns.filter(|_| !greeter.redraw);
        let wait = [greeter.network.timeout(), turns]
            .into_iter()
            .flatten()
            .min();
        let wait = watchdog.wait(wait);
        let mut dispatched = app.dispatch(wait, &watches).map_err(|e| e.to_string())?;
        watchdog.beat();
        let is_ready = |which: usize| {
            let before = places[..which].iter().filter(|there| **there).count();
            places[which] && dispatched.ready.contains(&before)
        };
        let (changed, answered, talked) = (is_ready(0), is_ready(1), is_ready(2));
        let (minute, refused) = (is_ready(3), is_ready(4));
        if minute {
            minutes
                .take()
                .map_err(|e| format!("the minute's timer: {e}"))?;
        }
        if refused {
            greeter.power_refused();
        }
        if let Some(status) = greeter.network.changed(changed, answered) {
            greeter.redraw |= status.connected != greeter.online;
            greeter.online = status.connected;
        }
        if let Some((id, _)) = greeter.menu {
            let events = dispatched.take(id);
            greeter.menu_events(&mut app, &events);
        }
        if let Some((id, ..)) = greeter.asking {
            let events = dispatched.take(id);
            greeter.dialog_events(&mut app, &events);
        }
        // The key itself types nothing: its sign comes and goes with it.
        if app.modifiers().caps_lock != greeter.caps_lock {
            greeter.caps_lock = !greeter.caps_lock;
            greeter.redraw = true;
        }
        // From which apps something came while it is locked.
        if app.lock_notes() != greeter.came_said {
            greeter.came_said = app.lock_notes().to_owned();
            greeter.came = came(&greeter.came_said);
            // The newest is above.
            greeter.scroll_to(0.0);
            greeter.came_new = true;
            let came = &greeter.came;
            greeter.wanted = greeter
                .wanted
                .take()
                .filter(|w| came.iter().any(|c| c.id == *w));
            greeter.redraw = true;
            info!("{who}: shows from which apps something came");
        }
        let events = dispatched.take(window);
        if events.closed {
            // The lock screen without unlocking: a failure, systemd starts
            // it again.
            return if lock && !greeter.done {
                Err("closed while locked".into())
            } else {
                Ok(())
            };
        }
        greeter.redraw |= events.configured;
        for mut input in events.input {
            greeter.input(&mut app, window, &input);
            // A character of the password, gone with the key.
            if let Input::Key(key) = &mut input
                && let Some(text) = key.text.take()
            {
                drop(Zeroizing::new(text));
            }
        }
        if talked {
            for heard in greeter.talk.heard() {
                greeter.heard(heard, app.modifiers().caps_lock);
            }
        }
        let now = greeter.since.elapsed();
        greeter.redraw |= greeter.busy.due(greeter.waiting, now) == Some(Duration::ZERO);
        // A new minute (or the clock was set).
        if time::minute_changed() {
            greeter.redraw = true;
        }
        // The cover comes at the start; unlocked, it goes.
        if greeter.here == greeter.done {
            greeter.here = !greeter.done;
            app.show_cover(window, greeter.here);
            if greeter.done {
                if let Some(wanted) = &greeter.wanted {
                    app.open_lock_note(wanted);
                }
                app.unlock();
            }
        }
        if greeter.redraw && app.ready(window) {
            greeter.redraw = false;
            greeter.draw(&mut app, window)?;
            if !shown {
                shown = true;
                app.desktop_ready();
                beize_ui::watchdog::ready();
            }
        }
        greeter.draw_menu(&mut app)?;
        greeter.draw_dialog(&mut app)?;
    }
}

impl Greeter {
    /// Which screen it is, for the journal.
    fn who(&self) -> &'static str {
        if self.lock { "lock" } else { "greeter" }
    }

    fn input(&mut self, app: &mut App, window: WindowId, input: &Input) {
        let key = match input {
            Input::Key(key) => key,
            Input::Pointer(pointer) => return self.pointer(app, window, pointer),
            // The keyboard went, and to none of its own: the computer sleeps
            // or its screen goes off, and nobody finishes this password. The
            // lock screen drops one being checked, too: it would unlock for
            // whoever wakes the computer.
            Input::Focus(false)
                if self.menu.is_none()
                    && self.asking.is_none()
                    && (self.lock || !self.waiting)
                    && !self.done =>
            {
                return self.put_away();
            }
            Input::Focus(_) => return,
        };
        if self.done || self.waiting || key.state == KeyState::Released {
            return;
        }
        // Who types looks at the field. Gone, the pointer cannot stand still
        // as the devices go to the desktop, nor jump (the owner, 24.12.).
        app.hide_cursor(window, true);
        match key.sym {
            Keysym::Return | Keysym::KP_Enter if key.state == KeyState::Pressed => {
                self.sign_in();
            }
            Keysym::Left | Keysym::Right if self.accounts.len() > 1 => {
                let n = self.accounts.len();
                let by = if key.sym == Keysym::Left { n - 1 } else { 1 };
                self.choose((self.chosen + by) % n);
            }
            Keysym::Escape => self.put_away(),
            Keysym::Tab if self.forgotten() => self.recover(),
            // It only brings the field; a password may begin with one once
            // that is there.
            Keysym::space if !self.asked => self.ask(),
            // A paste needs a clipboard: none at the greeter.
            _ => match self.field.key(key) {
                Edit::Changed => {
                    self.ask();
                    self.note = None;
                    self.redraw = true;
                }
                Edit::None | Edit::Paste => {}
            },
        }
    }

    /// The field is wanted.
    fn ask(&mut self) {
        if !std::mem::replace(&mut self.asked, true) {
            self.open.to(1.0, OPEN, self.since.elapsed());
            self.redraw = true;
        }
    }

    /// Escape: the field goes, empty, and with it what PAM was asked and what
    /// was to open.
    fn put_away(&mut self) {
        self.asked = false;
        self.wanted = None;
        self.open.to(0.0, OPEN, self.since.elapsed());
        self.note = None;
        self.reset();
    }

    /// Another account is asked for.
    fn choose(&mut self, i: usize) {
        if i == self.chosen {
            return;
        }
        self.chosen = i;
        self.tries = 0;
        info!("greeter: asks for {}", self.accounts[i].name);
        self.note = None;
        self.reset();
    }

    /// How far the list of what came scrolls.
    fn scrolls(&self) -> f64 {
        self.column().map_or(0.0, |column| column.last() as f64)
    }

    fn column(&self) -> Option<beize_ui::card::Column> {
        look::came_column(self.size, self.accounts.len(), self.came.len())
    }

    fn scroll_to(&mut self, to: f64) {
        let to = to.clamp(0.0, self.scrolls());
        if to != self.scrolled.target() {
            self.scrolled.to(to, SCROLL, self.since.elapsed());
            self.scrolling = true;
            self.redraw = true;
        }
    }

    /// The pointer: a press on the power button opens its menu, on another
    /// account chooses it; anywhere it brings the field.
    fn pointer(&mut self, app: &mut App, window: WindowId, pointer: &Pointer) {
        match *pointer {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                self.pointer = Some((x as f32, y as f32));
                // Not once the password is on its way: the desktop shows the
                // pointer as it moves there.
                if !self.waiting && matches!(pointer, Pointer::Motion(..)) {
                    app.hide_cursor(window, false);
                }
            }
            Pointer::Leave => self.pointer = None,
            // A notch of the wheel is a card; on a touchpad the list follows
            // the fingers.
            Pointer::Scroll { steps_y, .. } if steps_y != 0.0 => {
                self.notch += steps_y;
                let whole = self.notch.trunc();
                self.notch -= whole;
                self.scroll_to(self.scrolled.target().round() + whole);
            }
            Pointer::Scroll { y, .. } => {
                if let Some(column) = self.column() {
                    let to = column.on(self.scrolled.target() as f32, y as f32);
                    self.scrolled.jump(to.into());
                    self.redraw = true;
                }
            }
            Pointer::Button {
                button: Button::Left,
                pressed: true,
            } if !self.done && !self.opening => {
                let Some((x, y)) = self.pointer else {
                    return;
                };
                let on = |r: Rect| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
                if on(look::power(self.size)) {
                    self.open_menu(app, window);
                } else if !self.waiting && self.forgotten() && on(look::forgotten(self.size)) {
                    self.recover();
                } else if !self.waiting && !self.came_pressed((x, y)) {
                    let n = self.accounts.len();
                    let disc = |i: &usize| on(look::account(self.size, *i, n, self.chosen));
                    if let Some(i) = (0..n).find(disc) {
                        self.choose(i);
                    }
                    self.ask();
                }
            }
            _ => {}
        }
    }

    /// A press at `at` on a card of what came, if one is there: the password
    /// leads to it (macOS, iOS). One that waits comes up first.
    fn came_pressed(&mut self, at: (f32, f32)) -> bool {
        let scrolled = self.scrolled.at(self.since.elapsed());
        let Some(lie) = self.column().map(|column| column.lie(scrolled as f32)) else {
            return false;
        };
        let on = |l: &beize_ui::card::Lies| {
            l.shows > 0.0 && beize_ui::button::holds(l.glass, (at.0.into(), at.1.into()))
        };
        let Some(i) = lie.iter().position(on) else {
            return false;
        };
        if lie[i].waits > 0.0 {
            self.scroll_to(self.scrolled.target().round() + 1.0);
            return true;
        }
        let id = self.came[i].id.clone();
        info!("lock: what came from {id} opens once unlocked");
        self.wanted = Some(id);
        self.redraw = true;
        self.ask();
        true
    }

    fn open_menu(&mut self, app: &mut App, window: WindowId) {
        if self.menu.is_some() {
            return;
        }
        let update = Status::read().ready;
        let menu = Menu::new(
            POWER
                .iter()
                .map(|(what, symbol, title)| {
                    // The Beize menu's words, with a version that waits.
                    let title = match (what, &update) {
                        (Power::Restart, Some(_)) => "Update and Restart",
                        _ => title,
                    };
                    // Locked, each asks first (`confirm`), as macOS' menu
                    // entries that do say with their dots.
                    let title = if self.lock {
                        format!("{title}…")
                    } else {
                        title.to_owned()
                    };
                    Entry::item(title).symbol(symbol)
                })
                .collect(),
        );
        let popup = Popup {
            anchor: look::power(self.size),
            size: menu.size(app.text()),
            align: Align::Right,
            above: true,
        };
        match app.popup(window, &popup) {
            Ok(id) => {
                info!("{}: power menu open", self.who());
                info!("menu rows: {}", menu.places_said(popup.size.0));
                self.menu = Some((id, menu));
                self.redraw = true;
            }
            Err(e) => warn!("opening the power menu: {e}"),
        }
    }

    /// What happened to the power button's menu.
    fn menu_events(&mut self, app: &mut App, events: &Events) {
        let Some((id, menu)) = &mut self.menu else {
            return;
        };
        let id = *id;
        self.redraw_menu |= events.configured;
        let width = app.size(id).0;
        let mut close = events.closed;
        let mut chosen = None;
        for input in &events.input {
            match menu.input(input, width) {
                Outcome::None | Outcome::Neighbour(_) => {}
                Outcome::Changed => self.redraw_menu = true,
                Outcome::Dismissed => close = true,
                Outcome::Chosen(i) => {
                    close = true;
                    chosen = POWER.get(i).map(|(what, ..)| *what);
                }
            }
        }
        if close {
            app.close(id);
            self.menu = None;
            self.redraw = true;
        }
        match chosen {
            Some(what) if self.lock => self.confirm(app, what),
            Some(what) => self.power(what),
            None => {}
        }
    }

    fn draw_menu(&mut self, app: &mut App) -> Result<(), String> {
        let Some((id, menu)) = &self.menu else {
            return Ok(());
        };
        if !self.redraw_menu || !app.ready(*id) {
            return Ok(());
        }
        self.redraw_menu = false;
        let (size, appearance) = (app.size(*id), app.appearance());
        let scene = menu.draw(app.text(), size, appearance);
        app.set_glass(*id, Some(Menu::glass(size)));
        app.draw(*id, &scene).map_err(|e| e.to_string())
    }

    /// Locked, Restart or Shut Down asks first, with the words of the Beize
    /// menu's confirmation: unlike at the greeter, this session's apps
    /// would end with it, unsaved (the owner asked for it).
    fn confirm(&mut self, app: &mut App, what: Power) {
        let (title, action) = match (what, Status::read().ready) {
            (Power::Restart, Some(version)) => {
                (format!("Update to Beize {version} and restart?"), "Restart")
            }
            (Power::Restart, None) => ("Restart this computer?".to_owned(), "Restart"),
            _ => ("Shut down this computer?".to_owned(), "Shut Down"),
        };
        let dialog = Dialog::new(title, "Unsaved work may be lost.", action);
        let overlay = Overlay {
            namespace: "confirmation",
            size: dialog.size(app.text()),
            keyboard: true,
            at: Place::Centre,
        };
        match app.overlay(&overlay) {
            Ok(id) => {
                info!("lock: asks: {what:?}");
                app.mark_dialog(id);
                self.asking = Some((id, dialog, what));
                self.redraw_asking = false;
            }
            Err(e) => warn!("lock: asking before {what:?}: {e}"),
        }
    }

    /// The confirmation's answer.
    fn dialog_events(&mut self, app: &mut App, events: &Events) {
        let Some((id, dialog, what)) = &mut self.asking else {
            return;
        };
        let (id, what) = (*id, *what);
        self.redraw_asking |= events.configured;
        let mut answer = events.closed.then_some(false);
        let size = app.size(id);
        for input in &events.input {
            match dialog.input(input, size) {
                // No field in it.
                dialog::Outcome::None
                | dialog::Outcome::Paste
                | dialog::Outcome::Choose
                | dialog::Outcome::Chosen(_) => {}
                dialog::Outcome::Changed => self.redraw_asking = true,
                dialog::Outcome::Confirmed => answer = Some(true),
                dialog::Outcome::Cancelled => answer = Some(false),
            }
        }
        let Some(answer) = answer else {
            return;
        };
        info!(
            "lock: asked: {what:?}, {}",
            if answer { "yes" } else { "no" }
        );
        app.close(id);
        self.asking = None;
        if answer {
            self.power(what);
        }
    }

    fn draw_dialog(&mut self, app: &mut App) -> Result<(), String> {
        let Some((id, dialog, _)) = &self.asking else {
            return Ok(());
        };
        if !self.redraw_asking || !app.ready(*id) {
            return Ok(());
        }
        self.redraw_asking = false;
        let (size, appearance) = (app.size(*id), app.appearance());
        app.set_glass(*id, Some(Dialog::glass(size)));
        let scene = dialog.draw(app.text(), size, appearance);
        app.draw(*id, &scene).map_err(|e| e.to_string())
    }

    /// Restart or Shut Down, now, on a thread of its own: logind may take
    /// sd-bus' 25 s to answer, longer than the screen may stand still
    /// (WatchdogSec=).
    fn power(&mut self, what: Power) {
        let who = self.who();
        info!("{who}: {what:?}");
        let says = self.refused.1.clone();
        let asks = std::thread::Builder::new().spawn(move || {
            if what == Power::Restart
                && Status::read().ready.is_some()
                && let Err(e) = beize_update_client::come_back()
            {
                warn!("{who}: Beize may not be what starts next: {e}");
            }
            if let Err(e) = login::power(what) {
                warn!("{who}: {what:?}: {e}");
                let byte = [u8::from(what == Power::Restart)];
                if let Err(e) = (&*says).write_all(&byte) {
                    warn!("telling that it failed: {e}");
                }
            }
        });
        if let Err(e) = asks {
            warn!("starting a thread: {e}");
        }
    }

    /// logind refused (someone else is signed in, polkit would ask): the note
    /// says so. The password typed so far stays.
    fn power_refused(&mut self) {
        let mut told = [0u8; 16];
        let n = (&self.refused.0).read(&mut told).unwrap_or(0);
        if let Some(&restart) = told[..n].last() {
            self.refuse(if restart == 1 {
                "Beize can't restart right now."
            } else {
                "Beize can't shut down right now."
            });
        }
    }

    /// Why it did not work, with a shake.
    fn refuse(&mut self, note: impl Into<String>) {
        let now = self.since.elapsed();
        self.aside.kick(-SHAKE.kick_for(SHAKE_REACH), SHAKE, now);
        self.noted.jump(0.0);
        self.noted.to(1.0, OPEN, now);
        self.note = Some(note.into());
        self.redraw = true;
    }

    /// The password to PAM: a new conversation, or the answer to a
    /// question PAM asks in this one.
    fn sign_in(&mut self) {
        if !self.asked {
            return self.ask();
        }
        // None found at the start (NSS not answering yet, an account made
        // since): looked for again, not a dead field.
        if self.accounts.is_empty() {
            self.accounts = if self.lock {
                accounts::own()
            } else {
                accounts::persons()
            };
            self.chosen = 0;
            self.redraw = true;
            info!(
                "greeter: {} accounts, looked for again",
                self.accounts.len()
            );
        }
        let Some(account) = self.accounts.get(self.chosen) else {
            return;
        };
        let answer = self.field.take();
        self.waiting = true;
        self.redraw = true;
        let sent = if self.talk.asking() {
            self.talk.answer(&answer)
        } else {
            self.talk.begin(&account.name, answer)
        };
        if let Err(e) = sent {
            warn!("asking beize-login: {e}");
            self.failed("Beize can't check the password right now.");
        }
    }

    fn heard(&mut self, heard: Heard, caps_lock: bool) {
        match heard {
            // PAM asks something more (a second factor): the field takes it.
            Heard::Ask {
                secret,
                text,
                notes,
            } => {
                self.waiting = false;
                self.field.release();
                // A code shows as typed, a password as dots.
                self.field.set_prompt(&text, !secret);
                self.redraw = true;
                // The question, as PAM's no secret: from here on it takes keys.
                info!("{}: is asked for: {text}", self.who());
                match shown(notes) {
                    // Not the recovery key, no password: as a wrong one.
                    Some(note) if self.recovering => {
                        info!("{}: {note}", self.who());
                        self.redden();
                        self.refuse(note);
                    }
                    note => {
                        self.note = note;
                        self.noted.jump(1.0);
                    }
                }
            }
            // The desktop starts: the field goes on waiting.
            Heard::Opening => self.opening = true,
            Heard::SignedIn => info!("greeter: signed in"),
            Heard::Unlocked => {
                info!("lock: the password was right");
                self.done = true;
            }
            Heard::Wrong { notes } => {
                let said = shown(notes);
                // PAM's notes say nothing secret (pam_faillock's lock).
                match &said {
                    Some(note) => info!("{}: wrong password; {note}", self.who()),
                    None => info!("{}: wrong password", self.who()),
                }
                self.tries += 1;
                if self.tries == FORGOTTEN {
                    info!("{}: the recovery key is offered", self.who());
                }
                self.redden();
                match said {
                    Some(note) => self.failed(locked(&note).unwrap_or(note)),
                    None if caps_lock => self.failed("Wrong password. Caps Lock is on."),
                    None => self.failed("Wrong password. Please try again."),
                }
            }
            Heard::NotNow { notes } => {
                let note =
                    shown(notes).unwrap_or_else(|| "This account can't sign in right now.".into());
                self.failed(note);
            }
            Heard::Failed { reason } => {
                warn!("{}: {reason}", self.who());
                self.failed(if self.recovering {
                    "Beize can't set a new password right now."
                } else {
                    "Beize can't check the password right now."
                });
            }
            Heard::SessionFailed { reason } => {
                warn!("greeter: the desktop did not start: {reason}");
                self.failed("Your desktop didn't start. Please try again.");
            }
        }
    }

    /// The recovery key is offered: enough wrong passwords.
    fn forgotten(&self) -> bool {
        self.asked && !self.recovering && self.tries >= FORGOTTEN
    }

    /// A new password with the recovery key.
    fn recover(&mut self) {
        let Some(account) = self.accounts.get(self.chosen) else {
            return;
        };
        let name = account.name.clone();
        self.note = None;
        self.reset();
        self.recovering = true;
        self.waiting = true;
        if let Err(e) = self.talk.recover(&name) {
            warn!("asking beize-login: {e}");
            self.failed("Beize can't set a new password right now.");
        }
    }

    /// The field turns red for a moment.
    fn redden(&mut self) {
        self.wrong.jump(1.0);
        self.wrong.to(0.0, CALM, self.since.elapsed());
    }

    fn failed(&mut self, note: impl Into<String>) {
        self.refuse(note);
        self.reset();
    }

    /// Ready for the next attempt: a new conversation.
    fn reset(&mut self) {
        self.waiting = false;
        self.recovering = false;
        self.opening = false;
        self.done = false;
        self.field.release();
        self.field = Field::password();
        self.talk.cancel();
        self.redraw = true;
    }

    /// Draws the screen as it is now, and again while something moves.
    fn draw(&mut self, app: &mut App, window: WindowId) -> Result<(), String> {
        let (w, h) = app.size(window);
        self.size = (w as f32, h as f32);
        let now: Duration = self.since.elapsed();
        let shown = look::Shown {
            accounts: &self.accounts,
            chosen: self.chosen,
            field: &self.field,
            open: self.open.at(now) as f32,
            wrong: self.wrong.at(now) as f32,
            aside: self.aside.at(now) as f32,
            note: self.note.as_deref(),
            noted: self.noted.at(now) as f32,
            forgotten: self.forgotten(),
            waiting: self.waiting,
            busy: self.busy.at(self.waiting, now),
            came: &self.came,
            came_scrolled: self.scrolled.at(now) as f32,
            wanted: self.wanted.as_deref(),
            caps_lock: app.modifiers().caps_lock,
            keyboard: &self.keyboard,
            online: self.online,
            power: true,
            power_open: self.menu.is_some(),
            appearance: app.appearance(),
        };
        let (scene, glass) = look::draw(app.text(), self.size, &shown);
        self.redraw = self.busy.shows()
            || [
                &self.open,
                &self.wrong,
                &self.aside,
                &self.noted,
                &self.scrolled,
            ]
            .iter()
            .any(|m| m.moving());
        if std::mem::take(&mut self.came_new) {
            let lie = self.column().map(|column| column.lie(0.0));
            let whole = self
                .came
                .iter()
                .zip(lie.iter().flatten())
                .filter(|(_, l)| l.waits == 0.0);
            let places = whole.map(|(one, l)| {
                let (x, y) = (l.rect.x + l.rect.w / 2.0, l.rect.y + l.rect.h / 2.0);
                format!("{} {},{}", one.id, x as i32, y as i32)
            });
            let places: Vec<String> = places.collect();
            info!("{}: what came lies at {}", self.who(), places.join(" | "));
        }
        if self.scrolling && !self.scrolled.moving() {
            self.scrolling = false;
            let first = self.scrolled.target().round();
            info!("{}: what came is scrolled to {first}", self.who());
        }
        if self.glass.as_ref() != Some(&glass) {
            app.set_glass(window, Some(glass.clone()));
            self.glass = Some(glass);
        }
        app.draw(window, &scene).map_err(|e| e.to_string())
    }
}

/// The sign that something goes on that takes long: small dots that turn at the
/// field's end. After a second, as GNOME's login shows its own
/// (`WORK_SPINNER_ANIMATION_DELAY`): most passwords are checked and most
/// desktops ready before, and a sign that only flashes is worse than none.
#[derive(Default)]
struct Busy {
    since: Option<Duration>,
    shown: Option<Motion>,
}

/// GNOME's.
const BUSY_AFTER: Duration = Duration::from_secs(1);

impl Busy {
    /// How long until it comes or goes, `waiting` or not; none if nothing is
    /// to change.
    fn due(&mut self, waiting: bool, now: Duration) -> Option<Duration> {
        match (waiting, self.since) {
            (true, None) => self.since = Some(now),
            (false, Some(_)) => self.since = None,
            _ => {}
        }
        match (self.since, &self.shown) {
            (Some(since), None) => Some((since + BUSY_AFTER).saturating_sub(now)),
            (None, Some(_)) => Some(Duration::ZERO),
            _ => None,
        }
    }

    /// How much of it shows, and how far it has turned, 0 to 1.
    fn at(&mut self, waiting: bool, now: Duration) -> Option<(f32, f32)> {
        let come = self.since.is_some_and(|since| now >= since + BUSY_AFTER);
        if waiting && come && self.shown.is_none() {
            let mut shown = Motion::new(0.0, UNSEEN);
            shown.to(1.0, OPEN, now);
            self.shown = Some(shown);
        }
        // Answered, the field says how: with a shake, or it is gone.
        if !waiting {
            self.shown = None;
        }
        let shown = self.shown.as_mut()?;
        Some((shown.at(now) as f32, now.as_secs_f32().fract()))
    }

    fn shows(&self) -> bool {
        self.shown.is_some()
    }
}

/// pam_faillock's lock, said as Beize does: "The account is locked due to 5
/// failed logins. (1 minute left to unlock)".
fn locked(note: &str) -> Option<String> {
    let (_, after) = note
        .strip_prefix("The account is locked")?
        .rsplit_once('(')?;
    let left = after.strip_suffix(" left to unlock)")?;
    Some(format!("Too many attempts. Try again in {left}."))
}

/// PAM's notes as one line under the field: "The account is locked due to
/// 5 failed logins. (1 minute left to unlock)".
fn shown(notes: Vec<String>) -> Option<String> {
    let line = notes
        .iter()
        .map(|n| n.trim())
        .filter(|n| !n.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (!line.is_empty()).then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second after PAM or the desktop's start began it, not before; gone
    /// with the answer; and until it is drawn nothing asks for more.
    #[test]
    fn a_long_wait_shows_that_it_goes_on() {
        let ms = Duration::from_millis;
        let mut busy = Busy::default();
        assert_eq!(busy.due(false, ms(500)), None);
        assert_eq!(busy.due(true, ms(1000)), Some(ms(1000)));
        assert_eq!(busy.at(true, ms(1500)), None);
        assert_eq!(busy.due(true, ms(2000)), Some(Duration::ZERO));
        assert_eq!(busy.at(true, ms(2000)), Some((0.0, 0.0)));
        assert_eq!(busy.due(true, ms(2100)), None);
        let (there, turned) = busy.at(true, ms(2500)).expect("it turns");
        assert!(there > 0.9 && turned == 0.5 && busy.shows());
        assert_eq!(busy.due(false, ms(2600)), Some(Duration::ZERO));
        assert_eq!(busy.at(false, ms(2600)), None);
        assert!(!busy.shows() && busy.due(false, ms(2700)).is_none());
        // The next try begins anew.
        assert_eq!(busy.due(true, ms(3000)), Some(ms(1000)));
    }

    #[test]
    fn a_lock_says_how_long() {
        assert_eq!(
            locked("The account is locked due to 5 failed logins. (1 minute left to unlock)")
                .as_deref(),
            Some("Too many attempts. Try again in 1 minute.")
        );
        assert_eq!(locked("Your password expires tomorrow."), None);
    }
}

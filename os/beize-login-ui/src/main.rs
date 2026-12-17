//! `beize-login-ui` – Beize's greeter screen (ADR 0036 §1.3), in the
//! greeter's session in place of the shell: macOS' login window as it
//! looks since 14 – the date and a large time at the top, the account at
//! the bottom with its password field, over the desktop's background,
//! which the compositor draws behind it. A cover over the whole screen
//! (`App::cover`) with the keyboard.
//!
//! The password goes to `beize-login-auth` over the greeter's socket and
//! nowhere else (`talk`). Right, the controls go and the background stays:
//! the desktop shows the same one, and beize-login ends the greeter once
//! it does. Wrong, the field shakes and empties, as macOS'.
//!
//! The accounts are the persons' (`beize_login::is_person`'s range);
//! the first in the list is asked for, Up and Down choose another. Their
//! pictures and backgrounds come with the store of accounts (ADR 0036
//! §1.3, step 4 of its build).
//!
//! Restart and Shut Down below, as macOS' login window has them: a click
//! does it, without asking – nobody is signed in to lose anything. logind
//! decides (polkit: the active local session may); with someone else
//! signed in it would ask for a password, which the greeter does not, and
//! says so.

mod accounts;
mod talk;
mod time;

use std::process::ExitCode;

use beize_systemd::login::{self, Power};
use beize_ui::field::{self, Edit, Field};
use beize_ui::input::{Button, Input, KeyState, Keysym, Pointer};
use beize_ui::{App, Appearance, Color, Family, Rect, Scene, Style, Text, Watch, WindowId};
use tracing::{info, warn};
use zeroize::Zeroizing;

use talk::{Heard, Talk};

/// The look: light ink on the background, as macOS' login window has it
/// over any picture; the field in the dark appearance's colours.
const INK: Color = Color::rgb(0xffffff);
const INK_SECONDARY: Color = Color {
    r: 0xff,
    g: 0xff,
    b: 0xff,
    a: 0xb8,
};
/// The measures, macOS 15's login window at a 1x screen (the owner's
/// reference, D:\beize-ref): the date 22 semibold 64 below the top, the
/// time 96 bold beneath it; the field 220 wide, 120 above the bottom, the
/// name above it, the picture above that.
const DATE_TOP: f32 = 64.0;
const DATE_SIZE: f32 = 22.0;
const TIME_SIZE: f32 = 96.0;
const FIELD_WIDTH: f32 = 220.0;
const FIELD_BOTTOM: f32 = 120.0;
const NAME_SIZE: f32 = 17.0;
const PICTURE: f32 = 64.0;
const GAP: f32 = 12.0;
/// The note below the field: why it did not work.
const NOTE_SIZE: f32 = 13.0;
/// How long the field's dots stay dimmed while PAM decides (field::draw).
const WAITING: u8 = 0x60;
/// Restart and Shut Down: discs with their symbol, the label beneath,
/// centred on the bottom, clear of a note of two lines under the field
/// (the disc's centre `POWER_BOTTOM` above the bottom).
const POWER_DISC: f32 = 40.0;
const POWER_SYMBOL: u32 = 20;
const POWER_APART: f32 = 88.0;
const POWER_BOTTOM: f32 = 50.0;
const LABEL_SIZE: f32 = 12.0;
/// The two, left to right.
const POWER: [(Power, &str, &str); 2] = [
    (Power::Restart, "arrow-clockwise", "Restart"),
    (Power::ShutDown, "power", "Shut Down"),
];

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_notify(
        unset_environment: std::ffi::c_int,
        state: *const std::ffi::c_char,
    ) -> std::ffi::c_int;
}

fn main() -> ExitCode {
    beize_ui::log::init("BEIZE_LOGIN_UI_LOG");
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// What the screen shows.
struct Greeter {
    accounts: Vec<accounts::Account>,
    chosen: usize,
    field: Field,
    /// Why the last attempt did not work, below the field.
    note: Option<String>,
    /// PAM decides: the field takes nothing.
    waiting: bool,
    /// Signed in: only the background, until beize-login ends the greeter.
    done: bool,
    talk: Talk,
    redraw: bool,
    /// Where the pointer is, and the size drawn last: what a click hits.
    pointer: Option<(f32, f32)>,
    size: (f32, f32),
    /// The power button pressed, done once released over it.
    pressed: Option<Power>,
}

fn run() -> Result<(), String> {
    let mut app = App::connect().map_err(|e| e.to_string())?;
    // As the shell's: the compositor shows the screen once this one is
    // drawn (ADR 0028 §6), in one piece.
    app.watch_desktop().map_err(|e| e.to_string())?;
    let window = app.cover("greeter").map_err(|e| e.to_string())?;
    let accounts = accounts::persons();
    if accounts.is_empty() {
        warn!("no person's account: nothing to sign in to");
    }
    info!("greeter: {} accounts", accounts.len());
    if let Some(first) = accounts.first() {
        info!("greeter: asks for {}", first.name);
    }
    let mut greeter = Greeter {
        accounts,
        chosen: 0,
        field: Field::password(),
        note: None,
        waiting: false,
        done: false,
        talk: Talk::default(),
        redraw: false,
        pointer: None,
        size: (0.0, 0.0),
        pressed: None,
    };
    let mut shown = false;
    loop {
        let watches: Vec<Watch<'_>> = greeter.talk.fd().map(Watch::Read).into_iter().collect();
        let mut dispatched = app
            .dispatch(Some(time::until_next_minute()), &watches)
            .map_err(|e| e.to_string())?;
        let talked = !dispatched.ready.is_empty();
        let events = dispatched.take(window);
        if events.closed {
            return Ok(());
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
                greeter.heard(&mut app, window, heard);
            }
        }
        // A new minute (or the clock was set).
        if time::minute_changed() {
            greeter.redraw = true;
        }
        if greeter.redraw && app.ready(window) {
            greeter.redraw = false;
            let size = app.size(window);
            greeter.size = (size.0 as f32, size.1 as f32);
            let caps = app.modifiers().caps_lock;
            let scene = greeter.draw(app.text(), size, caps);
            app.draw(window, &scene).map_err(|e| e.to_string())?;
            if !shown {
                shown = true;
                app.desktop_ready();
                // SAFETY: a NUL-ended string sd_notify only reads.
                unsafe { sd_notify(0, c"READY=1".as_ptr()) };
            }
        }
    }
}

impl Greeter {
    fn input(&mut self, app: &mut App, window: WindowId, input: &Input) {
        let key = match input {
            Input::Key(key) => key,
            Input::Pointer(pointer) => return self.pointer(app, window, pointer),
            Input::Focus(_) => return,
        };
        if self.done || self.waiting || key.state == KeyState::Released {
            return;
        }
        match key.sym {
            Keysym::Return | Keysym::KP_Enter if key.state == KeyState::Pressed => {
                self.sign_in(app, window);
            }
            Keysym::Up | Keysym::Down if self.accounts.len() > 1 => {
                let n = self.accounts.len();
                self.chosen = if key.sym == Keysym::Up {
                    (self.chosen + n - 1) % n
                } else {
                    (self.chosen + 1) % n
                };
                info!("greeter: asks for {}", self.accounts[self.chosen].name);
                self.field.clear();
                self.note = None;
                self.talk.cancel();
                self.redraw = true;
            }
            // A paste needs a clipboard: none at the greeter.
            _ => match self.field.key(key) {
                Edit::Changed => {
                    self.note = None;
                    self.redraw = true;
                }
                Edit::None | Edit::Paste => {}
            },
        }
    }

    /// The pointer: a press and release over Restart or Shut Down does it.
    fn pointer(&mut self, app: &mut App, window: WindowId, pointer: &Pointer) {
        match *pointer {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                self.pointer = Some((x as f32, y as f32))
            }
            Pointer::Leave => {
                self.pointer = None;
                self.pressed = None;
            }
            Pointer::Button {
                button: Button::Left,
                pressed,
            } => {
                let over = self.power_under();
                if pressed {
                    self.pressed = over;
                } else if let Some(what) = self.pressed.take()
                    && over == Some(what)
                    && !self.done
                {
                    self.power(app, window, what);
                }
            }
            _ => {}
        }
    }

    /// Restart or Shut Down, now. Refused (someone else is signed in,
    /// polkit would ask), the note says so.
    fn power(&mut self, app: &mut App, window: WindowId, what: Power) {
        info!("greeter: {what:?}");
        if let Err(e) = login::power(what) {
            warn!("greeter: {what:?}: {e}");
            let note = match what {
                Power::Restart => "Beize can't restart right now.",
                _ => "Beize can't shut down right now.",
            };
            // The password typed so far stays.
            app.shake(window);
            self.note = Some(note.into());
            self.redraw = true;
        }
    }

    /// The power button under the pointer.
    fn power_under(&self) -> Option<Power> {
        let (x, y) = self.pointer?;
        POWER.iter().enumerate().find_map(|(i, (what, _, _))| {
            let [cx, cy] = power_centre(self.size, i);
            let r = POWER_DISC / 2.0;
            // The disc and its label beneath.
            (x >= cx - POWER_APART / 2.0
                && x < cx + POWER_APART / 2.0
                && y >= cy - r
                && y < cy + r + GAP / 2.0 + LABEL_SIZE * 1.4)
                .then_some(*what)
        })
    }

    /// The password to PAM: a new conversation, or the answer to a
    /// question PAM asks in this one.
    fn sign_in(&mut self, app: &mut App, window: WindowId) {
        // None found at the start (NSS not answering yet, an account made
        // since): looked for again, not a dead field.
        if self.accounts.is_empty() {
            self.accounts = accounts::persons();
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
            self.failed(
                app,
                window,
                "Beize can't check the password right now.".into(),
            );
        }
    }

    fn heard(&mut self, app: &mut App, window: WindowId, heard: Heard) {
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
                self.note = shown(notes);
                self.redraw = true;
            }
            Heard::SignedIn => {
                info!("greeter: signed in");
                self.done = true;
                self.redraw = true;
            }
            Heard::Wrong { notes } => {
                self.note = shown(notes);
                // PAM's notes say nothing secret (pam_faillock's lock).
                match &self.note {
                    Some(note) => info!("greeter: wrong password; {note}"),
                    None => info!("greeter: wrong password"),
                }
                app.shake(window);
                self.reset();
            }
            Heard::NotNow { notes } => {
                let note =
                    shown(notes).unwrap_or_else(|| "This account can't sign in right now.".into());
                self.failed(app, window, note);
            }
            Heard::Failed { reason } => {
                warn!("greeter: {reason}");
                self.failed(app, window, "Beize couldn't sign you in.".into());
            }
            Heard::SessionFailed { reason } => {
                warn!("greeter: the desktop did not start: {reason}");
                self.failed(
                    app,
                    window,
                    "Your desktop didn't start. Please try again.".into(),
                );
            }
        }
    }

    fn failed(&mut self, app: &mut App, window: WindowId, note: String) {
        app.shake(window);
        self.note = Some(note);
        self.reset();
    }

    /// Ready for the next attempt: a new conversation.
    fn reset(&mut self) {
        self.waiting = false;
        self.field.release();
        self.field = Field::password();
        self.talk.cancel();
        self.redraw = true;
    }

    fn draw(&self, text: &mut Text, (w, h): (u32, u32), caps_lock: bool) -> Scene {
        let (w, h) = (w as f32, h as f32);
        let mut scene = Scene::new();
        // All transparent: the background shows.
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        });
        if self.done {
            return scene;
        }
        let style = |size, weight, color| Style {
            family: Family::Sans,
            size,
            weight,
            color,
        };
        let mut centred = |scene: &mut Scene, line: &str, style: &Style, y: f32| {
            let layout = text.layout(line, style, None);
            let height = layout.height();
            scene.text(&layout, ((w - layout.width()) / 2.0).round(), y);
            height
        };
        if let Some((date, clock)) = time::now() {
            let date_height = centred(&mut scene, &date, &style(DATE_SIZE, 600.0, INK), DATE_TOP);
            centred(
                &mut scene,
                &clock,
                &style(TIME_SIZE, 700.0, INK),
                DATE_TOP + date_height,
            );
        }
        let field_top = h - FIELD_BOTTOM - field::HEIGHT;
        if let Some(account) = self.accounts.get(self.chosen) {
            let name_top = field_top - GAP - NAME_SIZE * 1.3;
            centred(
                &mut scene,
                &account.shown,
                &style(NAME_SIZE, 600.0, INK),
                name_top,
            );
            // The picture: its initial on a disc, until accounts have
            // pictures (step 4).
            let centre = [w / 2.0, name_top - GAP - PICTURE / 2.0];
            scene.circle(centre, PICTURE / 2.0, Color { a: 0x50, ..INK });
            let initial: String = account.shown.chars().take(1).collect();
            let layout = text.layout(&initial.to_uppercase(), &style(28.0, 600.0, INK), None);
            scene.text(
                &layout,
                (centre[0] - layout.width() / 2.0).round(),
                (centre[1] - layout.height() / 2.0).round(),
            );
        }
        let rect = Rect {
            x: ((w - FIELD_WIDTH) / 2.0).round(),
            y: field_top,
            w: FIELD_WIDTH,
            h: field::HEIGHT,
        };
        self.field.draw(
            &mut scene,
            text,
            rect,
            Appearance::Dark,
            true,
            caps_lock,
            self.waiting.then_some(WAITING),
        );
        // Under the field: why it did not work, else the hint to the other
        // accounts.
        let under = match &self.note {
            Some(note) => Some(note.as_str()),
            None => (self.accounts.len() > 1).then_some("↑ ↓ other accounts"),
        };
        if let Some(note) = under {
            let layout = text.layout(
                note,
                &style(NOTE_SIZE, 400.0, INK_SECONDARY),
                Some(w - 2.0 * GAP),
            );
            scene.text(
                &layout,
                ((w - layout.width()) / 2.0).round(),
                field_top + field::HEIGHT + GAP,
            );
        }
        for (i, (_, symbol, label)) in POWER.iter().enumerate() {
            let [cx, cy] = power_centre((w, h), i);
            scene.circle([cx, cy], POWER_DISC / 2.0, Color { a: 0x50, ..INK });
            let half = POWER_SYMBOL as f32 / 2.0;
            scene.symbol(symbol, cx - half, cy - half, POWER_SYMBOL, INK);
            let layout = text.layout(label, &style(LABEL_SIZE, 500.0, INK), None);
            scene.text(
                &layout,
                (cx - layout.width() / 2.0).round(),
                cy + POWER_DISC / 2.0 + GAP / 2.0,
            );
        }
        scene
    }
}

/// The centre of the `i`th power button's disc on a screen of `(w, h)`.
fn power_centre((w, h): (f32, f32), i: usize) -> [f32; 2] {
    let first = w / 2.0 - POWER_APART * (POWER.len() - 1) as f32 / 2.0;
    [
        (first + POWER_APART * i as f32).round(),
        (h - POWER_BOTTOM).round(),
    ]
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

//! A dialog (VISION: one dialog style; ADR 0028 §3, ADR 0031): a question or a
//! name, its lines below, Cancel and the action side by side, in a window of
//! its own on menu glass. Return is the action, Escape cancels; a press and
//! release on a button is that button. Only a key's press counts, so the
//! Return that chose a menu's command, still held, does not answer. The
//! arrows and Tab pick a button, which shows an outline from then on: Return
//! and Space then answer with it. The first press leaves the action, so a
//! key held by accident cannot end in it. Where a dialog comes in the place
//! of another, or its action becomes another, the second click of a double
//! click must not answer what nobody has read: for that long the action waits
//! (Chromium's dialogs do the same, `InputEventActivationProtector`).
//!
//! A dialog that asks for a password (ADR 0031) has a symbol above its title
//! – an image with the app's icon as a badge, macOS 26's – and a field
//! (`field`) between its lines and the buttons, which has the keyboard
//! first: typing goes there, Space too. Tab goes from the field to Cancel, to
//! the action and back to the field (macOS' keyboard navigation), the arrows
//! from button to button. A note below the field says what went wrong. Where
//! one of several may answer, a row above the field names who does; a click on
//! it, or Down, asks for the others (`Outcome::Choose`).
//!
//! A dialog that asks what an app may (ADR 0039 §4) has its answers one below
//! the other (`Dialog::choice`), all alike: no colour and no key pushes to a
//! yes. Return and Space answer only with a button that was picked, and it
//! takes nothing that was typed or clicked for something else (`ahead`).
//!
//! The layout is macOS 26's alert, measured in the Human Interface Guidelines'
//! image of it (alert-macos@2x.png, 350 px across, in Beize's 325): text left
//! and all on one edge, the same space below the buttons as beside them. The
//! text's closer lines are the owner's, on mock-ups (31.10.); the buttons
//! side by side, Cancel on the left, and the password dialog's measures his
//! too (15.11.). Its corners, colours and type are `tokens`' (ADR 0033): a
//! surface's radius, the neutral fill and the accent for the buttons,
//! danger for an error.

use std::cell::Cell;
use std::time::Instant;

use beize_draw::titlebar::DOUBLE_CLICK;
use beize_draw::tokens;
use beize_draw::{AppIcon, Color, Family, IconFiles, Rect, Scene, Style, Text};
use zeroize::Zeroizing;

use crate::Appearance;
use crate::ahead::Ahead;
use crate::button::{self, Kind, Look};
use crate::desktop::{Density, Glass, GlassShape, Shadow};
use crate::field::{self, Edit, Field};
use crate::input::{Button, Input, Key, KeyState, Keysym, Pointer};

/// The measures in Apple's image, at Beize's width of the panel.
const WIDTH: f32 = 325.0;
const TEXT_INSET: f32 = 28.0;
const BUTTON_INSET: f32 = 20.0;
const BUTTON_HEIGHT: f32 = button::HEIGHT;
const BUTTON_SPACE: f32 = button::SPACE;
/// Its top to the title, the title to its line and one line to the next, the
/// text to the buttons.
const TITLE_TOP: f32 = 26.0;
const TITLE_TO_LINE: f32 = 8.0;
const TEXT_TO_BUTTONS: f32 = 21.0;
const RADIUS: f32 = tokens::RADIUS_SURFACE;
/// The symbol: the image 56 pt, the badge 30 on its lower right, 10 beyond
/// it (about 0.55 of it, as macOS 26's), 12 above the title.
const IMAGE: u32 = 56;
const BADGE: u32 = 30;
const BADGE_BEYOND: f32 = 10.0;
/// Over an image narrower than that it moves in with it.
const BADGE_OVER: f32 = 12.0;
const SYMBOL_TO_TITLE: f32 = 12.0;
/// The text to the field, the field to its note, the note's inset.
const TEXT_TO_FIELD: f32 = 16.0;
const WHO_TO_FIELD: f32 = 8.0;
const FIELD_TO_NOTE: f32 = 8.0;
/// The arrow in the row with who answers, and its name's inset, as the
/// field's text has it.
const ARROW: u32 = 12;
const WHO_INSET: f32 = 12.0;
const NOTE_INSET: f32 = 4.0;
/// How much of what waits shows (`set_busy`).
const WAITING: u8 = 128;

/// What an input did to the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    None,
    /// It looks different: draw again.
    Changed,
    Confirmed,
    /// This one of the answers of a `Dialog::choice`.
    Chosen(usize),
    Cancelled,
    /// Ctrl+V in its field: the app asks for the clipboard and hands the
    /// text to `paste`.
    Paste,
    /// Who answers is to be chosen: the app opens a menu at `chooser`.
    Choose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Cancel,
    Confirm,
    Of(usize),
}

/// The symbol above a dialog's title: an image, with a badge on its lower
/// right – the app's icon – if there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub image: IconFiles,
    /// How much of its square the image takes from the left, in points.
    pub wide: u32,
    pub badge: Option<Badge>,
}

/// An app's icon as the dock shows it: Beize's own apps' drawn
/// (`AppIcon`), others' from their file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Badge {
    Own(&'static AppIcon),
    File(IconFiles),
}

impl Badge {
    /// Drawn with its top left corner at x, y, `size` points wide.
    pub fn draw(&self, scene: &mut Scene, x: f32, y: f32, size: u32) {
        let (w, h) = (size as f32, size as f32);
        match self {
            Badge::Own(icon) => icon.draw(scene, Rect { x, y, w, h }),
            Badge::File(files) => scene.image(files, x, y, size),
        }
    }
}

/// A line below the field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    /// It says something went wrong: red.
    pub error: bool,
}

pub struct Dialog {
    symbol: Option<Symbol>,
    title: String,
    lines: Vec<String>,
    /// A smaller line below them.
    small: Option<String>,
    /// Who answers, of several who may.
    who: Option<String>,
    field: Option<Field>,
    note: Option<Note>,
    /// The note is about the answer before the one being checked: hidden
    /// while it is, so the verdict on this one shows anew (GNOME sets its
    /// message on each failure).
    note_stale: bool,
    action: String,
    /// The answers one below the other, in place of Cancel and the action.
    choices: Vec<String>,
    ahead: Cell<Ahead>,
    /// It offers a choice: Cancel beside the action. An alert that only tells
    /// has its one button (`Dialog::info`).
    cancel: bool,
    /// What Cancel is called.
    cancel_label: String,
    /// It waits for its answer to be checked: the field takes nothing, the
    /// action does nothing.
    busy: bool,
    /// Until then the action takes no answer (`after_another`).
    unread_until: Option<Instant>,
    /// The window has the keyboard: the field shows its outline and caret.
    focused: bool,
    caps_lock: bool,
    pointer: Option<(f64, f64)>,
    held: Option<Choice>,
    /// The button the keys picked; none has an outline before they did, and
    /// the field has the keys while none is.
    picked: Option<Choice>,
    /// Where the field was drawn last, for a click on it.
    field_rect: Cell<Option<Rect>>,
    /// As well, for its row with who answers.
    who_rect: Cell<Option<Rect>>,
}

impl Dialog {
    /// A question: Cancel and `action`.
    pub fn new(
        title: impl Into<String>,
        line: impl Into<String>,
        action: impl Into<String>,
    ) -> Dialog {
        Dialog {
            symbol: None,
            title: title.into(),
            lines: vec![line.into()],
            small: None,
            who: None,
            field: None,
            note: None,
            note_stale: false,
            action: action.into(),
            choices: Vec::new(),
            ahead: Cell::default(),
            cancel: true,
            cancel_label: "Cancel".to_owned(),
            busy: false,
            unread_until: None,
            focused: true,
            caps_lock: false,
            pointer: None,
            held: None,
            picked: None,
            field_rect: Cell::new(None),
            who_rect: Cell::new(None),
        }
    }

    /// Something to read: only OK, as Apple's informational alerts.
    pub fn info(title: impl Into<String>, line: impl Into<String>) -> Dialog {
        Dialog::single(title, line, "OK")
    }

    /// One button, `button`, which answers `Confirmed`: something that
    /// happens elsewhere and can only be stopped – a code to type on a
    /// Bluetooth keyboard, whose only button is Cancel (macOS).
    pub fn single(
        title: impl Into<String>,
        line: impl Into<String>,
        button: impl Into<String>,
    ) -> Dialog {
        Dialog {
            cancel: false,
            ..Dialog::new(title, line, button)
        }
    }

    /// A question with `choices` as its answers, one below the other.
    pub fn choice(
        title: impl Into<String>,
        line: impl Into<String>,
        choices: impl IntoIterator<Item = String>,
    ) -> Dialog {
        Dialog {
            choices: choices.into_iter().collect(),
            ..Dialog::single(title, line, "")
        }
    }

    /// With a smaller line below the others.
    pub fn with_small(mut self, line: impl Into<String>) -> Dialog {
        self.small = Some(line.into());
        self
    }

    /// With `symbol` above the title.
    pub fn with_symbol(mut self, symbol: Symbol) -> Dialog {
        self.symbol = Some(symbol);
        self
    }

    /// With another line below the ones it has.
    pub fn with_line(mut self, line: impl Into<String>) -> Dialog {
        self.lines.push(line.into());
        self
    }

    /// With `label` on the button beside the action: "Close" where nothing
    /// is cancelled.
    pub fn with_cancel(mut self, label: impl Into<String>) -> Dialog {
        self.cancel_label = label.into();
        self
    }

    /// Other lines, for what goes on while it is open; its height may change.
    pub fn set_lines(&mut self, lines: Vec<String>) {
        self.lines = lines;
    }

    /// Another action on its button; if it is another, a second click meant
    /// for the one before does not answer.
    pub fn set_action(&mut self, action: impl Into<String>) {
        let action = action.into();
        if action != self.action {
            self.action = action;
            self.held = None;
            self.unread_until = Some(Instant::now() + DOUBLE_CLICK);
        }
    }

    /// It comes where another's button was just pressed.
    pub fn after_another(mut self) -> Dialog {
        self.unread_until = Some(Instant::now() + DOUBLE_CLICK);
        self
    }

    fn unread(&self) -> bool {
        self.unread_until
            .is_some_and(|until| Instant::now() < until)
    }

    /// With `field` below its lines.
    pub fn with_field(mut self, field: Field) -> Dialog {
        self.field = Some(field);
        self
    }

    /// The note below the field; a new one changes its height.
    pub fn set_note(&mut self, note: Option<Note>) {
        self.note = note;
        self.note_stale = false;
    }

    /// Whether it waits for its answer to be checked. Waiting, the answer's
    /// dots stay dimmed in the field and the note before hides, in its
    /// place; once the verdict is in, the field is empty (macOS, GNOME, UAC
    /// empty it with the verdict, not before).
    pub fn set_busy(&mut self, busy: bool) {
        self.busy = busy;
        if busy {
            self.note_stale = self.note.is_some();
        } else if let Some(field) = &mut self.field {
            field.release();
        }
    }

    /// Caps Lock is on or off: true if that changes what it shows.
    pub fn set_caps_lock(&mut self, on: bool) -> bool {
        let changed = self.field.is_some() && self.caps_lock != on;
        self.caps_lock = on;
        changed
    }

    /// What PAM asks for, in its field (`Field::set_prompt`).
    pub fn set_prompt(&mut self, prompt: &str, echo: bool) {
        if let Some(field) = &mut self.field {
            field.set_prompt(prompt, echo);
        }
    }

    /// The field has the keys again, no button picked.
    pub fn focus_field(&mut self) {
        if self.field.is_some() {
            self.picked = None;
        }
    }

    /// What its field holds, which it no longer does.
    pub fn take_answer(&mut self) -> Option<Zeroizing<String>> {
        self.field.as_mut().map(Field::take)
    }

    /// Who answers, of several who may: shown above the field.
    pub fn set_who(&mut self, name: impl Into<String>) {
        self.who = Some(name.into());
    }

    /// The row with who answers, as drawn last: where its menu opens.
    pub fn chooser(&self) -> Option<Rect> {
        self.who_rect.get()
    }

    /// The clipboard's text into its field.
    pub fn paste(&mut self, text: &str) -> Outcome {
        if self.busy {
            return Outcome::None;
        }
        match self.field.as_mut().map(|field| field.paste(text)) {
            Some(Edit::Changed) => Outcome::Changed,
            _ => Outcome::None,
        }
    }

    fn style(size: f32, weight: f32, color: Color) -> Style {
        Style {
            family: Family::Sans,
            size,
            weight,
            color,
        }
    }

    /// How wide its text may run.
    fn text_width() -> f32 {
        WIDTH - 2.0 * TEXT_INSET
    }

    fn field_width() -> f32 {
        WIDTH - 2.0 * BUTTON_INSET
    }

    /// Where its parts lie from the top, as its text wraps.
    fn layout(&self, text: &mut Text, ink: Color, soft: Color, red: Color) -> Layout {
        let room = Some(Self::text_width());
        let mut y = TITLE_TOP;
        let symbol = self.symbol.as_ref().map(|_| {
            let at = y;
            y += IMAGE as f32 + BADGE_BEYOND + SYMBOL_TO_TITLE;
            at
        });
        let title = text.layout(
            &self.title,
            &Self::style(tokens::TEXT, tokens::SEMIBOLD, ink),
            room,
        );
        let title_y = y;
        y += title.height();
        let mut lines = Vec::new();
        for line in &self.lines {
            y += TITLE_TO_LINE;
            let layout = text.layout(line, &Self::style(tokens::TEXT, tokens::REGULAR, ink), room);
            lines.push((layout, y.round()));
            y += lines.last().map_or(0.0, |(l, _)| l.height());
        }
        if let Some(small) = &self.small {
            y += TITLE_TO_LINE;
            let style = Self::style(tokens::TEXT_SMALL, tokens::REGULAR, soft);
            let layout = text.layout(small, &style, room);
            let at = y.round();
            y += layout.height();
            lines.push((layout, at));
        }
        let mut row = |space: f32| {
            y += space;
            let rect = Rect {
                x: BUTTON_INSET,
                y: y.round(),
                w: Self::field_width(),
                h: field::HEIGHT,
            };
            y += field::HEIGHT;
            rect
        };
        let who = self.who.as_ref().map(|_| row(TEXT_TO_FIELD));
        let field = self.field.as_ref().map(|_| {
            row(if who.is_some() {
                WHO_TO_FIELD
            } else {
                TEXT_TO_FIELD
            })
        });
        let note = match (&self.note, field) {
            (Some(note), Some(_)) => {
                y += FIELD_TO_NOTE;
                let color = if note.error { red } else { ink };
                let room = Some(Self::field_width() - 2.0 * NOTE_INSET);
                let layout = text.layout(
                    &note.text,
                    &Self::style(tokens::TEXT_SMALL, tokens::REGULAR, color),
                    room,
                );
                let at = y.round();
                y += layout.height();
                Some((layout, at))
            }
            _ => None,
        };
        let more = self.choices.len().saturating_sub(1) as f32;
        y += TEXT_TO_BUTTONS + BUTTON_HEIGHT + BUTTON_INSET;
        y += more * (BUTTON_HEIGHT + BUTTON_SPACE);
        Layout {
            symbol,
            title: (title, title_y.round()),
            lines,
            who,
            field,
            note,
            height: y.ceil(),
        }
    }

    pub fn size(&self, text: &mut Text) -> (u32, u32) {
        let layout = self.layout(
            text,
            tokens::LIGHT.ink,
            tokens::LIGHT.ink_secondary,
            tokens::LIGHT.danger,
        );
        (WIDTH as u32, layout.height as u32)
    }

    /// The glass below a dialog of `size`, as below a menu.
    pub fn glass((w, h): (u32, u32)) -> Glass {
        Glass {
            shapes: vec![GlassShape {
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    w: w as f32,
                    h: h as f32,
                },
                radius: RADIUS,
                rim: true,
                opacity: 1.0,
            }],
            density: Density::Dense,
            shadow: Shadow::Floating,
            smoke: None,
        }
    }

    /// Where the buttons lie in a dialog of `(w, h)`, along its bottom: Cancel
    /// on the left and the action on the right, each half the width in whole
    /// points; one alone, or several answers one below the other, across it.
    fn buttons(&self, (w, h): (f32, f32)) -> Vec<(Choice, Rect)> {
        let y = h - BUTTON_INSET - BUTTON_HEIGHT;
        let across = w - 2.0 * BUTTON_INSET;
        let button = |x: f32, y: f32, w: f32| Rect {
            x,
            y,
            w,
            h: BUTTON_HEIGHT,
        };
        if !self.choices.is_empty() {
            let last = self.choices.len() - 1;
            return (0..=last)
                .map(|i| {
                    let above = (last - i) as f32 * (BUTTON_HEIGHT + BUTTON_SPACE);
                    (Choice::Of(i), button(BUTTON_INSET, y - above, across))
                })
                .collect();
        }
        if !self.cancel {
            return vec![(Choice::Confirm, button(BUTTON_INSET, y, across))];
        }
        let half = ((across - BUTTON_SPACE) / 2.0).floor();
        let x = BUTTON_INSET + half + BUTTON_SPACE;
        vec![
            (Choice::Cancel, button(BUTTON_INSET, y, half)),
            (Choice::Confirm, button(x, y, w - BUTTON_INSET - x)),
        ]
    }

    fn pointer_in(&self, r: Rect) -> bool {
        self.pointer.is_some_and(|at| button::holds(r, at))
    }

    fn choice_at(&self, size: (f32, f32)) -> Option<Choice> {
        self.buttons(size)
            .into_iter()
            .find_map(|(choice, r)| self.pointer_in(r).then_some(choice))
    }

    /// The button an arrow goes to: the other, or the only one; of several
    /// answers the next, or `back`, the one before. The first goes to the last
    /// of them, the no: Down and Return are also how one picks from a list, and
    /// a question may come in the middle of that.
    fn next(&self, back: bool) -> Choice {
        let n = self.choices.len();
        if n > 0 {
            return Choice::Of(match self.picked {
                Some(Choice::Of(i)) if back => (i + n - 1) % n,
                Some(Choice::Of(i)) => (i + 1) % n,
                _ => n - 1,
            });
        }
        match (self.cancel, self.picked) {
            (false, _) | (true, Some(Choice::Cancel)) => Choice::Confirm,
            (true, _) => Choice::Cancel,
        }
    }

    /// Where Tab goes: with a field from it to Cancel, the action and back,
    /// backwards with Shift; without one as an arrow.
    fn tab(&self, back: bool) -> Option<Choice> {
        if self.field.is_none() {
            return Some(self.next(back));
        }
        let order = if self.cancel {
            &[None, Some(Choice::Cancel), Some(Choice::Confirm)][..]
        } else {
            &[None, Some(Choice::Confirm)][..]
        };
        let at = order.iter().position(|c| *c == self.picked).unwrap_or(0);
        let n = order.len();
        order[if back { (at + n - 1) % n } else { (at + 1) % n }]
    }

    fn answer(&self, choice: Choice) -> Outcome {
        match choice {
            Choice::Cancel => Outcome::Cancelled,
            Choice::Confirm | Choice::Of(_) if self.busy || self.unread() => Outcome::None,
            Choice::Of(i) => Outcome::Chosen(i),
            Choice::Confirm => Outcome::Confirmed,
        }
    }

    /// The field has the keys: it has one and no button is picked.
    fn typing(&self) -> bool {
        self.field.is_some() && self.picked.is_none()
    }

    fn may_choose(&self) -> bool {
        self.who.is_some() && !self.busy
    }

    fn key(&mut self, key: &Key) -> Outcome {
        let pressed = key.state == KeyState::Pressed;
        match key.sym {
            Keysym::Escape if pressed => Outcome::Cancelled,
            Keysym::Return | Keysym::KP_Enter if pressed => match self.picked {
                Some(choice) => self.answer(choice),
                None if self.choices.is_empty() => self.answer(Choice::Confirm),
                None => Outcome::None,
            },
            Keysym::Tab | Keysym::ISO_Left_Tab if pressed => {
                let back = key.sym == Keysym::ISO_Left_Tab || key.mods.shift;
                self.picked = self.tab(back);
                Outcome::Changed
            }
            Keysym::Up | Keysym::Down | Keysym::Left | Keysym::Right
                if pressed && !self.typing() =>
            {
                let back = matches!(key.sym, Keysym::Up | Keysym::Left);
                self.picked = Some(self.next(back));
                Outcome::Changed
            }
            Keysym::Down if pressed && self.may_choose() => Outcome::Choose,
            Keysym::space if pressed && !self.typing() => {
                self.picked.map_or(Outcome::None, |c| self.answer(c))
            }
            _ if self.typing() && !self.busy => match self.field.as_mut().map(|f| f.key(key)) {
                Some(Edit::Changed) => Outcome::Changed,
                Some(Edit::Paste) => Outcome::Paste,
                _ => Outcome::None,
            },
            _ => Outcome::None,
        }
    }

    /// Typed or clicked before anyone can have read the question. Escape gives
    /// nothing away, so it counts at once.
    fn for_something_else(&self, input: &Input) -> bool {
        if self.choices.is_empty() {
            return false;
        }
        let now = Instant::now();
        match input {
            Input::Key(key) if key.sym != Keysym::Escape && key.state != KeyState::Released => {
                let mut ahead = self.ahead.get();
                let is = ahead.key(now);
                self.ahead.set(ahead);
                is
            }
            Input::Pointer(Pointer::Button { pressed: true, .. }) => self.ahead.get().click(now),
            _ => false,
        }
    }

    /// What `input`, to the dialog of `size`, does.
    pub fn input(&mut self, input: &Input, (w, h): (u32, u32)) -> Outcome {
        let size = (w as f32, h as f32);
        if self.for_something_else(input) {
            return Outcome::None;
        }
        match input {
            Input::Key(key) if key.state != KeyState::Released => self.key(key),
            Input::Focus(focused) => {
                self.focused = *focused;
                if self.field.is_some() {
                    Outcome::Changed
                } else {
                    Outcome::None
                }
            }
            Input::Pointer(Pointer::Enter(x, y) | Pointer::Motion(x, y)) => {
                self.pointer = Some((*x, *y));
                Outcome::None
            }
            Input::Pointer(Pointer::Leave) => {
                self.pointer = None;
                if self.held.take().is_some() {
                    Outcome::Changed
                } else {
                    Outcome::None
                }
            }
            Input::Pointer(Pointer::Button {
                button: Button::Left,
                pressed: true,
            }) => {
                self.held = self
                    .choice_at(size)
                    .filter(|&c| c == Choice::Cancel || !self.unread());
                if self.held.is_some() {
                    return Outcome::Changed;
                }
                if self.may_choose() && self.who_rect.get().is_some_and(|r| self.pointer_in(r)) {
                    return Outcome::Choose;
                }
                // A click on the field gives it the keys back.
                let on_field = self.field_rect.get().is_some_and(|r| self.pointer_in(r));
                if on_field && self.picked.take().is_some() {
                    Outcome::Changed
                } else {
                    Outcome::None
                }
            }
            Input::Pointer(Pointer::Button {
                button: Button::Left,
                pressed: false,
            }) => {
                let held = self.held.take();
                match (held, self.choice_at(size)) {
                    (Some(a), Some(b)) if a == b => match self.answer(a) {
                        Outcome::None => Outcome::Changed,
                        answer => answer,
                    },
                    (Some(_), _) => Outcome::Changed,
                    (None, _) => Outcome::None,
                }
            }
            _ => Outcome::None,
        }
    }

    /// Its content in `(w, h)` for `appearance`; the rest shows the glass.
    pub fn draw(&self, text: &mut Text, (w, h): (u32, u32), appearance: Appearance) -> Scene {
        let (w, h) = (w as f32, h as f32);
        let mut ahead = self.ahead.get();
        ahead.shows(Instant::now());
        self.ahead.set(ahead);
        let mut scene = Scene::new();
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        });
        let palette = tokens::palette(appearance);
        let ink = palette.ink;
        let layout = self.layout(text, ink, palette.ink_secondary, palette.danger);
        if let (Some(symbol), Some(y)) = (&self.symbol, layout.symbol) {
            scene.image(&symbol.image, TEXT_INSET, y, IMAGE);
            let at = IMAGE as f32 + BADGE_BEYOND - BADGE as f32;
            let left = at.min(symbol.wide as f32 - BADGE_OVER);
            if let Some(badge) = &symbol.badge {
                badge.draw(&mut scene, TEXT_INSET + left, y + at, BADGE);
            }
        }
        let (title, title_y) = &layout.title;
        scene.text(title, TEXT_INSET, *title_y);
        for (line, y) in &layout.lines {
            scene.text(line, TEXT_INSET, *y);
        }
        self.who_rect.set(layout.who);
        if let (Some(who), Some(rect)) = (&self.who, layout.who) {
            let shown = Color {
                a: if self.busy { WAITING } else { ink.a },
                ..ink
            };
            scene.rounded(rect, field::RADIUS, palette.fill);
            let style = Self::style(tokens::TEXT, tokens::REGULAR, shown);
            let room = rect.w - 3.0 * WHO_INSET - ARROW as f32;
            let name = crate::menu::fitted(text, who, &style, room);
            let name = text.layout(&name, &style, None);
            scene.text(
                &name,
                rect.x + WHO_INSET,
                (rect.y + (rect.h - name.height()) / 2.0).round(),
            );
            let size = ARROW as f32;
            scene.symbol(
                "caret-down-bold",
                rect.x + rect.w - WHO_INSET - size,
                (rect.y + (rect.h - size) / 2.0).round(),
                ARROW,
                shown,
            );
        }
        self.field_rect.set(layout.field);
        if let (Some(field), Some(rect)) = (&self.field, layout.field) {
            let focused = self.focused && self.picked.is_none();
            let waiting = self.busy.then_some(WAITING);
            field.draw(
                &mut scene,
                text,
                rect,
                appearance,
                focused,
                self.caps_lock,
                waiting,
            );
        }
        if let (Some((note, y)), Some(rect)) = (&layout.note, layout.field)
            && !self.note_stale
        {
            scene.text(note, rect.x + NOTE_INSET, *y);
        }

        let look = |choice: Choice| {
            if self.busy && choice == Choice::Confirm {
                Look::Waiting
            } else if self.held == Some(choice) {
                Look::Held
            } else {
                Look::Rest
            }
        };
        let mut button = |rect: Rect, label: &str, kind: Kind, choice: Choice| {
            button::push(
                &mut scene,
                text,
                rect,
                label,
                kind,
                look(choice),
                appearance,
            );
            if self.picked == Some(choice) {
                button::focus(&mut scene, rect, rect.h / 2.0);
            }
        };
        for (choice, rect) in self.buttons((w, h)) {
            let (label, kind) = match choice {
                Choice::Cancel => (&self.cancel_label, Kind::Neutral),
                Choice::Confirm => (&self.action, Kind::Action),
                Choice::Of(i) => (&self.choices[i], Kind::Neutral),
            };
            button(rect, label, kind, choice);
        }
        scene
    }
}

/// Where a dialog's parts lie: the symbol's top, the title and each line
/// with theirs, the field, the note with its top, the whole height.
struct Layout {
    symbol: Option<f32>,
    title: (beize_draw::text::Layout<Color>, f32),
    lines: Vec<(beize_draw::text::Layout<Color>, f32)>,
    who: Option<Rect>,
    field: Option<Rect>,
    note: Option<(beize_draw::text::Layout<Color>, f32)>,
    height: f32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Modifiers;

    const SIZE: (u32, u32) = (325, 148);

    fn size() -> (f32, f32) {
        (SIZE.0 as f32, SIZE.1 as f32)
    }

    fn buttons(dialog: &Dialog) -> (Option<Rect>, Rect) {
        let find = |wanted| {
            let mut buttons = dialog.buttons(size()).into_iter();
            buttons.find_map(|(choice, r)| (choice == wanted).then_some(r))
        };
        (find(Choice::Cancel), find(Choice::Confirm).unwrap())
    }

    fn question() -> Dialog {
        Dialog::choice(
            "t",
            "l",
            ["Allow", "Allow Once", "Don't"].map(str::to_owned),
        )
    }

    /// As if it had shown for a while.
    fn read(dialog: &Dialog) {
        let mut ahead = Ahead::default();
        ahead.shows(Instant::now() - std::time::Duration::from_secs(5));
        dialog.ahead.set(ahead);
    }

    #[test]
    fn a_question_is_answered_only_by_a_button_that_was_picked() {
        let mut dialog = question();
        read(&dialog);
        assert_eq!(key(&mut dialog, Keysym::Return), Outcome::None);
        assert_eq!(key(&mut dialog, Keysym::space), Outcome::None);
        // The first key goes to the no, whichever it is.
        for first in [Keysym::Down, Keysym::Up, Keysym::Tab] {
            dialog.picked = None;
            key(&mut dialog, first);
            assert_eq!(key(&mut dialog, Keysym::Return), Outcome::Chosen(2));
        }
        key(&mut dialog, Keysym::Up);
        assert_eq!(key(&mut dialog, Keysym::Return), Outcome::Chosen(1));
        key(&mut dialog, Keysym::Up);
        assert_eq!(key(&mut dialog, Keysym::space), Outcome::Chosen(0));
        key(&mut dialog, Keysym::Up);
        assert_eq!(key(&mut dialog, Keysym::space), Outcome::Chosen(2));
        let places = dialog.buttons(size());
        for (i, (choice, r)) in places.iter().enumerate() {
            assert_eq!(*choice, Choice::Of(i));
            at(&mut dialog, middle(*r));
            press(&mut dialog, true);
            assert_eq!(press(&mut dialog, false), Outcome::Chosen(i));
        }
        assert!(places.is_sorted_by(|a, b| a.1.y + a.1.h < b.1.y));
        assert_eq!(places[2].1.y + places[2].1.h, size().1 - BUTTON_INSET);
        assert_eq!(key(&mut dialog, Keysym::Escape), Outcome::Cancelled);
    }

    #[test]
    fn a_question_takes_nothing_meant_for_something_else() {
        let mut dialog = question();
        let first = dialog.buttons(size())[0].1;
        let mut ahead = Ahead::default();
        ahead.shows(Instant::now());
        dialog.ahead.set(ahead);
        key(&mut dialog, Keysym::Tab);
        assert_eq!(dialog.picked, None);
        assert_eq!(key(&mut dialog, Keysym::Return), Outcome::None);
        at(&mut dialog, middle(first));
        press(&mut dialog, true);
        assert_eq!(press(&mut dialog, false), Outcome::None);
        assert_eq!(key(&mut dialog, Keysym::Escape), Outcome::Cancelled);
    }

    fn at(dialog: &mut Dialog, (x, y): (f32, f32)) {
        dialog.input(
            &Input::Pointer(Pointer::Motion(f64::from(x), f64::from(y))),
            SIZE,
        );
    }

    fn press(dialog: &mut Dialog, pressed: bool) -> Outcome {
        dialog.input(
            &Input::Pointer(Pointer::Button {
                button: Button::Left,
                pressed,
            }),
            SIZE,
        )
    }

    fn middle(r: Rect) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    #[test]
    fn a_press_and_release_on_a_button_is_that_button() {
        let mut dialog = Dialog::new("t", "l", "a");
        let (cancel, confirm) = buttons(&dialog);
        at(&mut dialog, middle(cancel.unwrap()));
        assert_eq!(press(&mut dialog, true), Outcome::Changed);
        assert_eq!(press(&mut dialog, false), Outcome::Cancelled);
        at(&mut dialog, middle(confirm));
        press(&mut dialog, true);
        assert_eq!(press(&mut dialog, false), Outcome::Confirmed);
    }

    #[test]
    fn who_answers_is_chosen_until_the_answer_is_checked() {
        let mut dialog = Dialog::new("t", "l", "a").with_field(Field::password());
        assert_eq!(key(&mut dialog, Keysym::Down), Outcome::None);
        dialog.set_who("anna");
        let row = Rect {
            x: 20.0,
            y: 60.0,
            w: 285.0,
            h: 28.0,
        };
        dialog.who_rect.set(Some(row));
        at(&mut dialog, middle(row));
        assert_eq!(press(&mut dialog, true), Outcome::Choose);
        assert_eq!(key(&mut dialog, Keysym::Down), Outcome::Choose);
        dialog.set_busy(true);
        assert_eq!(press(&mut dialog, true), Outcome::None);
        assert_eq!(key(&mut dialog, Keysym::Down), Outcome::None);
    }

    #[test]
    fn a_second_click_does_not_answer_what_nobody_read() {
        let mut dialog = Dialog::new("t", "l", "a").after_another();
        let (cancel, confirm) = buttons(&dialog);
        at(&mut dialog, middle(confirm));
        assert_eq!(press(&mut dialog, true), Outcome::None);
        // Released later, it is still that click.
        dialog.unread_until = Some(Instant::now());
        assert_eq!(press(&mut dialog, false), Outcome::None);
        press(&mut dialog, true);
        assert_eq!(press(&mut dialog, false), Outcome::Confirmed);
        // The same action stays, another one waits; Cancel never does.
        dialog.set_action("a");
        assert_eq!(key(&mut dialog, Keysym::Return), Outcome::Confirmed);
        dialog.set_action("b");
        assert_eq!(key(&mut dialog, Keysym::Return), Outcome::None);
        assert_eq!(key(&mut dialog, Keysym::Escape), Outcome::Cancelled);
        at(&mut dialog, middle(cancel.unwrap()));
        press(&mut dialog, true);
        assert_eq!(press(&mut dialog, false), Outcome::Cancelled);
    }

    #[test]
    fn moved_off_a_button_a_release_chooses_nothing() {
        let mut dialog = Dialog::new("t", "l", "a");
        let (cancel, confirm) = buttons(&dialog);
        at(&mut dialog, middle(confirm));
        press(&mut dialog, true);
        at(&mut dialog, middle(cancel.unwrap()));
        assert_eq!(press(&mut dialog, false), Outcome::Changed);
        // A press beside the buttons chooses nothing either.
        at(&mut dialog, (2.0, 2.0));
        assert_eq!(press(&mut dialog, true), Outcome::None);
        assert_eq!(press(&mut dialog, false), Outcome::None);
    }

    #[test]
    fn the_buttons_lie_side_by_side_with_cancel_on_the_left() {
        let dialog = Dialog::new("t", "l", "a");
        let (cancel, confirm) = buttons(&dialog);
        let cancel = cancel.unwrap();
        assert_eq!(cancel.y, confirm.y);
        assert_eq!(cancel.x + cancel.w + BUTTON_SPACE, confirm.x);
        // Half each, in whole points; the same space below them as beside them.
        assert!((cancel.w - confirm.w).abs() <= 1.0);
        assert_eq!(cancel.w.fract(), 0.0);
        assert_eq!(size().1 - (cancel.y + cancel.h), cancel.x);
        assert_eq!(size().0 - (confirm.x + confirm.w), cancel.x);
    }

    fn key_with(dialog: &mut Dialog, sym: Keysym, text: Option<&str>, shift: bool) -> Outcome {
        dialog.input(
            &Input::Key(Key {
                sym,
                text: text.map(str::to_owned),
                mods: Modifiers {
                    shift,
                    ..Modifiers::default()
                },
                state: KeyState::Pressed,
            }),
            SIZE,
        )
    }

    fn key(dialog: &mut Dialog, sym: Keysym) -> Outcome {
        key_with(dialog, sym, None, false)
    }

    #[test]
    fn return_is_the_action_until_the_keys_pick_another() {
        let mut dialog = Dialog::new("t", "l", "a");
        assert_eq!(key(&mut dialog, Keysym::space), Outcome::None);
        assert_eq!(key(&mut dialog, Keysym::Down), Outcome::Changed);
        assert_eq!(key(&mut dialog, Keysym::Return), Outcome::Cancelled);
        let mut dialog = Dialog::new("t", "l", "a");
        assert_eq!(key(&mut dialog, Keysym::Return), Outcome::Confirmed);
    }

    #[test]
    fn the_arrows_go_from_one_button_to_the_other() {
        let mut dialog = Dialog::new("t", "l", "a");
        key(&mut dialog, Keysym::Left);
        assert_eq!(dialog.picked, Some(Choice::Cancel));
        key(&mut dialog, Keysym::Tab);
        assert_eq!(dialog.picked, Some(Choice::Confirm));
        assert_eq!(key(&mut dialog, Keysym::space), Outcome::Confirmed);
        // Escape stays Cancel, whatever is picked.
        assert_eq!(key(&mut dialog, Keysym::Escape), Outcome::Cancelled);
    }

    #[test]
    fn an_info_dialogs_one_button_gets_the_outline() {
        let mut dialog = Dialog::info("t", "l");
        assert_eq!(key(&mut dialog, Keysym::Down), Outcome::Changed);
        assert_eq!(dialog.picked, Some(Choice::Confirm));
        assert_eq!(key(&mut dialog, Keysym::Return), Outcome::Confirmed);
    }

    #[test]
    fn an_info_dialog_has_its_one_button_across() {
        let mut dialog = Dialog::info("t", "l");
        let (cancel, confirm) = buttons(&dialog);
        assert!(cancel.is_none());
        assert_eq!(confirm.w, size().0 - 2.0 * BUTTON_INSET);
        at(&mut dialog, middle(confirm));
        press(&mut dialog, true);
        assert_eq!(press(&mut dialog, false), Outcome::Confirmed);
    }

    fn password() -> Dialog {
        Dialog::new("t", "l", "Allow").with_field(Field::password())
    }

    #[test]
    fn the_field_has_the_keys_space_and_arrows_too() {
        let mut dialog = password();
        assert_eq!(
            key_with(&mut dialog, Keysym::a, Some("a"), false),
            Outcome::Changed
        );
        assert_eq!(
            key_with(&mut dialog, Keysym::space, Some(" "), false),
            Outcome::Changed
        );
        assert_eq!(key(&mut dialog, Keysym::Left), Outcome::None);
        assert_eq!(dialog.picked, None);
        assert_eq!(key(&mut dialog, Keysym::Return), Outcome::Confirmed);
        assert_eq!(dialog.take_answer().unwrap().as_str(), "a ");
    }

    #[test]
    fn tab_goes_from_the_field_to_the_buttons_and_back() {
        let mut dialog = password();
        key(&mut dialog, Keysym::Tab);
        assert_eq!(dialog.picked, Some(Choice::Cancel));
        // A button picked: typing goes nowhere, the arrows go along.
        assert_eq!(
            key_with(&mut dialog, Keysym::a, Some("a"), false),
            Outcome::None
        );
        key(&mut dialog, Keysym::Right);
        assert_eq!(dialog.picked, Some(Choice::Confirm));
        key(&mut dialog, Keysym::Tab);
        assert_eq!(dialog.picked, None);
        key_with(&mut dialog, Keysym::ISO_Left_Tab, None, true);
        assert_eq!(dialog.picked, Some(Choice::Confirm));
        assert!(dialog.take_answer().unwrap().is_empty());
    }

    #[test]
    fn while_busy_the_field_takes_nothing_and_allow_waits() {
        let mut dialog = password();
        dialog.set_busy(true);
        assert_eq!(
            key_with(&mut dialog, Keysym::a, Some("a"), false),
            Outcome::None
        );
        assert_eq!(dialog.paste("x"), Outcome::None);
        assert_eq!(key(&mut dialog, Keysym::Return), Outcome::None);
        assert_eq!(key(&mut dialog, Keysym::Escape), Outcome::Cancelled);
        dialog.set_busy(false);
        assert_eq!(dialog.paste("x"), Outcome::Changed);
    }

    #[test]
    fn the_last_note_hides_while_the_next_answer_is_checked() {
        let mut dialog = password();
        let wrong = || {
            Some(Note {
                text: "wrong".into(),
                error: true,
            })
        };
        dialog.set_note(wrong());
        dialog.set_busy(true);
        assert!(dialog.note_stale);
        // The verdict: the same words, shown anew.
        dialog.set_note(wrong());
        dialog.set_busy(false);
        assert!(!dialog.note_stale && dialog.note.is_some());
    }

    #[test]
    fn ctrl_v_in_the_field_asks_for_the_clipboard() {
        let mut dialog = password();
        let outcome = dialog.input(
            &Input::Key(Key {
                sym: Keysym::v,
                text: Some("\u{16}".into()),
                mods: Modifiers {
                    ctrl: true,
                    ..Modifiers::default()
                },
                state: KeyState::Pressed,
            }),
            SIZE,
        );
        assert_eq!(outcome, Outcome::Paste);
    }

    #[test]
    fn caps_lock_matters_only_with_a_field() {
        let mut plain = Dialog::new("t", "l", "a");
        assert!(!plain.set_caps_lock(true));
        let mut dialog = password();
        assert!(dialog.set_caps_lock(true));
        assert!(!dialog.set_caps_lock(true));
    }
}

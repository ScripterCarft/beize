//! A text field (ADR 0031). A password's shows dots in place of the
//! characters, macOS' secure field: typing adds at the end, Backspace takes
//! the last character; pasting works, copying does not, and nothing shows
//! the text (macOS). One that asks openly (PAM's `ECHO_ON`), a file's name
//! or a search shows what is typed, and has a caret that moves and marks:
//! the arrows, with Ctrl by words and with Shift marking, Home, End, Ctrl+A,
//! a click and a drag.
//!
//! What is typed lies in one buffer of fixed size, PAM's longest answer
//! (`PAM_MAX_RESP_SIZE`, 512 bytes): it never grows, so no copy of it stays
//! behind in memory a larger one replaced, and it is overwritten when taken
//! or dropped (`zeroize`, RustCrypto's). Input beyond it is refused, as PAM
//! would cut it.

use beize_draw::tokens;
use beize_draw::{Color, Family, Rect, Scene, Strip, Style, Text};
use zeroize::{Zeroize, Zeroizing};

use crate::Appearance;
use crate::input::{Key, KeyState, Keysym};

/// PAM's longest answer, Linux-PAM's `PAM_MAX_RESP_SIZE`.
pub const MAX_BYTES: usize = 512;

/// The field's measures, from the mock-up the owner approved (15.11.): as
/// high as a button, its text 12 in, the caret 2 wide and 9 short of its
/// top and bottom; the Caps Lock symbol 17 pt, 10 from its right. Its
/// corners a detail's (ADR 0033 §3), its colours `tokens`'.
pub const HEIGHT: f32 = 35.0;
pub const RADIUS: f32 = tokens::RADIUS_DETAIL;
const TEXT_INSET: f32 = 12.0;
const CARET_WIDTH: f32 = 2.0;
const CARET_INSET: f32 = 9.0;
const CAPS_LOCK: u32 = 17;
const CAPS_LOCK_INSET: f32 = 10.0;
/// What stands for each character typed.
const DOT: char = '•';

/// What a key did to the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    None,
    /// Its text changed: draw again.
    Changed,
    /// Ctrl+V: the app asks for the clipboard and hands it to `paste`.
    Paste,
}

pub struct Field {
    text: Zeroizing<String>,
    /// It shows dots, not the text.
    secret: bool,
    /// Where the caret is and where what is marked began, in bytes; the same
    /// for nothing marked. At the end in a secret one.
    caret: usize,
    anchor: usize,
    placeholder: String,
    /// How many characters the last `take` handed over, still shown as
    /// dots while they are checked (macOS, GNOME): a count, not the text.
    /// `release` lets go of them, as the verdict comes.
    handed: usize,
}

impl Field {
    /// A password's: dots, "Password" while empty.
    pub fn password() -> Field {
        Field::with(true, "Password")
    }

    /// One that shows what is typed, with `placeholder` while empty.
    pub fn plain(placeholder: impl Into<String>) -> Field {
        Field::with(false, placeholder)
    }

    fn with(secret: bool, placeholder: impl Into<String>) -> Field {
        Field {
            text: Zeroizing::new(String::with_capacity(MAX_BYTES)),
            secret,
            caret: 0,
            anchor: 0,
            placeholder: placeholder.into(),
            handed: 0,
        }
    }

    /// What PAM asks for: shown as the placeholder ("Password: " is
    /// "Password"), the text open when it asks openly (`echo`).
    pub fn set_prompt(&mut self, prompt: &str, echo: bool) {
        let name = prompt.trim().trim_end_matches(':').trim_end();
        self.placeholder = if name.is_empty() { "Password" } else { name }.to_owned();
        self.secret = !echo;
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// What one that is not secret holds.
    pub fn text(&self) -> &str {
        if self.secret { "" } else { &self.text }
    }

    /// `text` in place of what it held, its first `marked` bytes marked: a
    /// file's name without its ending, which typing then replaces.
    pub fn set_text(&mut self, text: &str, marked: usize) {
        self.clear();
        self.add(text);
        self.anchor = 0;
        self.caret = self.text.floor_char_boundary(marked);
        if self.caret == 0 {
            self.anchor = self.text.len();
            self.caret = self.anchor;
        }
    }

    fn marked(&self) -> std::ops::Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    /// The caret to `at`, `marking` what it passes.
    fn go(&mut self, at: usize, marking: bool) -> Edit {
        if at == self.caret && (marking || self.anchor == at) {
            return Edit::None;
        }
        self.caret = at;
        if !marking {
            self.anchor = at;
        }
        Edit::Changed
    }

    /// The character before or after `from`, with `word` the next word's edge.
    fn beside(&self, from: usize, back: bool, word: bool) -> usize {
        let step = |at: usize| {
            if back {
                self.text[..at].char_indices().next_back()
            } else {
                self.text[at..]
                    .chars()
                    .next()
                    .map(|c| (at + c.len_utf8(), c))
            }
        };
        let mut at = from;
        let mut inside = false;
        while let Some((next, c)) = step(at) {
            if word && inside && !c.is_alphanumeric() {
                break;
            }
            inside |= c.is_alphanumeric();
            at = next;
            if !word {
                break;
            }
        }
        at
    }

    /// What is marked goes; true if something was.
    fn cut(&mut self) -> bool {
        let marked = self.marked();
        self.caret = marked.start;
        self.anchor = marked.start;
        if marked.is_empty() {
            return false;
        }
        self.text.replace_range(marked, "");
        true
    }

    /// A press at `x` in the field drawn at `rect`, or with `marking` the
    /// drag after it: the caret goes to the nearest character's edge.
    pub fn point(
        &mut self,
        text: &mut Text,
        rect: Rect,
        inset: f32,
        x: f32,
        marking: bool,
    ) -> Edit {
        if self.secret {
            return Edit::None;
        }
        let style = field_style(Color::rgb(0));
        let mut width = |to: usize| text.layout(&self.text[..to], &style, None).width();
        let caret = width(self.caret);
        let x = x - rect.x - inset + scrolled(width(self.text.len()), caret, rect.w - 2.0 * inset);
        let edges = self.text.char_indices().map(|(i, _)| i);
        let nearest = edges
            .chain([self.text.len()])
            .map(|i| (i, (width(i) - x).abs()))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(0, |(i, _)| i);
        self.go(nearest, marking)
    }

    /// What a key does: a character it types goes to the end, Backspace
    /// takes the last one. A press or its repeat; no control characters.
    pub fn key(&mut self, key: &Key) -> Edit {
        if key.state == KeyState::Released {
            return Edit::None;
        }
        if key.mods.ctrl && !key.mods.alt && matches!(key.sym, Keysym::v | Keysym::V) {
            return if key.state == KeyState::Pressed {
                Edit::Paste
            } else {
                Edit::None
            };
        }
        if !self.secret {
            let (marking, word) = (key.mods.shift, key.mods.ctrl);
            let marked = self.marked();
            let to = match key.sym {
                Keysym::Left if !marking && !marked.is_empty() => Some(marked.start),
                Keysym::Right if !marking && !marked.is_empty() => Some(marked.end),
                Keysym::Left => Some(self.beside(self.caret, true, word)),
                Keysym::Right => Some(self.beside(self.caret, false, word)),
                Keysym::Home => Some(0),
                Keysym::End => Some(self.text.len()),
                _ => None,
            };
            if let Some(to) = to {
                return self.go(to, marking);
            }
            if key.mods.ctrl && !key.mods.alt && matches!(key.sym, Keysym::a | Keysym::A) {
                self.anchor = 0;
                self.caret = self.text.len();
                return Edit::Changed;
            }
        }
        if matches!(key.sym, Keysym::BackSpace | Keysym::Delete) {
            let back = key.sym == Keysym::BackSpace;
            if self.marked().is_empty() && (back || !self.secret) {
                self.anchor = self.beside(self.caret, back, key.mods.ctrl && !self.secret);
            }
            return if self.cut() {
                Edit::Changed
            } else {
                Edit::None
            };
        }
        match &key.text {
            Some(typed) if !key.mods.ctrl => self.add(typed),
            _ => Edit::None,
        }
    }

    /// Text from the clipboard, at the end, up to its first line break (a
    /// field holds one line).
    pub fn paste(&mut self, text: &str) -> Edit {
        self.add(text.split(['\n', '\r']).next().unwrap_or(""))
    }

    fn add(&mut self, typed: &str) -> Edit {
        if typed.is_empty() || typed.chars().any(char::is_control) {
            return Edit::None;
        }
        if self.text.len() - self.marked().len() + typed.len() > MAX_BYTES {
            return Edit::None;
        }
        self.cut();
        self.text.insert_str(self.caret, typed);
        self.caret += typed.len();
        self.anchor = self.caret;
        Edit::Changed
    }

    /// What it holds, which it no longer does: overwritten when dropped.
    pub fn take(&mut self) -> Zeroizing<String> {
        let mut taken = Zeroizing::new(String::with_capacity(MAX_BYTES));
        taken.push_str(&self.text);
        self.handed = if self.secret {
            self.text.chars().count()
        } else {
            0
        };
        self.clear();
        taken
    }

    /// The dots of what `take` handed over gone: the field is empty to see.
    pub fn release(&mut self) {
        self.handed = 0;
    }

    /// Empty, the bytes it held overwritten.
    pub fn clear(&mut self) {
        self.text.zeroize();
        self.caret = 0;
        self.anchor = 0;
        // `zeroize` truncates the string and overwrites its spare capacity
        // too, and keeps the allocation.
        debug_assert!(self.text.capacity() >= MAX_BYTES);
    }

    /// Drawn into `scene` at `rect`: the outline while it has the keyboard
    /// (`focused`), the caret too, the Caps Lock symbol while it is on.
    /// While what it handed over is checked (`waiting`), its dots dimmed,
    /// with neither outline nor caret: it takes nothing then (GNOME's
    /// insensitive entry).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        scene: &mut Scene,
        text: &mut Text,
        rect: Rect,
        appearance: Appearance,
        focused: bool,
        caps_lock: bool,
        waiting: Option<u8>,
    ) {
        let palette = tokens::palette(appearance);
        if focused && waiting.is_none() {
            crate::button::focus(scene, rect, RADIUS);
        }
        scene.rounded(rect, RADIUS, palette.field);
        scene.ring(rect, RADIUS, 1.0, palette.field_rim);
        let caret = focused.then_some(palette.accent);
        self.content(
            scene, text, rect, TEXT_INSET, appearance, caret, caps_lock, waiting,
        );
    }

    /// What the field holds without the field itself, for one that lies on
    /// glass (the greeter's): the dots or the text `inset` in, the caret in
    /// its colour while it has the keyboard, the Caps Lock symbol while it
    /// is on; `waiting` as `draw` has it.
    #[allow(clippy::too_many_arguments)]
    pub fn content(
        &self,
        scene: &mut Scene,
        text: &mut Text,
        rect: Rect,
        inset: f32,
        appearance: Appearance,
        caret: Option<Color>,
        caps_lock: bool,
        waiting: Option<u8>,
    ) {
        let palette = tokens::palette(appearance);
        let ink = match waiting {
            Some(by) => Color {
                a: by,
                ..palette.ink
            },
            None => palette.ink,
        };
        // The placeholder and the Caps Lock symbol.
        let hint = palette.ink_secondary;
        let style = field_style;
        let x = rect.x + inset;
        let mut end = x;
        if self.text.is_empty() && self.handed == 0 {
            let layout = text.layout(&self.placeholder, &style(hint), None);
            let y = (rect.y + (rect.h - layout.height()) / 2.0).round();
            scene.text(&layout, x + CARET_WIDTH, y);
        } else {
            let shown: Zeroizing<String> = Zeroizing::new(if self.text.is_empty() {
                std::iter::repeat_n(DOT, self.handed).collect()
            } else if self.secret {
                std::iter::repeat_n(DOT, self.text.chars().count()).collect()
            } else {
                self.text.as_str().to_owned()
            });
            let layout = text.layout(&shown, &style(ink), None);
            let y = (rect.y + (rect.h - layout.height()) / 2.0).round();
            if self.secret || self.text.is_empty() {
                scene.text(&layout, x, y);
                end = (x + layout.width() + 1.0).round();
            } else {
                // A text longer than the field shows where its caret is.
                let mut width = |to: usize| text.layout(&shown[..to], &style(ink), None).width();
                let room = rect.w - 2.0 * inset;
                let by = scrolled(layout.width(), width(self.caret), room);
                let marked = self.marked();
                if caret.is_some() && !marked.is_empty() {
                    let from = (x - by + width(marked.start)).max(x);
                    let to = (x - by + width(marked.end)).min(x + room);
                    scene.fill(
                        Rect {
                            x: from.round(),
                            y: rect.y + CARET_INSET - 1.0,
                            w: (to - from).round(),
                            h: rect.h - 2.0 * CARET_INSET + 2.0,
                        },
                        tokens::SELECTION,
                    );
                }
                let strip = Strip {
                    left: x - 1.0,
                    right: x + room + 1.0,
                    fade_left: 0.0,
                    fade_right: 0.0,
                };
                scene.text_within(&layout, x - by, y, strip);
                let last = self.caret == self.text.len();
                end = (x - by + width(self.caret) + f32::from(u8::from(last))).round();
            }
        }
        if let Some(color) = caret.filter(|_| waiting.is_none()) {
            scene.fill(
                Rect {
                    x: end,
                    y: rect.y + CARET_INSET,
                    w: CARET_WIDTH,
                    h: rect.h - 2.0 * CARET_INSET,
                },
                color,
            );
        }
        if caps_lock {
            let size = CAPS_LOCK as f32;
            scene.symbol(
                "arrow-fat-line-up",
                rect.x + rect.w - CAPS_LOCK_INSET - size,
                (rect.y + (rect.h - size) / 2.0).round(),
                CAPS_LOCK,
                hint,
            );
        }
    }
}

fn field_style(color: Color) -> Style {
    Style {
        family: Family::Sans,
        size: tokens::TEXT,
        weight: tokens::REGULAR,
        color,
    }
}

/// How far a text `whole` wide is moved to the left in a field with `room`
/// for less, its caret at `caret` of it: as little as shows the caret.
fn scrolled(whole: f32, caret: f32, room: f32) -> f32 {
    if whole <= room {
        0.0
    } else {
        (caret - room).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Modifiers;

    fn key(sym: Keysym, text: Option<&str>, ctrl: bool) -> Key {
        Key {
            sym,
            text: text.map(str::to_owned),
            mods: Modifiers {
                ctrl,
                ..Modifiers::default()
            },
            state: KeyState::Pressed,
        }
    }

    #[test]
    fn typing_adds_and_backspace_takes_the_last_character() {
        let mut field = Field::password();
        assert_eq!(field.key(&key(Keysym::a, Some("a"), false)), Edit::Changed);
        assert_eq!(
            field.key(&key(Keysym::adiaeresis, Some("ä"), false)),
            Edit::Changed
        );
        assert_eq!(
            field.key(&key(Keysym::BackSpace, None, false)),
            Edit::Changed
        );
        assert_eq!(field.take().as_str(), "a");
        assert!(field.is_empty());
        assert_eq!(field.key(&key(Keysym::BackSpace, None, false)), Edit::None);
    }

    #[test]
    fn an_open_field_edits_where_its_caret_is() {
        let press = |field: &mut Field, sym, shift, ctrl| {
            field.key(&Key {
                mods: Modifiers {
                    shift,
                    ctrl,
                    ..Modifiers::default()
                },
                ..key(sym, None, false)
            })
        };
        let mut field = Field::plain("Name");
        // The name without its ending is marked: typing replaces it.
        field.set_text("Boarding pass.pdf", "Boarding pass".len());
        field.paste("Tür");
        assert_eq!(field.text(), "Tür.pdf");
        press(&mut field, Keysym::Left, false, false);
        press(&mut field, Keysym::BackSpace, false, false);
        assert_eq!(field.text(), "Tr.pdf");
        press(&mut field, Keysym::Delete, false, false);
        assert_eq!(field.text(), "T.pdf");
        // By words, marking.
        press(&mut field, Keysym::End, false, false);
        press(&mut field, Keysym::Left, true, true);
        field.paste("txt");
        assert_eq!(field.text(), "T.txt");
        field.key(&key(Keysym::a, Some("\u{1}"), true));
        press(&mut field, Keysym::BackSpace, false, false);
        assert_eq!(field.text(), "");
    }

    #[test]
    fn a_password_knows_no_place_but_its_end() {
        let mut field = Field::password();
        field.paste("abc");
        assert_eq!(field.key(&key(Keysym::Left, None, false)), Edit::None);
        assert_eq!(field.key(&key(Keysym::Home, None, false)), Edit::None);
        assert_eq!(field.text(), "");
        field.paste("d");
        assert_eq!(field.take().as_str(), "abcd");
    }

    #[test]
    fn a_long_text_shows_its_caret() {
        assert_eq!(scrolled(50.0, 50.0, 100.0), 0.0);
        assert_eq!(scrolled(150.0, 150.0, 100.0), 50.0);
        assert_eq!(scrolled(150.0, 20.0, 100.0), 0.0);
    }

    #[test]
    fn control_characters_and_ctrl_keys_type_nothing() {
        let mut field = Field::password();
        assert_eq!(field.key(&key(Keysym::c, Some("\u{3}"), true)), Edit::None);
        assert_eq!(
            field.key(&key(Keysym::Return, Some("\r"), false)),
            Edit::None
        );
        assert_eq!(field.key(&key(Keysym::Tab, Some("\t"), false)), Edit::None);
        assert!(field.is_empty());
        assert_eq!(
            field.key(&key(Keysym::v, Some("\u{16}"), true)),
            Edit::Paste
        );
    }

    #[test]
    fn the_prompt_names_the_field() {
        let mut field = Field::password();
        field.set_prompt("Password: ", false);
        assert_eq!(
            (field.placeholder.as_str(), field.secret),
            ("Password", true)
        );
        field.set_prompt("Verification code:", true);
        assert_eq!(
            (field.placeholder.as_str(), field.secret),
            ("Verification code", false)
        );
        field.set_prompt(" ", false);
        assert_eq!(field.placeholder, "Password");
    }

    #[test]
    fn what_it_handed_over_shows_as_dots_until_released() {
        let mut field = Field::password();
        field.paste("pässword");
        assert_eq!(field.take().as_str(), "pässword");
        assert!(field.is_empty());
        assert_eq!(field.handed, 8);
        field.release();
        assert_eq!(field.handed, 0);
        // An open field shows no dots for what it handed over.
        let mut open = Field::plain("Code");
        open.paste("123");
        open.take();
        assert_eq!(open.handed, 0);
    }

    #[test]
    fn a_paste_takes_its_first_line() {
        let mut field = Field::password();
        assert_eq!(field.paste("secret\nmore"), Edit::Changed);
        assert_eq!(field.take().as_str(), "secret");
    }

    #[test]
    fn it_holds_no_more_than_pam_takes_and_never_grows() {
        let mut field = Field::password();
        let capacity = field.text.capacity();
        assert_eq!(field.paste(&"x".repeat(MAX_BYTES)), Edit::Changed);
        assert_eq!(field.key(&key(Keysym::a, Some("a"), false)), Edit::None);
        assert_eq!(field.text.capacity(), capacity);
        assert_eq!(field.take().len(), MAX_BYTES);
    }

    #[test]
    fn clearing_overwrites_what_it_held() {
        let mut field = Field::password();
        field.paste("secret");
        let bytes = field.text.as_ptr();
        field.clear();
        // SAFETY: the allocation is still the field's (`zeroize` keeps it,
        // asserted in `clear`), and its first bytes were initialized.
        let held = unsafe { std::slice::from_raw_parts(bytes, 6) };
        assert_eq!(held, [0; 6]);
    }
}

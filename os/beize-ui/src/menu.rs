//! A menu (ADR 0028 §3): a list of commands with separators, drawn on menu
//! glass – live, tinted thickly, with a shadow, which the compositor draws
//! (`Density::Dense`) – in a popup (`App::popup`), as macOS' menus: the
//! Beize menu, the app menus, context and dock menus.
//!
//! Its measures are macOS 26's, measured in the menus of Apple's Human
//! Interface Guidelines (images at exactly 2 px per pt), at Beize's scale
//! (`measures::MACOS_TO_BEIZE`): rows of 24 pt, 5 pt above the first and below the
//! last, text 13 pt – the menu bar's, 15 in Beize – set in 16 pt, a
//! separator of 1 pt across the text's width with 5.5 pt each side. Its
//! corners, the highlight's and its colours are `tokens`' (ADR 0033): an
//! element's radius as the windows', the highlight a detail's in the
//! accent, concentric in the menu; shortcuts in the secondary ink. A
//! command that opens another menu has a caret at the right
//! (`Item::submenu`); a group may have its symbols (`Item::symbol`), as
//! Apple's HIG has them for a whole group or none.
//!
//! A command is chosen as macOS chooses it: released over it – after a
//! press on the button that opened the menu and a drag, or a click –, or
//! with Return after the arrow keys; Escape closes the menu. A menu that
//! opens under a still pointer chooses nothing by the release of the press
//! that opened it (`armed`).

use beize_draw::measures::MACOS_TO_BEIZE;
use beize_draw::tokens::{self, ON_ACCENT};
use beize_draw::{Color, Family, Rect, Scene, Style, Text};

use crate::Appearance;
use crate::desktop::{Density, Glass, GlassShape, Shadow};
use crate::input::{Button, Input, Key, KeyState, Keysym, Pointer};

/// macOS' measures in pt (`MACOS_TO_BEIZE` makes them Beize's).
const ROW: f32 = 24.0;
const PADDING: f32 = 5.0;
const INSET: f32 = 16.0;
const SEPARATOR: f32 = 11.0;
/// The narrowest menu: Apple's examples, 180 pt.
const MIN_WIDTH: f32 = 180.0;
/// The widest, in points: a window's title may be as long as it likes.
const MAX_WIDTH: f32 = 480.0;
/// The corners: an element's, the windows' radius, as macOS 27's menus
/// match them.
pub const RADIUS: f32 = tokens::RADIUS_ELEMENT;
/// The highlight: a detail's corners, inset so they are concentric with the
/// menu's (outer = inner + space, ADR 0033 §3).
const HIGHLIGHT_RADIUS: f32 = tokens::RADIUS_DETAIL;
const HIGHLIGHT_INSET: f32 = RADIUS - HIGHLIGHT_RADIUS;
/// The symbol before a title and the space after it, the caret at the right
/// and the least space before it, a mark in the inset (Phosphor's; the
/// owner's, on mock-ups, 31.10.).
const SYMBOL: u32 = 18;
const SYMBOL_GAP: f32 = 8.0;
const CARET: u32 = 14;
const CARET_GAP: f32 = 14.0;
const CHECK: u32 = 14;
/// A menu with a mark gives all its rows the column for it (Apple's image
/// menus-toggled-item: mark from 17 pt, 8.5 wide, titles at 36): its centre and
/// the titles, in Beize's points, as the owner chose them (31.10.).
const MARK_CENTRE: f32 = 26.5;
const MARKED_TITLE: f32 = 45.0;
/// The least space between a title and its shortcut.
const SHORTCUT_GAP: f32 = 24.0;
/// The dot where shortcuts stand (`Item::dot`), and the least space before it.
const DOT_RADIUS: f32 = 3.0;
const DOT_GAP: f32 = 14.0;

/// What stands before a title in the inset, as macOS' lists of windows have
/// it: the active window. A minimized one says so where shortcuts stand
/// ("Minimized"), in words rather than macOS' diamond, which has to be
/// learnt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    None,
    Check,
}

/// A command of a menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    /// Greyed, not to be chosen.
    pub enabled: bool,
    /// Its keys, shown at the right: the app handles them itself.
    pub shortcut: Option<String>,
    pub mark: Mark,
    /// A symbol before the title, by its name (`Scene::symbol`).
    pub symbol: Option<&'static str>,
    /// It opens another menu instead of being chosen (`Menu::opening`).
    pub submenu: bool,
    /// Something new waits behind it: a dot in the accent at the right. Not
    /// with a shortcut or a submenu, which stand there.
    pub dot: bool,
}

/// One entry of a menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Item(Item),
    /// A line between groups of commands.
    Separator,
}

impl Entry {
    /// A command by its title.
    pub fn item(title: impl Into<String>) -> Entry {
        Entry::Item(Item {
            title: title.into(),
            enabled: true,
            shortcut: None,
            mark: Mark::None,
            symbol: None,
            submenu: false,
            dot: false,
        })
    }

    /// `self` with its mark.
    pub fn mark(mut self, mark: Mark) -> Entry {
        if let Entry::Item(item) = &mut self {
            item.mark = mark;
        }
        self
    }

    /// `self` with a symbol before its title.
    pub fn symbol(mut self, symbol: &'static str) -> Entry {
        if let Entry::Item(item) = &mut self {
            item.symbol = Some(symbol);
        }
        self
    }

    /// `self`, opening another menu.
    pub fn submenu(mut self) -> Entry {
        if let Entry::Item(item) = &mut self {
            item.submenu = true;
        }
        self
    }

    /// `self` with a dot: something new waits behind it.
    pub fn dot(mut self) -> Entry {
        if let Entry::Item(item) = &mut self {
            item.dot = true;
        }
        self
    }

    /// `self`, enabled or not.
    pub fn enabled(mut self, enabled: bool) -> Entry {
        if let Entry::Item(item) = &mut self {
            item.enabled = enabled;
        }
        self
    }

    /// `self` with its keys shown.
    pub fn shortcut(mut self, keys: impl Into<String>) -> Entry {
        if let Entry::Item(item) = &mut self {
            item.shortcut = Some(keys.into());
        }
        self
    }

    fn chosen_able(&self) -> bool {
        matches!(self, Entry::Item(Item { enabled: true, .. }))
    }

    fn opens_menu(&self) -> bool {
        matches!(self, Entry::Item(Item { submenu: true, .. }))
    }
}

/// A menu of an app in the menu bar (`App::set_menus`): its title and
/// entries, each command with the id it comes back by (`Events::commands`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppMenu {
    pub title: String,
    pub entries: Vec<(Entry, u32)>,
}

/// What an input did to the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The left or right arrow: to the menu beside it in the bar (macOS).
    Neighbour(isize),
    /// Nothing to show.
    None,
    /// The highlight moved: draw again.
    Changed,
    /// The command at this index of the entries was chosen: close the menu
    /// and act.
    Chosen(usize),
    /// Escape: close it.
    Dismissed,
}

/// `title`, cut with an ellipsis to fit `room` points.
pub fn fitted(text: &mut Text, title: &str, style: &Style, room: f32) -> String {
    if text.layout(title, style, None).width() <= room {
        return title.to_owned();
    }
    if title.is_empty() {
        return String::new();
    }
    // Halved, not letter by letter: a program may send a name of any length.
    let ends: Vec<usize> = title
        .char_indices()
        .map(|(at, _)| at)
        .take(LETTERS)
        .collect();
    let cut = |letters: usize| title[..ends[letters]].to_owned() + "…";
    let (mut fits, mut over) = (0, ends.len());
    while over - fits > 1 {
        let middle = usize::midpoint(fits, over);
        if text.layout(&cut(middle), style, None).width() <= room {
            fits = middle;
        } else {
            over = middle;
        }
    }
    cut(fits)
}

/// More letters than any line on a screen has.
const LETTERS: usize = 1000;
/// Between a button and its menu, so that the ring of the keys shows whole.
const BUTTON_GAP: f32 = 6.0;

pub struct Menu {
    entries: Vec<Entry>,
    /// The highlighted command, by its index in `entries`.
    highlight: Option<usize>,
    /// The pointer moved or a button went down over the menu since it
    /// opened: a release chooses now.
    armed: bool,
    /// The command whose menu should show (`Menu::opening`).
    opening: Option<usize>,
    /// The command whose menu shows: it stays highlighted while the pointer
    /// is over that menu (`Menu::hold`).
    held: Option<usize>,
}

impl Menu {
    pub fn new(entries: Vec<Entry>) -> Menu {
        Menu {
            entries,
            highlight: None,
            armed: false,
            opening: None,
            held: None,
        }
    }

    /// The command whose menu should show now: the pointer on it, or Right,
    /// Return or a click there. Its owner opens that menu in a popup of this
    /// one (`Align::Beside`), or closes it when this is none.
    pub fn opening(&self) -> Option<usize> {
        self.opening
    }

    /// Where the entry `i` lies in a menu `width` wide, for its menu's anchor.
    pub fn row(&self, i: usize, width: u32) -> Option<Rect> {
        self.rows(width as f32)
            .find(|(j, ..)| *j == i)
            .map(|(.., rect)| rect)
    }

    /// The menu of command `i` shows, or none does: `i` stays highlighted
    /// meanwhile.
    pub fn hold(&mut self, i: Option<usize>) {
        self.held = i;
        if i.is_none() {
            self.opening = None;
        }
    }

    /// Whether the entry `i` opens another menu.
    fn opens_menu(&self, i: usize) -> bool {
        self.entries.get(i).is_some_and(Entry::opens_menu)
    }

    fn style(appearance: Appearance, color: Option<Color>) -> Style {
        Style {
            family: Family::Sans,
            size: tokens::TEXT,
            weight: tokens::REGULAR,
            color: color.unwrap_or(tokens::palette(appearance).ink),
        }
    }

    /// Where the titles start: further in when a row has a mark.
    fn title_inset(&self) -> f32 {
        let marked = |e: &Entry| matches!(e, Entry::Item(item) if item.mark != Mark::None);
        if self.entries.iter().any(marked) {
            MARKED_TITLE
        } else {
            INSET * MACOS_TO_BEIZE
        }
    }

    /// Where the menu of `button` (`button::chooser`) opens from: its rows
    /// begin where what stands in the button does.
    pub fn anchor(&self, button: Rect) -> Rect {
        Rect {
            x: button.x + crate::button::LABEL_INSET - self.title_inset(),
            y: button.y - BUTTON_GAP,
            w: button.w,
            h: button.h + 2.0 * BUTTON_GAP,
        }
    }

    /// What a row's dot takes of its width.
    fn dot_width(item: &Item) -> f32 {
        if item.dot {
            DOT_GAP + 2.0 * DOT_RADIUS
        } else {
            0.0
        }
    }

    /// The height of an entry.
    fn height(entry: &Entry) -> f32 {
        match entry {
            Entry::Item(_) => (ROW * MACOS_TO_BEIZE).round(),
            Entry::Separator => (SEPARATOR * MACOS_TO_BEIZE).round(),
        }
    }

    /// Its size: as wide as its longest row needs, between Apple's narrowest
    /// and `MAX_WIDTH`; a longer title is cut (`fitted`).
    pub fn size(&self, text: &mut Text) -> (u32, u32) {
        let style = Self::style(Appearance::Light, None);
        let widest = self
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::Item(item) => {
                    let keys = item.shortcut.as_ref().map_or(0.0, |keys| {
                        SHORTCUT_GAP * MACOS_TO_BEIZE + text.layout(keys, &style, None).width()
                    });
                    let symbol = item.symbol.map_or(0.0, |_| SYMBOL as f32 + SYMBOL_GAP);
                    let caret = if item.submenu {
                        CARET_GAP + CARET as f32
                    } else {
                        0.0
                    };
                    let title = text.layout(&item.title, &style, None).width();
                    Some(symbol + title + keys + caret + Self::dot_width(item))
                }
                Entry::Separator => None,
            })
            .fold(0.0, f32::max);
        let w = (widest + self.title_inset() + INSET * MACOS_TO_BEIZE)
            .clamp(MIN_WIDTH * MACOS_TO_BEIZE, MAX_WIDTH)
            .ceil();
        let h = 2.0 * (PADDING * MACOS_TO_BEIZE).round()
            + self.entries.iter().map(Self::height).sum::<f32>();
        (w as u32, h as u32)
    }

    /// The glass below a menu of `size`: all of it, menu glass with a rim
    /// and a shadow.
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

    /// Where each entry lies, top to bottom, in a menu `w` wide.
    fn rows(&self, w: f32) -> impl Iterator<Item = (usize, &Entry, Rect)> {
        let mut y = (PADDING * MACOS_TO_BEIZE).round();
        self.entries.iter().enumerate().map(move |(i, entry)| {
            let h = Self::height(entry);
            let rect = Rect { x: 0.0, y, w, h };
            y += h;
            (i, entry, rect)
        })
    }

    /// Where to press each command of a menu `width` wide, by its title, for
    /// the log and the tests that read it: no test knows how high a row is.
    pub fn places(&self, width: u32) -> Vec<(&str, (i32, i32))> {
        self.rows(width as f32)
            .filter_map(|(_, entry, r)| match entry {
                Entry::Item(item) => Some((
                    item.title.as_str(),
                    ((r.x + r.w / 4.0) as i32, (r.y + r.h / 2.0) as i32),
                )),
                Entry::Separator => None,
            })
            .collect()
    }

    /// `places` as one line: "Copy 56,21 | Paste 56,51".
    pub fn places_said(&self, width: u32) -> String {
        let said: Vec<String> = self
            .places(width)
            .iter()
            .map(|(title, (x, y))| format!("{title} {x},{y}"))
            .collect();
        said.join(" | ")
    }

    /// The command under the point `(x, y)` of a menu `w` wide.
    fn command_at(&self, w: f32, (x, y): (f64, f64)) -> Option<usize> {
        let (x, y) = (x as f32, y as f32);
        if x < 0.0 || x >= w {
            return None;
        }
        self.rows(w)
            .find(|(_, entry, r)| entry.chosen_able() && y >= r.y && y < r.y + r.h)
            .map(|(i, _, _)| i)
    }

    /// The next command from the highlight up (`-1`) or down (`1`), round.
    fn step(&self, by: isize) -> Option<usize> {
        let n = self.entries.len() as isize;
        let commands = |i: &isize| self.entries[*i as usize].chosen_able();
        let start = self
            .highlight
            .map_or(if by > 0 { -1 } else { n }, |h| h as isize);
        (1..=n)
            .map(|k| (start + by * k).rem_euclid(n))
            .find(commands)
            .map(|i| i as usize)
    }

    /// What `input` – to the menu's popup, `width` wide – does.
    pub fn input(&mut self, input: &Input, width: u32) -> Outcome {
        let w = width as f32;
        let mut by_pointer = true;
        let highlight = match input {
            Input::Pointer(Pointer::Enter(x, y)) => self.command_at(w, (*x, *y)),
            Input::Pointer(Pointer::Motion(x, y)) => {
                self.armed = true;
                self.command_at(w, (*x, *y))
            }
            Input::Pointer(Pointer::Leave) => None,
            Input::Pointer(Pointer::Button {
                button: Button::Left | Button::Right,
                pressed: true,
            }) => {
                self.armed = true;
                return Outcome::None;
            }
            Input::Pointer(Pointer::Button {
                button: Button::Left | Button::Right,
                pressed: false,
            }) => {
                if !self.armed {
                    return Outcome::None;
                }
                return self.choose();
            }
            Input::Key(Key {
                sym,
                state: KeyState::Pressed | KeyState::Repeated,
                ..
            }) => {
                by_pointer = false;
                match *sym {
                    Keysym::Down => self.step(1),
                    Keysym::Up => self.step(-1),
                    Keysym::Left => return Outcome::Neighbour(-1),
                    Keysym::Right => {
                        return match self.highlight.filter(|i| self.opens_menu(*i)) {
                            Some(_) => self.choose(),
                            None => Outcome::Neighbour(1),
                        };
                    }
                    Keysym::Return | Keysym::KP_Enter | Keysym::space => return self.choose(),
                    Keysym::Escape => return Outcome::Dismissed,
                    _ => return Outcome::None,
                }
            }
            _ => return Outcome::None,
        };
        // Off its rows, the command whose menu shows stays lit: the pointer
        // is on the way there, or on it.
        let highlight = highlight.or(self.held);
        if by_pointer {
            self.opening = highlight.filter(|i| self.opens_menu(*i));
        }
        if highlight == self.highlight {
            return Outcome::None;
        }
        self.highlight = highlight;
        Outcome::Changed
    }

    /// The highlighted command is chosen, or its menu opens.
    fn choose(&mut self) -> Outcome {
        match self.highlight {
            Some(i) if self.opens_menu(i) => {
                self.opening = Some(i);
                Outcome::Changed
            }
            Some(i) => Outcome::Chosen(i),
            None => Outcome::None,
        }
    }

    /// The menu's content in `(w, h)` for `appearance`: the rest is
    /// transparent, the glass below shows.
    pub fn draw(&self, text: &mut Text, (w, h): (u32, u32), appearance: Appearance) -> Scene {
        let (w, h) = (w as f32, h as f32);
        let mut scene = Scene::new();
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        });
        let inset = (INSET * MACOS_TO_BEIZE).round();
        let title_inset = self.title_inset();
        let palette = tokens::palette(appearance);
        for (i, entry, row) in self.rows(w) {
            match entry {
                Entry::Separator => {
                    let line = palette.line;
                    let y = (row.y + row.h / 2.0).floor();
                    scene.fill(
                        Rect {
                            x: inset,
                            y,
                            w: w - 2.0 * inset,
                            h: 1.0,
                        },
                        line,
                    );
                }
                Entry::Item(item) => {
                    let lit = self.highlight == Some(i);
                    if lit {
                        let s = HIGHLIGHT_INSET;
                        scene.rounded(
                            Rect {
                                x: s,
                                y: row.y,
                                w: w - 2.0 * s,
                                h: row.h,
                            },
                            HIGHLIGHT_RADIUS,
                            palette.accent,
                        );
                    }
                    let shown = if !item.enabled {
                        palette.ink_disabled
                    } else if lit {
                        ON_ACCENT
                    } else {
                        palette.ink
                    };
                    let style = Self::style(appearance, Some(shown));
                    let keys_width = item.shortcut.as_ref().map_or(0.0, |keys| {
                        SHORTCUT_GAP * MACOS_TO_BEIZE + text.layout(keys, &style, None).width()
                    });
                    let caret_width = if item.submenu {
                        CARET_GAP + CARET as f32
                    } else {
                        0.0
                    };
                    let symbol_width = item.symbol.map_or(0.0, |_| SYMBOL as f32 + SYMBOL_GAP);
                    let signs = symbol_width + keys_width + caret_width + Self::dot_width(item);
                    let room = w - title_inset - inset - signs;
                    let title = fitted(text, &item.title, &style, room);
                    let layout = text.layout(&title, &style, None);
                    let y = (row.y + (row.h - layout.height()) / 2.0).round();
                    let centred = |size: u32| (row.y + (row.h - size as f32) / 2.0).round();
                    match item.mark {
                        Mark::None => {}
                        Mark::Check => {
                            let x = (MARK_CENTRE - CHECK as f32 / 2.0).round();
                            scene.symbol("check-bold", x, centred(CHECK), CHECK, shown);
                        }
                    }
                    let title_x = match item.symbol {
                        Some(symbol) => {
                            scene.symbol(symbol, title_inset, centred(SYMBOL), SYMBOL, shown);
                            title_inset + SYMBOL as f32 + SYMBOL_GAP
                        }
                        None => title_inset,
                    };
                    scene.text(&layout, title_x, y);
                    if item.submenu {
                        let x = w - inset - CARET as f32;
                        scene.symbol("caret-right-bold", x, centred(CARET), CARET, shown);
                    }
                    if item.dot {
                        let centre = [w - inset - DOT_RADIUS, row.y + row.h / 2.0];
                        let color = if lit { ON_ACCENT } else { palette.accent };
                        scene.circle(centre, DOT_RADIUS, color);
                    }
                    if let Some(keys) = &item.shortcut {
                        // On the highlight as its title, as macOS'.
                        let keys_ink = if !item.enabled || lit {
                            shown
                        } else {
                            palette.ink_secondary
                        };
                        let style = Self::style(appearance, Some(keys_ink));
                        let layout = text.layout(keys, &style, None);
                        let x = (w - inset - caret_width - layout.width()).round();
                        scene.text(&layout, x, y);
                    }
                }
            }
        }
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every place it says is that command: pressed there, it is chosen.
    #[test]
    fn a_press_at_a_place_chooses_that_command() {
        let mut menu = Menu::new(vec![
            Entry::item("Copy"),
            Entry::item("Paste"),
            Entry::Separator,
            Entry::item("Select All"),
        ]);
        let places: Vec<(String, (i32, i32))> = menu
            .places(225)
            .into_iter()
            .map(|(title, at)| (title.to_owned(), at))
            .collect();
        assert_eq!(places.len(), 3);
        for (title, (x, y)) in places {
            menu.input(
                &Input::Pointer(Pointer::Motion(f64::from(x), f64::from(y))),
                225,
            );
            let Outcome::Chosen(i) = menu.choose() else {
                panic!("a press at {title} ({x}, {y}) chooses nothing");
            };
            assert!(
                matches!(&menu.entries[i], Entry::Item(item) if item.title == title),
                "a press at {title} ({x}, {y}) chooses another command"
            );
        }
    }
}

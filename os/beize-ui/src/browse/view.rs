//! What a folder holds, on a white card's room: as a list with columns, or
//! as pictures in a grid. One choice, one scroll place and the same keys in
//! both; only where an item lies differs.
//!
//! A click chooses, with Ctrl one more or less, with Shift all from the last
//! one; a double click opens. The arrows go from item to item, typing goes
//! to the name that begins so (macOS, Windows, GNOME).

use std::time::{Duration, Instant};

use beize_draw::titlebar::DOUBLE_CLICK;
use beize_draw::tokens::{self, ON_ACCENT};
use beize_draw::{Color, Family, Rect, Scene, Style, Text};

use super::{Outcome, Picture, folder};
use crate::Appearance;
use crate::button;
use crate::input::{Button, Input, Key, KeyState, Keysym, Pointer};

/// The list, from the picture the owner approved (28.12.2026): the head with
/// the columns' names, the rows, their inset in the card and their text's in
/// them, the symbol's column, the date's and the size's.
const HEAD: f32 = 29.0;
const ROW: f32 = 32.0;
const ABOVE: f32 = 6.0;
const ROW_INSET: f32 = 8.0;
const TEXT_INSET: f32 = 12.0;
const PICTURE_WIDTH: f32 = 28.0;
const PICTURE: u32 = 20;
const MODIFIED_WIDTH: f32 = 170.0;
const SIZE_WIDTH: f32 = 74.0;
const NAME_GAP: f32 = 12.0;
/// The grid: its inset, its least columns' width, a picture and its name.
const GRID_INSET: f32 = 18.0;
const COLUMN_GAP: f32 = 14.0;
const ROW_GAP: f32 = 18.0;
const COLUMN: f32 = 146.0;
const PHOTO: (f32, f32) = (146.0, 104.0);
const PHOTO_TO_NAME: f32 = 8.0;
const NAME: f32 = 20.0;
const NAME_PADDING: f32 = 8.0;
const NAME_RADIUS: f32 = 8.0;
const GRID_FOLDER: u32 = 80;
const GRID_SYMBOL: u32 = 40;
/// The chosen picture's ring: as wide and as far off as approved.
const RING: f32 = 3.0;
const RING_SPACE: f32 = 2.0;
/// The bar that says how much there is and where one is; at least so long.
const BAR: f32 = 6.0;
const BAR_INSET: f32 = 3.0;
const BAR_LEAST: f32 = 32.0;
/// A wheel's notch in rows.
const NOTCH: f32 = 3.0;
/// Letters typed within it belong together.
const TYPING: Duration = Duration::from_millis(1000);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    List,
    Grid,
}

/// A row: what it shows.
#[derive(Clone)]
pub struct Item {
    pub name: String,
    pub picture: Picture,
    pub modified: String,
    pub size: String,
    /// It can be chosen; others are greyed.
    pub enabled: bool,
}

pub struct View {
    mode: Mode,
    items: Vec<Item>,
    /// Several can be chosen.
    several: bool,
    chosen: Vec<bool>,
    /// The item the keys go on from, and the one Shift chooses from.
    lead: Option<usize>,
    anchor: usize,
    /// How far it is scrolled, in points.
    scroll: f32,
    pointer: Option<(f64, f64)>,
    /// The scroll bar is held: where in it.
    held: Option<f32>,
    /// The last click, for a double one.
    clicked: Option<(Instant, usize)>,
    typed: Option<(Instant, String)>,
    /// What it says when there is nothing to show.
    empty: String,
}

impl View {
    pub fn new(mode: Mode, several: bool) -> View {
        View {
            mode,
            items: Vec::new(),
            several,
            chosen: Vec::new(),
            lead: None,
            anchor: 0,
            scroll: 0.0,
            pointer: None,
            held: None,
            clicked: None,
            typed: None,
            empty: String::new(),
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// As a list or a grid, the chosen one in sight.
    pub fn set_mode(&mut self, mode: Mode, area: Rect) {
        self.mode = mode;
        self.scroll = 0.0;
        if let Some(lead) = self.lead {
            self.show(lead, area);
        }
    }

    /// Other items, from the top, none chosen; `empty` is said if there are
    /// none.
    pub fn set_items(&mut self, items: Vec<Item>, empty: impl Into<String>) {
        self.chosen = vec![false; items.len()];
        self.items = items;
        self.empty = empty.into();
        self.lead = None;
        self.anchor = 0;
        self.scroll = 0.0;
        self.clicked = None;
        self.typed = None;
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// The picture of the item `i`, once it is read.
    pub fn set_picture(&mut self, i: usize, picture: Picture) {
        if let Some(item) = self.items.get_mut(i) {
            item.picture = picture;
        }
    }

    /// The chosen items, in their order.
    pub fn chosen(&self) -> Vec<usize> {
        let chosen = self.chosen.iter().enumerate();
        chosen.filter(|(_, c)| **c).map(|(i, _)| i).collect()
    }

    /// Only `i` is chosen, and in sight.
    pub fn choose(&mut self, i: usize, area: Rect) {
        if !self.items.get(i).is_some_and(|item| item.enabled) {
            return;
        }
        self.chosen.fill(false);
        self.chosen[i] = true;
        self.lead = Some(i);
        self.anchor = i;
        self.show(i, area);
    }

    /// Where the rows scroll: below the list's head.
    fn body(&self, area: Rect) -> Rect {
        let head = match self.mode {
            Mode::List => HEAD,
            Mode::Grid => 0.0,
        };
        Rect {
            y: area.y + head,
            h: area.h - head,
            ..area
        }
    }

    fn columns(&self, area: Rect) -> usize {
        match self.mode {
            Mode::List => 1,
            Mode::Grid => {
                let room = area.w - 2.0 * GRID_INSET + COLUMN_GAP;
                ((room / (COLUMN + COLUMN_GAP)) as usize).max(1)
            }
        }
    }

    /// From one row to the next.
    fn pitch(&self) -> f32 {
        match self.mode {
            Mode::List => ROW,
            Mode::Grid => PHOTO.1 + PHOTO_TO_NAME + NAME + ROW_GAP,
        }
    }

    /// The space above the first row, and below the last.
    fn margins(&self) -> (f32, f32) {
        match self.mode {
            Mode::List => (ABOVE, ABOVE),
            Mode::Grid => (GRID_INSET, GRID_INSET - ROW_GAP),
        }
    }

    /// How high all rows are.
    fn height(&self, area: Rect) -> f32 {
        let (above, below) = self.margins();
        above + self.items.len().div_ceil(self.columns(area)) as f32 * self.pitch() + below
    }

    fn most(&self, area: Rect) -> f32 {
        (self.height(area) - self.body(area).h).max(0.0)
    }

    /// Where the item `i` lies, scrolled as it is.
    pub fn place(&self, i: usize, area: Rect) -> Rect {
        let body = self.body(area);
        let columns = self.columns(area);
        let y = body.y + self.margins().0 + (i / columns) as f32 * self.pitch() - self.scroll;
        match self.mode {
            Mode::List => Rect {
                x: area.x + ROW_INSET,
                y,
                w: area.w - 2.0 * ROW_INSET,
                h: ROW,
            },
            Mode::Grid => {
                let gaps = (columns - 1) as f32 * COLUMN_GAP;
                let w = (area.w - 2.0 * GRID_INSET - gaps) / columns as f32;
                Rect {
                    x: area.x + GRID_INSET + (i % columns) as f32 * (w + COLUMN_GAP),
                    y,
                    w,
                    h: self.pitch() - ROW_GAP,
                }
            }
        }
    }

    /// The items in sight, for whoever reads their pictures.
    pub fn in_sight(&self, area: Rect) -> std::ops::Range<usize> {
        let columns = self.columns(area);
        let row = |y: f32| (((y - self.margins().0) / self.pitch()).floor().max(0.0)) as usize;
        let from = row(self.scroll) * columns;
        let to = (row(self.scroll + self.body(area).h) + 1) * columns;
        from.min(self.items.len())..to.min(self.items.len())
    }

    /// Scrolled as little as shows the item `i` whole.
    fn show(&mut self, i: usize, area: Rect) {
        let (body, (above, _)) = (self.body(area), self.margins());
        let place = self.place(i, area);
        let (over, under) = (
            body.y + above - place.y,
            place.y + place.h + above - body.y - body.h,
        );
        if over > 0.0 {
            self.scroll -= over;
        } else if under > 0.0 {
            self.scroll += under;
        }
        self.scroll = self.scroll.clamp(0.0, self.most(area)).round();
    }

    fn at(&self, area: Rect) -> Option<usize> {
        let at = self.pointer?;
        if !button::holds(self.body(area), at) {
            return None;
        }
        self.in_sight(area)
            .find(|&i| button::holds(self.place(i, area), at))
    }

    /// The scroll bar, if there is more than fits.
    fn bar(&self, area: Rect) -> Option<Rect> {
        let (body, most) = (self.body(area), self.most(area));
        if most <= 0.0 {
            return None;
        }
        let track = body.h - 2.0 * BAR_INSET;
        let h = (track * body.h / self.height(area)).max(BAR_LEAST);
        Some(Rect {
            x: area.x + area.w - BAR_INSET - BAR,
            y: body.y + BAR_INSET + (track - h) * self.scroll / most,
            w: BAR,
            h,
        })
    }

    fn scroll_to(&mut self, to: f32, area: Rect) -> Outcome {
        let to = to.clamp(0.0, self.most(area)).round();
        if to == self.scroll {
            return Outcome::None;
        }
        self.scroll = to;
        Outcome::Changed
    }

    /// A click on `i`, or on nothing.
    fn click(&mut self, i: Option<usize>, more: bool, to: bool) -> Outcome {
        let Some(i) = i.filter(|&i| self.items[i].enabled) else {
            self.clicked = None;
            if more || to || !self.chosen.contains(&true) {
                return Outcome::None;
            }
            self.chosen.fill(false);
            return Outcome::Chosen;
        };
        let now = Instant::now();
        let twice = self
            .clicked
            .replace((now, i))
            .is_some_and(|(then, last)| last == i && now - then < DOUBLE_CLICK);
        if twice && !more && !to {
            self.clicked = None;
            return Outcome::Opened(i);
        }
        self.lead = Some(i);
        if self.several && to {
            self.range(i);
        } else if self.several && more {
            self.chosen[i] = !self.chosen[i];
            self.anchor = i;
        } else {
            self.chosen.fill(false);
            self.chosen[i] = true;
            self.anchor = i;
        }
        Outcome::Chosen
    }

    /// All from the anchor to `i`.
    fn range(&mut self, i: usize) {
        let (from, to) = (self.anchor.min(i), self.anchor.max(i));
        for (j, chosen) in self.chosen.iter_mut().enumerate() {
            *chosen = (from..=to).contains(&j) && self.items[j].enabled;
        }
    }

    /// The next item that can be chosen from `at` on, `by` further each time.
    fn next(&self, at: Option<usize>, by: isize) -> Option<usize> {
        let n = self.items.len() as isize;
        let mut i = match at {
            Some(at) => at as isize + by,
            None if by > 0 => 0,
            None => n - 1,
        };
        while (0..n).contains(&i) {
            if self.items[i as usize].enabled {
                return Some(i as usize);
            }
            i += by;
        }
        None
    }

    fn key(&mut self, key: &Key, area: Rect) -> Outcome {
        let columns = self.columns(area) as isize;
        let page = ((self.body(area).h / self.pitch()) as isize).max(1) * columns;
        let last = self.items.len().saturating_sub(1);
        let grid = self.mode == Mode::Grid;
        if key.mods.ctrl && matches!(key.sym, Keysym::a | Keysym::A) && self.several {
            for (chosen, item) in self.chosen.iter_mut().zip(&self.items) {
                *chosen = item.enabled;
            }
            return Outcome::Chosen;
        }
        let far = |by: isize| {
            // As far as there is, then to the nearest that can be chosen.
            let at = self.lead.map_or(0, |l| l as isize) + by;
            let at = at.clamp(0, last as isize) as usize;
            self.next(Some(at), 0)
                .filter(|_| self.items.get(at).is_some_and(|i| i.enabled))
                .or_else(|| self.next(Some(at), -by.signum()))
        };
        let to = match key.sym {
            Keysym::Down => self.next(self.lead, columns),
            Keysym::Up => self.next(self.lead, -columns),
            Keysym::Right if grid => self.next(self.lead, 1),
            Keysym::Left if grid => self.next(self.lead, -1),
            Keysym::Home => self.next(None, 1),
            Keysym::End => self.next(None, -1),
            Keysym::Page_Down if !self.items.is_empty() => far(page),
            Keysym::Page_Up if !self.items.is_empty() => far(-page),
            _ => match &key.text {
                Some(typed)
                    if !key.mods.ctrl && !key.mods.alt && !typed.chars().any(char::is_control) =>
                {
                    self.type_to(typed.clone())
                }
                _ => None,
            },
        };
        let Some(to) = to else {
            return Outcome::None;
        };
        self.lead = Some(to);
        if key.mods.shift && self.several && key.text.is_none() {
            self.range(to);
        } else {
            self.chosen.fill(false);
            self.chosen[to] = true;
            self.anchor = to;
        }
        self.show(to, area);
        Outcome::Chosen
    }

    /// The item whose name begins with what was typed, `typed` the last of
    /// it; the same letter again goes on to the next.
    fn type_to(&mut self, typed: String) -> Option<usize> {
        let now = Instant::now();
        let before = self.typed.take().filter(|(then, _)| now - *then < TYPING);
        let mut all = before.map(|(_, text)| text).unwrap_or_default();
        all.push_str(&typed.to_lowercase());
        let first = all.chars().next()?;
        let same = all.chars().all(|c| c == first);
        let (start, looked) = if same {
            (self.lead.map_or(0, |l| l + 1), first.to_string())
        } else {
            (self.lead.unwrap_or(0), all.clone())
        };
        self.typed = Some((now, all));
        let n = self.items.len();
        (0..n).map(|k| (start + k) % n).find(|&i| {
            self.items[i].enabled && self.items[i].name.to_lowercase().starts_with(&looked)
        })
    }

    /// What `input` does; `focused`: it has the keys. `mods` are those held,
    /// for a click.
    pub fn input(
        &mut self,
        input: &Input,
        mods: crate::Modifiers,
        area: Rect,
        focused: bool,
    ) -> Outcome {
        match input {
            Input::Pointer(Pointer::Enter(x, y) | Pointer::Motion(x, y)) => {
                self.pointer = Some((*x, *y));
                let (Some(held), Some(bar)) = (self.held, self.bar(area)) else {
                    return Outcome::None;
                };
                let body = self.body(area);
                let room = body.h - 2.0 * BAR_INSET - bar.h;
                let at = (*y as f32 - held - body.y - BAR_INSET) / room.max(1.0);
                self.scroll_to(at * self.most(area), area)
            }
            Input::Pointer(Pointer::Leave) => {
                self.pointer = None;
                Outcome::None
            }
            Input::Pointer(Pointer::Button {
                button: Button::Left,
                pressed: true,
            }) => {
                let Some(at) = self.pointer.filter(|at| button::holds(area, *at)) else {
                    return Outcome::None;
                };
                // The bar is taken from beside it too.
                let grip = self.bar(area).map(|bar| Rect {
                    x: bar.x - BAR_INSET,
                    w: bar.w + 2.0 * BAR_INSET,
                    ..bar
                });
                if let Some(bar) = grip.filter(|bar| button::holds(*bar, at)) {
                    self.held = Some(at.1 as f32 - bar.y);
                    return Outcome::None;
                }
                self.click(self.at(area), mods.ctrl, mods.shift)
            }
            Input::Pointer(Pointer::Button {
                button: Button::Left,
                pressed: false,
            }) => {
                self.held = None;
                Outcome::None
            }
            Input::Pointer(Pointer::Scroll { y, steps_y, .. })
                if self.pointer.is_some_and(|at| button::holds(area, at)) =>
            {
                let by = if *steps_y == 0.0 {
                    *y as f32
                } else {
                    *steps_y as f32 * NOTCH * ROW
                };
                self.scroll_to(self.scroll + by, area)
            }
            Input::Key(key) if focused && key.state != KeyState::Released => self.key(key, area),
            _ => Outcome::None,
        }
    }

    pub fn draw(&self, scene: &mut Scene, text: &mut Text, area: Rect, appearance: Appearance) {
        let palette = tokens::palette(appearance);
        let body = self.body(area);
        if self.mode == Mode::List {
            head(scene, text, area, appearance);
        }
        if self.items.is_empty() {
            let style = small(tokens::REGULAR, palette.ink_secondary);
            let layout = text.layout(&self.empty, &style, None);
            scene.text(
                &layout,
                (body.x + (body.w - layout.width()) / 2.0).round(),
                (body.y + (body.h - layout.height()) / 2.0).round(),
            );
            return;
        }
        let start = scene.len();
        for i in self.in_sight(area) {
            let place = self.place(i, area);
            match self.mode {
                Mode::List => self.row(scene, text, i, place, appearance),
                Mode::Grid => self.tile(scene, text, i, place, appearance),
            }
        }
        scene.cut_since(start, body);
        if let Some(bar) = self.bar(area) {
            scene.rounded(bar, bar.w / 2.0, palette.fill_chosen);
        }
    }

    fn row(&self, scene: &mut Scene, text: &mut Text, i: usize, row: Rect, appearance: Appearance) {
        let palette = tokens::palette(appearance);
        let (item, chosen) = (&self.items[i], self.chosen[i]);
        if chosen {
            scene.rounded(row, tokens::RADIUS_DETAIL, palette.accent);
        }
        let (ink, second) = match (item.enabled, chosen) {
            (false, _) => (palette.ink_disabled, palette.ink_disabled),
            (_, true) => (ON_ACCENT, ON_ACCENT),
            _ => (palette.ink, palette.ink_secondary),
        };
        let centred = |h: f32| (row.y + (row.h - h) / 2.0).round();
        let x = row.x + TEXT_INSET;
        let y = centred(PICTURE as f32);
        match &item.picture {
            // On the accent its blue would not show.
            Picture::Folder if chosen => scene.symbol("folder-fill", x, y, PICTURE, ink),
            Picture::Folder => {
                let start = scene.len();
                scene.image(&folder(), x, y, PICTURE);
                if !item.enabled {
                    scene.fade_since(start, f32::from(palette.ink_disabled.a) / 255.0);
                }
            }
            Picture::Symbol(symbol) | Picture::Photo(symbol, _) => {
                scene.symbol(symbol, x, y, PICTURE, second);
            }
        }
        let right = row.x + row.w - TEXT_INSET;
        let modified = right - SIZE_WIDTH - MODIFIED_WIDTH;
        let weight = if chosen {
            tokens::MEDIUM
        } else {
            tokens::REGULAR
        };
        let x = x + PICTURE_WIDTH;
        let style = Style {
            family: Family::Sans,
            size: tokens::TEXT,
            weight,
            color: ink,
        };
        let name = crate::menu::fitted(text, &item.name, &style, modified - NAME_GAP - x);
        let layout = text.layout(&name, &style, None);
        scene.text(&layout, x, centred(layout.height()));
        let style = small(weight, second);
        let layout = text.layout(&item.modified, &style, None);
        scene.text(&layout, modified, centred(layout.height()));
        let layout = text.layout(&item.size, &style, None);
        scene.text(
            &layout,
            (right - layout.width()).round(),
            centred(layout.height()),
        );
    }

    fn tile(
        &self,
        scene: &mut Scene,
        text: &mut Text,
        i: usize,
        tile: Rect,
        appearance: Appearance,
    ) {
        let palette = tokens::palette(appearance);
        let (item, chosen) = (&self.items[i], self.chosen[i]);
        let photo = Rect {
            x: (tile.x + (tile.w - PHOTO.0) / 2.0).round(),
            y: tile.y,
            w: PHOTO.0,
            h: PHOTO.1,
        };
        let start = scene.len();
        let middle = |size: u32| {
            let size = size as f32;
            (
                (photo.x + (photo.w - size) / 2.0).round(),
                (photo.y + (photo.h - size) / 2.0).round(),
            )
        };
        match &item.picture {
            Picture::Photo(_, picture) => scene.photo(picture, photo, tokens::RADIUS_DETAIL),
            Picture::Folder => {
                let (x, y) = middle(GRID_FOLDER);
                scene.image(&folder(), x, y, GRID_FOLDER);
            }
            Picture::Symbol(symbol) => {
                scene.rounded(photo, tokens::RADIUS_DETAIL, palette.fill);
                let (x, y) = middle(GRID_SYMBOL);
                scene.symbol(symbol, x, y, GRID_SYMBOL, palette.ink_secondary);
            }
        }
        if !item.enabled {
            scene.fade_since(start, f32::from(palette.ink_disabled.a) / 255.0);
        }
        if chosen {
            let out = RING_SPACE + RING;
            let around = Rect {
                x: photo.x - out,
                y: photo.y - out,
                w: photo.w + 2.0 * out,
                h: photo.h + 2.0 * out,
            };
            scene.ring(around, tokens::RADIUS_DETAIL + out, RING, palette.accent);
        }
        let ink = match (item.enabled, chosen) {
            (false, _) => palette.ink_disabled,
            (_, true) => ON_ACCENT,
            _ => palette.ink,
        };
        let style = small(tokens::MEDIUM, ink);
        let name = crate::menu::fitted(text, &item.name, &style, tile.w - 2.0 * NAME_PADDING);
        let layout = text.layout(&name, &style, None);
        let w = (layout.width() + 2.0 * NAME_PADDING).ceil();
        let below = Rect {
            x: (tile.x + (tile.w - w) / 2.0).round(),
            y: photo.y + photo.h + PHOTO_TO_NAME,
            w,
            h: NAME,
        };
        if chosen {
            scene.rounded(below, NAME_RADIUS, palette.accent);
        }
        scene.text(
            &layout,
            below.x + NAME_PADDING,
            (below.y + (below.h - layout.height()) / 2.0).round(),
        );
    }
}

fn small(weight: f32, color: Color) -> Style {
    Style {
        family: Family::Sans,
        size: tokens::TEXT_SMALL,
        weight,
        color,
    }
}

/// The list's head: the columns' names above a line.
fn head(scene: &mut Scene, text: &mut Text, area: Rect, appearance: Appearance) {
    let palette = tokens::palette(appearance);
    let style = small(tokens::MEDIUM, palette.ink_secondary);
    let line = |y: f32| Rect {
        x: area.x,
        y,
        w: area.w,
        h: 1.0,
    };
    scene.fill(line(area.y + HEAD - 1.0), palette.line);
    let left = area.x + ROW_INSET + TEXT_INSET;
    let right = area.x + area.w - ROW_INSET - TEXT_INSET;
    for (name, x, to_right) in [
        ("Name", left + PICTURE_WIDTH, false),
        ("Modified", right - SIZE_WIDTH - MODIFIED_WIDTH, false),
        ("Size", right, true),
    ] {
        let layout = text.layout(name, &style, None);
        let x = if to_right { x - layout.width() } else { x };
        let y = area.y + (HEAD - 1.0 - layout.height()) / 2.0;
        scene.text(&layout, x.round(), y.round());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Modifiers;

    /// The card below its head, as approved.
    const AREA: Rect = Rect {
        x: 212.0,
        y: 110.0,
        w: 688.0,
        h: 429.0,
    };

    fn view(mode: Mode, several: bool, names: &[&str]) -> View {
        let mut view = View::new(mode, several);
        let items = names.iter().map(|name| Item {
            name: (*name).to_owned(),
            picture: Picture::Symbol("file"),
            modified: String::new(),
            size: String::new(),
            enabled: !name.starts_with('-'),
        });
        view.set_items(items.collect(), "Empty");
        view
    }

    fn many(mode: Mode, n: usize) -> View {
        let names: Vec<String> = (0..n).map(|i| format!("file {i}")).collect();
        view(
            mode,
            true,
            &names.iter().map(String::as_str).collect::<Vec<_>>(),
        )
    }

    fn key(sym: Keysym, shift: bool) -> Input {
        Input::Key(Key {
            sym,
            text: None,
            mods: Modifiers {
                shift,
                ..Modifiers::default()
            },
            state: KeyState::Pressed,
        })
    }

    fn typed(text: &str) -> Input {
        Input::Key(Key {
            sym: Keysym::NoSymbol,
            text: Some(text.to_owned()),
            mods: Modifiers::default(),
            state: KeyState::Pressed,
        })
    }

    fn click(view: &mut View, i: usize, mods: Modifiers) -> Outcome {
        let place = view.place(i, AREA);
        let at = (f64::from(place.x) + 20.0, f64::from(place.y) + 10.0);
        view.input(
            &Input::Pointer(Pointer::Motion(at.0, at.1)),
            mods,
            AREA,
            true,
        );
        let press = |pressed| {
            Input::Pointer(Pointer::Button {
                button: Button::Left,
                pressed,
            })
        };
        let outcome = view.input(&press(true), mods, AREA, true);
        view.input(&press(false), mods, AREA, true);
        outcome
    }

    #[test]
    fn it_lies_as_in_the_approved_pictures() {
        // The window's corner at 180, 72 in both.
        let list = many(Mode::List, 9);
        let row = list.place(3, AREA);
        assert_eq!((row.x + 180.0, row.y + 72.0, row.w), (400.0, 313.0, 672.0));
        let grid = many(Mode::Grid, 8);
        let tile = grid.place(5, AREA);
        assert_eq!((grid.columns(AREA), tile.y + 72.0), (4, 350.0));
    }

    #[test]
    fn clicks_choose_one_more_or_a_range_and_two_open() {
        let none = Modifiers::default();
        let ctrl = Modifiers { ctrl: true, ..none };
        let shift = Modifiers {
            shift: true,
            ..none
        };
        let mut view = many(Mode::List, 9);
        assert_eq!(click(&mut view, 2, none), Outcome::Chosen);
        assert_eq!(click(&mut view, 2, none), Outcome::Opened(2));
        click(&mut view, 4, ctrl);
        assert_eq!(view.chosen(), [2, 4]);
        click(&mut view, 6, shift);
        assert_eq!(view.chosen(), [4, 5, 6]);
        // Where one is chosen, only one.
        let mut one = self::view(Mode::List, false, &["a", "b", "-c"]);
        click(&mut one, 0, none);
        click(&mut one, 1, ctrl);
        assert_eq!(one.chosen(), [1]);
        // One greyed is not chosen, and lets go of the others.
        assert_eq!(click(&mut one, 2, none), Outcome::Chosen);
        assert_eq!(one.chosen(), [0; 0]);
    }

    #[test]
    fn the_keys_pass_what_is_greyed_and_keep_the_choice_in_sight() {
        let none = Modifiers::default();
        let mut view = self::view(Mode::List, true, &["a", "-b", "c", "d"]);
        for _ in 0..2 {
            view.input(&key(Keysym::Down, false), none, AREA, true);
        }
        assert_eq!(view.chosen(), [2]);
        view.input(&key(Keysym::Down, true), none, AREA, true);
        assert_eq!(view.chosen(), [2, 3]);
        // Without the keys nothing happens.
        assert_eq!(
            view.input(&key(Keysym::Up, false), none, AREA, false),
            Outcome::None
        );
        for mode in [Mode::List, Mode::Grid] {
            let mut view = many(mode, 200);
            view.input(&key(Keysym::End, false), none, AREA, true);
            let (last, body) = (view.place(199, AREA), view.body(AREA));
            assert!(
                last.y >= body.y && last.y + last.h <= body.y + body.h,
                "{mode:?}"
            );
            assert!(view.in_sight(AREA).contains(&199));
            view.input(&key(Keysym::Page_Up, false), none, AREA, true);
            assert!(view.chosen()[0] < 199);
            view.input(&key(Keysym::Home, false), none, AREA, true);
            assert_eq!((view.chosen(), view.scroll), (vec![0], 0.0));
        }
    }

    #[test]
    fn typing_goes_to_the_name() {
        let none = Modifiers::default();
        let mut view = self::view(Mode::List, false, &["Alpha", "Beta", "Bravo", "Gamma"]);
        view.input(&typed("b"), none, AREA, true);
        assert_eq!(view.chosen(), [1]);
        view.input(&typed("r"), none, AREA, true);
        assert_eq!(view.chosen(), [2]);
        // The same letter again: the next one, round.
        view.typed = None;
        view.input(&typed("b"), none, AREA, true);
        view.input(&typed("b"), none, AREA, true);
        assert_eq!(view.chosen(), [2]);
    }

    #[test]
    fn the_wheel_and_the_bar_stop_at_the_ends() {
        let none = Modifiers::default();
        let mut view = many(Mode::List, 100);
        view.input(
            &Input::Pointer(Pointer::Enter(400.0, 300.0)),
            none,
            AREA,
            true,
        );
        let wheel = |steps_y| {
            Input::Pointer(Pointer::Scroll {
                x: 0.0,
                y: 15.0,
                steps_x: 0.0,
                steps_y,
            })
        };
        assert_eq!(view.input(&wheel(-1.0), none, AREA, true), Outcome::None);
        assert_eq!(view.input(&wheel(1.0), none, AREA, true), Outcome::Changed);
        assert_eq!(view.scroll, 96.0);
        view.input(&wheel(1000.0), none, AREA, true);
        let (bar, body) = (view.bar(AREA).expect("a bar"), view.body(AREA));
        assert_eq!(bar.y + bar.h, body.y + body.h - BAR_INSET);
        assert!(many(Mode::List, 5).bar(AREA).is_none());
    }
}

//! Alt+Tab's window (ADR 0028 §7): the compositor keeps the keys and says
//! which windows and which is selected (`App::desktop_switcher`); the shell
//! lays them out in rows on menu glass: each window's live picture, which the
//! compositor draws there (`App::show_thumbnails`), and below it its app's
//! icon and its title. A click on one chooses it; a pointer moved onto one
//! selects it, a pointer that only lies there does not, as GNOME's.
//!
//! The look is the owner's choice among drafts (30.12.): the accent as a ring
//! around the selected picture (ADR 0033 §5), with the glass between them, so
//! it covers nothing. All pictures of a row are as high and lie as far apart,
//! and each is as wide as its window is: in tiles of one width there was a
//! hole on both sides of a narrow window. They lie in as few rows as four
//! fifths of the room's width allow, those as even as they get, and shrink
//! until all fit. With more than that (some 26 on 1280 × 800), the rows go along
//! with the selection, and an arrow says where there are more.
//!
//! The ring springs from picture to picture as the selection moves (ADR 0032 §5: macOS' ⌘⇥, SwiftUI's `interactiveSpring`),
//! drawn anew each time the switcher's surface is ready (its frame
//! callbacks); it comes at once with the switcher and with tiles that move.
//! The compositor keeps the selection: Alt let go chooses it, wherever the
//! ring is drawn (ADR 0032 §2). `BEIZE_ANIMATIONS_SLOWER` makes it slower,
//! as the compositor's springs, for the smoke test.

use std::ops::Range;
use std::time::Instant;

use beize_ui::menu::fitted;
use beize_ui::tokens;
use beize_ui::{
    AppIcon, Appearance, Density, DesktopWindow, DesktopWindowId, Family, Glass, Motion, Rect,
    Scene, Shadow, Spring, Style, SwitcherEntry, Text,
};
use tracing::info;

use crate::apps::App;

/// From the glass's edge to the pictures, and from one to the next.
const SPACE: f32 = tokens::RADIUS_SURFACE;
/// The pictures' heights to try, largest first: with few windows, in one
/// row, they are larger (`ONE_ROW` and more).
const HEIGHTS: [f32; 6] = [220.0, 190.0, 160.0, 128.0, 96.0, 72.0];
const ONE_ROW: f32 = 190.0;
/// How wide a picture gets, by its height: a window wider than that (one over
/// an ultrawide screen) is less high than the others.
const WIDEST: f32 = 2.4;
/// As wide at least is the place below a picture, for its title.
const NARROWEST: f32 = 96.0;
/// The icon and the title below the picture, and the glass's edge below them.
const TO_LABEL: f32 = 16.0;
const ICON: u32 = 20;
const BELOW: f32 = 20.0;
/// How much of the room's width it takes at most: a row from edge to edge is
/// more than one sees at once.
const OF_WIDTH: f32 = 0.8;
/// The arrow where more rows are, in the space above and below them.
const MORE: u32 = 16;
const RADIUS: f32 = tokens::RADIUS_SURFACE;
/// The ring around the selected picture: how far off, and how wide.
const RING_OFF: f32 = tokens::GRID;
const RING_WIDE: f32 = tokens::GRID;
// It stays clear of the glass's edge and of the next picture.
const _: () = assert!(RING_OFF + RING_WIDE < SPACE / 2.0);
/// The ring from picture to picture: 0.1 s, not past it, as the switcher fades in
/// (ADR 0032 §5; the owner on 0.5.132: quick, but not out of nowhere; it
/// swung 0.5 % past until 0.5.131).
const RING: Spring = Spring::new(0.1, 0.0);
/// An edge moves less than a quarter of a point: the ring rests.
const RING_UNSEEN: f64 = 0.25;

/// A window in the switcher as it is laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tile {
    /// Its picture, as large as it shows.
    picture: Rect,
    /// The picture's corners: the window's, shrunk with it (the compositor's).
    radius: f32,
    /// The picture's place in its row, with the icon and the title below.
    place: Rect,
    row: usize,
}

impl Tile {
    fn higher(mut self, by: f32) -> Tile {
        self.picture.y -= by;
        self.place.y -= by;
        self
    }

    /// Whether it is the one at `(x, y)`: half the way to the next is its own.
    fn has(&self, (x, y): (f32, f32)) -> bool {
        let (r, half) = (self.place, SPACE / 2.0);
        x >= r.x - half && x < r.x + r.w + half && y >= r.y - half && y < r.y + r.h + half
    }

    /// The ring around its picture: its edges – left, top, right, bottom –
    /// and its corners' radius, on the outside.
    fn ring(&self) -> [f64; 5] {
        let (r, out) = (self.picture, RING_OFF + RING_WIDE);
        [
            r.x - out,
            r.y - out,
            r.x + r.w + out,
            r.y + r.h + out,
            self.radius + out,
        ]
        .map(f64::from)
    }
}

/// How large the picture of a window of `(w, h)` is, in a row as high as
/// `height` and never wider than `most`; and by how much it shrinks.
fn picture((w, h): (u32, u32), height: f32, most: f32) -> (f32, f32, f32) {
    if w == 0 || h == 0 {
        return ((height * 1.5).min(most), height, 1.0);
    }
    let (w, h) = (w as f32, h as f32);
    let shrink = (height / h).min((height * WIDEST).min(most) / w).min(1.0);
    let whole = |length: f32| (length * shrink).round().max(1.0);
    (whole(w), whole(h), shrink)
}

/// How wide `widths` are side by side.
fn beside(widths: &[f32]) -> f32 {
    widths.iter().sum::<f32>() + widths.len().saturating_sub(1) as f32 * SPACE
}

/// `widths` in rows no wider than `most`, each as full as it gets.
fn filled(widths: &[f32], most: f32) -> Vec<Range<usize>> {
    let mut rows: Vec<Range<usize>> = Vec::new();
    for i in 0..widths.len() {
        match rows.last_mut() {
            Some(row) if beside(&widths[row.start..=i]) <= most => row.end = i + 1,
            _ => rows.push(i..i + 1),
        }
    }
    rows
}

/// `widths` in as few rows as fit `most`, and those as even as they get: not
/// one left alone below a full row.
fn rows(widths: &[f32], most: f32) -> Vec<Range<usize>> {
    let widest = |rows: &[Range<usize>]| {
        let each = rows.iter().map(|row| beside(&widths[row.clone()]));
        each.fold(0.0, f32::max)
    };
    let mut rows = filled(widths, most);
    loop {
        let wide = widest(&rows);
        let closer = filled(widths, wide - 1.0);
        if closer.len() > rows.len() || widest(&closer) >= wide {
            return rows;
        }
        rows = closer;
    }
}

/// The switcher as laid out: all of its rows, one below the other, though
/// there may be room for fewer.
#[derive(Debug, Default)]
struct Laid {
    tiles: Vec<Tile>,
    size: (u32, u32),
    rows: usize,
    /// How many of them there is room for, and from one to the next.
    fit: usize,
    step: f32,
}

/// The windows of these sizes in at most `room`, with space around it.
fn laid_out(sizes: &[(u32, u32)], room: (u32, u32)) -> Laid {
    let most = (room.0 as f32 * OF_WIDTH - 2.0 * SPACE).max(NARROWEST);
    let deep = room.1 as f32 - 2.0 * SPACE;
    let step = |height: f32| height + TO_LABEL + ICON as f32 + SPACE;
    // A last row has the glass's edge below it instead of the space.
    let high = |rows: usize, height: f32| SPACE + rows as f32 * step(height) - SPACE + BELOW;
    let at = |height: f32| {
        let pictures: Vec<_> = sizes.iter().map(|s| picture(*s, height, most)).collect();
        let widths: Vec<f32> = pictures.iter().map(|p| p.0.max(NARROWEST)).collect();
        let rows = rows(&widths, most);
        (height, pictures, widths, rows)
    };
    let least = HEIGHTS[HEIGHTS.len() - 1];
    let (height, pictures, widths, rows) = HEIGHTS
        .into_iter()
        .map(at)
        .find(|(height, _, _, rows)| {
            high(rows.len(), *height) <= deep && (*height < ONE_ROW || rows.len() <= 1)
        })
        .unwrap_or_else(|| at(least));
    let step = step(height);
    let fit = (((deep - BELOW) / step).floor() as usize).clamp(1, rows.len().max(1));
    let wide = rows
        .iter()
        .map(|row| beside(&widths[row.clone()]))
        .fold(0.0, f32::max);
    let mut tiles = Vec::with_capacity(sizes.len());
    for (n, row) in rows.iter().enumerate() {
        let mut x = SPACE + ((wide - beside(&widths[row.clone()])) / 2.0).round();
        let y = SPACE + n as f32 * step;
        for i in row.clone() {
            let (w, h, shrink) = pictures[i];
            tiles.push(Tile {
                picture: Rect {
                    x: x + ((widths[i] - w) / 2.0).round(),
                    y: y + ((height - h) / 2.0).round(),
                    w,
                    h,
                },
                radius: tokens::RADIUS_ELEMENT * shrink,
                place: Rect {
                    x,
                    y,
                    w: widths[i],
                    h: step - SPACE,
                },
                row: n,
            });
            x += widths[i] + SPACE;
        }
    }
    Laid {
        tiles,
        size: ((2.0 * SPACE + wide) as u32, high(fit, height) as u32),
        rows: rows.len(),
        fit,
        step,
    }
}

/// The switcher's windows as the compositor last said.
pub struct Switcher {
    entries: Vec<SwitcherEntry>,
    selected: Option<DesktopWindowId>,
    /// The room it may take, from the compositor.
    room: (u32, u32),
    laid: Laid,
    /// The first row that shows.
    first: usize,
    pointer: Option<(f64, f64)>,
    /// The ring as drawn (`Tile::ring`), on springs timed from `since`;
    /// whether it said it moves.
    ring: Option<[Motion; 5]>,
    since: Instant,
    ring_moves: bool,
    /// Every spring this many times longer (the smoke test's).
    slower: f64,
}

impl Switcher {
    pub fn new(room: (u32, u32)) -> Switcher {
        let slower = std::env::var("BEIZE_ANIMATIONS_SLOWER")
            .ok()
            .and_then(|factor| factor.trim().parse::<f64>().ok())
            .filter(|factor| factor.is_finite() && *factor >= 1.0)
            .unwrap_or(1.0);
        Switcher {
            entries: Vec::new(),
            selected: None,
            room,
            laid: Laid::default(),
            first: 0,
            pointer: None,
            ring: None,
            since: Instant::now(),
            ring_moves: false,
            slower,
        }
    }

    /// What the compositor says now; whether it looks different.
    pub fn update(
        &mut self,
        entries: Vec<SwitcherEntry>,
        selected: Option<DesktopWindowId>,
    ) -> bool {
        let changed = entries != self.entries || selected != self.selected;
        // The tiles move: until it moves again, the pointer is on none, and
        // the ring is on its tile at once.
        let mut moved = entries != self.entries;
        if moved {
            self.pointer = None;
            let sizes: Vec<_> = entries.iter().map(|e| e.size).collect();
            self.laid = laid_out(&sizes, self.room);
        }
        self.entries = entries;
        self.selected = selected;
        // The rows go along, no further than they have to.
        let row = self.tile_of_selected().map_or(0, |tile| tile.row);
        let first = self
            .first
            .clamp((row + 1).saturating_sub(self.laid.fit), row)
            .min(self.laid.rows.saturating_sub(self.laid.fit));
        if first != self.first {
            self.first = first;
            self.pointer = None;
            moved = true;
        }
        self.aim(moved);
        changed
    }

    fn tile_of_selected(&self) -> Option<Tile> {
        let id = self.selected?;
        let i = self.entries.iter().position(|e| e.id == id)?;
        self.laid.tiles.get(i).copied()
    }

    /// How much of the rows lies above the first that shows.
    fn above(&self) -> f32 {
        self.first as f32 * self.laid.step
    }

    /// The windows whose rows show, each with its tile where it shows.
    fn showing(&self) -> impl Iterator<Item = (DesktopWindowId, Tile)> {
        let rows = self.first..self.first + self.laid.fit;
        let above = self.above();
        let all = self.entries.iter().zip(&self.laid.tiles);
        all.filter(move |(_, tile)| rows.contains(&tile.row))
            .map(move |(entry, tile)| (entry.id, tile.higher(above)))
    }

    /// The ring goes to the selected tile: there at once, `moved` tiles
    /// too, else on its spring.
    fn aim(&mut self, moved: bool) {
        let to = self
            .tile_of_selected()
            .map(|tile| tile.higher(self.above()).ring());
        let Some(to) = to else {
            self.ring = None;
            return;
        };
        let now = self.since.elapsed();
        let spring = Spring::new(RING.duration * self.slower, RING.bounce);
        match &mut self.ring {
            Some(ring) if !moved => {
                if ring.iter().zip(to).any(|(edge, to)| edge.target() != to) {
                    for (edge, to) in ring.iter_mut().zip(to) {
                        edge.to(to, spring, now);
                    }
                    if !self.ring_moves {
                        info!("switcher: ring moves");
                    }
                    self.ring_moves = true;
                }
            }
            _ => self.ring = Some(to.map(|edge| Motion::new(edge, RING_UNSEEN))),
        }
    }

    /// Whether the ring moves: it is drawn again once the switcher is
    /// ready.
    pub fn moving(&self) -> bool {
        self.ring
            .as_ref()
            .is_some_and(|ring| ring.iter().any(Motion::moving))
    }

    /// Its size for the windows now.
    pub fn size(&self) -> (u32, u32) {
        self.laid.size
    }

    /// Each window that shows with the place of its picture.
    pub fn pictures(&self) -> Vec<(DesktopWindowId, Rect)> {
        self.showing()
            .map(|(id, tile)| (id, tile.picture))
            .collect()
    }

    /// The pointer moved or left; the window of the tile under it.
    pub fn pointer(&mut self, at: Option<(f64, f64)>) -> Option<DesktopWindowId> {
        self.pointer = at;
        self.under()
    }

    /// The window of the tile under the pointer.
    pub fn under(&self) -> Option<DesktopWindowId> {
        let (x, y) = self.pointer?;
        let at = (x as f32, y as f32);
        self.showing()
            .find_map(|(id, tile)| tile.has(at).then_some(id))
    }

    /// Its glass in `(w, h)`, as below a menu.
    pub fn glass((w, h): (u32, u32)) -> Glass {
        let all = Rect {
            x: 0.0,
            y: 0.0,
            w: w as f32,
            h: h as f32,
        };
        Glass {
            shadow: Shadow::Floating,
            ..Glass::one(all, RADIUS, true, Density::Dense)
        }
    }

    /// Its content: the ring around the selected picture, a line around each,
    /// and each one's icon and title; the rest shows the glass, the pictures
    /// the compositor draws.
    pub fn draw(
        &mut self,
        text: &mut Text,
        (w, h): (u32, u32),
        appearance: Appearance,
        window: impl Fn(DesktopWindowId) -> Option<DesktopWindow>,
        names: &mut impl FnMut(&str) -> App,
    ) -> Scene {
        let mut scene = Scene::new();
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w: w as f32,
            h: h as f32,
        });
        let now = self.since.elapsed();
        let ring = self.ring.as_mut().map(|ring| {
            let [left, top, right, bottom, radius] =
                [0, 1, 2, 3, 4].map(|i| ring[i].at(now) as f32);
            let around = Rect {
                x: left,
                y: top,
                w: right - left,
                h: bottom - top,
            };
            (around, radius)
        });
        if self.ring_moves && !self.moving() {
            self.ring_moves = false;
            info!("switcher: ring rests");
        }
        let palette = tokens::palette(appearance);
        // A dark window on dark glass, a light one on light, has an edge: what
        // shows of this below its picture.
        for Tile {
            picture: r, radius, ..
        } in self.showing().map(|(_, tile)| tile)
        {
            let around = Rect {
                x: r.x - 1.0,
                y: r.y - 1.0,
                w: r.w + 2.0,
                h: r.h + 2.0,
            };
            scene.rounded(around, radius + 1.0, palette.field_rim);
        }
        if let Some((around, radius)) = ring {
            scene.ring(around, radius, RING_WIDE, palette.accent);
        }
        let last = self.first + self.laid.fit;
        for (more, arrow, y) in [
            (self.first > 0, "caret-up-bold", (SPACE - MORE as f32) / 2.0),
            (
                last < self.laid.rows,
                "caret-down-bold",
                h as f32 - (BELOW + MORE as f32) / 2.0,
            ),
        ] {
            if more {
                let x = ((w as f32 - MORE as f32) / 2.0).round();
                scene.symbol(arrow, x, y.round(), MORE, palette.ink_secondary);
            }
        }
        // Strong below the picture the ring's middle is over.
        let centre = ring.map(|(r, _)| (r.x + r.w / 2.0, r.y + r.h / 2.0));
        for (id, tile) in self.showing() {
            let place = tile.place;
            let selected = centre.is_some_and(|at| tile.has(at));
            let (weight, color) = if selected {
                (tokens::SEMIBOLD, palette.ink)
            } else {
                (tokens::MEDIUM, palette.ink_secondary)
            };
            let style = Style {
                family: Family::Sans,
                size: tokens::TEXT_SMALL,
                weight,
                color,
            };
            let Some(window) = window(id) else {
                continue;
            };
            let app = names(&window.app_id);
            let title = if window.title.is_empty() {
                app.name.as_str()
            } else {
                window.title.as_str()
            };
            // The icon and the title, together in the middle.
            let beside = ICON as f32 + 6.0;
            let shown = fitted(text, title, &style, place.w - beside);
            let layout = text.layout(&shown, &style, None);
            let x = (place.x + (place.w - beside - layout.width()) / 2.0).round();
            let middle = place.y + place.h - ICON as f32 / 2.0;
            let icon = Rect {
                x,
                y: middle - ICON as f32 / 2.0,
                w: ICON as f32,
                h: ICON as f32,
            };
            if let Some(symbol) = AppIcon::of(&window.app_id) {
                symbol.draw(&mut scene, icon);
            } else if let Some(file) = &app.icon {
                scene.image(file, icon.x, icon.y, ICON);
            }
            scene.text(
                &layout,
                x + beside,
                (middle - layout.height() / 2.0).round(),
            );
        }
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: (u32, u32) = (1280, 700);

    fn entries(sizes: &[(u32, u32)]) -> Vec<SwitcherEntry> {
        let ids = (0..).map(DesktopWindowId);
        let each = ids.zip(sizes);
        each.map(|(id, size)| SwitcherEntry { id, size: *size })
            .collect()
    }

    #[test]
    fn each_picture_is_shaped_as_its_window_and_all_lie_as_far_apart() {
        let sizes = [(656, 504), (920, 608), (306, 504)];
        let Laid {
            tiles,
            size: (w, h),
            ..
        } = laid_out(&sizes, (2560, 1300));
        for (tile, (w, h)) in tiles.iter().zip(sizes) {
            let r = tile.picture;
            assert_eq!((r.h, r.y), (HEIGHTS[0], SPACE));
            assert!((r.w / r.h - w as f32 / h as f32).abs() < 0.01, "{r:?}");
            assert_eq!(
                r,
                Rect {
                    h: r.h,
                    ..tile.place
                }
            );
        }
        for pair in tiles.windows(2) {
            let end = pair[0].picture.x + pair[0].picture.w;
            assert_eq!(pair[1].picture.x - end, SPACE);
        }
        let last = tiles[2].place;
        assert_eq!((w, h), ((last.x + last.w + SPACE) as u32, 304));
    }

    /// Every count of windows from none to 60, on a small screen and a large.
    #[test]
    fn any_count_of_windows_fits_the_screen() {
        for room in [(1280, 640), (1920, 1000), (2560, 1360), (5120, 1360)] {
            for count in 0..=60 {
                let laid = laid_out(&vec![(1600, 1000); count], room);
                let (w, h) = laid.size;
                assert_eq!(laid.tiles.len(), count);
                assert!(
                    w <= room.0 * 4 / 5 && h + 2 * SPACE as u32 <= room.1,
                    "{count} in {room:?}: {w}x{h}"
                );
                for t in laid.tiles.iter().filter(|t| t.row < laid.fit) {
                    let r = t.place;
                    assert!(r.x >= SPACE && r.x + r.w + SPACE <= w as f32, "{r:?}");
                    assert!(r.y >= SPACE && r.y + r.h + BELOW <= h as f32, "{r:?}");
                }
                // Twenty show at once on every screen.
                assert!(
                    count > 20 || laid.fit == laid.rows.max(1),
                    "{count}: {laid:?}"
                );
            }
        }
    }

    #[test]
    fn eight_windows_are_two_rows_and_shrink_only_where_they_must() {
        let eight = |room| {
            let laid = laid_out(&[(1600, 1000); 8], room);
            (laid.rows, laid.tiles[0].picture.h)
        };
        assert_eq!(eight((2560, 1360)), (2, 160.0));
        assert_eq!(eight((1920, 1000)), (2, 160.0));
        assert_eq!(eight((1280, 640)), (2, 128.0));
    }

    #[test]
    fn few_windows_are_larger() {
        let height = |count, room| {
            let laid = laid_out(&vec![(1600, 1000); count], room);
            (laid.rows, laid.tiles[0].picture.h)
        };
        let wide = [1, 2, 4, 5, 7].map(|count| height(count, (2560, 1360)));
        assert_eq!(wide, [220.0, 220.0, 220.0, 220.0, 160.0].map(|h| (1, h)));
        let small = [2, 3].map(|count| height(count, (1280, 700)));
        assert_eq!(small, [220.0, 190.0].map(|h| (1, h)));
    }

    #[test]
    fn more_rows_than_fit_go_along_with_the_selection() {
        let room = (1280, 640);
        let many = entries(&[(1600, 1000); 60]);
        let mut switcher = Switcher::new(room);
        switcher.update(many.clone(), Some(many[0].id));
        let (rows, fit) = (switcher.laid.rows, switcher.laid.fit);
        assert!(rows > fit && fit >= 3, "{rows} {fit}");
        let size = switcher.size();
        // Through all of them, round to the first, and back to the last.
        let there = (0..many.len()).chain([0, many.len() - 1]);
        for i in there.chain((0..many.len()).rev()) {
            let was = switcher.first;
            switcher.update(many.clone(), Some(many[i].id));
            let shown = switcher.pictures();
            let (_, r) = shown.iter().find(|(id, _)| *id == many[i].id).unwrap();
            assert!(r.y >= SPACE && r.y + r.h <= size.1 as f32, "{i}: {r:?}");
            // Rows that went along: the ring is there at once.
            assert!(switcher.first == was || !switcher.moving(), "{i}");
            assert!(switcher.first + fit <= rows);
            assert_eq!(switcher.size(), size);
        }
        // Fewer again: no empty rows stay below.
        switcher.update(many[..3].to_vec(), Some(many[2].id));
        assert_eq!((switcher.first, switcher.pictures().len()), (0, 3));
    }

    #[test]
    fn none_is_left_alone_below_a_full_row() {
        let widths = [200.0; 6];
        assert_eq!(filled(&widths, beside(&widths[..5])), [0..5, 5..6]);
        assert_eq!(rows(&widths, beside(&widths[..5])), [0..3, 3..6]);
        assert_eq!(rows(&widths, 2000.0).len(), 1);
        // One wider than there is room for still has its row.
        assert_eq!(rows(&[300.0, 100.0], 200.0), [0..1, 1..2]);
    }

    #[test]
    fn a_window_of_any_shape_has_a_picture() {
        // Flat and wide, a strip, tiny, one without a size yet.
        let sizes = [(5120, 1000), (60, 1200), (40, 30), (0, 0)];
        let tiles = laid_out(&sizes, (2560, 1300)).tiles;
        let [flat, strip, tiny, none] = [0, 1, 2, 3].map(|i| tiles[i]);
        assert_eq!(flat.picture.w, HEIGHTS[0] * WIDEST);
        assert!(flat.picture.h < HEIGHTS[0]);
        assert_eq!((strip.picture.w, strip.place.w), (11.0, NARROWEST));
        // Not enlarged, and in the middle.
        assert_eq!((tiny.picture.w, tiny.picture.h), (40.0, 30.0));
        assert_eq!(tiny.picture.y, SPACE + 95.0);
        assert_eq!(none.picture.w, 330.0);
    }

    #[test]
    fn the_tile_under_the_pointer_is_its_windows() {
        let mut switcher = Switcher::new(ROOM);
        let both = entries(&[(800, 600), (800, 600)]);
        let (a, b) = (both[0].id, both[1].id);
        assert!(switcher.update(both.clone(), Some(b)));
        assert!(!switcher.update(both, Some(b)));
        let r = switcher.laid.tiles[1].place;
        let mut at = |x: f32, y: f32| switcher.pointer(Some((f64::from(x), f64::from(y))));
        assert_eq!(at(r.x + 1.0, r.y + 1.0), Some(b));
        // No hole between two: half of it is each one's.
        assert_eq!(at(r.x - 1.0, r.y + 1.0), Some(b));
        assert_eq!(at(r.x - SPACE + 1.0, r.y + 1.0), Some(a));
        assert_eq!(at(1.0, 1.0), None);
        assert_eq!(switcher.pointer(None), None);
    }

    #[test]
    fn the_ring_springs_to_the_selection_and_rests() {
        let mut switcher = Switcher::new(ROOM);
        switcher.slower = 1.0;
        let all = entries(&[(800, 600), (400, 600), (800, 600)]);
        let two = &all[..2];
        let (a, b) = (all[0].id, all[1].id);
        // Shown: on its tile at once.
        switcher.update(two.to_vec(), Some(b));
        assert!(!switcher.moving());
        // Another selected: it moves, and rests on that tile.
        switcher.update(two.to_vec(), Some(a));
        assert!(switcher.moving());
        let to = switcher.laid.tiles[0].ring();
        let ring = switcher.ring.as_mut().unwrap();
        let rest = (1..2000u64)
            .find(|&ms| {
                let now = std::time::Duration::from_millis(ms);
                ring.iter_mut().for_each(|e| {
                    e.at(now);
                });
                !ring.iter().any(Motion::moving)
            })
            .unwrap_or(0);
        assert!((100..400).contains(&rest), "{rest} ms");
        assert!(ring.iter().zip(to).all(|(e, to)| e.target() == to));
        // The tiles move (a window joins): at once on its tile.
        switcher.update(all.clone(), Some(a));
        assert!(!switcher.moving());
    }
}

//! The dock (ADR 0028 §4): floating, centred along the bottom edge, with
//! round corners – the pinned apps, then the running ones in the order
//! they opened, a dot below each that runs, blue while a window of it waits
//! behind that would have come to the front (ADR 0030). macOS' defaults: no
//! magnification, not hidden.
//!
//! An app started here hops once, and if it still loads a moment later its dot
//! pulses until its window is there (the owner, 31.12., on a prototype; macOS'
//! goes on hopping).
//!
//! A click starts an app that does not run (`beize_systemd::apps`), and
//! otherwise brings its windows to the front, the one used last on top; a
//! minimized one comes back only when none is left on the screen, the one
//! minimized last – as macOS' Dock and GNOME Shell (`shell_app_compare_windows`
//! sorts windows showing before others, Mutter counts a minimized one as not
//! showing). A hidden app comes back whole (the compositor). Like a button,
//! an app acts when the press is released over it.
//!
//! Its measures are macOS 26's, measured in Apple's press image of it (a
//! 14-inch MacBook Pro, 1512 pt across; as its commit says), in Beize's measures
//! as the menu bar (`measures`), its corners the continuous ones of
//! `beize_vulkan`'s shader. Beize's apps show their
//! symbols (`AppIcon`), others their icons (hicolor, `apps`), an app
//! without one a tile with its initial. It lies on Beize glass of medium
//! density with a rim of light, which the compositor draws (`glass`, ADR
//! 0033 §6): a window behind it shows through, blurred, as on macOS. The
//! dock draws only its content.

use std::collections::HashMap;
use std::time::Duration;

use crate::apps::App;
use beize_app_client::Right;
use beize_ui::DesktopPlace;
use beize_ui::measures::{MACOS_TO_BEIZE, scaled};
use beize_ui::menu::{Entry, Mark};
use beize_ui::{
    AppIcon, Appearance, Color, Density, DesktopWindow, DesktopWindowId, Family, Glass, IconFiles,
    Motion, Rect, Scene, Shadow, Spring, Style, Text, icon, tokens,
};

/// Pinned when the desktop starts (ADR 0028 §4), before what is installed
/// (`Dock::installed`).
const PINNED: [&str; 1] = ["beize-terminal"];

/// An app's tile, square, the space between tiles and around them. macOS
/// 26 measured: 52 pt from tile to tile, the icon 38.6 pt – 48 on Apple's
/// icon grid –, 9.7 pt to the middle of the dock's rim. At `MACOS_TO_BEIZE` the owner
/// found the icons small and the spaces large (25.10.): the icons larger
/// and the tiles side by side – the icon grid's margin alone parts them,
/// about 14 pt. One padding all round, so the icons keep the same space to
/// the rim above, below and at the sides: 17 pt (the owner: a little more
/// than 15; the dock 90 high; `tokens`).
pub const TILE: u32 = 70;
pub const GAP: u32 = 0;
pub const PADDING: u32 = tokens::DOCK_INSET as u32 - (TILE - ICON_PIXELS) / 2;
/// The dock's height: tile and padding above and below, the dot in the
/// lower padding.
pub const HEIGHT: u32 = TILE + 2 * PADDING;
/// Between the dock and the bottom of the screen, it floats: measured
/// 5.1 pt.
pub const MARGIN: u32 = scaled(5.0);

/// Its corners: measured 20.4 pt on a dock 76.3 pt high in a screenshot
/// of macOS 27, in proportion as the dock grows with its tiles (`tokens`).
const RADIUS: f32 = tokens::DOCK_RADIUS;
/// The icon on its tile, as Apple's icon grid: 824 of 1024, in whole
/// points, which the scene puts on whole pixels (as AppKit aligns to the
/// backing store): its soft edge lies within the quad, none of it cut off. Beize's app symbols with their
/// corners, other apps' icons filling the square.
pub const ICON_PIXELS: u32 = (TILE as f32 * 824.0 / 1024.0 + 0.5) as u32;
const ICON: f32 = ICON_PIXELS as f32;
const ICON_RADIUS: f32 = ICON * icon::RADIUS;
// Centred on whole points in the tile.
const _: () = assert!((TILE - ICON_PIXELS).is_multiple_of(2));
/// The dot below a running app: measured 4.0 pt; its middle 3.7 pt above
/// the dock's bottom on macOS, higher in Beize, a small space below it (the
/// owner, 25.10.): halfway between the icon and the dock's rim, whatever
/// the padding.
const DOT: f32 = 4.0 * MACOS_TO_BEIZE;
const DOT_ABOVE: f32 = (PADDING as f32 + (TILE as f32 - ICON) / 2.0) / 2.0;
/// An app's initial on its tile, when it has no icon: 22 on a tile of 48.
const INITIAL_SIZE: f32 = 22.0 * TILE as f32 / 48.0;

const TILE_COLOR: Color = Color::rgb(0x3a3a3c);
const INITIAL: Color = Color::rgb(0xffffff);
/// Over a tile while it is pressed: darker, as macOS shows it.
const PRESSED: Color = Color {
    a: 0x40,
    ..Color::rgb(0x000000)
};

/// An app started hops as high, of its icon, in this time.
const HOP: f64 = 0.24;
const HOP_TAKES: f64 = 0.45;
/// It loads if its window is not there after `LOADS_AFTER`; not longer than
/// `LOADS_AT_MOST`, for some start without a window.
const LOADS_AFTER: Duration = Duration::from_millis(400);
const LOADS_AT_MOST: Duration = Duration::from_secs(30);
/// How long the dot takes from full to faint and back, and how much is left.
const PULSE: f64 = 1.3;
const FAINT: f64 = 0.2;

/// An app started here whose window is not there yet.
struct Starting {
    app_id: String,
    at: Duration,
    /// How far up its icon is, in points.
    hop: Motion,
}

impl Starting {
    /// How much of its dot shows `now`.
    fn dot(&self, now: Duration) -> f32 {
        let Some(loads) = now.checked_sub(self.at + LOADS_AFTER) else {
            return 0.0;
        };
        // From nothing, softly, then on.
        let wave = (loads.as_secs_f64() / PULSE * std::f64::consts::TAU).cos();
        let full = FAINT + (1.0 - FAINT) * (0.5 - 0.5 * wave);
        let begins = (loads.as_secs_f64() / 0.2).min(1.0);
        (full * begins) as f32
    }
}

/// What a click on the dock asks for.
#[derive(Debug, PartialEq)]
pub enum Action {
    /// Start the app.
    Start(String),
    /// Bring these windows to the front, in this order (the last ends on
    /// top).
    Activate(Vec<DesktopWindowId>),
}

/// What a command of a menu of the shell's asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Activate(DesktopWindowId),
    /// These windows to the front, in this order (the last ends on top).
    Show(Vec<DesktopWindowId>),
    /// These windows off the screen.
    Minimize(Vec<DesktopWindowId>),
    /// The apps of these windows hidden (macOS' Hide).
    Hide(Vec<DesktopWindowId>),
    Zoom(DesktopWindowId),
    MoveTo(DesktopWindowId, DesktopPlace),
    /// The dialog about the app of this name.
    About(String),
    Start(String),
    /// Whether the app may hear the microphone or film, from now on.
    May(String, Right, bool),
    /// The app's windows close, as with their own close buttons, and then the
    /// app ends.
    Quit(String, Vec<DesktopWindowId>),
    /// A command of a window's menus.
    App(DesktopWindowId, u32),
}

/// A tile's menu (macOS' dock menu): where it opens, its entries, and each
/// entry's command.
pub struct TileMenu {
    pub tile: Rect,
    pub entries: Vec<Entry>,
    pub commands: Vec<Option<Command>>,
}

struct Item {
    app_id: String,
    name: String,
    icon: Option<IconFiles>,
    /// Its windows, in the order they opened.
    windows: Vec<DesktopWindow>,
}

impl Item {
    fn waits(&self) -> bool {
        self.windows.iter().any(|w| w.waits)
    }
}

#[derive(Default)]
pub struct Dock {
    /// Apps from their vendors, each with a tile as a pinned one
    /// (`installed`).
    pub installed: Vec<String>,
    items: Vec<Item>,
    /// When each window was last active, and last minimized (a running
    /// count, newer is larger).
    activated: HashMap<DesktopWindowId, u64>,
    minimized: HashMap<DesktopWindowId, u64>,
    count: u64,
    /// The window active at the last update.
    active: Option<DesktopWindowId>,
    pointer: Option<(f64, f64)>,
    pressed: Option<usize>,
    starting: Vec<Starting>,
}

impl Dock {
    pub fn new(installed: Vec<String>, names: &mut impl FnMut(&str) -> App) -> Dock {
        let mut dock = Dock {
            installed,
            ..Dock::default()
        };
        dock.update(&[], names);
        dock
    }

    /// The desktop's windows now; `names` gives an app's name and icon.
    pub fn update(&mut self, windows: &[DesktopWindow], names: &mut impl FnMut(&str) -> App) {
        for window in windows {
            if window.active && self.active != Some(window.id) {
                self.count += 1;
                self.activated.insert(window.id, self.count);
            }
            if !window.minimized {
                self.minimized.remove(&window.id);
            } else if !self.minimized.contains_key(&window.id) {
                self.count += 1;
                self.minimized.insert(window.id, self.count);
                // From now on a press on its tile brings it back: the tests
                // press then, not after a guessed pause.
                tracing::info!("dock minimized: {}", window.app_id);
            }
        }
        self.active = windows.iter().find(|w| w.active).map(|w| w.id);
        let open = |id: &DesktopWindowId| windows.iter().any(|w| w.id == *id);
        self.activated.retain(|id, _| open(id));
        self.minimized.retain(|id, _| open(id));
        let installed = self.installed.iter().map(String::as_str);
        let mut items: Vec<Item> = PINNED
            .into_iter()
            .chain(installed)
            .map(|app_id| {
                let App { name, icon } = names(app_id);
                Item {
                    app_id: app_id.to_owned(),
                    name,
                    icon,
                    windows: Vec::new(),
                }
            })
            .collect();
        for window in windows {
            match items.iter_mut().find(|i| i.app_id == window.app_id) {
                Some(item) => item.windows.push(window.clone()),
                None => {
                    let App { name, icon } = names(&window.app_id);
                    items.push(Item {
                        app_id: window.app_id.clone(),
                        name,
                        icon,
                        windows: vec![window.clone()],
                    });
                }
            }
        }
        if items.len() != self.items.len() {
            self.pressed = None;
        }
        self.starting.retain(|s| {
            items
                .iter()
                .any(|i| i.app_id == s.app_id && i.windows.is_empty())
        });
        self.items = items;
    }

    /// `app_id` was started here: it hops, all `slower` times slower. One that runs
    /// has its dot already.
    pub fn starts(&mut self, app_id: &str, now: Duration, slower: f64) {
        let here = |i: &Item| i.app_id == app_id && i.windows.is_empty();
        if !self.items.iter().any(here) || self.starting.iter().any(|s| s.app_id == app_id) {
            return;
        }
        let spring = Spring::new(HOP_TAKES * slower, 0.0);
        let mut hop = Motion::new(0.0, 0.05);
        hop.kick(spring.kick_for(HOP * f64::from(ICON)), spring, now);
        self.starting.push(Starting {
            app_id: app_id.to_owned(),
            at: now,
            hop,
        });
    }

    /// Whether its next frame shows something new, though nobody did anything.
    pub fn moves(&mut self, now: Duration) -> bool {
        self.starting.retain(|s| now < s.at + LOADS_AT_MOST);
        !self.starting.is_empty()
    }

    /// The apps in it, for the log: `id`, `id running`, `id waits`.
    pub fn summary(&self) -> String {
        let items: Vec<String> = self
            .items
            .iter()
            .map(|i| {
                if i.windows.is_empty() {
                    i.app_id.clone()
                } else if i.waits() {
                    format!("{} waits", i.app_id)
                } else {
                    format!("{} running", i.app_id)
                }
            })
            .collect();
        items.join(", ")
    }

    /// Its width for the apps in it.
    pub fn width(&self) -> u32 {
        let n = self.items.len().max(1) as u32;
        2 * PADDING + n * TILE + (n - 1) * GAP
    }

    /// Where the tile of the `i`th app lies.
    fn tile(i: usize) -> Rect {
        Rect {
            x: (PADDING + i as u32 * (TILE + GAP)) as f32,
            y: PADDING as f32,
            w: TILE as f32,
            h: TILE as f32,
        }
    }

    /// Where the icon of the `i`th app lies, on its tile.
    fn icon(i: usize) -> Rect {
        let tile = Dock::tile(i);
        Rect {
            x: tile.x + (tile.w - ICON) / 2.0,
            y: tile.y + (tile.h - ICON) / 2.0,
            w: ICON,
            h: ICON,
        }
    }

    /// Where to press each app's tile, by its id, for the log and the tests
    /// that read it.
    pub fn places(&self) -> Vec<(&str, (i32, i32))> {
        self.items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let t = Dock::tile(i);
                let at = ((t.x + t.w / 2.0) as i32, (t.y + t.h / 2.0) as i32);
                (item.app_id.as_str(), at)
            })
            .collect()
    }

    /// Each app's icon, by its id: its windows go into it when minimized
    /// and come back out of it (ADR 0032).
    pub fn icons(&self) -> Vec<(String, Rect)> {
        self.items
            .iter()
            .enumerate()
            .map(|(i, item)| (item.app_id.clone(), Dock::icon(i)))
            .collect()
    }

    fn item_at(&self, (x, y): (f64, f64)) -> Option<usize> {
        (0..self.items.len()).find(|&i| {
            let t = Dock::tile(i);
            let (x, y) = (x as f32, y as f32);
            x >= t.x && x < t.x + t.w && y >= t.y && y < t.y + t.h
        })
    }

    /// The pointer moved on the dock, or left it (None).
    pub fn hover(&mut self, at: Option<(f64, f64)>) {
        self.pointer = at;
    }

    /// The menu of the tile under the pointer: the app's windows, then a new
    /// one and quitting it; of an app that does not run, opening it. What it
    /// asked for and the person said (`rights`) is changed here.
    pub fn menu(&self, rights: impl Fn(&str) -> Vec<(Right, bool)>) -> Option<TileMenu> {
        let i = self.pointer.and_then(|at| self.item_at(at))?;
        let item = &self.items[i];
        let mut entries = Vec::new();
        let mut commands = Vec::new();
        let rights = rights(&item.app_id).into_iter().map(|(right, may)| {
            let mark = if may { Mark::Check } else { Mark::None };
            let name = match right {
                Right::Microphone => "Microphone",
                Right::Camera => "Camera",
            };
            let command = Command::May(item.app_id.clone(), right, !may);
            (Entry::item(name).mark(mark), Some(command))
        });
        for window in &item.windows {
            let title = if window.title.is_empty() {
                &item.name
            } else {
                &window.title
            };
            let mut entry = Entry::item(title).mark(if window.active {
                Mark::Check
            } else {
                Mark::None
            });
            if window.minimized {
                entry = entry.shortcut("Minimized");
            }
            entries.push(entry);
            commands.push(Some(Command::Activate(window.id)));
        }
        if item.windows.is_empty() {
            entries.push(Entry::item("Open"));
            commands.push(Some(Command::Start(item.app_id.clone())));
            for (entry, command) in rights {
                entries.push(entry);
                commands.push(command);
            }
        } else {
            entries.push(Entry::Separator);
            commands.push(None);
            entries.push(Entry::item("New Window"));
            commands.push(Some(Command::Start(item.app_id.clone())));
            for (entry, command) in rights {
                entries.push(entry);
                commands.push(command);
            }
            entries.push(Entry::item("Quit"));
            let all = item.windows.iter().map(|w| w.id).collect();
            commands.push(Some(Command::Quit(item.app_id.clone(), all)));
        }
        Some(TileMenu {
            tile: Dock::tile(i),
            entries,
            commands,
        })
    }

    /// The left button went down; whether the dock looks different now.
    pub fn press(&mut self) -> bool {
        self.pressed = self.pointer.and_then(|at| self.item_at(at));
        self.pressed.is_some()
    }

    /// The left button came up: what the app it went down on asks for,
    /// if the pointer is still over it.
    pub fn release(&mut self) -> Option<Action> {
        let pressed = self.pressed.take()?;
        if self.pointer.and_then(|at| self.item_at(at)) != Some(pressed) {
            return None;
        }
        let item = &self.items[pressed];
        if item.windows.is_empty() {
            return Some(Action::Start(item.app_id.clone()));
        }
        // The windows not minimized (on the screen, or hidden) in the order
        // they were used, and one that waits; with all minimized, the one used last.
        let windows = self.by_use(item, |w| !w.minimized || w.waits);
        if !windows.is_empty() {
            return Some(Action::Activate(windows));
        }
        let last = item.windows.iter().max_by_key(|w| self.used(w))?;
        Some(Action::Activate(vec![last.id]))
    }

    /// When `window` was last used: active, else minimized (one never
    /// active, minimized later, counts as used later). One that waits is what the
    /// person comes for.
    fn used(&self, window: &DesktopWindow) -> (bool, u64, u64, DesktopWindowId) {
        let at = |map: &HashMap<DesktopWindowId, u64>| map.get(&window.id).copied().unwrap_or(0);
        let (activated, minimized) = (at(&self.activated), at(&self.minimized));
        (window.waits, activated, minimized, window.id)
    }

    /// The windows of `item` that `keep`, the one used last at the end.
    fn by_use(&self, item: &Item, keep: impl Fn(&DesktopWindow) -> bool) -> Vec<DesktopWindowId> {
        let mut windows: Vec<&DesktopWindow> = item.windows.iter().filter(|w| keep(w)).collect();
        windows.sort_by_key(|w| self.used(w));
        windows.iter().map(|w| w.id).collect()
    }

    /// The app's windows on the screen to raise so they keep their order: the
    /// one used last ends on top.
    pub fn front_to_top(&self, app_id: &str) -> Vec<DesktopWindowId> {
        let Some(item) = self.items.iter().find(|item| item.app_id == app_id) else {
            return Vec::new();
        };
        self.by_use(item, |w| !w.minimized && !w.hidden)
    }

    /// Its glass in `(w, h)`: all of it, medium, with round corners, its rim
    /// and the resting shadow (over a white window it is what shows the
    /// glass, as Apple's).
    pub fn glass((w, h): (u32, u32)) -> Glass {
        let all = Rect {
            x: 0.0,
            y: 0.0,
            w: w as f32,
            h: h as f32,
        };
        Glass {
            shadow: Shadow::Resting,
            ..Glass::one(all, RADIUS, true, Density::Medium)
        }
    }

    /// The dock's content in `(w, h)` as it is `now`, for `appearance`: the rest is
    /// transparent, the glass below shows.
    pub fn draw(
        &mut self,
        text: &mut Text,
        (w, h): (u32, u32),
        appearance: Appearance,
        now: Duration,
    ) -> Scene {
        let (w, h) = (w as f32, h as f32);
        let mut scene = Scene::new();
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        });
        // The dot below a running app: the ink, solid (the owner, 25.10.:
        // blacker than macOS' 60 %).
        let palette = tokens::palette(appearance);
        let style = Style {
            family: Family::Sans,
            size: INITIAL_SIZE,
            weight: tokens::SEMIBOLD,
            color: INITIAL,
        };
        let over = self.pointer.and_then(|at| self.item_at(at));
        let pressed = self.pressed.filter(|_| over == self.pressed);
        for (i, item) in self.items.iter().enumerate() {
            let (mut tile, mut icon) = (Dock::tile(i), Dock::icon(i));
            let mut starting = self.starting.iter_mut().find(|s| s.app_id == item.app_id);
            if let Some(starting) = &mut starting {
                let up = starting.hop.at(now) as f32;
                (tile.y, icon.y) = (tile.y - up, icon.y - up);
            }
            if let Some(symbol) = AppIcon::of(&item.app_id) {
                symbol.draw(&mut scene, icon);
            } else if let Some(file) = &item.icon {
                let at = |start: f32, side: f32| start + (side - ICON_PIXELS as f32) / 2.0;
                scene.image(file, at(tile.x, tile.w), at(tile.y, tile.h), ICON_PIXELS);
            } else {
                scene.rounded(icon, ICON_RADIUS, TILE_COLOR);
                let initial: String = item.name.chars().take(1).collect();
                let layout = text.layout(&initial.to_uppercase(), &style, None);
                scene.text(
                    &layout,
                    (tile.x + (tile.w - layout.width()) / 2.0).round(),
                    (tile.y + (tile.h - layout.height()) / 2.0).round(),
                );
            }
            if pressed == Some(i) {
                scene.rounded(icon, ICON_RADIUS, PRESSED);
            }
            let dot = match starting {
                Some(starting) => starting.dot(now),
                None if item.windows.is_empty() => 0.0,
                None => 1.0,
            };
            if dot > 0.0 {
                let shown = dot;
                // On whole points, as the icon.
                let dot = Rect {
                    x: (tile.x + (tile.w - DOT) / 2.0).round(),
                    y: (h - DOT_ABOVE - DOT / 2.0).round(),
                    w: DOT,
                    h: DOT,
                };
                let color = if item.waits() {
                    palette.accent
                } else {
                    palette.ink
                };
                let color = Color {
                    a: (f32::from(color.a) * shown).round() as u8,
                    ..color
                };
                scene.rounded(dot, DOT / 2.0, color);
            }
        }
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u64, app: &str, active: bool, minimized: bool) -> DesktopWindow {
        DesktopWindow {
            id: DesktopWindowId(id),
            app_id: app.into(),
            title: String::new(),
            active,
            minimized,
            hidden: false,
            waits: false,
            menus: Vec::new(),
        }
    }

    fn hidden(id: u64, app: &str) -> DesktopWindow {
        DesktopWindow {
            hidden: true,
            ..window(id, app, false, false)
        }
    }

    /// Every place it says is that app's tile.
    #[test]
    fn a_press_at_a_place_is_that_app() {
        let mut dock = Dock::new(Vec::new(), &mut names);
        let windows = [
            window(0, "one", false, false),
            window(1, "two", true, false),
        ];
        dock.update(&windows, &mut names);
        let places = dock.places();
        assert!(places.len() >= 2, "{places:?}");
        for (app, (x, y)) in places {
            let i = dock.item_at((f64::from(x), f64::from(y)));
            assert_eq!(i.map(|i| dock.items[i].app_id.as_str()), Some(app));
        }
    }

    fn names(id: &str) -> App {
        App {
            name: id.to_owned(),
            icon: None,
        }
    }

    /// Pressed and released over the `i`th app.
    fn click(dock: &mut Dock, i: usize) -> Option<Action> {
        let t = Dock::tile(i);
        dock.hover(Some((f64::from(t.x) + 1.0, f64::from(t.y) + 1.0)));
        assert!(dock.press());
        dock.release()
    }

    #[test]
    fn an_app_started_hops_once_and_then_pulses_until_its_window_is_there() {
        let at = Duration::from_millis;
        let mut dock = Dock::new(Vec::new(), &mut names);
        dock.starts("beize-terminal", at(1000), 1.0);
        assert!(dock.moves(at(1001)));
        let starting = &mut dock.starting[0];
        let up: Vec<f64> = (0..200)
            .map(|t| starting.hop.at(at(1000 + 10 * t)))
            .collect();
        let highest = up.iter().copied().fold(0.0, f64::max);
        assert!((highest - HOP * f64::from(ICON)).abs() < 0.5, "{highest}");
        // Within the dock, and not below its place.
        assert!(highest < f64::from(Dock::icon(0).y) && up.iter().all(|y| *y > -0.1));
        assert!(!starting.hop.moving());
        // Quick, it needs no dot; else it is faint and full in turn.
        assert_eq!(starting.dot(at(1399)), 0.0);
        let dots: Vec<f32> = (0..260).map(|t| starting.dot(at(1700 + 10 * t))).collect();
        assert!(dots.iter().any(|d| *d > 0.99) && dots.iter().any(|d| *d < 0.21));
        assert!(dots.iter().all(|d| *d > 0.19));
        dock.update(&[window(0, "beize-terminal", true, false)], &mut names);
        assert!(!dock.moves(at(5000)));
        // It runs: another window is no start.
        dock.starts("beize-terminal", at(6000), 1.0);
        assert!(!dock.moves(at(6000)));
        // One that never shows a window pulses not for ever.
        dock.update(&[], &mut names);
        dock.starts("beize-terminal", at(7000), 1.0);
        assert!(dock.moves(at(36_999)) && !dock.moves(at(37_000)));
    }

    #[test]
    fn a_window_that_waits_is_named_and_comes_out_on_top() {
        let mut dock = Dock::new(Vec::new(), &mut names);
        let mut windows = [
            window(0, "one", false, false),
            window(1, "one", false, false),
            window(2, "two", true, false),
        ];
        windows[0].waits = true;
        dock.update(&[window(1, "one", true, false)], &mut names);
        dock.update(&windows, &mut names);
        assert_eq!(dock.summary(), "beize-terminal, one waits, two running");
        let both = [1, 0].map(DesktopWindowId).to_vec();
        assert_eq!(click(&mut dock, 1), Some(Action::Activate(both)));
    }

    #[test]
    fn a_pinned_app_that_does_not_run_starts() {
        let mut dock = Dock::new(Vec::new(), &mut names);
        assert_eq!(dock.summary(), "beize-terminal");
        assert_eq!(dock.width(), 2 * PADDING + TILE);
        assert_eq!(
            click(&mut dock, 0),
            Some(Action::Start("beize-terminal".into()))
        );
        // Released beside the app: nothing.
        let t = Dock::tile(0);
        dock.hover(Some((f64::from(t.x) + 1.0, f64::from(t.y) + 1.0)));
        assert!(dock.press());
        dock.hover(Some((0.0, 0.0)));
        assert_eq!(dock.release(), None);
    }

    #[test]
    fn running_apps_follow_the_pinned_ones() {
        let mut dock = Dock::new(Vec::new(), &mut names);
        dock.update(
            &[
                window(0, "beize-ui-test", false, false),
                window(1, "beize-terminal", true, false),
                window(2, "other", false, false),
            ],
            &mut names,
        );
        assert_eq!(
            dock.summary(),
            "beize-terminal running, beize-ui-test running, other running"
        );
        assert_eq!(dock.width(), 2 * PADDING + 3 * TILE + 2 * GAP);
    }

    #[test]
    fn a_click_brings_the_windows_the_one_used_last_on_top() {
        let mut dock = Dock::new(Vec::new(), &mut names);
        let t = "beize-terminal";
        // Window 1 active, then 0.
        dock.update(
            &[window(0, t, false, false), window(1, t, true, false)],
            &mut names,
        );
        dock.update(
            &[window(0, t, true, false), window(1, t, false, false)],
            &mut names,
        );
        assert_eq!(
            click(&mut dock, 0),
            Some(Action::Activate(vec![
                DesktopWindowId(1),
                DesktopWindowId(0)
            ]))
        );
        // One minimized: only the other comes to the front.
        dock.update(
            &[window(0, t, false, true), window(1, t, true, false)],
            &mut names,
        );
        assert_eq!(
            click(&mut dock, 0),
            Some(Action::Activate(vec![DesktopWindowId(1)]))
        );
    }

    #[test]
    fn a_minimized_window_stays_while_another_is_shown() {
        let mut dock = Dock::new(Vec::new(), &mut names);
        let t = "beize-terminal";
        // 1 then 0 active; 0 minimized, another app's window active.
        dock.update(
            &[window(0, t, false, false), window(1, t, true, false)],
            &mut names,
        );
        dock.update(
            &[window(0, t, true, false), window(1, t, false, false)],
            &mut names,
        );
        dock.update(
            &[
                window(0, t, false, true),
                window(1, t, false, false),
                window(2, "other", true, false),
            ],
            &mut names,
        );
        assert_eq!(
            click(&mut dock, 0),
            Some(Action::Activate(vec![DesktopWindowId(1)]))
        );
    }

    #[test]
    fn a_hidden_app_comes_back_and_bring_all_to_front_leaves_it() {
        let mut dock = Dock::new(Vec::new(), &mut names);
        let t = "beize-terminal";
        dock.update(
            &[window(0, t, true, false), window(1, t, false, false)],
            &mut names,
        );
        dock.update(
            &[hidden(0, t), hidden(1, t), window(2, "other", true, false)],
            &mut names,
        );
        assert_eq!(
            click(&mut dock, 0),
            Some(Action::Activate(vec![
                DesktopWindowId(1),
                DesktopWindowId(0)
            ]))
        );
        assert!(dock.front_to_top(t).is_empty());
    }

    #[test]
    fn a_minimized_window_says_so_in_the_dock_menu() {
        let mut dock = Dock::new(Vec::new(), &mut names);
        let t = "beize-terminal";
        dock.update(
            &[window(0, t, true, false), window(1, t, false, true)],
            &mut names,
        );
        let tile = Dock::tile(0);
        dock.hover(Some((f64::from(tile.x) + 1.0, f64::from(tile.y) + 1.0)));
        let menu = dock.menu(|_| Vec::new()).expect("a menu");
        let shortcut = |i: usize| match &menu.entries[i] {
            Entry::Item(item) => (item.mark, item.shortcut.clone()),
            Entry::Separator => panic!("a separator"),
        };
        assert_eq!(shortcut(0), (Mark::Check, None));
        assert_eq!(shortcut(1), (Mark::None, Some("Minimized".into())));
    }

    #[test]
    fn an_installed_app_has_one_tile_running_or_not() {
        let mut names = |id: &str| App {
            name: id.into(),
            icon: None,
        };
        let mut dock = Dock::new(vec!["browser".into()], &mut names);
        assert_eq!(dock.summary(), "beize-terminal, browser");
        let window = window(1, "browser", true, false);
        dock.update(std::slice::from_ref(&window), &mut names);
        assert_eq!(dock.items.len(), 2);
        // Removed while it runs: its tile stays as long as its window.
        dock.installed.clear();
        dock.update(&[window], &mut names);
        assert_eq!(dock.items.len(), 2);
        dock.update(&[], &mut names);
        assert_eq!(dock.items.len(), 1);
    }

    #[test]
    fn with_all_minimized_the_one_minimized_last_comes_back() {
        let mut dock = Dock::new(Vec::new(), &mut names);
        let t = "beize-terminal";
        dock.update(
            &[window(0, t, false, false), window(1, t, false, true)],
            &mut names,
        );
        dock.update(
            &[window(0, t, false, true), window(1, t, false, true)],
            &mut names,
        );
        assert_eq!(
            click(&mut dock, 0),
            Some(Action::Activate(vec![DesktopWindowId(0)]))
        );
    }
}

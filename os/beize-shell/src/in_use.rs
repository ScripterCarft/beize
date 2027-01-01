//! Who hears the microphone or films (ADR 0039 §4): one dot in the screen's upper right
//! corner, above every window, always in the same place. As something begins it is a
//! capsule with a symbol for a moment, to be noticed; then a dot, not to be in the way
//! for a whole call. Under the pointer it is the capsule again, and a click opens the
//! menu of who it is, which ends it (the owner, 1.1.2027, on a prototype).
//!
//! Here is what it shows at which time, and how it looks; `shell::in_use` puts it on
//! the screen. An app cannot hide it or make it short: what it has comes from
//! WirePlumber, and the least time is counted here.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use beize_app_client::Right;
use beize_ui::input::{Button, Input, KeyState, Keysym, Pointer};
use beize_ui::menu::fitted;
use beize_ui::{
    AppIcon, Appearance, Color, Family, Motion, Rect, Scene, Spring, Style, Text, button, tokens,
};

use crate::apps;

/// An app, and what of the person's it has.
pub type Use = (String, Right);

/// The room its surface takes in the corner, in points: the widest capsule, what its
/// springs go beyond it, and the edges.
pub const SIZE: (u32, u32) = (76, 32);
/// Where its middle is, from the right and the top, as a dot.
pub const MIDDLE: f32 = 16.0;

const DOT: f32 = 8.0;
/// Around the dot, so that it shows on any window: white, and a dark line around that.
const RING: f32 = 1.5;
const LINE: f32 = 1.0;
const DOT_LINE: u8 = 115;
const CAPSULE_LINE: u8 = 46;
const HEIGHT: f32 = 24.0;
/// From the capsule to the screen's edges.
const EDGE: f32 = 4.0;
const SYMBOL: f32 = 16.0;
const SIDE: f32 = 9.0;
const BETWEEN: f32 = 6.0;
/// How small it is as it goes.
const GONE: f32 = 0.3;
/// What the bar keeps free next to it, and how far from the edge its clock ends anyway.
const BAR_SPACE: f32 = 14.0;
const BAR_MARGIN: f32 = crate::bar::MARGIN;

const OPENS: Spring = Spring::new(0.3, 0.2);
const SHUTS: Spring = Spring::new(0.3, 0.0);
const COLOURS: Spring = Spring::new(0.17, 0.0);
/// The symbols come once the capsule has room for them, and go before it has none.
const SYMBOLS_COME: Spring = Spring::new(0.16, 0.0);
const SYMBOLS_WAIT: f64 = 0.05;
const SYMBOLS_GO: Spring = Spring::new(0.1, 0.0);
const COMES: Spring = Spring::new(0.25, 0.0);

fn capsule(hears: bool, films: bool) -> f32 {
    let more = if hears && films {
        SYMBOL + BETWEEN
    } else {
        0.0
    };
    2.0 * SIDE + SYMBOL + more
}

struct Shown {
    /// It has it now.
    has: bool,
    /// Shown until then even if it has not: a recording of a moment is seen, too.
    until: Duration,
}

/// Which apps hear or film, as it is shown.
pub struct InUse {
    uses: BTreeMap<Use, Shown>,
    /// Whether that is known.
    known: bool,
    /// When each was last told about with a capsule.
    told_of: BTreeMap<Use, Duration>,
    /// Until then it is a capsule by itself.
    told: Duration,
    /// Where the pointer is, from the right and the top.
    pointer: Option<(f64, f64)>,
    /// It is the capsule for the pointer, and when that changes.
    over: bool,
    turns: Option<Duration>,
    menu: Option<UseMenu>,
    /// What it shows, or showed last: the microphone, the camera.
    what: (bool, bool),
    open: bool,
    there: bool,
    opens: Motion,
    colours: Motion,
    symbols: Motion,
    shows: Motion,
    width: Motion,
    room: Motion,
    /// All of it so many times slower, to be looked at.
    slower: f64,
}

impl InUse {
    /// So long at least one is shown.
    const LEAST: Duration = Duration::from_secs(2);
    /// So long it is a capsule after something new began.
    const TOLD: Duration = Duration::from_secs(3);
    /// It is not told about again so soon: an app that begins again and again would hold
    /// the capsule over what the person clicks at. Counted from the last capsule, not from
    /// when it last ended: else such an app would never get one again.
    const NEW: Duration = Duration::from_secs(60);
    /// The pointer only goes by; it left, or came off for a moment.
    const OVER: Duration = Duration::from_millis(80);
    const LEFT: Duration = Duration::from_millis(400);

    pub fn new(slower: f64) -> InUse {
        InUse {
            uses: BTreeMap::new(),
            known: true,
            told_of: BTreeMap::new(),
            told: Duration::ZERO,
            pointer: None,
            over: false,
            turns: None,
            menu: None,
            what: (false, false),
            open: false,
            there: false,
            opens: Motion::new(0.0, 0.002),
            colours: Motion::new(0.0, 0.002),
            symbols: Motion::new(0.0, 0.002),
            shows: Motion::new(0.0, 0.002),
            width: Motion::new(0.0, 0.05),
            room: Motion::new(0.0, 0.05),
            slower,
        }
    }

    /// `has` have it `now`; whether that changes what is shown. As long as it is
    /// not `known` who has it, those stay that were shown.
    pub fn turn(&mut self, now: Duration, has: &BTreeSet<Use>, known: bool) -> bool {
        let before: Vec<Use> = self.uses.keys().cloned().collect();
        let until = now + Self::LEAST;
        self.known = known;
        for (what, shown) in &mut self.uses {
            let has = has.contains(what);
            if !known || has && !shown.has {
                shown.until = until;
            }
            shown.has = has || !known && shown.has;
        }
        for what in has {
            self.uses.entry(what.clone()).or_insert_with(|| {
                let told = self.told_of.get(what);
                if told.is_none_or(|told| now >= *told + Self::NEW) {
                    self.told = now + Self::TOLD;
                    self.told_of.insert(what.clone(), now);
                }
                Shown { has: true, until }
            });
        }
        self.uses.retain(|_, shown| shown.has || now < shown.until);
        self.stands(now);
        !self.uses.keys().eq(&before)
    }

    /// The person has just let it: as it begins, they are told, however short ago that was.
    pub fn allowed(&mut self, what: &Use) {
        self.told_of.remove(what);
    }

    /// The person stopped it: it goes as soon as it has ended.
    pub fn stopped(&mut self, what: &Use) {
        if let Some(shown) = self.uses.get_mut(what) {
            shown.until = Duration::ZERO;
        }
    }

    /// What `app` is shown to have, of the two: also what it has not this very moment,
    /// but is to lose with it, if it takes it in bursts.
    pub fn of(&self, app: &str) -> Vec<Right> {
        let its = self.uses.keys().filter(|(a, _)| a == app);
        its.map(|(_, right)| *right).collect()
    }

    /// How long until something changes by itself, but for what moves.
    pub fn timeout(&self, now: Duration) -> Option<Duration> {
        // While nobody knows, none goes.
        let ended = self.uses.values().filter(|s| self.known && !s.has);
        let ended = ended.map(|shown| shown.until);
        let told = (self.there && now < self.told).then_some(self.told);
        let menu = self.menu.as_ref().and_then(|menu| menu.goes);
        let next = ended.chain(told).chain(self.turns).chain(menu).min();
        next.map(|next| next.saturating_sub(now))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Use> {
        self.uses.keys()
    }

    /// Whether anything of it is to be seen.
    pub fn shown(&self) -> bool {
        self.there || self.shows.moving()
    }

    /// Whether it is the capsule, or on its way there.
    pub fn open(&self) -> bool {
        self.open
    }

    pub fn moving(&self) -> bool {
        [
            &self.opens,
            &self.colours,
            &self.symbols,
            &self.shows,
            &self.width,
        ]
        .into_iter()
        .any(Motion::moving)
    }

    /// How far the bar's right side makes room for it, in points, and whether that moves.
    pub fn room(&mut self, now: Duration) -> (f32, bool) {
        (self.room.at(now).max(0.0) as f32, self.room.moving())
    }

    /// Where a click is its: as a dot the whole corner, so that it is easily hit, as the
    /// capsule a little around it.
    pub fn place(&self) -> (f32, f32) {
        let (hears, films) = self.what;
        let wide = if self.open {
            capsule(hears, films) + 2.0 * EDGE
        } else {
            2.0 * MIDDLE
        };
        (wide, 2.0 * MIDDLE)
    }

    /// Whether `at`, from the right and the top, is on it.
    pub fn holds(&self, (x, y): (f64, f64)) -> bool {
        let (wide, high) = self.place();
        self.there && (0.0..f64::from(wide)).contains(&x) && (0.0..f64::from(high)).contains(&y)
    }

    /// The pointer is there now, from the right and the top, or nowhere near.
    pub fn pointer(&mut self, now: Duration, at: Option<(f64, f64)>) {
        self.pointer = at;
        self.stands(now);
    }

    /// What it is at `now`, and sets off what has to move for that.
    fn stands(&mut self, now: Duration) {
        let live = !self.uses.is_empty();
        if live {
            let any = |right| self.uses.keys().any(|(_, r)| *r == right);
            self.what = (any(Right::Microphone), any(Right::Camera));
        } else {
            self.told = Duration::ZERO;
        }
        if let Some(menu) = &mut self.menu {
            menu.stands(now, &self.uses);
        }
        self.there = live || self.menu.is_some();

        let over = self.pointer.is_some_and(|at| self.holds(at));
        if !self.there {
            (self.over, self.turns) = (false, None);
        } else if over == self.over {
            self.turns = None;
        } else {
            let after = if over { Self::OVER } else { Self::LEFT };
            let at = *self.turns.get_or_insert(now + after);
            if now >= at {
                (self.over, self.turns) = (over, None);
            }
        }
        self.open = self.there && (self.menu.is_some() || self.over || now < self.told);

        let slower = self.slower;
        if (self.symbols.target() == 1.0) != self.open {
            let (spring, wait) = if self.open {
                (SYMBOLS_COME, SYMBOLS_WAIT)
            } else {
                (SYMBOLS_GO, 0.0)
            };
            // Still there from before, they come back at once.
            let wait = if self.symbols.at(now) < 0.05 {
                wait
            } else {
                0.0
            };
            self.symbols.to(
                f64::from(u8::from(self.open)),
                Spring::new(spring.duration * slower, spring.bounce),
                now + Duration::from_secs_f64(wait * slower),
            );
        }
        let to = |motion: &mut Motion, target: f64, spring: Spring| {
            if (motion.target() - target).abs() > 1e-9 {
                motion.to(
                    target,
                    Spring::new(spring.duration * slower, spring.bounce),
                    now,
                );
            }
        };
        let open = f64::from(u8::from(self.open));
        let opens = if self.open { OPENS } else { SHUTS };
        to(&mut self.opens, open, opens);
        to(&mut self.colours, open, COLOURS);
        to(&mut self.shows, f64::from(u8::from(self.there)), COMES);
        let (hears, films) = self.what;
        let width = capsule(hears, films);
        if self.width.target() == 0.0 {
            self.width.jump(f64::from(width));
        }
        to(&mut self.width, f64::from(width), OPENS);
        // As a dot the room of the small capsule, so that under the pointer most of the
        // time nothing else moves.
        let takes = if self.open {
            width
        } else {
            capsule(true, false)
        };
        let room = if self.there {
            takes + BAR_SPACE - BAR_MARGIN
        } else {
            0.0
        };
        // With the capsule, and back without going beyond.
        let moves = if f64::from(room) > self.room.target() {
            OPENS
        } else {
            COMES
        };
        to(&mut self.room, f64::from(room), moves);
    }

    /// Draws it into its surface, `w` wide, as it is at `now`.
    pub fn draw(&mut self, scene: &mut Scene, w: f32, now: Duration) {
        let (hears, films) = self.what;
        let shows = self.shows.at(now).clamp(0.0, 1.0) as f32;
        if shows == 0.0 {
            return;
        }
        // Only its width goes beyond and back: it stays off the screen's edges.
        let beyond = self.opens.at(now) as f32;
        let open = beyond.clamp(0.0, 1.0);
        let dark = self.colours.at(now).clamp(0.0, 1.0) as f32;
        let full = self.width.at(now) as f32;
        let (wide, high) = (
            (DOT + (full - DOT) * beyond).max(DOT),
            DOT + (HEIGHT - DOT) * open,
        );
        let right = w - (MIDDLE - DOT / 2.0 + (EDGE - MIDDLE + DOT / 2.0) * open);
        let scale = GONE + (1.0 - GONE) * shows;
        let around = |by: f32| {
            let (w, h) = ((wide + 2.0 * by) * scale, (high + 2.0 * by) * scale);
            Rect {
                x: right - wide / 2.0 - w / 2.0,
                y: MIDDLE - h / 2.0,
                w,
                h,
            }
        };
        let faint = |color: Color, by: f32| Color {
            a: (f32::from(color.a) * by * shows).round() as u8,
            ..color
        };
        let (capsule, dot) = if films {
            (tokens::FILMS, tokens::FILMS_DOT)
        } else {
            (tokens::HEARS, tokens::HEARS_DOT)
        };
        let ring = RING * (1.0 - dark);
        let line = Color {
            a: (f32::from(DOT_LINE) + (f32::from(CAPSULE_LINE) - f32::from(DOT_LINE)) * dark) as u8,
            ..Color::rgb(0)
        };
        scene.pill(around(ring + LINE), faint(line, 1.0));
        if ring > 0.05 {
            scene.pill(around(ring), faint(tokens::ON_ACCENT, 1.0));
        }
        scene.pill(around(0.0), faint(dot.mixed(capsule, dark), 1.0));

        let seen = self.symbols.at(now).clamp(0.0, 1.0) as f32;
        if seen < 0.01 {
            return;
        }
        // In the middle of the capsule on its way, too, and never beyond it.
        let start = scene.len();
        let large = 0.5 + 0.5 * open;
        let both = if hears && films {
            SYMBOL + BETWEEN
        } else {
            0.0
        };
        let mut x = right - wide / 2.0 - (SYMBOL + both) * large / 2.0;
        for (name, shown) in [("video-camera-fill", films), ("microphone-fill", hears)] {
            if shown {
                let side = SYMBOL * large;
                let ink = faint(tokens::ON_ACCENT, seen);
                let y = MIDDLE - side / 2.0;
                if large == 1.0 {
                    scene.symbol(name, x, y, SYMBOL as u32, ink);
                } else {
                    let rect = Rect {
                        x,
                        y,
                        w: side,
                        h: side,
                    };
                    scene.symbol_within(name, rect, SYMBOL as u32, ink);
                }
                x += (SYMBOL + BETWEEN) * large;
            }
        }
        scene.cut_since(start, around(0.0));
    }

    /// Opens its menu: how large that is, if anybody hears or films.
    pub fn menu_opens(
        &mut self,
        now: Duration,
        names: &mut dyn FnMut(&str) -> apps::App,
    ) -> Option<(u32, u32)> {
        if self.uses.is_empty() {
            return None;
        }
        self.menu = Some(UseMenu::default());
        self.stands(now);
        self.menu_named(names);
        self.menu.as_ref().map(UseMenu::size)
    }

    pub fn menu_shut(&mut self, now: Duration) {
        self.menu = None;
        self.stands(now);
    }

    pub fn menu(&mut self) -> Option<&mut UseMenu> {
        self.menu.as_mut()
    }

    /// Those new in the menu with their names.
    pub fn menu_named(&mut self, names: &mut dyn FnMut(&str) -> apps::App) {
        for row in self.menu.iter_mut().flat_map(|menu| &mut menu.rows) {
            row.shown.get_or_insert_with(|| names(&row.app));
        }
    }

    /// Whether the menu is to close: nobody hears or films any more, and that was seen.
    pub fn menu_done(&self, now: Duration) -> bool {
        let goes = self.menu.as_ref().and_then(|menu| menu.goes);
        goes.is_some_and(|goes| now >= goes)
    }
}

/// An app in the menu: it stays once it was there, and says that it stopped.
struct Row {
    app: String,
    shown: Option<apps::App>,
    hears: bool,
    films: bool,
    stopped: bool,
}

/// The menu of who it is, a button for each that stops it.
#[derive(Default)]
pub struct UseMenu {
    rows: Vec<Row>,
    /// The button under the pointer or the keys, and the one held down.
    lit: Option<usize>,
    held: Option<usize>,
    /// It closes then: all in it stopped.
    goes: Option<Duration>,
    /// It is to be drawn anew; with more rows, in another size.
    pub changed: bool,
    pub grew: bool,
}

/// What the person did in the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Did {
    Nothing,
    Stop(String),
    Shut,
}

impl UseMenu {
    const WIDTH: f32 = 276.0;
    const PADDING: f32 = 6.0;
    const ROW: f32 = 51.0;
    const INSET: f32 = 8.0;
    const ICON: u32 = 32;
    const GAP: f32 = 10.0;
    const STOP: (f32, f32) = (56.0, 28.0);
    /// How much of its icon one that stopped keeps.
    const STOPPED: f32 = 0.45;
    /// The name is higher than its line would put it, so that both lines of letters are
    /// around the icon's middle.
    const NAME_UP: f32 = 2.0;
    /// After all stopped it stays so long, to be read.
    const READ: Duration = Duration::from_millis(1200);

    pub fn size(&self) -> (u32, u32) {
        let high = 2.0 * Self::PADDING + Self::ROW * self.rows.len() as f32;
        (Self::WIDTH as u32, high as u32)
    }

    fn stands(&mut self, now: Duration, uses: &BTreeMap<Use, Shown>) {
        let mut has: BTreeMap<&str, (bool, bool)> = BTreeMap::new();
        for (app, right) in uses.keys() {
            let its = has.entry(app).or_default();
            match right {
                Right::Microphone => its.0 = true,
                Right::Camera => its.1 = true,
            }
        }
        for row in &mut self.rows {
            let now = has.remove(row.app.as_str());
            let (hears, films) = now.unwrap_or((row.hears, row.films));
            let stopped = now.is_none();
            self.changed |= (row.hears, row.films, row.stopped) != (hears, films, stopped);
            (row.hears, row.films, row.stopped) = (hears, films, stopped);
        }
        self.grew |= !has.is_empty();
        self.rows
            .extend(has.into_iter().map(|(app, (hears, films))| Row {
                app: app.to_owned(),
                shown: None,
                hears,
                films,
                stopped: false,
            }));
        if self.rows.iter().all(|row| row.stopped) {
            self.goes.get_or_insert(now + Self::READ);
        } else {
            self.goes = None;
        }
    }

    fn row(i: usize) -> Rect {
        Rect {
            x: Self::PADDING,
            y: Self::PADDING + Self::ROW * i as f32,
            w: Self::WIDTH - 2.0 * Self::PADDING,
            h: Self::ROW,
        }
    }

    fn stop(i: usize) -> Rect {
        let row = Self::row(i);
        let (w, h) = Self::STOP;
        Rect {
            x: row.x + row.w - Self::INSET - w,
            y: row.y + ((row.h - h) / 2.0).floor(),
            w,
            h,
        }
    }

    /// Where its buttons are, for the tests, as `Menu::places_said`.
    pub fn places_said(&self) -> String {
        let rows = self.rows.iter().enumerate().filter(|(_, r)| !r.stopped);
        let places = rows.map(|(i, row)| {
            let r = Self::stop(i);
            let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            format!("Stop {} {},{}", row.app, x as i32, y as i32)
        });
        places.collect::<Vec<_>>().join(" | ")
    }

    pub fn input(&mut self, input: &Input) -> Did {
        let button_at = |at: (f64, f64)| {
            let mut rows = self.rows.iter().enumerate();
            rows.position(|(i, row)| !row.stopped && button::holds(Self::stop(i), at))
        };
        let lit = match input {
            Input::Pointer(Pointer::Enter(x, y) | Pointer::Motion(x, y)) => button_at((*x, *y)),
            Input::Pointer(Pointer::Leave) => None,
            Input::Pointer(Pointer::Button {
                button: Button::Left,
                pressed,
            }) => {
                self.changed = true;
                if *pressed {
                    self.held = self.lit;
                    return Did::Nothing;
                }
                let held = self.held.take();
                return self.presses(held.filter(|_| held == self.lit));
            }
            Input::Key(key) if key.state != KeyState::Released => match key.sym {
                Keysym::Escape => return Did::Shut,
                Keysym::Return | Keysym::KP_Enter | Keysym::space => return self.presses(self.lit),
                Keysym::Down | Keysym::Tab => self.next(true),
                Keysym::Up | Keysym::ISO_Left_Tab => self.next(false),
                _ => return Did::Nothing,
            },
            _ => return Did::Nothing,
        };
        self.changed |= lit != self.lit;
        self.lit = lit;
        Did::Nothing
    }

    fn presses(&self, button: Option<usize>) -> Did {
        let row = button.and_then(|i| self.rows.get(i));
        row.filter(|row| !row.stopped)
            .map_or(Did::Nothing, |row| Did::Stop(row.app.clone()))
    }

    fn next(&self, down: bool) -> Option<usize> {
        let n = self.rows.len();
        let from = self
            .lit
            .unwrap_or(if down { n.saturating_sub(1) } else { 0 });
        let order = (1..=n).map(|by| (from + if down { by } else { n - by }) % n);
        order.into_iter().find(|i| !self.rows[*i].stopped)
    }

    pub fn draw(&self, text: &mut Text, appearance: Appearance) -> Scene {
        let (w, h) = self.size();
        let mut scene = Scene::new();
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w: w as f32,
            h: h as f32,
        });
        let palette = tokens::palette(appearance);
        let style = |size, weight, color| Style {
            family: Family::Sans,
            size,
            weight,
            color,
        };
        for (i, row) in self.rows.iter().enumerate() {
            let (place, stop) = (Self::row(i), Self::stop(i));
            let icon = Rect {
                x: place.x + Self::INSET,
                y: place.y + ((place.h - Self::ICON as f32) / 2.0).floor(),
                w: Self::ICON as f32,
                h: Self::ICON as f32,
            };
            let known = row.shown.as_ref();
            let start = scene.len();
            if let Some(symbol) = AppIcon::of(&row.app) {
                symbol.draw(&mut scene, icon);
            } else if let Some(files) = known.and_then(|app| app.icon.as_ref()) {
                scene.image(files, icon.x, icon.y, Self::ICON);
            } else {
                scene.rounded(icon, icon.w / 4.0, palette.fill_chosen);
            }
            if row.stopped {
                scene.fade_since(start, Self::STOPPED);
            }
            let (ink, small) = if row.stopped {
                (palette.ink_secondary, palette.ink_secondary)
            } else {
                (palette.ink, palette.ink_secondary)
            };
            let x = icon.x + icon.w + Self::GAP;
            let name = known
                .map(|app| app.name.as_str())
                .filter(|name| !name.is_empty())
                .unwrap_or(&row.app);
            let head = style(tokens::TEXT, tokens::SEMIBOLD, ink);
            let name = fitted(text, name, &head, stop.x - Self::GAP - x);
            let name = text.layout(&name, &head, None);
            let said = match (row.stopped, row.hears, row.films) {
                (true, ..) => "Stopped",
                (_, true, true) => "Camera and Microphone",
                (_, _, true) => "Camera",
                _ => "Microphone",
            };
            let said = text.layout(
                said,
                &style(tokens::TEXT_SMALL, tokens::REGULAR, small),
                None,
            );
            let top = place.y + (place.h - name.height() - said.height()) / 2.0;
            scene.text(&name, x, (top - Self::NAME_UP).round());
            scene.text(&said, x, (top + name.height()).round());
            if row.stopped {
                continue;
            }
            let lit = self.lit == Some(i);
            let (fill, ink) = if lit {
                (palette.accent, tokens::ON_ACCENT)
            } else {
                (palette.fill_chosen, palette.ink)
            };
            let fill = Color {
                a: if lit && self.held == self.lit {
                    200
                } else {
                    fill.a
                },
                ..fill
            };
            scene.rounded(stop, stop.h / 2.0, fill);
            let label = text.layout(
                "Stop",
                &style(tokens::TEXT_SMALL, tokens::SEMIBOLD, ink),
                None,
            );
            scene.text(
                &label,
                (stop.x + (stop.w - label.width()) / 2.0).round(),
                (stop.y + (stop.h - label.height()) / 2.0).round(),
            );
        }
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn hears(app: &str) -> BTreeSet<Use> {
        BTreeSet::from([(app.to_owned(), Right::Microphone)])
    }

    fn names(id: &str) -> apps::App {
        apps::App {
            name: id.to_owned(),
            icon: None,
        }
    }

    #[test]
    fn who_heard_for_a_moment_is_shown_and_who_hears_never_goes() {
        let (none, brave) = (BTreeSet::new(), hears("brave"));
        let mut shown = InUse::new(1.0);
        assert!(shown.turn(at(0), &brave, true) && shown.shown());
        // Ended at once: shown for a while all the same, and longer once it hears again.
        assert!(!shown.turn(at(50), &none, true));
        assert_eq!(shown.timeout(at(50)), Some(at(1950)));
        assert!(!shown.turn(at(1000), &brave, true));
        assert!(!shown.turn(at(1050), &none, true));
        assert!(!shown.turn(at(2999), &none, true));
        assert!(shown.turn(at(3000), &none, true) && shown.iter().next().is_none());
        // It heard long enough to be seen: gone as it ends.
        shown.turn(at(5000), &brave, true);
        assert!(!shown.turn(at(60_000), &brave, true));
        assert_eq!(shown.timeout(at(60_000)), None);
        assert!(shown.turn(at(60_010), &none, true));
        // The person stopped it: no longer than it takes to end.
        shown.turn(at(61_000), &brave, true);
        shown.stopped(&("brave".to_owned(), Right::Microphone));
        assert!(!shown.turn(at(61_010), &brave, true));
        assert!(shown.turn(at(61_020), &none, true));
        // PipeWire cannot be heard: nobody knows that it ended, or waits for that.
        shown.turn(at(70_000), &brave, true);
        assert!(!shown.turn(at(80_000), &none, false));
        assert_eq!(shown.timeout(at(80_000)), None);
        assert_eq!(shown.of("brave"), [Right::Microphone]);
        assert!(!shown.turn(at(81_999), &none, true));
        assert!(shown.turn(at(82_000), &none, true));
    }

    #[test]
    fn a_capsule_as_it_begins_then_a_dot_and_gone_with_the_last() {
        let mut shown = InUse::new(1.0);
        shown.turn(at(0), &hears("brave"), true);
        assert!(shown.open());
        assert_eq!(shown.timeout(at(0)), Some(at(3000)));
        shown.turn(at(2999), &hears("brave"), true);
        assert!(shown.open());
        shown.turn(at(3000), &hears("brave"), true);
        assert!(!shown.open() && shown.shown());
        // Another begins: to be noticed again, and wider for the camera, too.
        let mut both = hears("brave");
        both.insert(("signal".to_owned(), Right::Camera));
        shown.turn(at(9000), &both, true);
        assert!(shown.open());
        assert_eq!(shown.place(), (64.0, 32.0));
        shown.turn(at(20_000), &BTreeSet::new(), true);
        assert!(!shown.open() && shown.shown(), "it goes, not at once");
        shown.draw(&mut Scene::new(), 76.0, at(22_000));
        assert!(!shown.shown());
    }

    #[test]
    fn one_that_begins_again_and_again_is_shown_but_holds_no_capsule() {
        let (none, brave) = (BTreeSet::new(), hears("brave"));
        let mut shown = InUse::new(1.0);
        shown.turn(at(0), &brave, true);
        let mut capsules = 0;
        for i in 1..100 {
            shown.turn(at(4000 * i), &none, true);
            shown.turn(at(4000 * i + 1), &brave, true);
            assert!(shown.shown());
            capsules += u32::from(shown.open());
        }
        // Once a minute, in nearly seven: never for good, and never not at all.
        assert_eq!(capsules, 6);
        // The person let it again: that it begins is news.
        shown.turn(at(400_000), &none, true);
        shown.allowed(&("brave".to_owned(), Right::Microphone));
        shown.turn(at(400_001), &brave, true);
        assert!(shown.open());
    }

    #[test]
    fn the_menu_names_and_stops_one_that_hears_in_bursts() {
        let (none, brave) = (BTreeSet::new(), hears("brave"));
        let mut shown = InUse::new(1.0);
        shown.turn(at(0), &brave, true);
        // Opened and used just as it does not hear.
        shown.turn(at(300), &none, true);
        assert_eq!(shown.menu_opens(at(500), &mut names), Some((276, 63)));
        assert_eq!(shown.of("brave"), [Right::Microphone]);
        let menu = shown.menu().expect("it is open");
        assert_eq!(menu.places_said(), "Stop brave 234,31");
        assert_eq!(menu.goes, None);
    }

    #[test]
    fn its_symbol_waits_until_the_capsule_has_room_and_goes_before_that() {
        let mut shown = InUse::new(1.0);
        shown.turn(at(0), &hears("brave"), true);
        assert_eq!(shown.symbols.at(at(49)), 0.0);
        assert!(shown.symbols.at(at(60)) < 0.2);
        assert!(shown.symbols.at(at(300)) > 0.98);
        shown.turn(at(3000), &hears("brave"), true);
        assert!(shown.symbols.at(at(3080)) < 0.05 && shown.opens.at(at(3080)) > 0.3);
        // Back under the pointer as it goes: without a wait, and without a jump.
        shown.pointer(at(3900), Some((10.0, 10.0)));
        shown.turn(at(4000), &hears("brave"), true);
        shown.pointer(at(5000), None);
        shown.turn(at(5400), &hears("brave"), true);
        let before = shown.symbols.at(at(5430));
        assert!(before > 0.3, "{before}");
        shown.pointer(at(5430), Some((10.0, 10.0)));
        shown.over = true;
        shown.turn(at(5430), &hears("brave"), true);
        assert!((shown.symbols.at(at(5431)) - before).abs() < 0.1);
    }

    #[test]
    fn the_bar_makes_room_for_it_and_takes_it_back() {
        let mut shown = InUse::new(1.0);
        let room = |shown: &mut InUse, ms| shown.room(at(ms));
        assert_eq!(room(&mut shown, 0), (0.0, false));
        shown.turn(at(0), &hears("brave"), true);
        assert!(room(&mut shown, 1).1);
        assert_eq!(room(&mut shown, 2000), (28.0, false));
        // For the capsule with one symbol nothing moves.
        shown.turn(at(4000), &hears("brave"), true);
        assert_eq!(room(&mut shown, 4001), (28.0, false));
        let mut both = hears("brave");
        both.insert(("brave".to_owned(), Right::Camera));
        shown.turn(at(5000), &both, true);
        assert_eq!(room(&mut shown, 7000), (50.0, false));
        shown.turn(at(9000), &both, true);
        assert_eq!(room(&mut shown, 11_000), (28.0, false));
        shown.turn(at(12_000), &BTreeSet::new(), true);
        assert_eq!(room(&mut shown, 14_000), (0.0, false));
    }

    #[test]
    fn under_the_pointer_it_opens_but_not_for_one_that_goes_by() {
        let brave = hears("brave");
        let mut shown = InUse::new(1.0);
        shown.turn(at(0), &brave, true);
        shown.turn(at(4000), &brave, true);
        assert!(shown.holds((31.0, 31.0)) && !shown.holds((33.0, 10.0)));
        // It goes by.
        shown.pointer(at(5000), Some((10.0, 10.0)));
        assert_eq!(shown.timeout(at(5000)), Some(at(80)));
        shown.pointer(at(5050), Some((200.0, 10.0)));
        shown.turn(at(5200), &brave, true);
        assert!(!shown.open() && shown.timeout(at(5200)).is_none());
        // It stays, and moves on it meanwhile.
        shown.pointer(at(6000), Some((10.0, 10.0)));
        shown.pointer(at(6050), Some((11.0, 10.0)));
        shown.turn(at(6080), &brave, true);
        assert!(shown.open() && shown.holds((41.0, 10.0)));
        // Off it for less than it takes, and then for good.
        shown.pointer(at(7000), None);
        shown.pointer(at(7300), Some((5.0, 5.0)));
        shown.turn(at(7500), &brave, true);
        assert!(shown.open());
        shown.pointer(at(8000), None);
        shown.turn(at(8399), &brave, true);
        assert!(shown.open());
        shown.turn(at(8400), &brave, true);
        assert!(!shown.open());
        // Nothing there: nothing to open.
        shown.turn(at(9000), &BTreeSet::new(), true);
        shown.pointer(at(9001), Some((5.0, 5.0)));
        shown.turn(at(9500), &BTreeSet::new(), true);
        assert!(!shown.open() && !shown.holds((5.0, 5.0)));
    }

    #[test]
    fn its_menu_names_each_once_says_who_stopped_and_closes_after_the_last() {
        let mut both = hears("brave");
        both.insert(("brave".to_owned(), Right::Camera));
        let mut shown = InUse::new(1.0);
        assert_eq!(shown.menu_opens(at(0), &mut names), None);
        shown.turn(at(0), &both, true);
        shown.turn(at(4000), &both, true);
        assert_eq!(shown.menu_opens(at(4000), &mut names), Some((276, 63)));
        assert!(shown.open());
        let click = |shown: &mut InUse, row: usize| {
            let menu = shown.menu().expect("it is open");
            let r = UseMenu::stop(row);
            let button = |pressed| {
                Input::Pointer(Pointer::Button {
                    button: Button::Left,
                    pressed,
                })
            };
            // The release of the press that opened it is none of its.
            menu.input(&button(false));
            menu.input(&Input::Pointer(Pointer::Motion(
                f64::from(r.x) + 5.0,
                f64::from(r.y) + 5.0,
            )));
            menu.input(&button(true));
            menu.input(&button(false))
        };
        assert_eq!(click(&mut shown, 0), Did::Stop("brave".to_owned()));
        // Another begins with the menu open: a row more.
        both.insert(("signal".to_owned(), Right::Microphone));
        shown.turn(at(5000), &both, true);
        assert_eq!(
            shown.menu().map(|m| (m.size(), m.grew)),
            Some(((276, 114), true))
        );
        // Brave stopped: it stays and says so, and cannot be stopped again.
        shown.turn(at(6000), &hears("signal"), true);
        assert_eq!(click(&mut shown, 0), Did::Nothing);
        assert!(!shown.menu_done(at(60_000)));
        shown.turn(at(7000), &BTreeSet::new(), true);
        shown.turn(at(7001), &BTreeSet::new(), true);
        assert!(shown.open(), "as long as the menu hangs from it");
        assert!(!shown.menu_done(at(8100)) && shown.menu_done(at(8200)));
        shown.menu_shut(at(8200));
        assert!(!shown.open());
    }
}

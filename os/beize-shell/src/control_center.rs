//! The control center (ADR 0028 §5): tiles under the menu bar's right end,
//! without a panel around them – each rests on the desktop for itself, as
//! macOS 26's. A popup of the menu bar (`App::popup`): a click beside the
//! tiles goes to what lies below, and closes it.
//!
//! Its grid is macOS 26's, measured in Apple's press image of it (3840 px,
//! ~3.94 px per pt by the menu bar's cap height): four columns of 64 pt with
//! 12 pt between, at Beize's scale and the owner's size (28.10.: a cell of
//! 75 px), on Beize's grid (`tokens`): cells of 76 with the inset between
//! them; its right edge under the clock's. A tile is one cell (a circle),
//! two across (a capsule), two by two (a surface's corners) or a row of four
//! (a slider under its title, a surface's corners). The tiles are dense Beize glass, the menus'
//! material, with the resting shadow: ink reads on them over anything
//! (`tokens`' contrast test). The layout is the owner's (28.10.): network
//! top left, the media player beside it, Bluetooth below the network,
//! light/dark below that, then brightness and volume. Every tile is always
//! there, in its place (the owner, 1.12.; macOS): one that cannot be used
//! is greyed and says why – not available (no hardware, or its service
//! has not taken it), no driver, cannot start (`devices`, ADR 0035 §6) –,
//! one switched off is grey, one on has the accent. So the grid never
//! moves when a device comes or goes. A service that does not answer –
//! the sound server, BlueZ' bus, networkd, or the Wi-Fi service while no
//! cable is online (`beize_varlink::retry`'s failing, from a failure until
//! it answers again) – greys its tile the same way, its line saying so
//! ("Server Not Responding" below "Sound"); the device service failing
//! greys nothing by itself – its chain is only why a tile is not usable,
//! named so when a tile is not usable anyway; a press on it asks the services at once, as opening
//! the control center does, besides the pauses they are asked again after.
//! A line too long for its tile ends in an ellipsis; while the pointer
//! rests on the tile a second, it scrolls through, its edges faded, as
//! macOS scrolls a title too long, and starts over while the pointer stays. One exception (the owner, 11.12.): the
//! brightness of a screen that cannot be set has no row at all.
//!
//! The media player (ADR 0035 §5), as macOS' Now Playing: the symbol of the
//! app that plays, the title and the artist, and the buttons for the song
//! before, play or pause, and the next – greyed when the app cannot; with
//! nothing playing it is greyed whole, "Not Playing". The app's symbol
//! stands for a cover: that is a picture from any web page, and the shell
//! decodes none.
//!
//! The volume (ADR 0035 §5) is macOS 26's sound tile once the sound server
//! answers: its title "Sound" above the slider, the small speaker at its
//! start without a disc – a press mutes, the level stays where it is, as
//! the speaker in Windows 11's quick settings; muted, it is slashed –, the
//! loud one at its end, and after it the button for the outputs. A press
//! or drag on the slider sets the volume. The brightness (`brightness`) is a
//! slider too, "Display", between two suns, as macOS'. A slider at rest is
//! its bar alone, filled up to the level; while a finger drags it, the knob
//! shows as a capsule, as macOS 26's. Bluetooth's button switches it on and
//! off, the rest of its tile opens its devices (`bluetooth`); the network
//! tile's button switches Wi-Fi, the rest opens the network's module –
//! Wi-Fi's networks and the cable –, with or without a Wi-Fi device.
//!
//! A module (macOS 26: "click an item to show more options") opens over
//! the control center: the sound's outputs and inputs, Bluetooth's devices,
//! the network's, as wide as the grid and in its place – the tiles give way
//! to it, the popup keeps its size unless the module is taller. It grows out
//! of the tile that opened it, its content fading in as it reaches its size
//! (the shell draws it, on its frames: [`Live`]). One is open at a time; a
//! click beside it closes the control center, which opens again with its
//! grid, as macOS'. A module is macOS 26's: its title, and the switch of
//! its radio at the end of the title's row; the sound's slider below the
//! title; then its sections, each under a line and a heading, a row for each
//! device or network – its symbol on a disc, the accent's while it is the one
//! that plays, records or is connected, its name, what goes on at the end.
//! The row under the pointer is lit, as a menu's, if a press does something.

use std::cell::Cell;
use std::fmt;

use beize_ui::menu::fitted;
use beize_ui::tokens::{self, ON_ACCENT, Palette};
use beize_ui::{
    Appearance, Color, Density, Family, Glass, GlassShape, Rect, Scene, Shadow, Strip, Style, Text,
};

use crate::bluetooth::{self, Power};
use crate::media;
use crate::sound;
use crate::wifi;
use beize_devices::{self as devices, Chain, Stage};
use beize_systemd::mpris::Press;
use beize_systemd::network::{Kind, Status};

/// A cell of the grid.
const CELL: f32 = 19.0 * tokens::GRID;
/// Between tiles, and below the menu bar.
const GAP: f32 = tokens::INSET;
/// A capsule's round button – its margin to the tile's edge the same all
/// round – and its symbol.
const BUTTON: f32 = 11.0 * tokens::GRID;
const SYMBOL: u32 = 5 * tokens::GRID as u32;
/// The media player's square, an app's symbol or empty, as large as in
/// the dock.
const ARTWORK: f32 = 14.0 * tokens::GRID;
/// A circle's symbol, larger: it fills its tile alone.
const TOGGLE_SYMBOL: u32 = 7 * tokens::GRID as u32;
/// Between a title and the line below it.
const LINE_GAP: f32 = 2.0;
/// A slider's bar, and the knob along it: its reach, and the capsule it
/// shows as (macOS 26's sound module).
const TRACK: f32 = 2.0 * tokens::GRID;
const KNOB: f32 = 5.0 * tokens::GRID;
const KNOB_WIDTH: f32 = 8.0 * tokens::GRID;
/// The capsule with a dragged slider's value, above its knob.
const BUBBLE: f32 = 6.0 * tokens::GRID;
/// The shadow below the knob and the value's capsule, two as Apple's
/// lifted controls have (macOS 26's knobs): a close one that sets the edge
/// on the glass, and a wide faint one that lifts it (offset, sigma,
/// black's alpha; the owner, 12.12.: "leicht, mit Stil").
const LIFTED: [(f32, f32, u8); 2] = [(0.5, 0.75, 0x1a), (3.0, 6.0, 0x14)];

/// `LIFTED` below `r`, a capsule, faded as its caster's `alpha` (0xff whole).
fn lifted(scene: &mut Scene, r: Rect, alpha: u8) {
    for (offset, sigma, a) in LIFTED {
        let black = Color {
            r: 0,
            g: 0,
            b: 0,
            a: (u16::from(a) * u16::from(alpha) / 0xff) as u8,
        };
        scene.shadow(r, r.h / 2.0, offset, sigma, black);
    }
}
/// The sound tile's margin at its sides – the capsules' buttons' – and the
/// button for the outputs at its end, smaller than a capsule's: it shares
/// the tile with the title (macOS 26's).
///
/// The margin is Apple's, measured on `macos26-kontrollzentrum.jpg` (the
/// title and the small symbol 32 of the tile's 590 pixels from its edge:
/// 18.4 of our 340), on the half grid; 16 had them too near the edge (the
/// owner, 12.12.).
const SIDE: f32 = 4.5 * tokens::GRID;
const OUTPUTS: f32 = 8.0 * tokens::GRID;

/// A module's rows (macOS 26's, on Beize's grid): the title's, a slider's,
/// a heading's, a device's or network's, a line of text's, and the line
/// between sections with the room around it.
const HEADER: f32 = 11.0 * tokens::GRID;
const SLIDER_ROW: f32 = 10.0 * tokens::GRID;
const HEADING: f32 = 7.0 * tokens::GRID;
const ITEM: f32 = 10.0 * tokens::GRID;
const TEXT_ROW: f32 = 7.0 * tokens::GRID;
const DIVIDER: f32 = 3.0 * tokens::GRID;
/// Below the last row, as far as a lit row's edge from the module's.
const BOTTOM: f32 = tokens::INSET;
/// A device's disc and its symbol.
const DISC: f32 = 7.0 * tokens::GRID;
const DISC_SYMBOL: u32 = 4 * tokens::GRID as u32;
/// Where text and discs begin in a module: a lit row's margin (concentric
/// to the module's corners, ADR 0033 §3) plus its padding – free text at
/// 20, as everywhere.
const TEXT: f32 = tokens::INSET + tokens::CAPSULE_PADDING;
/// The switch in the title's row: its track and knob (macOS' proportions).
const SWITCH_WIDTH: f32 = 9.0 * tokens::GRID;
const SWITCH_HEIGHT: f32 = 5.0 * tokens::GRID;
const SWITCH_KNOB: f32 = 4.0 * tokens::GRID;

/// A row of a module's list: a heading, something a press acts on – a
/// device, a network, an output – or a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// What a press acts on: a device's or a network's path, an output's
    /// or input's place (`sound_rows`).
    pub target: Option<String>,
    pub label: String,
    /// Its symbol (Phosphor), on a disc – the accent's while `on`
    /// (connected, playing, recording).
    pub symbol: Option<&'static str>,
    pub on: bool,
    /// At the row's end: what goes on, or the battery.
    pub state: Option<String>,
    pub heading: bool,
}

pub fn heading(label: &str) -> Row {
    Row {
        target: None,
        label: label.to_owned(),
        symbol: None,
        on: false,
        state: None,
        heading: true,
    }
}

pub fn line(label: &str) -> Row {
    Row {
        heading: false,
        ..heading(label)
    }
}

/// The rows of the sound's module: the outputs, then the inputs, each
/// under its heading, the one that plays or records on the accent. A row's
/// target says which: `output <i>` or `input <i>` of `now`.
pub fn sound_rows(now: &sound::Now) -> Vec<Row> {
    let mut rows = Vec::new();
    let lists = [
        ("Output", "output", &now.outputs, now.chosen, false),
        ("Input", "input", &now.inputs, now.input, true),
    ];
    for (title, kind, list, chosen, input) in lists {
        if list.is_empty() {
            continue;
        }
        rows.push(heading(title));
        rows.extend(list.iter().enumerate().map(|(i, o)| Row {
            target: Some(format!("{kind} {i}")),
            label: o.label.clone(),
            symbol: Some(o.symbol(input)),
            on: chosen == Some(i),
            state: None,
            heading: false,
        }));
    }
    rows
}

/// The cable's section of the network's module: whether the computer is
/// online by it.
pub fn cable(network: Status) -> [Row; 2] {
    let wired = network.connected && network.kind == Some(Kind::Ethernet);
    [
        heading("Ethernet"),
        Row {
            symbol: Some("network"),
            on: wired,
            state: Some(if wired { "Connected" } else { "Not Connected" }.to_owned()),
            ..line("Ethernet")
        },
    ]
}

/// The tiles there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tile {
    Network,
    Media,
    Bluetooth,
    Appearance,
    /// Do Not Disturb (ADR 0040).
    Quiet,
    /// The brightness' row.
    Brightness,
    /// The volume's row.
    Sound,
    /// The open module, over the grid.
    Module,
}

/// A module the control center opens over its grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Module {
    /// The sound's outputs and inputs, from the volume's button.
    Outputs,
    /// Bluetooth's devices, from its tile.
    Devices,
    /// The network's: Wi-Fi's networks and the cable, from its tile.
    Networks,
}

impl Module {
    /// The tile it grows out of.
    fn tile(self) -> Tile {
        match self {
            Module::Outputs => Tile::Sound,
            Module::Devices => Tile::Bluetooth,
            Module::Networks => Tile::Network,
        }
    }
}

/// A module as it shows: which, its title, its rows, and its switch –
/// on or off – if it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub which: Module,
    pub title: &'static str,
    pub rows: Vec<Row>,
    pub switch: Option<bool>,
}

/// What a module's row is, for its height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowKind {
    Heading,
    Item,
    Text,
}

fn kind_of(row: &Row) -> RowKind {
    if row.heading {
        RowKind::Heading
    } else if row.symbol.is_some() {
        RowKind::Item
    } else {
        RowKind::Text
    }
}

/// Where a module's parts lie: the title's row, the slider's, each row's
/// rectangle and the lines between sections (their y).
#[derive(Debug, PartialEq)]
struct Layout {
    header: Rect,
    slider: Option<Rect>,
    rows: Vec<Rect>,
    dividers: Vec<f32>,
    height: f32,
}

/// A module's layout in `r` (its height is what it needs): below the
/// title – and the slider, for the sound's –, a line before the first row
/// and before every later heading.
fn layout(r: Rect, which: Module, rows: &[Row]) -> Layout {
    let header = Rect { h: HEADER, ..r };
    let mut y = r.y + HEADER;
    let slider = (which == Module::Outputs).then(|| {
        let row = Rect {
            y,
            h: SLIDER_ROW,
            ..r
        };
        y += SLIDER_ROW;
        row
    });
    let mut rects = Vec::new();
    let mut dividers = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let kind = kind_of(row);
        if i == 0 || kind == RowKind::Heading {
            dividers.push(y + DIVIDER / 2.0);
            y += DIVIDER;
        }
        let h = match kind {
            RowKind::Heading => HEADING,
            RowKind::Item => ITEM,
            RowKind::Text => TEXT_ROW,
        };
        rects.push(Rect { y, h, ..r });
        y += h;
    }
    Layout {
        header,
        slider,
        rows: rects,
        dividers,
        height: y + BOTTOM - r.y,
    }
}

/// The switch's rectangle in a module's title row: at its end, where text
/// would end.
fn switch_rect(header: Rect) -> Rect {
    Rect {
        x: header.x + header.w - TEXT - SWITCH_WIDTH,
        y: (header.y + (header.h - SWITCH_HEIGHT) / 2.0).round(),
        w: SWITCH_WIDTH,
        h: SWITCH_HEIGHT,
    }
}

/// A lit row: inside the module by its corners' margin, an element's
/// corners – concentric to the module's (ADR 0033 §3).
fn lit(row: Rect) -> Rect {
    Rect {
        x: row.x + tokens::INSET,
        w: row.w - 2.0 * tokens::INSET,
        ..row
    }
}

/// The layout's rows.
const ROWS: u32 = 5;

/// Where each tile lies in the owner's layout: column, row, width, height
/// in cells. The control center is as wide as the columns used, right under
/// its button.
const LAYOUT: [(Tile, u32, u32, u32, u32); 7] = [
    (Tile::Network, 0, 0, 2, 1),
    (Tile::Media, 2, 0, 2, 2),
    (Tile::Bluetooth, 0, 1, 2, 1),
    (Tile::Appearance, 0, 2, 1, 1),
    (Tile::Quiet, 1, 2, 1, 1),
    (Tile::Brightness, 0, 3, 4, 1),
    (Tile::Sound, 0, 4, 4, 1),
];

/// The level shown a moment when it changes with the control center closed
/// – the keys, the AirPods' own buttons –, as macOS 26 shows it at the top
/// right below the menu bar, where the control center opens (`D:\beize-ref\
/// soundadjust.jpg`): the control center's slider tile itself, its title
/// the device's name, a speaker at each end as Apple's, no number. The
/// knob shows only while the pointer is over it (the owner, 12.12.: for
/// this display alone), which then sets the level as the control center's
/// slider does, the number above the knob while dragged.
///
/// Apple's, measured (283 by 61, the row's centre at 66 % of the height),
/// is the tile's shape: 340 by 76, the row at 63 %; Apple's title scaled
/// to the width is the tiles' 15 pt. One tile, one radius, one layout.
///
/// Its own, as Apple's: under the volume's bar a dot for each step of the
/// keys. They are the keys' steps: a key goes to the nearest sixteenth and
/// one further (`sound::Sound::key`), from 76 % down to 69 %, so after a
/// key the fill ends on a dot, and the dots left say how many presses
/// remain. The brightness has no steps: no dots.
pub struct Hud;

/// The keys' steps (`sound`): a dot at each, none and all included.
const HUD_STEPS: u32 = 16;

impl Hud {
    /// Its window: the tile, the gap above it.
    pub fn size() -> (u32, u32) {
        let r = Hud::tile();
        (r.w as u32, (r.y + r.h) as u32)
    }

    /// Its tile, as wide as the control center, one cell high; it also
    /// takes the pointer.
    pub fn tile() -> Rect {
        Rect {
            x: 0.0,
            y: GAP,
            w: 4.0 * CELL + 3.0 * GAP,
            h: CELL,
        }
    }

    /// The level a press or drag at `x` sets.
    pub fn level_at(x: f64) -> f32 {
        Slider::of(Level::Brightness, Hud::tile()).level_at(x as f32)
    }

    /// Its glass; the compositor fades it with the tile (`fades`).
    pub fn glass() -> Glass {
        Glass {
            shapes: vec![GlassShape::new(Hud::tile(), tokens::RADIUS_SURFACE, true)],
            density: Density::Dense,
            shadow: Shadow::Resting,
            smoke: None,
        }
    }

    /// The device `name` – the volume's, else the screen's brightness –
    /// at `value`, 0 to 1, muted or not; its knob `knob` shown and the
    /// number above it `bubble`.
    pub fn draw(
        text: &mut Text,
        (level, name): (Level, &str),
        (value, muted): (f32, bool),
        (knob, bubble): (f32, f32),
        appearance: Appearance,
    ) -> Scene {
        let p = tokens::palette(appearance);
        let (w, h) = Hud::size();
        let mut scene = Scene::new();
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w: w as f32,
            h: h as f32,
        });
        let r = Hud::tile();
        let name = fitted(
            text,
            name,
            &style(tokens::TEXT, tokens::SEMIBOLD, p.ink),
            r.w - 2.0 * SIDE,
        );
        let after = title(&mut scene, text, r, &name, &p);
        let (symbols, fill) = match level {
            Level::Volume if muted => (["speaker-slash", "speaker-high"], p.ink_secondary),
            Level::Volume => (["speaker-none", "speaker-high"], p.accent),
            Level::Brightness => (["sun-dim", "sun"], p.accent),
        };
        let s = Slider::of(Level::Brightness, r);
        // Where the fill ends at each step: the centre of its round end.
        if level == Level::Volume {
            let first = s.track.x - KNOB_WIDTH / 2.0 + TRACK / 2.0;
            let reach = s.track.w + KNOB_WIDTH - TRACK;
            // 9 below the bar's edge to their centre: a little air above
            // them, larger as they are (the owner, 12.12.).
            let y = s.track.y + TRACK + 9.0;
            for i in 0..=HUD_STEPS {
                let x = first + reach * i as f32 / HUD_STEPS as f32;
                scene.circle([x, y], 1.25, fade(p.ink_secondary, 0.6));
            }
        }
        slider(
            &mut scene,
            text,
            s,
            symbols,
            (value, fill, Some(bubble)),
            (&p, fade(ON_ACCENT, knob), after),
        );
        scene
    }
}

/// What a slider sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Brightness,
    Volume,
}

impl Level {
    fn tile(self) -> Tile {
        match self {
            Level::Brightness => Tile::Brightness,
            Level::Volume => Tile::Sound,
        }
    }
}

/// What a press in the control center does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Switch to the other appearance.
    Appearance(Appearance),
    /// Do Not Disturb on, or off.
    Quiet(bool),
    /// Mute the output, or no more.
    Mute(bool),
    /// Set the level of this slider, 0 to 1; a drag follows (`level_at`).
    Slide(Level, f32),
    /// Press a button of the media player.
    Media(Press),
    /// Open the outputs' module.
    Outputs,
    /// Switch Bluetooth on or off.
    BluetoothPower,
    /// Open Bluetooth's devices.
    Devices,
    /// Switch Wi-Fi on or off.
    WifiPower,
    /// Open the network's module.
    Networks,
    /// A press on this row of the open module.
    Row(usize),
    /// A press on a tile greyed for a service that does not answer: the
    /// services are asked at once.
    AskAgain,
}

/// What changes from frame to frame and is no model's: the module's row
/// under the pointer, the slider being dragged, how far the module has
/// grown out of its tile, 0 to 1, and the slider whose value shows above
/// its knob, with how far it has faded in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Live {
    pub hover: Option<usize>,
    pub drag: Option<Level>,
    pub grown: f32,
    pub bubble: Option<(Level, f32)>,
    /// The tile whose line scrolls, and for how many seconds it has.
    pub scroll: Option<(Tile, f32)>,
}

impl Default for Live {
    fn default() -> Live {
        Live {
            hover: None,
            drag: None,
            grown: 1.0,
            bubble: None,
            scroll: None,
        }
    }
}

/// Where a slider's parts lie in its tile, below its title: the centres of
/// the symbols at its ends – the volume's small speaker mutes, as far as a
/// button's reach around it –, the track (the knob's centre runs along it)
/// and, of the volume, the outputs' button.
struct Slider {
    little: [f32; 2],
    much: [f32; 2],
    track: Rect,
    outputs: Option<[f32; 2]>,
}

impl Slider {
    fn of(level: Level, r: Rect) -> Slider {
        let y = r.y + r.h - tokens::INSET - OUTPUTS / 2.0;
        let half = SYMBOL as f32 / 2.0;
        let little = [r.x + SIDE + half, y];
        let side = r.x + r.w - SIDE;
        let (outputs, right) = match level {
            Level::Volume => (
                Some([side - OUTPUTS / 2.0, y]),
                side - OUTPUTS - tokens::INSET,
            ),
            Level::Brightness => (None, side),
        };
        Slider::between(little, [right - half, y], outputs)
    }

    /// The sound's slider in its module's row: from where text begins to
    /// where it ends, no button after it.
    fn in_module(row: Rect) -> Slider {
        let y = row.y + row.h / 2.0;
        let half = SYMBOL as f32 / 2.0;
        Slider::between(
            [row.x + TEXT + half, y],
            [row.x + row.w - TEXT - half, y],
            None,
        )
    }

    fn between(little: [f32; 2], much: [f32; 2], outputs: Option<[f32; 2]>) -> Slider {
        let half = SYMBOL as f32 / 2.0;
        let start = little[0] + half + tokens::INSET + KNOB_WIDTH / 2.0;
        let end = much[0] - half - tokens::INSET - KNOB_WIDTH / 2.0;
        Slider {
            little,
            much,
            track: Rect {
                x: start,
                y: (little[1] - TRACK / 2.0).round(),
                w: end - start,
                h: TRACK,
            },
            outputs,
        }
    }

    /// The level at `x`, held to the track's ends.
    fn level_at(&self, x: f32) -> f32 {
        ((x - self.track.x) / self.track.w).clamp(0.0, 1.0)
    }
}

/// Whether `(x, y)` is within `size`'s circle around `centre`.
fn within(centre: [f32; 2], size: f32, (x, y): (f32, f32)) -> bool {
    let (dx, dy) = (x - centre[0], y - centre[1]);
    dx * dx + dy * dy <= (size / 2.0) * (size / 2.0)
}

fn inside(r: Rect, (x, y): (f32, f32)) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// What the tiles show and a press depends on, as it is now.
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub network: Status,
    /// The devices' chains (`devices`).
    pub chain: &'a Chain,
    pub failing: Failing,
    pub sound: Option<&'a sound::Now>,
    pub bluetooth: &'a bluetooth::Now,
    pub wifi: &'a wifi::Now,
    pub media: Option<&'a media::Now>,
    /// The screen's brightness, 0 to 1.
    pub brightness: Option<f32>,
    /// Do Not Disturb is on.
    pub quiet: bool,
}

/// The services that do not answer (`beize_varlink::retry`'s failing).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Failing {
    pub devices: bool,
    pub sound: bool,
    pub bluetooth: bool,
    pub network: bool,
    pub wifi: bool,
}

impl fmt::Display for Failing {
    /// For the journal and the tests: `sound, network`, or `none`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = [
            (self.devices, "devices"),
            (self.sound, "sound"),
            (self.bluetooth, "bluetooth"),
            (self.network, "network"),
            (self.wifi, "wifi"),
        ];
        let failing: Vec<&str> = names.iter().filter(|(f, _)| *f).map(|(_, n)| *n).collect();
        if failing.is_empty() {
            return f.write_str("none");
        }
        f.write_str(&failing.join(", "))
    }
}

/// What a greyed tile's line says of a service that does not answer: its
/// title names the service ("Wi-Fi", "Not Connected" in macOS' way); the
/// device service, another one, by its name.
const SOUND_FAILS: &str = "Server Not Responding";
const BLUETOOTH_FAILS: &str = "Service Not Responding";
const NETWORK_FAILS: &str = "Service Not Responding";
const WIFI_FAILS: &str = "Service Not Responding";
const DEVICES_FAIL: &str = "Device Service Not Responding";

/// A line too long scrolls this fast, in points a second, with this gap
/// before it starts over, faded over this much at the edges (macOS' Now
/// Playing title, by eye).
const SCROLL_SPEED: f32 = 30.0;
const SCROLL_GAP: f32 = 4.0 * tokens::GRID;
const SCROLL_FADE: f32 = 2.0 * tokens::GRID;

/// Whether the volume's slider shows: the sound server answered with an
/// output, and the sound card is up – or the device service, failing,
/// cannot say.
fn volume_shows(chain: &Chain, sound: Option<&sound::Now>, failing: Failing) -> bool {
    sound.is_some() && (chain.stage(devices::Kind::Sound) == Some(Stage::Up) || failing.devices)
}

/// Whether Bluetooth's tile can be used: BlueZ has the adapter, and the
/// adapter is up – or the device service cannot say.
fn bluetooth_usable(chain: &Chain, bluetooth: &bluetooth::Now, failing: Failing) -> bool {
    bluetooth.power != Power::Unavailable
        && (chain.stage(devices::Kind::Bluetooth) == Some(Stage::Up) || failing.devices)
}

/// Why a tile of hardware cannot be used: where the hardware's chain
/// breaks, then its service (`fails`, saying so as `says`), then the
/// device service, else not available – no such hardware, or its service
/// has not taken it.
fn why_not(
    kind: devices::Kind,
    chain: &Chain,
    (fails, says): (bool, &'static str),
    failing: Failing,
) -> &'static str {
    match chain.stage(kind) {
        Some(stage) if stage != Stage::Up => stage.words(),
        _ if fails => says,
        _ if failing.devices => DEVICES_FAIL,
        _ => "Not Available",
    }
}

/// The network tile greyed, its symbol, title and line: networkd does not
/// answer, or the Wi-Fi service while no cable is online.
fn network_fails(
    network: Status,
    failing: Failing,
) -> Option<(&'static str, &'static str, &'static str)> {
    let wired = network.connected && network.kind == Some(Kind::Ethernet);
    if failing.network {
        Some(("globe-simple-x", "Network", NETWORK_FAILS))
    } else if failing.wifi && !wired {
        Some(("wifi-slash", "Wi-Fi", WIFI_FAILS))
    } else {
        None
    }
}

/// The centres of the media player's buttons – the song before, play or
/// pause, the next –, along the tile's bottom.
fn media_buttons(r: Rect) -> [[f32; 2]; 3] {
    let y = r.y + r.h - tokens::INSET - OUTPUTS / 2.0;
    let middle = r.x + r.w / 2.0;
    let apart = OUTPUTS + tokens::INSET;
    [[middle - apart, y], [middle, y], [middle + apart, y]]
}

pub struct ControlCenter {
    /// Each tile there is, with its rectangle in the popup and its corners;
    /// while a module is open, only the module.
    tiles: Vec<(Tile, Rect, f32)>,
    /// The module open, and the rectangle and corners of the tile it grows
    /// out of.
    module: Option<(Opened, Rect, f32)>,
    /// With a module open, the grid's tiles below it: drawn while it grows
    /// and goes back, faded (`grid_shows`).
    grid: Vec<(Tile, Rect, f32)>,
    size: (u32, u32),
    /// The last `draw` scrolled a line: the next frame moves it on.
    scrolls: Cell<bool>,
}

/// How much of the grid shows below a module grown so far, 0 to 1: gone
/// by the time it is half grown, where its content begins to show; going
/// back, the grid comes in over the second half of its shrinking, the
/// tile's own content in the place the module shrinks to – no tile is
/// empty for a moment (0.5.139), as macOS 26's control center.
fn grid_shows(grown: f32) -> f32 {
    ((0.5 - grown) * 2.0).clamp(0.0, 1.0)
}

impl ControlCenter {
    /// The tiles – the brightness' if the screen's can be set –, or the
    /// module `opened` over them.
    pub fn new(opened: Option<&Opened>, brightness: bool) -> ControlCenter {
        let shown: Vec<_> = LAYOUT
            .into_iter()
            .filter(|t| t.0 != Tile::Brightness || brightness)
            .collect();
        // Without it, its row closes up.
        let used = |row: u32| shown.iter().any(|t| t.2 == row);
        let row_of = |row: u32| (0..row).filter(|&r| used(r)).count() as f32;
        let rows = (0..ROWS).filter(|&r| used(r)).count() as f32;
        // As wide as the columns used, so it lies under its button.
        let columns = shown.iter().map(|t| t.1 + t.3).max().unwrap_or(1) as f32;
        let mut tiles: Vec<(Tile, Rect, f32)> = shown
            .iter()
            .map(|&(tile, col, row, w, h)| {
                let rect = Rect {
                    x: col as f32 * (CELL + GAP),
                    y: GAP + row_of(row) * (CELL + GAP),
                    w: w as f32 * CELL + (w - 1) as f32 * GAP,
                    h: h as f32 * CELL + (h - 1) as f32 * GAP,
                };
                // A row of one cell is round at its ends; a larger tile and
                // a slider's row – its title above it – have a surface's
                // corners, concentric to the slider's button (macOS 26).
                let radius = if h == 1 && w < 4 {
                    rect.h / 2.0
                } else {
                    tokens::RADIUS_SURFACE
                };
                (tile, rect, radius)
            })
            .collect();
        let width = columns * (CELL + GAP) - GAP;
        let mut height = GAP + rows * (CELL + GAP) - GAP;
        // The module in the grid's place, a surface's corners; taller than
        // the grid, the popup grows.
        let mut module = None;
        let mut grid = Vec::new();
        if let Some(opened) = opened {
            let full = Rect {
                x: 0.0,
                y: GAP,
                w: width,
                h: 0.0,
            };
            let rect = Rect {
                h: layout(full, opened.which, &opened.rows).height,
                ..full
            };
            height = height.max(GAP + rect.h);
            let (from, radius) = tiles
                .iter()
                .find(|(t, ..)| *t == opened.which.tile())
                .map_or((rect, tokens::RADIUS_SURFACE), |&(_, r, radius)| {
                    (r, radius)
                });
            module = Some((opened.clone(), from, radius));
            grid = std::mem::replace(
                &mut tiles,
                vec![(Tile::Module, rect, tokens::RADIUS_SURFACE)],
            );
        }
        ControlCenter {
            tiles,
            module,
            grid,
            size: (width as u32, height as u32),
            scrolls: Cell::new(false),
        }
    }

    /// Whether the last `draw` scrolled a line: frames go on.
    pub fn scrolls(&self) -> bool {
        self.scrolls.get()
    }

    /// The tile with a line under `at`, whose line may scroll.
    pub fn tile_at(&self, at: Option<(f64, f64)>) -> Option<Tile> {
        let at = at.map(|(x, y)| (x as f32, y as f32))?;
        self.tiles
            .iter()
            .find(|(tile, r, _)| {
                matches!(tile, Tile::Network | Tile::Bluetooth | Tile::Sound) && inside(*r, at)
            })
            .map(|&(tile, ..)| tile)
    }

    /// The module open, if any.
    pub fn module(&self) -> Option<Module> {
        self.module.as_ref().map(|(opened, ..)| opened.which)
    }

    /// The open module's rows.
    pub fn module_rows(&self) -> &[Row] {
        self.module
            .as_ref()
            .map_or(&[], |(opened, ..)| opened.rows.as_slice())
    }

    fn layout(&self) -> Option<(Layout, &Opened)> {
        let r = self.tile(Tile::Module)?;
        let (opened, ..) = self.module.as_ref()?;
        Some((layout(r, opened.which, &opened.rows), opened))
    }

    /// The centres of the open module's rows, in the popup: where to click,
    /// for the tests.
    pub fn rows(&self) -> Vec<(i32, i32)> {
        let Some((layout, _)) = self.layout() else {
            return Vec::new();
        };
        layout
            .rows
            .iter()
            .map(|r| ((r.x + r.w / 2.0) as i32, (r.y + r.h / 2.0) as i32))
            .collect()
    }

    /// The grid's buttons by name, with a point in the popup where a press
    /// is theirs: where to click, for the tests. A slider has its two ends,
    /// "volume 0" and "volume 100". None while a module lies over the grid.
    pub fn controls(&self) -> Vec<(&'static str, (i32, i32))> {
        let mut found = Vec::new();
        let mut add = |name, [x, y]: [f32; 2]| {
            found.push((name, (x.round() as i32, y.round() as i32)));
        };
        for &(tile, r, _) in &self.tiles {
            let middle = [r.x + r.w / 2.0, r.y + r.h / 2.0];
            let ends = |track: Rect| {
                let y = track.y + track.h / 2.0;
                ([track.x, y], [track.x + track.w, y])
            };
            match tile {
                Tile::Network => {
                    add("network", middle);
                    add("network button", capsule_button(r));
                }
                Tile::Bluetooth => {
                    add("bluetooth", middle);
                    add("bluetooth button", capsule_button(r));
                }
                Tile::Media => {
                    let [previous, play, next] = media_buttons(r);
                    add("previous", previous);
                    add("play", play);
                    add("next", next);
                }
                Tile::Appearance => add("appearance", middle),
                Tile::Quiet => add("quiet", middle),
                Tile::Brightness => {
                    let (none, all) = ends(Slider::of(Level::Brightness, r).track);
                    add("brightness 0", none);
                    add("brightness 100", all);
                }
                Tile::Sound => {
                    let slider = Slider::of(Level::Volume, r);
                    let (none, all) = ends(slider.track);
                    add("speaker", slider.little);
                    add("volume 0", none);
                    add("volume 100", all);
                    if let Some(outputs) = slider.outputs {
                        add("outputs", outputs);
                    }
                }
                Tile::Module => {}
            }
        }
        found
    }

    /// The open module's row under `at` that a press acts on.
    pub fn hovered(&self, at: Option<(f64, f64)>) -> Option<usize> {
        let at = at.map(|(x, y)| (x as f32, y as f32))?;
        let (layout, opened) = self.layout()?;
        layout
            .rows
            .iter()
            .zip(&opened.rows)
            .position(|(r, row)| row.target.is_some() && inside(lit(*r), at))
    }

    /// The popup's size: the grid, and the space above it below the bar.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Where it takes the pointer: its tiles. Beside them a click goes to
    /// what lies below, and closes it. A module takes it in its whole
    /// place while it grows (ADR 0032 §2: clicks hit the model).
    pub fn input(&self) -> Vec<Rect> {
        self.tiles.iter().map(|&(_, rect, _)| rect).collect()
    }

    /// A tile's rectangle and corners as drawn: the module's between its
    /// tile and its place, as far as it has `grown`.
    fn drawn(&self, tile: Tile, rect: Rect, radius: f32, grown: f32) -> (Rect, f32) {
        match (&self.module, tile) {
            (Some((_, from, from_radius)), Tile::Module) if grown < 1.0 => {
                let t = grown.clamp(0.0, 1.0);
                let mix = |a: f32, b: f32| a + (b - a) * t;
                let r = Rect {
                    x: mix(from.x, rect.x),
                    y: mix(from.y, rect.y),
                    w: mix(from.w, rect.w),
                    h: mix(from.h, rect.h),
                };
                (r, mix(*from_radius, radius).min(r.h / 2.0))
            }
            _ => (rect, radius),
        }
    }

    /// The tiles' glass: dense, each with a rim and the resting shadow; the
    /// module's as far as it has `grown`, the grid's below it faded
    /// (`grid_shows`) – but the tile it grows out of, which it covers.
    pub fn glass(&self, grown: f32) -> Glass {
        let mut shapes: Vec<GlassShape> = self
            .tiles
            .iter()
            .map(|&(tile, rect, radius)| {
                let (rect, radius) = self.drawn(tile, rect, radius, grown);
                GlassShape::new(rect, radius, true)
            })
            .collect();
        let shows = grid_shows(grown);
        if let Some((opened, ..)) = &self.module
            && shows > 0.0
        {
            shapes.extend(
                self.grid
                    .iter()
                    .filter(|(tile, ..)| *tile != opened.which.tile())
                    .map(|&(_, rect, radius)| GlassShape {
                        opacity: shows,
                        ..GlassShape::new(rect, radius, true)
                    }),
            );
        }
        Glass {
            shapes,
            density: Density::Dense,
            shadow: Shadow::Resting,
            smoke: Some((self.whole(grown), 0.0)),
        }
    }

    /// The tiles as one: what lies between and around them is blurred
    /// (`Glass::smoke`); from the grid's height to the module's as far as it
    /// has `grown`.
    fn whole(&self, grown: f32) -> Rect {
        let bottom = |tiles: &[(Tile, Rect, f32)]| {
            tiles.iter().map(|(_, r, _)| r.y + r.h).fold(GAP, f32::max)
        };
        let end = bottom(&self.tiles);
        let from = if self.module.is_some() {
            bottom(&self.grid)
        } else {
            end
        };
        Rect {
            x: 0.0,
            y: GAP,
            w: self.size.0 as f32,
            h: from + (end - from) * grown.clamp(0.0, 1.0) - GAP,
        }
    }

    fn tile(&self, which: Tile) -> Option<Rect> {
        self.tiles
            .iter()
            .find(|(t, ..)| *t == which)
            .map(|&(_, r, _)| r)
    }

    /// What a press at `(x, y)` does, on a desktop in `appearance`, with
    /// what is `shown`.
    pub fn press(
        &self,
        (x, y): (f64, f64),
        appearance: Appearance,
        Shown {
            network,
            chain,
            failing,
            sound,
            bluetooth,
            wifi,
            media,
            brightness,
            quiet,
        }: Shown<'_>,
    ) -> Option<Action> {
        let at = (x as f32, y as f32);
        let (tile, r, _) = *self.tiles.iter().find(|(_, r, _)| inside(*r, at))?;
        match tile {
            Tile::Quiet => Some(Action::Quiet(!quiet)),
            Tile::Appearance => Some(Action::Appearance(match appearance {
                Appearance::Light => Appearance::Dark,
                Appearance::Dark => Appearance::Light,
            })),
            Tile::Sound if !volume_shows(chain, sound, failing) => Some(Action::AskAgain),
            Tile::Sound => {
                let sound = sound?;
                let slider = Slider::of(Level::Volume, r);
                if within(slider.little, OUTPUTS, at) {
                    Some(Action::Mute(!sound.muted))
                } else if slider.outputs.is_some_and(|o| within(o, OUTPUTS, at)) {
                    Some(Action::Outputs)
                } else {
                    slide(Level::Volume, &slider, at)
                }
            }
            Tile::Brightness => {
                brightness?;
                slide(Level::Brightness, &Slider::of(Level::Brightness, r), at)
            }
            Tile::Media => {
                let media = media?;
                let buttons = [
                    (Press::Previous, media.can_previous),
                    (Press::PlayPause, media.can_play_pause),
                    (Press::Next, media.can_next),
                ];
                buttons
                    .into_iter()
                    .zip(media_buttons(r))
                    .find(|&((_, can), centre)| can && within(centre, OUTPUTS, at))
                    .map(|((press, _), _)| Action::Media(press))
            }
            Tile::Module => {
                let (layout, opened) = self.layout()?;
                // The switch, with the title's row around it as its reach.
                if opened.switch.is_some() && inside(layout.header, at) {
                    let s = switch_rect(layout.header);
                    let reach = Rect {
                        x: s.x - tokens::INSET,
                        w: s.w + 2.0 * tokens::INSET,
                        ..layout.header
                    };
                    if inside(reach, at) {
                        return match opened.which {
                            Module::Devices => Some(Action::BluetoothPower),
                            Module::Networks => Some(Action::WifiPower),
                            Module::Outputs => None,
                        };
                    }
                }
                if let Some(row) = layout.slider.filter(|row| inside(*row, at)) {
                    let sound = sound?;
                    let slider = Slider::in_module(row);
                    return if within(slider.little, OUTPUTS, at) {
                        Some(Action::Mute(!sound.muted))
                    } else {
                        slide(Level::Volume, &slider, at)
                    };
                }
                layout
                    .rows
                    .iter()
                    .zip(&opened.rows)
                    .position(|(r, row)| row.target.is_some() && inside(*r, at))
                    .map(Action::Row)
            }
            // Greyed, there is nothing to switch or list: asked again.
            Tile::Bluetooth if !bluetooth_usable(chain, bluetooth, failing) => {
                Some(Action::AskAgain)
            }
            Tile::Bluetooth if within(capsule_button(r), BUTTON, at) => {
                Some(Action::BluetoothPower)
            }
            Tile::Bluetooth => Some(Action::Devices),
            Tile::Network if network_fails(network, failing).is_some() => Some(Action::AskAgain),
            // With a Wi-Fi device its button switches Wi-Fi; the rest – the
            // whole tile without one – opens the network's module.
            // Not while the Wi-Fi service does not answer: nothing to switch.
            Tile::Network
                if wifi.present && !failing.wifi && within(capsule_button(r), BUTTON, at) =>
            {
                Some(Action::WifiPower)
            }
            Tile::Network => Some(Action::Networks),
        }
    }

    /// The level a drag that began on a slider is at, at `x`: the volume's
    /// in the sound's module while it is open.
    pub fn level_at(&self, level: Level, x: f64) -> Option<f32> {
        if level == Level::Volume
            && let Some((layout, _)) = self.layout()
            && let Some(row) = layout.slider
        {
            return Some(Slider::in_module(row).level_at(x as f32));
        }
        let r = self.tile(level.tile())?;
        Some(Slider::of(level, r).level_at(x as f32))
    }

    /// The tiles' content for what is `Shown`, what is `Live` and the
    /// `appearance`; the rest is transparent, the glass below shows.
    pub fn draw(
        &self,
        text: &mut Text,
        Shown {
            network,
            chain,
            failing,
            sound,
            bluetooth,
            wifi,
            media,
            brightness,
            quiet,
        }: Shown<'_>,
        live: Live,
        appearance: Appearance,
    ) -> Scene {
        let p = tokens::palette(appearance);
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let mut scene = Scene::new();
        self.scrolls.set(false);
        let scroll = |tile: Tile| {
            let at = live.scroll.filter(|s| s.0 == tile).map(|s| s.1);
            (at, &self.scrolls)
        };
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        });
        let bubble = |level: Level| live.bubble.filter(|b| b.0 == level).map(|b| b.1);
        // With a module growing or going back, the grid below it, faded –
        // the module's own tile too: its content where the module shrinks
        // to (`grid_shows`). One multiplication a quad (`fade_since`).
        let shows = grid_shows(live.grown);
        let grid = self
            .grid
            .iter()
            .filter(|_| self.module.is_some() && shows > 0.0)
            .map(|&(tile, r, _)| (tile, r, shows));
        let drawn: Vec<(Tile, Rect, f32)> = self
            .tiles
            .iter()
            .map(|&(tile, r, _)| (tile, r, 1.0))
            .chain(grid)
            .collect();
        for (tile, r, shown) in drawn {
            let start = scene.len();
            match tile {
                Tile::Network => {
                    if let Some((symbol, title, why)) = network_fails(network, failing) {
                        let button = (p.fill_chosen, symbol, p.ink_secondary);
                        let line = (why, scroll(tile));
                        greyed(&mut scene, text, r, button, title, line, appearance);
                    } else {
                        let (button, title, state) = network_tile(network, wifi, appearance);
                        let line = Some((state.as_str(), scroll(tile)));
                        capsule(&mut scene, text, r, button, title, line, appearance);
                    }
                }
                Tile::Media => player(&mut scene, text, r, media, appearance),
                Tile::Brightness => {
                    if let Some(level) = brightness {
                        let s = Slider::of(Level::Brightness, r);
                        let after = title(&mut scene, text, r, "Display", &p);
                        slider(
                            &mut scene,
                            text,
                            s,
                            ["sun-dim", "sun"],
                            (level, p.accent, bubble(Level::Brightness)),
                            (&p, ON_ACCENT, after),
                        );
                    }
                }
                // The volume, once the sound server answered with an output.
                Tile::Sound if volume_shows(chain, sound, failing) => {
                    if let Some(sound) = sound {
                        let after = title(&mut scene, text, r, "Sound", &p);
                        volume(
                            &mut scene,
                            text,
                            Slider::of(Level::Volume, r),
                            sound,
                            bubble(Level::Volume),
                            (&p, ON_ACCENT, after),
                        );
                    }
                }
                // Bluetooth, once BlueZ has the adapter: on – the accent –
                // or off, slashed; the devices connected, or whether it is
                // on.
                Tile::Bluetooth if bluetooth_usable(chain, bluetooth, failing) => {
                    let on = bluetooth.power == Power::On;
                    let button = if on {
                        (p.accent, "bluetooth", ON_ACCENT)
                    } else {
                        (p.fill_chosen, "bluetooth-slash", p.ink)
                    };
                    let joined = bluetooth.connected.join(", ");
                    let state = match bluetooth.power {
                        Power::On if !joined.is_empty() => joined.as_str(),
                        Power::On => "On",
                        // rfkill's block, too: switched on again by the
                        // service that takes rfkill (ADR 0035 §2).
                        Power::Off | Power::Blocked | Power::Unavailable => "Off",
                    };
                    let line = Some((state, scroll(tile)));
                    capsule(&mut scene, text, r, button, "Bluetooth", line, appearance);
                }
                // Not usable: greyed, saying why (`why_not`), its symbol
                // crossed out, as the network's without a connection.
                Tile::Bluetooth | Tile::Sound => {
                    let (kind, title, broken, service) = if tile == Tile::Bluetooth {
                        let fails = (failing.bluetooth, BLUETOOTH_FAILS);
                        (devices::Kind::Bluetooth, "Bluetooth", "bluetooth-x", fails)
                    } else {
                        let fails = (failing.sound, SOUND_FAILS);
                        (devices::Kind::Sound, "Sound", "speaker-x", fails)
                    };
                    let state = why_not(kind, chain, service, failing);
                    let button = (p.fill_chosen, broken, p.ink_secondary);
                    let line = (state, scroll(tile));
                    greyed(&mut scene, text, r, button, title, line, appearance);
                }
                Tile::Module => {
                    if let Some((opened, ..)) = &self.module {
                        // Its content fades in over the second half of its
                        // growing, as it reaches its size.
                        let shown = ((live.grown - 0.5) * 2.0).clamp(0.0, 1.0);
                        if shown > 0.0 {
                            let p = faded(&p, shown);
                            let on_accent = fade(ON_ACCENT, shown);
                            module(&mut scene, text, (r, opened), sound, live, (&p, on_accent));
                        }
                    }
                }
                // On – the accent – when dark is on, as macOS' switch.
                Tile::Appearance => {
                    let dark = appearance == Appearance::Dark;
                    toggle(&mut scene, r, "circle-half-fill", dark, &p);
                }
                Tile::Quiet => toggle(&mut scene, r, "moon-fill", quiet, &p),
            }
            scene.fade_since(start, shown);
        }
        scene
    }
}

/// A round tile that is a switch: filled with the accent while it is `on`.
fn toggle(scene: &mut Scene, r: Rect, symbol: &str, on: bool, p: &tokens::Palette) {
    let centre = [r.x + r.w / 2.0, r.y + r.h / 2.0];
    if on {
        scene.circle(centre, r.w / 2.0, p.accent);
    }
    let half = TOGGLE_SYMBOL as f32 / 2.0;
    scene.symbol(
        symbol,
        (centre[0] - half).round(),
        (centre[1] - half).round(),
        TOGGLE_SYMBOL,
        if on { ON_ACCENT } else { p.ink },
    );
}

/// `c` at `alpha` of its own alpha.
fn fade(c: Color, alpha: f32) -> Color {
    Color {
        a: (f32::from(c.a) * alpha).round() as u8,
        ..c
    }
}

/// The palette at `alpha`: a module's content as it fades in.
fn faded(p: &Palette, alpha: f32) -> Palette {
    Palette {
        ink: fade(p.ink, alpha),
        ink_secondary: fade(p.ink_secondary, alpha),
        ink_disabled: fade(p.ink_disabled, alpha),
        fill: fade(p.fill, alpha),
        fill_chosen: fade(p.fill_chosen, alpha),
        accent: fade(p.accent, alpha),
        waits: fade(p.waits, alpha),
        danger: fade(p.danger, alpha),
        line: fade(p.line, alpha),
        field: fade(p.field, alpha),
        field_rim: fade(p.field_rim, alpha),
    }
}

/// An open module's content in `r`: the title and the switch, the sound's
/// slider, the lines between sections and each row – lit under the
/// pointer if a press acts on it.
fn module(
    scene: &mut Scene,
    text: &mut Text,
    (r, opened): (Rect, &Opened),
    sound: Option<&sound::Now>,
    live: Live,
    (p, on_accent): (&Palette, Color),
) {
    let layout = layout(r, opened.which, &opened.rows);
    let header = layout.header;
    let title = text.layout(
        opened.title,
        &style(tokens::TEXT, tokens::SEMIBOLD, p.ink),
        None,
    );
    let middle = header.y + header.h / 2.0;
    scene.text(&title, r.x + TEXT, (middle - title.height() / 2.0).round());
    let after = r.x + TEXT + title.width();
    if let Some(on) = opened.switch {
        switch(scene, switch_rect(header), on, (p, on_accent));
    }
    if let (Some(row), Some(sound)) = (layout.slider, sound) {
        volume(
            scene,
            text,
            Slider::in_module(row),
            sound,
            // Faded with the module, as the rest of its content.
            live.bubble
                .filter(|b| b.0 == Level::Volume)
                .map(|b| b.1 * f32::from(on_accent.a) / 255.0),
            (p, on_accent, after),
        );
    }
    for y in &layout.dividers {
        scene.fill(
            Rect {
                x: r.x + TEXT,
                y: y.round(),
                w: r.w - 2.0 * TEXT,
                h: 1.0,
            },
            p.line,
        );
    }
    for (i, (rect, row)) in layout.rows.iter().zip(&opened.rows).enumerate() {
        if live.hover == Some(i) && row.target.is_some() {
            scene.rounded(lit(*rect), tokens::RADIUS_ELEMENT, p.fill);
        }
        module_row(scene, text, *rect, row, (p, on_accent));
    }
}

/// A module's row: a heading, a line, or a device with its disc, its name
/// – cut to fit – and at the end what goes on with it.
fn module_row(
    scene: &mut Scene,
    text: &mut Text,
    r: Rect,
    row: &Row,
    (p, on_accent): (&Palette, Color),
) {
    let middle = r.y + r.h / 2.0;
    let mut left = r.x + TEXT;
    let (size, weight, ink) = match kind_of(row) {
        RowKind::Heading => (tokens::TEXT_SMALL, tokens::SEMIBOLD, p.ink_secondary),
        RowKind::Text => (tokens::TEXT, tokens::REGULAR, p.ink_secondary),
        RowKind::Item => (tokens::TEXT, tokens::REGULAR, p.ink),
    };
    if let Some(symbol) = row.symbol {
        let centre = [left + DISC / 2.0, middle];
        let (disc, ink) = if row.on {
            (p.accent, on_accent)
        } else {
            (p.fill_chosen, p.ink)
        };
        scene.circle(centre, DISC / 2.0, disc);
        let half = DISC_SYMBOL as f32 / 2.0;
        scene.symbol(
            symbol,
            (centre[0] - half).round(),
            (centre[1] - half).round(),
            DISC_SYMBOL,
            ink,
        );
        left += DISC + tokens::INSET;
    }
    // The state first: the name gets the room left of it.
    let mut right = r.x + r.w - TEXT;
    if let Some(state) = &row.state {
        let state = text.layout(
            state,
            &style(tokens::TEXT_SMALL, tokens::REGULAR, p.ink_secondary),
            None,
        );
        right -= state.width();
        scene.text(
            &state,
            right.round(),
            (middle - state.height() / 2.0).round(),
        );
        right -= tokens::INSET;
    }
    let style = style(size, weight, ink);
    let label = fitted(text, &row.label, &style, right - left);
    let label = text.layout(&label, &style, None);
    scene.text(&label, left, (middle - label.height() / 2.0).round());
}

/// A switch, macOS' and Windows 11's: on, the accent with the knob at its
/// end; off, a neutral track with the knob at its start.
fn switch(scene: &mut Scene, r: Rect, on: bool, (p, on_accent): (&Palette, Color)) {
    let track = if on { p.accent } else { p.fill_chosen };
    scene.rounded(r, r.h / 2.0, track);
    let margin = (r.h - SWITCH_KNOB) / 2.0;
    let x = if on {
        r.x + r.w - margin - SWITCH_KNOB / 2.0
    } else {
        r.x + margin + SWITCH_KNOB / 2.0
    };
    let knob = Rect {
        x: x - SWITCH_KNOB / 2.0,
        y: r.y + margin,
        w: SWITCH_KNOB,
        h: SWITCH_KNOB,
    };
    scene.rounded(knob, SWITCH_KNOB / 2.0, on_accent);
    // Its edge, as the slider's capsule: white on a light track stays seen.
    scene.ring(knob, SWITCH_KNOB / 2.0, 1.0, p.line);
}

/// The network tile. With a Wi-Fi device it is Wi-Fi's, as macOS' and
/// Windows 11's: its button the switch – on, the accent with a white
/// symbol by the joined network's signal; off, slashed –, below its title
/// the network joined, or, when Wi-Fi has none, how the computer is online
/// (the cable). Without one, it says how the computer is online: by cable,
/// or not.
fn network_tile(
    network: Status,
    wifi: &wifi::Now,
    appearance: Appearance,
) -> ((Color, &'static str, Color), &'static str, String) {
    let p = tokens::palette(appearance);
    let wired = network.connected && network.kind == Some(Kind::Ethernet);
    if !wifi.present {
        let button = if network.connected {
            (p.accent, "globe-simple", ON_ACCENT)
        } else {
            (p.fill_chosen, "globe-simple-x", p.ink)
        };
        let title = match network.kind {
            Some(Kind::Ethernet) => "Ethernet",
            Some(Kind::WiFi) => "Wi-Fi",
            None => "Network",
        };
        let state = if network.connected {
            "Connected"
        } else {
            "Not Connected"
        };
        return (button, title, state.to_owned());
    }
    let off = (p.fill_chosen, "wifi-slash", p.ink);
    let elsewhere = if wired { "Ethernet" } else { "Not Connected" };
    match &wifi.connected {
        _ if !wifi.powered => (off, "Wi-Fi", if wired { elsewhere } else { "Off" }.into()),
        Some((name, signal)) => (
            (p.accent, wifi::symbol(*signal), ON_ACCENT),
            "Wi-Fi",
            name.clone(),
        ),
        None => (
            (p.accent, "wifi-high", ON_ACCENT),
            "Wi-Fi",
            elsewhere.into(),
        ),
    }
}

/// The centre of a capsule's button: at its start, its margin the same all
/// round.
fn capsule_button(r: Rect) -> [f32; 2] {
    let margin = ((r.h - BUTTON) / 2.0).round();
    [r.x + margin + BUTTON / 2.0, r.y + r.h / 2.0]
}

/// A round button: disc and symbol.
fn button(scene: &mut Scene, centre: [f32; 2], disc: Color, symbol: &str, color: Color) {
    scene.circle(centre, BUTTON / 2.0, disc);
    let half = SYMBOL as f32 / 2.0;
    scene.symbol(symbol, centre[0] - half, centre[1] - half, SYMBOL, color);
}

/// The volume's slider: the small speaker – slashed when muted –, the
/// loud one, the bar – grey when muted, as macOS'.
fn volume(
    scene: &mut Scene,
    text: &mut Text,
    s: Slider,
    sound: &sound::Now,
    bubble: Option<f32>,
    (p, knob, after): (&Palette, Color, f32),
) {
    let (speaker, fill) = if sound.muted {
        ("speaker-slash", p.ink_secondary)
    } else {
        ("speaker-none", p.accent)
    };
    slider(
        scene,
        text,
        s,
        [speaker, "speaker-high"],
        (sound.volume, fill, bubble),
        (p, knob, after),
    );
}

/// A slider's title, at the top of its tile.
/// Where it ends: a dragged slider's value keeps right of it.
fn title(scene: &mut Scene, text: &mut Text, r: Rect, title: &str, p: &Palette) -> f32 {
    let title = text.layout(title, &style(tokens::TEXT, tokens::SEMIBOLD, p.ink), None);
    scene.text(&title, r.x + SIDE, r.y + tokens::INSET);
    r.x + SIDE + title.width()
}

/// A press on a slider sets its level; on the symbol at its end nothing:
/// only a symbol, as macOS 26's.
fn slide(level: Level, slider: &Slider, at: (f32, f32)) -> Option<Action> {
    let symbol = within(slider.much, OUTPUTS, at);
    (!symbol).then(|| Action::Slide(level, slider.level_at(at.0)))
}

/// A slider: the symbols at its ends, the bar filled up to the level, the
/// knob over it as a capsule, white with a hairline, as macOS 26's sound
/// module – at rest too, so the level has a handle (the owner, 12.12.) –,
/// and the outputs' button if it has one. While dragged, the value shows
/// above the knob, `bubble` faded in, right of the title that ends at
/// `after` (`value_bubble`). The knob in `knob`: faded with a module.
fn slider(
    scene: &mut Scene,
    text: &mut Text,
    s: Slider,
    [little, much]: [&str; 2],
    (level, fill, bubble): (f32, Color, Option<f32>),
    (p, knob_color, after): (&Palette, Color, f32),
) {
    let half = SYMBOL as f32 / 2.0;
    for (symbol, at) in [(little, s.little), (much, s.much)] {
        let (x, y) = ((at[0] - half).round(), (at[1] - half).round());
        scene.symbol(symbol, x, y, SYMBOL, p.ink);
    }
    let t = s.track;
    let knob = t.x + level.clamp(0.0, 1.0) * t.w;
    let bar = Rect {
        x: t.x - KNOB_WIDTH / 2.0,
        w: t.w + KNOB_WIDTH,
        ..t
    };
    scene.rounded(bar, TRACK / 2.0, p.fill_chosen);
    // The fill over the whole bar: a dot at none, the bar at all.
    scene.rounded(
        Rect {
            w: TRACK + level.clamp(0.0, 1.0) * (bar.w - TRACK),
            ..bar
        },
        TRACK / 2.0,
        fill,
    );
    let capsule = Rect {
        x: (knob - KNOB_WIDTH / 2.0).round(),
        y: (t.y + TRACK / 2.0 - KNOB / 2.0).round(),
        w: KNOB_WIDTH,
        h: KNOB,
    };
    // Faded, its hairline with it; gone, nothing (the level display's
    // while the pointer is elsewhere).
    if knob_color.a > 0 {
        let line = Color {
            a: (u16::from(p.line.a) * u16::from(knob_color.a) / 0xff) as u8,
            ..p.line
        };
        lifted(scene, capsule, knob_color.a);
        scene.rounded(capsule, KNOB / 2.0, knob_color);
        scene.ring(capsule, KNOB / 2.0, 1.0, line);
    }
    if let Some(shown) = bubble.filter(|b| *b > 0.0) {
        value_bubble(scene, text, (capsule, after), level, shown, p);
    }
    if let Some(at) = s.outputs {
        scene.circle(at, OUTPUTS / 2.0, p.fill_chosen);
        let (x, y) = ((at[0] - half).round(), (at[1] - half).round());
        scene.symbol("caret-right", x, y, SYMBOL, p.ink);
    }
}

/// The value of a slider being dragged, 0 to 100, in a capsule above its
/// knob that goes along with it, as Windows 11's slider shows its value
/// over the thumb (macOS and GNOME show none; the owner, 12.12.). White
/// with a hairline as the knob, `shown` faded in.
fn value_bubble(
    scene: &mut Scene,
    text: &mut Text,
    (knob, after): (Rect, f32),
    level: f32,
    shown: f32,
    p: &Palette,
) {
    let fade = |c: Color| Color {
        a: (f32::from(c.a) * shown.clamp(0.0, 1.0)).round() as u8,
        ..c
    };
    // The number alone, no "%" (the owner, 12.12.).
    let percent = format!("{}", (level.clamp(0.0, 1.0) * 100.0).round());
    let ink = tokens::palette(Appearance::Light).ink;
    let label = text.layout(
        &percent,
        &style(tokens::TEXT_SMALL, tokens::MEDIUM, fade(ink)),
        None,
    );
    let h = BUBBLE;
    // As wide for every value with as many digits: it does not wobble.
    let digits = "0".repeat(percent.len());
    let widest = text.layout(
        &digits,
        &style(tokens::TEXT_SMALL, tokens::MEDIUM, ink),
        None,
    );
    let w = (widest.width().max(label.width()) + h).round();
    // Off the knob's centre near the start, not over the title.
    let x = (knob.x + knob.w / 2.0 - w / 2.0).max(after + tokens::GRID);
    let r = Rect {
        x: x.round(),
        y: knob.y - tokens::GRID - h,
        w,
        h,
    };
    lifted(scene, r, fade(ON_ACCENT).a);
    scene.rounded(r, h / 2.0, fade(ON_ACCENT));
    scene.ring(r, h / 2.0, 1.0, fade(p.line));
    scene.text(
        &label,
        (r.x + (w - label.width()) / 2.0).round(),
        (r.y + (h - label.height()) / 2.0).round(),
    );
}

/// The media player: the app's symbol, what plays, and the buttons.
fn player(
    scene: &mut Scene,
    text: &mut Text,
    r: Rect,
    media: Option<&media::Now>,
    appearance: Appearance,
) {
    let p = tokens::palette(appearance);
    let (title, artist, ink) = match media {
        Some(m) => (m.title.as_str(), m.artist.as_str(), p.ink),
        None => ("Not Playing", "", p.ink_secondary),
    };
    let (x, top) = (r.x + SIDE, r.y + SIDE);
    match media.and_then(|m| m.icon.as_ref()) {
        Some(icon) => scene.image(icon, x, top, ARTWORK as u32),
        None => {
            let square = Rect {
                x,
                y: top,
                w: ARTWORK,
                h: ARTWORK,
            };
            scene.rounded(square, ARTWORK / 4.0, p.fill_chosen);
        }
    }
    // The lines stand on the buttons: an artist moves the title up, a title
    // alone lies right above them.
    let room = r.w - 2.0 * SIDE;
    let mut y = media_buttons(r)[0][1] - SYMBOL as f32 / 2.0 - tokens::INSET / 2.0;
    let mut lines = Vec::new();
    for (line, style) in [
        (title, style(tokens::TEXT, tokens::SEMIBOLD, ink)),
        (
            artist,
            style(tokens::TEXT_SMALL, tokens::REGULAR, p.ink_secondary),
        ),
    ] {
        if line.is_empty() {
            continue;
        }
        let line = fitted(text, line, &style, room);
        lines.push(text.layout(&line, &style, None));
    }
    for line in lines.iter().rev() {
        y -= line.height();
        scene.text(line, x, y.round());
        y -= LINE_GAP;
    }
    let play = if media.is_some_and(|m| m.playing) {
        "pause-fill"
    } else {
        "play-fill"
    };
    let buttons = [
        ("skip-back-fill", media.is_some_and(|m| m.can_previous)),
        (play, media.is_some_and(|m| m.can_play_pause)),
        ("skip-forward-fill", media.is_some_and(|m| m.can_next)),
    ];
    let half = SYMBOL as f32 / 2.0;
    for ((symbol, can), at) in buttons.into_iter().zip(media_buttons(r)) {
        let ink = if can { p.ink } else { p.ink_disabled };
        let (x, y) = ((at[0] - half).round(), (at[1] - half).round());
        scene.symbol(symbol, x, y, SYMBOL, ink);
    }
}

/// A capsule's line and how it scrolls: for how many seconds it has, if
/// it does, and where the control center hears that it did.
type Line<'a> = (&'a str, (Option<f32>, &'a Cell<bool>));

/// A capsule that cannot be used: its title in the secondary ink too.
fn greyed(
    scene: &mut Scene,
    text: &mut Text,
    r: Rect,
    button: (Color, &str, Color),
    title: &str,
    line: Line<'_>,
    appearance: Appearance,
) {
    let ink = tokens::palette(appearance).ink_secondary;
    capsule_in(scene, text, r, button, (title, ink), Some(line), appearance);
}

/// A capsule's content: its round button – disc, symbol and the symbol's
/// colour – at its left end, the title beside it and the line below, or
/// the title alone in the middle.
fn capsule(
    scene: &mut Scene,
    text: &mut Text,
    r: Rect,
    button: (Color, &str, Color),
    title: &str,
    line: Option<Line<'_>>,
    appearance: Appearance,
) {
    let ink = tokens::palette(appearance).ink;
    capsule_in(scene, text, r, button, (title, ink), line, appearance);
}

/// `capsule`, its title in `ink`.
fn capsule_in(
    scene: &mut Scene,
    text: &mut Text,
    r: Rect,
    (disc, symbol, color): (Color, &str, Color),
    (title, ink): (&str, Color),
    line: Option<Line<'_>>,
    appearance: Appearance,
) {
    let p = tokens::palette(appearance);
    let margin = ((r.h - BUTTON) / 2.0).round();
    button(scene, capsule_button(r), disc, symbol, color);
    let x = r.x + margin + BUTTON + tokens::INSET;
    // Within the capsule, as far from its end as the button from its start.
    let room = r.x + r.w - margin - x;
    let title = text.layout(title, &style(tokens::TEXT, tokens::SEMIBOLD, ink), None);
    // Too long: cut with an ellipsis, or, while it scrolls, whole and
    // moved on (`scrolled`).
    let line = line.map(|(line, (scroll, scrolls))| {
        let style = style(tokens::TEXT_SMALL, tokens::REGULAR, p.ink_secondary);
        let whole = text.layout(line, &style, None);
        match scroll {
            _ if whole.width() <= room => (whole, None),
            Some(seconds) => {
                scrolls.set(true);
                let offset = scrolled(seconds, whole.width());
                (whole, Some(offset))
            }
            None => {
                let cut = fitted(text, line, &style, room);
                (text.layout(&cut, &style, None), None)
            }
        }
    });
    let block = title.height() + line.as_ref().map_or(0.0, |(l, _)| LINE_GAP + l.height());
    let y = (r.y + (r.h - block) / 2.0).round();
    scene.text(&title, x, y);
    if let Some((line, offset)) = &line {
        let y = (y + title.height() + LINE_GAP).round();
        match offset {
            None => scene.text(line, x, y),
            // The line and, after the gap, its start again, as it comes
            // round; the left edge fades once it has moved.
            Some(offset) => {
                let strip = Strip {
                    left: x,
                    right: x + room,
                    fade_left: offset.min(SCROLL_FADE),
                    fade_right: SCROLL_FADE,
                };
                let again = line.width() + SCROLL_GAP;
                scene.text_within(line, x - offset, y, strip);
                scene.text_within(line, x - offset + again, y, strip);
            }
        }
    }
}

/// How far a line `width` points long has scrolled after `seconds`: it
/// moves at `SCROLL_SPEED` and starts over after itself and the gap.
fn scrolled(seconds: f32, width: f32) -> f32 {
    (seconds.max(0.0) * SCROLL_SPEED) % (width + SCROLL_GAP)
}

fn style(size: f32, weight: f32, color: Color) -> Style {
    Style {
        family: Family::Sans,
        size,
        weight,
        color,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen that cannot be set has no row, not a grey one.
    #[test]
    fn the_brightness_has_a_row_only_if_it_can_be_set() {
        let with = ControlCenter::new(None, true);
        let without = ControlCenter::new(None, false);
        assert!(with.tile(Tile::Brightness).is_some());
        assert!(without.tile(Tile::Brightness).is_none());
        let row = (CELL + GAP) as u32;
        assert_eq!(with.size().1, without.size().1 + row);
        // The volume takes its place.
        assert_eq!(
            with.tile(Tile::Brightness).unwrap().y,
            without.tile(Tile::Sound).unwrap().y
        );
    }

    #[test]
    fn a_drag_goes_from_none_to_all() {
        let open = ControlCenter::new(None, true);
        for level in [Level::Brightness, Level::Volume] {
            let track = Slider::of(level, open.tile(level.tile()).unwrap()).track;
            for (x, to) in [
                (-100.0, 0.0),
                (track.x, 0.0),
                (track.x + track.w / 2.0, 0.5),
                (9999.0, 1.0),
            ] {
                let at = open.level_at(level, f64::from(x)).unwrap();
                assert!((at - to).abs() < 0.001, "{level:?} at {x}: {at}");
            }
        }
    }

    fn device(label: &str, on: bool) -> Row {
        Row {
            target: Some(label.to_owned()),
            symbol: Some("headphones"),
            on,
            ..line(label)
        }
    }

    fn bluetooth() -> Opened {
        Opened {
            which: Module::Devices,
            title: "Bluetooth",
            rows: vec![
                heading("My Devices"),
                device("AirPods", true),
                heading("Nearby Devices"),
                line("Searching…"),
            ],
            switch: Some(true),
        }
    }

    /// Its rows lie one below the other, a line before each section, and a
    /// press finds the row it was on – a device, not a heading – and the
    /// switch in the title's row.
    #[test]
    fn a_press_finds_the_row_and_the_switch() {
        let open = ControlCenter::new(Some(&bluetooth()), true);
        let rows = open.rows();
        assert_eq!(rows.len(), 4);
        assert!(rows.windows(2).all(|w| w[0].1 < w[1].1));
        let (layout, _) = open.layout().unwrap();
        assert_eq!(layout.dividers.len(), 2);
        let shown = |press| {
            open.press(
                press,
                Appearance::Light,
                Shown {
                    network: Status::default(),
                    chain: &Chain::default(),
                    failing: Failing::default(),
                    sound: None,
                    bluetooth: &bluetooth::Now {
                        power: Power::On,
                        connected: Vec::new(),
                        rows: Vec::new(),
                    },
                    wifi: &wifi::Now {
                        present: false,
                        powered: false,
                        connected: None,
                        rows: Vec::new(),
                    },
                    media: None,
                    brightness: None,
                    quiet: false,
                },
            )
        };
        let at = |(x, y): (i32, i32)| (f64::from(x), f64::from(y));
        assert_eq!(shown(at(rows[1])), Some(Action::Row(1)));
        assert_eq!(shown(at(rows[0])), None);
        assert_eq!(shown(at(rows[3])), None);
        let s = switch_rect(layout.header);
        let middle = (f64::from(s.x + s.w / 2.0), f64::from(s.y + s.h / 2.0));
        assert_eq!(shown(middle), Some(Action::BluetoothPower));
        assert_eq!(open.hovered(Some(at(rows[1]))), Some(1));
        assert_eq!(open.hovered(Some(at(rows[3]))), None);
        // Taller than the grid's free room or not, it fits in the popup.
        let module = open.tile(Tile::Module).unwrap();
        assert!(module.y + module.h <= open.size().1 as f32);
    }

    /// What the tests click by name is what a press there does: a button
    /// that moves takes its name with it.
    #[test]
    fn a_press_at_a_name_is_that_button() {
        let shown = Shown {
            network: Status::default(),
            chain: &Chain::default(),
            // The device service cannot say: every tile can be used.
            failing: Failing {
                devices: true,
                ..Failing::default()
            },
            sound: Some(&sound::Now {
                volume: 0.5,
                muted: false,
                outputs: Vec::new(),
                chosen: None,
                inputs: Vec::new(),
                input: None,
            }),
            bluetooth: &bluetooth::Now {
                power: Power::On,
                connected: Vec::new(),
                rows: Vec::new(),
            },
            wifi: &wifi::Now {
                present: true,
                powered: true,
                connected: None,
                rows: Vec::new(),
            },
            media: Some(&media::Now::with_every_button()),
            brightness: Some(0.5),
            quiet: false,
        };
        for brightness in [true, false] {
            let grid = ControlCenter::new(None, brightness);
            let controls = grid.controls();
            assert_eq!(controls.len(), if brightness { 15 } else { 13 });
            for (name, (x, y)) in controls {
                let at = (f64::from(x), f64::from(y));
                let does = grid.press(at, Appearance::Light, shown);
                let slid = |level, to: f32| matches!(does, Some(Action::Slide(l, at)) if l == level && (at - to).abs() < 0.01);
                let right = match name {
                    "network" => does == Some(Action::Networks),
                    "network button" => does == Some(Action::WifiPower),
                    "bluetooth" => does == Some(Action::Devices),
                    "bluetooth button" => does == Some(Action::BluetoothPower),
                    "previous" => does == Some(Action::Media(Press::Previous)),
                    "play" => does == Some(Action::Media(Press::PlayPause)),
                    "next" => does == Some(Action::Media(Press::Next)),
                    "appearance" => does == Some(Action::Appearance(Appearance::Dark)),
                    "quiet" => does == Some(Action::Quiet(true)),
                    "brightness 0" => slid(Level::Brightness, 0.0),
                    "brightness 100" => slid(Level::Brightness, 1.0),
                    "speaker" => does == Some(Action::Mute(true)),
                    "volume 0" => slid(Level::Volume, 0.0),
                    "volume 100" => slid(Level::Volume, 1.0),
                    "outputs" => does == Some(Action::Outputs),
                    _ => false,
                };
                assert!(right, "a press at {name} {at:?} does {does:?}");
            }
        }
        assert!(
            ControlCenter::new(Some(&bluetooth()), true)
                .controls()
                .is_empty()
        );
    }

    /// It grows out of its tile: there at first, in its place at the end.
    #[test]
    fn a_module_grows_out_of_its_tile() {
        let grid = ControlCenter::new(None, true);
        let open = ControlCenter::new(Some(&bluetooth()), true);
        let tile = grid.tile(Tile::Bluetooth).unwrap();
        let module = open.tile(Tile::Module).unwrap();
        let shape = |grown| open.glass(grown).shapes[0].rect;
        assert_eq!(shape(0.0), tile);
        assert_eq!(shape(1.0), module);
        let half = shape(0.5);
        assert!(half.h > tile.h && half.h < module.h);
    }

    /// The grid below a module fades, its glass with it: gone at half
    /// grown, back whole when the module is in its tile – the tile's glass
    /// left out, the module's covers it (0.5.139: an empty tile, then the
    /// grid in one frame).
    #[test]
    fn the_grid_fades_below_a_module() {
        let grid = ControlCenter::new(None, true);
        let open = ControlCenter::new(Some(&bluetooth()), true);
        let others = grid.tiles.len() - 1;
        let faded = |grown| {
            let shapes = open.glass(grown).shapes;
            assert_eq!(shapes[0].opacity, 1.0, "the module's own glass shows whole");
            shapes[1..].iter().map(|s| s.opacity).collect::<Vec<_>>()
        };
        assert!(faded(1.0).is_empty());
        assert!(faded(0.5).is_empty());
        assert_eq!(faded(0.25), vec![0.5; others]);
        assert_eq!(faded(0.0), vec![1.0; others]);
        // Back in its tile, the grid as the control center without a
        // module draws it: the same shapes.
        let back: Vec<Rect> = open.glass(0.0).shapes.iter().map(|s| s.rect).collect();
        for (_, rect, _) in &grid.tiles {
            assert!(back.contains(rect), "{rect:?} should be back");
        }
    }

    /// The sound's module: its slider sets the volume, its rows say which
    /// output and which input.
    #[test]
    fn the_sound_module_has_its_slider_and_both_lists() {
        let rows = vec![
            heading("Output"),
            device("output 0", true),
            heading("Input"),
            device("input 0", false),
        ];
        let opened = Opened {
            which: Module::Outputs,
            title: "Sound",
            rows,
            switch: None,
        };
        let open = ControlCenter::new(Some(&opened), true);
        let (layout, _) = open.layout().unwrap();
        let track = Slider::in_module(layout.slider.unwrap()).track;
        let middle = open
            .level_at(Level::Volume, f64::from(track.x + track.w / 2.0))
            .unwrap();
        assert!((middle - 0.5).abs() < 0.001);
        assert_eq!(layout.rows.len(), 4);
        assert!(layout.rows[0].y > layout.slider.unwrap().y);
    }

    /// Without a Wi-Fi device – or its service – the network tile still
    /// opens its module (on 0.5.137 it did nothing).
    #[test]
    fn the_network_tile_opens_without_wifi() {
        let grid = ControlCenter::new(None, false);
        let r = grid.tile(Tile::Network).unwrap();
        let wifi = wifi::Now {
            present: false,
            powered: false,
            connected: None,
            rows: Vec::new(),
        };
        let bluetooth = bluetooth::Now {
            power: Power::Unavailable,
            connected: Vec::new(),
            rows: Vec::new(),
        };
        let chain = Chain::default();
        let shown = Shown {
            network: Status::default(),
            chain: &chain,
            failing: Failing::default(),
            sound: None,
            bluetooth: &bluetooth,
            wifi: &wifi,
            media: None,
            brightness: None,
            quiet: false,
        };
        let button = capsule_button(r);
        for at in [button, [r.x + r.w - 20.0, r.y + r.h / 2.0]] {
            let at = (f64::from(at[0]), f64::from(at[1]));
            assert_eq!(
                grid.press(at, Appearance::Light, shown),
                Some(Action::Networks)
            );
        }
        // networkd does not answer: the tile asks again; Wi-Fi's service
        // alone only while no cable is online.
        let middle = (f64::from(r.x + r.w / 2.0), f64::from(r.y + r.h / 2.0));
        let failing = |failing| Shown { failing, ..shown };
        let network = Failing {
            network: true,
            ..Failing::default()
        };
        let wifi_only = Failing {
            wifi: true,
            ..Failing::default()
        };
        assert_eq!(
            grid.press(middle, Appearance::Light, failing(network)),
            Some(Action::AskAgain)
        );
        assert_eq!(
            grid.press(middle, Appearance::Light, failing(wifi_only)),
            Some(Action::AskAgain)
        );
        let wired = Shown {
            network: Status {
                kind: Some(Kind::Ethernet),
                connected: true,
            },
            ..failing(wifi_only)
        };
        assert_eq!(
            grid.press(middle, Appearance::Light, wired),
            Some(Action::Networks)
        );
        // Bluetooth and the sound greyed ask again too.
        for tile in [Tile::Bluetooth, Tile::Sound] {
            let r = grid.tile(tile).unwrap();
            let at = (f64::from(r.x + r.w / 2.0), f64::from(r.y + r.h / 2.0));
            assert_eq!(
                grid.press(at, Appearance::Light, shown),
                Some(Action::AskAgain)
            );
        }
    }

    #[test]
    fn a_greyed_tile_says_first_where_its_hardware_breaks_then_which_service_fails() {
        let chain = Chain::default();
        let none = Failing::default();
        let kind = devices::Kind::Sound;
        assert_eq!(
            why_not(kind, &chain, (false, SOUND_FAILS), none),
            "Not Available"
        );
        assert_eq!(
            why_not(kind, &chain, (true, SOUND_FAILS), none),
            SOUND_FAILS
        );
        let devices = Failing {
            devices: true,
            ..none
        };
        assert_eq!(
            why_not(kind, &chain, (false, SOUND_FAILS), devices),
            DEVICES_FAIL
        );
        assert_eq!(devices.to_string(), "devices");
        assert_eq!(none.to_string(), "none");
    }

    #[test]
    fn a_long_line_scrolls_round_and_starts_over() {
        assert_eq!(scrolled(0.0, 100.0), 0.0);
        assert_eq!(scrolled(1.0, 100.0), SCROLL_SPEED);
        let round = (100.0 + SCROLL_GAP) / SCROLL_SPEED;
        assert!((scrolled(round + 0.5, 100.0) - SCROLL_SPEED / 2.0).abs() < 0.01);
    }
}

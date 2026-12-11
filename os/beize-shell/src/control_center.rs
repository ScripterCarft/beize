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
//! moves when a device comes or goes. One exception (the owner, 11.12.): the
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
//! slider too, "Display", between two suns, as macOS'. Bluetooth's button switches it
//! on and off, the rest of its tile opens its devices (`bluetooth`); the
//! network tile, with a Wi-Fi device, is Wi-Fi's the same way (`wifi`).
//!
//! A module (macOS 26: "click an item to show more options") opens over
//! the control center: the outputs' or Bluetooth's devices, under a title,
//! as wide as the grid and in its place – the tiles give way to it, the
//! popup keeps its size unless the module is taller. One is open at a time;
//! a click beside it closes the control center, which opens again with its
//! grid, as macOS'. Later modules (Wi-Fi's networks, 4.5) are one more
//! `Module`. Their looks and the zoom out of the tile are the facelift's
//! (Phase D).

use beize_ui::menu::fitted;
use beize_ui::tokens::{self, ON_ACCENT};
use beize_ui::{
    Appearance, Color, Density, Family, Glass, GlassShape, Rect, Scene, Shadow, Style, Text,
};

use crate::bluetooth::{self, Power};
use crate::media;
use crate::network::{Kind, Status};
use crate::sound;
use crate::wifi;
use beize_devices::{self as devices, Chain, Stage};
use beize_systemd::mpris::Press;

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
/// A slider's track and its knob.
const TRACK: f32 = 2.0 * tokens::GRID;
const KNOB: f32 = 5.0 * tokens::GRID;
/// The sound tile's margin at its sides – the capsules' buttons' – and the
/// button for the outputs at its end, smaller than a capsule's: it shares
/// the tile with the title (macOS 26's).
const SIDE: f32 = 4.0 * tokens::GRID;
const OUTPUTS: f32 = 8.0 * tokens::GRID;
/// A row of a list: a menu's row (`beize_ui::menu`).
const LIST_ROW: f32 = 7.0 * tokens::GRID;

/// A row of a module's list: a heading, something a press acts on – a
/// device, a network – or a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// What a press acts on: a device's or a network's path.
    pub target: Option<String>,
    pub label: String,
    /// Its symbol (Phosphor); in the accent while `on` (connected).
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

/// The tiles there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tile {
    Network,
    Media,
    Bluetooth,
    Appearance,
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
    /// The sound's outputs, from the volume's button.
    Outputs,
    /// Bluetooth's devices, from its tile.
    Devices,
    /// Wi-Fi's networks, from the network tile.
    Networks,
}

impl Module {
    /// Its title, as macOS 26's.
    fn title(self) -> &'static str {
        match self {
            Module::Outputs => "Sound Output",
            Module::Devices => "Bluetooth",
            Module::Networks => "Wi-Fi",
        }
    }
}

/// The layout's rows.
const ROWS: u32 = 5;

/// Where each tile lies in the owner's layout: column, row, width, height
/// in cells. The control center is as wide as the columns used, right under
/// its button.
const LAYOUT: [(Tile, u32, u32, u32, u32); 6] = [
    (Tile::Network, 0, 0, 2, 1),
    (Tile::Media, 2, 0, 2, 2),
    (Tile::Bluetooth, 0, 1, 2, 1),
    (Tile::Appearance, 0, 2, 1, 1),
    (Tile::Brightness, 0, 3, 4, 1),
    (Tile::Sound, 0, 4, 4, 1),
];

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
    /// Open Wi-Fi's networks.
    Networks,
    /// A press on this row of the open module.
    Row(usize),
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
        let much = [right - half, y];
        let start = little[0] + half + tokens::INSET + KNOB / 2.0;
        let end = much[0] - half - tokens::INSET - KNOB / 2.0;
        Slider {
            little,
            much,
            track: Rect {
                x: start,
                y: (y - TRACK / 2.0).round(),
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

/// What the tiles show and a press depends on, as it is now.
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub sound: Option<&'a sound::Now>,
    pub bluetooth: &'a bluetooth::Now,
    pub wifi: &'a wifi::Now,
    pub media: Option<&'a media::Now>,
    /// The screen's brightness, 0 to 1.
    pub brightness: Option<f32>,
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
    /// The module open, and its rows.
    module: Option<(Module, usize)>,
    size: (u32, u32),
}

impl ControlCenter {
    /// The tiles – the brightness' if the screen's can be set –, or the
    /// `module` open with its rows.
    pub fn new(module: Option<(Module, usize)>, brightness: bool) -> ControlCenter {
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
        // The module in the grid's place, its title a row above its rows,
        // a surface's corners; taller than the grid, the popup grows.
        if let Some((_, rows)) = module {
            let rect = Rect {
                x: 0.0,
                y: GAP,
                w: width,
                h: (rows + 1) as f32 * LIST_ROW + 2.0 * tokens::INSET,
            };
            height = height.max(GAP + rect.h);
            tiles = vec![(Tile::Module, rect, tokens::RADIUS_SURFACE)];
        }
        ControlCenter {
            tiles,
            module,
            size: (width as u32, height as u32),
        }
    }

    /// The module open, if any.
    pub fn module(&self) -> Option<Module> {
        self.module.map(|(which, _)| which)
    }

    /// The centres of the open module's rows, in the popup: where to click,
    /// for the tests.
    pub fn rows(&self) -> Vec<(i32, i32)> {
        let (Some(r), Some((_, rows))) = (self.tile(Tile::Module), self.module) else {
            return Vec::new();
        };
        (0..rows)
            .map(|i| {
                let y = r.y + tokens::INSET + (i as f32 + 1.5) * LIST_ROW;
                ((r.x + r.w / 2.0) as i32, y as i32)
            })
            .collect()
    }

    /// The popup's size: the grid, and the space above it below the bar.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Where it takes the pointer: its tiles. Beside them a click goes to
    /// what lies below, and closes it.
    pub fn input(&self) -> Vec<Rect> {
        self.tiles.iter().map(|&(_, rect, _)| rect).collect()
    }

    /// The tiles' glass: dense, each with a rim and the resting shadow.
    pub fn glass(&self) -> Glass {
        Glass {
            shapes: self
                .tiles
                .iter()
                .map(|&(_, rect, radius)| GlassShape {
                    rect,
                    radius,
                    rim: true,
                })
                .collect(),
            density: Density::Dense,
            shadow: Shadow::Resting,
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
            sound,
            bluetooth,
            wifi,
            media,
            brightness,
        }: Shown<'_>,
    ) -> Option<Action> {
        let at = (x as f32, y as f32);
        let (tile, r, _) = *self
            .tiles
            .iter()
            .find(|(_, r, _)| at.0 >= r.x && at.0 < r.x + r.w && at.1 >= r.y && at.1 < r.y + r.h)?;
        match tile {
            Tile::Appearance => Some(Action::Appearance(match appearance {
                Appearance::Light => Appearance::Dark,
                Appearance::Dark => Appearance::Light,
            })),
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
            // Below the title, a row.
            Tile::Module => {
                let row = ((at.1 - r.y - tokens::INSET) / LIST_ROW).floor() - 1.0;
                (row >= 0.0).then_some(Action::Row(row as usize))
            }
            // Without BlueZ there is nothing to switch or list.
            Tile::Bluetooth if bluetooth.power == Power::Unavailable => None,
            Tile::Bluetooth if within(capsule_button(r), BUTTON, at) => {
                Some(Action::BluetoothPower)
            }
            Tile::Bluetooth => Some(Action::Devices),
            // With a Wi-Fi device: its button switches Wi-Fi, the rest opens
            // its networks; without, there is nothing to press.
            Tile::Network if !wifi.present => None,
            Tile::Network if within(capsule_button(r), BUTTON, at) => Some(Action::WifiPower),
            Tile::Network => Some(Action::Networks),
        }
    }

    /// The level a drag that began on a slider is at, at `x`.
    pub fn level_at(&self, level: Level, x: f64) -> Option<f32> {
        let r = self.tile(level.tile())?;
        Some(Slider::of(level, r).level_at(x as f32))
    }

    /// The tiles' content for the `network`, the devices' `chain`, what
    /// else is `Shown` and the `appearance`; the rest is transparent, the
    /// glass below shows.
    pub fn draw(
        &self,
        text: &mut Text,
        network: Status,
        chain: &Chain,
        Shown {
            sound,
            bluetooth,
            wifi,
            media,
            brightness,
        }: Shown<'_>,
        appearance: Appearance,
    ) -> Scene {
        let p = tokens::palette(appearance);
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let mut scene = Scene::new();
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        });
        for &(tile, r, _) in &self.tiles {
            match tile {
                Tile::Network => {
                    let (button, title, state) = network_tile(network, wifi, appearance);
                    capsule(&mut scene, text, r, button, title, Some(&state), appearance);
                }
                Tile::Media => player(&mut scene, text, r, media, appearance),
                Tile::Brightness => {
                    if let Some(level) = brightness {
                        slider(
                            &mut scene,
                            text,
                            Slider::of(Level::Brightness, r),
                            (r, "Display"),
                            ["sun-dim", "sun"],
                            (level, p.accent),
                            appearance,
                        );
                    }
                }
                // The volume, once the sound server answered with an output.
                Tile::Sound
                    if chain.stage(devices::Kind::Sound) == Some(Stage::Up) && sound.is_some() =>
                {
                    if let Some(sound) = sound {
                        volume(&mut scene, text, r, sound, appearance);
                    }
                }
                // Bluetooth, once BlueZ has the adapter: on – the accent –
                // or off, slashed; the devices connected, or whether it is
                // on.
                Tile::Bluetooth
                    if chain.stage(devices::Kind::Bluetooth) == Some(Stage::Up)
                        && bluetooth.power != Power::Unavailable =>
                {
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
                    capsule(
                        &mut scene,
                        text,
                        r,
                        button,
                        "Bluetooth",
                        Some(state),
                        appearance,
                    );
                }
                // Not usable: greyed, saying why – where the hardware's chain
                // breaks (its symbol crossed out, as the network's without a
                // connection), or not available: no such hardware, or its
                // service has not taken it.
                Tile::Bluetooth | Tile::Sound => {
                    let (kind, title, broken) = if tile == Tile::Bluetooth {
                        (devices::Kind::Bluetooth, "Bluetooth", "bluetooth-x")
                    } else {
                        (devices::Kind::Sound, "Sound", "speaker-x")
                    };
                    let state = match chain.stage(kind) {
                        Some(stage) if stage != Stage::Up => stage.words(),
                        _ => "Not Available",
                    };
                    let button = (p.fill_chosen, broken, p.ink_secondary);
                    greyed(&mut scene, text, r, button, title, state, appearance);
                }
                Tile::Module => {
                    let Some(module) = self.module() else {
                        continue;
                    };
                    // The title, a row above the rows.
                    let p = tokens::palette(appearance);
                    let title = text.layout(
                        module.title(),
                        &style(tokens::TEXT, tokens::SEMIBOLD, p.ink),
                        None,
                    );
                    let middle = r.y + tokens::INSET + LIST_ROW / 2.0;
                    let top = (middle - title.height() / 2.0).round();
                    scene.text(&title, r.x + tokens::INSET, top);
                    let rows = Rect {
                        y: r.y + LIST_ROW,
                        h: r.h - LIST_ROW,
                        ..r
                    };
                    match module {
                        Module::Outputs => {
                            if let Some(sound) = sound {
                                outputs(&mut scene, text, rows, sound, appearance);
                            }
                        }
                        Module::Devices => {
                            list_rows(&mut scene, text, rows, &bluetooth.rows, appearance);
                        }
                        Module::Networks => {
                            list_rows(&mut scene, text, rows, &wifi.rows, appearance);
                        }
                    }
                }
                Tile::Appearance => {
                    let centre = [r.x + r.w / 2.0, r.y + r.h / 2.0];
                    // On – the accent – when dark is on, as macOS' switch.
                    let color = if appearance == Appearance::Dark {
                        scene.circle(centre, r.w / 2.0, p.accent);
                        ON_ACCENT
                    } else {
                        p.ink
                    };
                    let half = TOGGLE_SYMBOL as f32 / 2.0;
                    scene.symbol(
                        "circle-half-fill",
                        (centre[0] - half).round(),
                        (centre[1] - half).round(),
                        TOGGLE_SYMBOL,
                        color,
                    );
                }
            }
        }
        scene
    }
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

/// The sound tile's slider: the small speaker – slashed when muted –, the
/// loud one, the track – grey when muted, as macOS'.
fn volume(scene: &mut Scene, text: &mut Text, r: Rect, sound: &sound::Now, appearance: Appearance) {
    let p = tokens::palette(appearance);
    let (speaker, fill) = if sound.muted {
        ("speaker-slash", p.ink_secondary)
    } else {
        ("speaker-none", p.accent)
    };
    slider(
        scene,
        text,
        Slider::of(Level::Volume, r),
        (r, "Sound"),
        [speaker, "speaker-high"],
        (sound.volume, fill),
        appearance,
    );
}

/// A press on a slider sets its level; on the symbol at its end nothing:
/// only a symbol, as macOS 26's.
fn slide(level: Level, slider: &Slider, at: (f32, f32)) -> Option<Action> {
    let symbol = within(slider.much, OUTPUTS, at);
    (!symbol).then(|| Action::Slide(level, slider.level_at(at.0)))
}

/// A slider's tile: its title, the symbols at its ends, the track filled up
/// to the knob, and the outputs' button if it has one.
fn slider(
    scene: &mut Scene,
    text: &mut Text,
    s: Slider,
    (r, title): (Rect, &str),
    [little, much]: [&str; 2],
    (level, fill): (f32, Color),
    appearance: Appearance,
) {
    let p = tokens::palette(appearance);
    let title = text.layout(title, &style(tokens::TEXT, tokens::SEMIBOLD, p.ink), None);
    scene.text(&title, r.x + SIDE, r.y + tokens::INSET);
    let half = SYMBOL as f32 / 2.0;
    for (symbol, at) in [(little, s.little), (much, s.much)] {
        let (x, y) = ((at[0] - half).round(), (at[1] - half).round());
        scene.symbol(symbol, x, y, SYMBOL, p.ink);
    }
    let t = s.track;
    let knob = t.x + level * t.w;
    scene.rounded(
        Rect {
            x: t.x - KNOB / 2.0,
            w: t.w + KNOB,
            ..t
        },
        TRACK / 2.0,
        p.fill_chosen,
    );
    scene.rounded(
        Rect {
            x: t.x - KNOB / 2.0,
            w: knob - t.x + KNOB / 2.0,
            ..t
        },
        TRACK / 2.0,
        fill,
    );
    scene.circle([knob, t.y + TRACK / 2.0], KNOB / 2.0, fill);
    if let Some(at) = s.outputs {
        scene.circle(at, OUTPUTS / 2.0, p.fill_chosen);
        let (x, y) = ((at[0] - half).round(), (at[1] - half).round());
        scene.symbol("caret-right", x, y, SYMBOL, p.ink);
    }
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

/// The outputs' list: each output, cut to fit, the one playing checked.
fn outputs(
    scene: &mut Scene,
    text: &mut Text,
    r: Rect,
    sound: &sound::Now,
    appearance: Appearance,
) {
    let p = tokens::palette(appearance);
    let x = r.x + tokens::INSET;
    for (i, output) in sound.outputs.iter().enumerate() {
        let y = r.y + tokens::INSET + i as f32 * LIST_ROW;
        let middle = y + LIST_ROW / 2.0;
        if sound.chosen == Some(i) {
            let half = SYMBOL as f32 / 2.0;
            scene.symbol("check-bold", x, (middle - half).round(), SYMBOL, p.ink);
        }
        // Cut to fit, as the devices' names.
        let left = x + SYMBOL as f32 + tokens::INSET / 2.0;
        let style = style(tokens::TEXT, tokens::REGULAR, p.ink);
        let label = fitted(
            text,
            &output.label,
            &style,
            r.x + r.w - tokens::INSET - left,
        );
        let label = text.layout(&label, &style, None);
        scene.text(&label, left, (middle - label.height() / 2.0).round());
    }
}

/// A module's list – Bluetooth's devices, Wi-Fi's networks –: headings,
/// each device or network with its symbol – the accent's while it is
/// connected –, its name, cut to fit, and at the end what goes on with it
/// or its battery; and lines.
fn list_rows(scene: &mut Scene, text: &mut Text, r: Rect, rows: &[Row], appearance: Appearance) {
    let p = tokens::palette(appearance);
    let x = r.x + tokens::INSET;
    let half = SYMBOL as f32 / 2.0;
    for (i, row) in rows.iter().enumerate() {
        let y = r.y + tokens::INSET + i as f32 * LIST_ROW;
        let middle = y + LIST_ROW / 2.0;
        let (size, weight, ink) = if row.heading {
            (tokens::TEXT_SMALL, tokens::SEMIBOLD, p.ink_secondary)
        } else if row.target.is_some() {
            (tokens::TEXT, tokens::REGULAR, p.ink)
        } else {
            (tokens::TEXT, tokens::REGULAR, p.ink_secondary)
        };
        let mut left = x;
        if let Some(symbol) = row.symbol {
            let color = if row.on { p.accent } else { p.ink };
            scene.symbol(symbol, x, (middle - half).round(), SYMBOL, color);
            left += SYMBOL as f32 + tokens::INSET / 2.0;
        }
        // The state first: the name gets the room left of it.
        let mut right = r.x + r.w - tokens::INSET;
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
}

/// A capsule that cannot be used: its title in the secondary ink too.
fn greyed(
    scene: &mut Scene,
    text: &mut Text,
    r: Rect,
    button: (Color, &str, Color),
    title: &str,
    line: &str,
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
    line: Option<&str>,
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
    line: Option<&str>,
    appearance: Appearance,
) {
    let p = tokens::palette(appearance);
    let margin = ((r.h - BUTTON) / 2.0).round();
    button(scene, capsule_button(r), disc, symbol, color);
    let x = r.x + margin + BUTTON + tokens::INSET;
    // Within the capsule, as far from its end as the button from its start.
    let room = r.x + r.w - margin - x;
    let title = text.layout(title, &style(tokens::TEXT, tokens::SEMIBOLD, ink), None);
    let line = line.map(|line| {
        let style = style(tokens::TEXT_SMALL, tokens::REGULAR, p.ink_secondary);
        let line = fitted(text, line, &style, room);
        text.layout(&line, &style, None)
    });
    let block = title.height() + line.as_ref().map_or(0.0, |l| LINE_GAP + l.height());
    let y = (r.y + (r.h - block) / 2.0).round();
    scene.text(&title, x, y);
    if let Some(line) = &line {
        scene.text(line, x, (y + title.height() + LINE_GAP).round());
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
}

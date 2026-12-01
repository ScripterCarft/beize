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
//! (a slider, a capsule). The tiles are dense Beize glass, the menus'
//! material, with the resting shadow: ink reads on them over anything
//! (`tokens`' contrast test). The layout is the owner's (28.10.): network
//! top left, the media player beside it, Bluetooth below the network,
//! light/dark below that, then brightness and volume. Every tile is always
//! there, in its place (the owner, 1.12.; macOS): one that cannot be used
//! is greyed and says why – not available (no hardware, or its service
//! has not taken it), no driver, cannot start (`devices`, ADR 0035 §6) –,
//! one switched off is grey, one on has the accent. So the grid never
//! moves when a device comes or goes. Media and brightness come with MPRIS
//! and logind; until then their rows close up.
//!
//! The volume (ADR 0035 §5) is a slider once the sound server answers: the
//! speaker at its start mutes, a press or drag on it sets the volume, and
//! with more than one output the arrow at its end opens their list below
//! it, as GNOME's quick settings and macOS 26's sound module do. Bluetooth's
//! button switches it on and off, the rest of its tile opens its devices'
//! list (`bluetooth`). A list lies below its tile's row, as wide as the
//! control center, and the rows below move down for it (GNOME's quick
//! settings); one is open at a time. Its looks are the facelift's (Phase D).

use beize_ui::menu::fitted;
use beize_ui::tokens::{self, ON_ACCENT};
use beize_ui::{
    Appearance, Color, Density, Family, Glass, GlassShape, Rect, Scene, Shadow, Style, Text,
};

use crate::bluetooth::{self, Power};
use crate::network::{Kind, Status};
use crate::sound;
use beize_devices::{self as devices, Chain, Stage};

/// A cell of the grid.
const CELL: f32 = 19.0 * tokens::GRID;
/// Between tiles, and below the menu bar.
const GAP: f32 = tokens::INSET;
/// A capsule's round button – its margin to the tile's edge the same all
/// round – and its symbol.
const BUTTON: f32 = 11.0 * tokens::GRID;
const SYMBOL: u32 = 5 * tokens::GRID as u32;
/// A circle's symbol, larger: it fills its tile alone.
const TOGGLE_SYMBOL: u32 = 7 * tokens::GRID as u32;
/// Between a title and the line below it.
const LINE_GAP: f32 = 2.0;
/// The volume's track and its knob.
const TRACK: f32 = 2.0 * tokens::GRID;
const KNOB: f32 = 5.0 * tokens::GRID;
/// A row of a list: a menu's row (`beize_ui::menu`).
const LIST_ROW: f32 = 7.0 * tokens::GRID;

/// The tiles there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tile {
    Network,
    Bluetooth,
    Appearance,
    /// The volume's row.
    Sound,
    /// The open list, below its tile's row.
    List,
}

/// A list the control center opens below a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    /// The sound's outputs, below the volume.
    Outputs,
    /// Bluetooth's devices, below its tile.
    Devices,
}

impl List {
    /// The tile it opens below.
    fn below(self) -> Tile {
        match self {
            List::Outputs => Tile::Sound,
            List::Devices => Tile::Bluetooth,
        }
    }
}

/// The layout's rows.
const ROWS: u32 = 5;

/// Where each tile lies in the owner's layout: column, row, width, height
/// in cells. Those not built yet are listed for their place. The control
/// center is as wide as the columns used, right under its button.
const LAYOUT: [(Option<Tile>, u32, u32, u32, u32); 6] = [
    (Some(Tile::Network), 0, 0, 2, 1),
    (None, 2, 0, 2, 2), // the media player
    (Some(Tile::Bluetooth), 0, 1, 2, 1),
    (Some(Tile::Appearance), 0, 2, 1, 1),
    (None, 0, 3, 4, 1), // brightness
    (Some(Tile::Sound), 0, 4, 4, 1),
];

/// What a press in the control center does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Switch to the other appearance.
    Appearance(Appearance),
    /// Mute the output, or no more.
    Mute(bool),
    /// Set the volume, 0 to 1; a drag follows (`volume_at`).
    Volume(f32),
    /// Open the outputs' list, or close it.
    Outputs,
    /// Switch Bluetooth on or off.
    BluetoothPower,
    /// Open Bluetooth's devices, or close them.
    Devices,
    /// A press on this row of the open list.
    Row(usize),
}

/// Where the volume's parts lie in its row: the speaker's button, the
/// track (the knob's centre runs along it), the outputs' button if any.
struct Slider {
    speaker: [f32; 2],
    track: Rect,
    outputs: Option<[f32; 2]>,
}

impl Slider {
    fn of(r: Rect, outputs: bool) -> Slider {
        let margin = ((r.h - BUTTON) / 2.0).round();
        let y = r.y + r.h / 2.0;
        let speaker = [r.x + margin + BUTTON / 2.0, y];
        let outputs = outputs.then(|| [r.x + r.w - margin - BUTTON / 2.0, y]);
        let start = r.x + margin + BUTTON + tokens::INSET + KNOB / 2.0;
        let end = match outputs {
            Some(o) => o[0] - BUTTON / 2.0 - tokens::INSET - KNOB / 2.0,
            None => r.x + r.w - margin - KNOB / 2.0,
        };
        Slider {
            speaker,
            track: Rect {
                x: start,
                y: (y - TRACK / 2.0).round(),
                w: end - start,
                h: TRACK,
            },
            outputs,
        }
    }

    /// The volume at `x`, held to the track's ends.
    fn volume_at(&self, x: f32) -> f32 {
        ((x - self.track.x) / self.track.w).clamp(0.0, 1.0)
    }
}

fn within_button(centre: [f32; 2], (x, y): (f32, f32)) -> bool {
    let (dx, dy) = (x - centre[0], y - centre[1]);
    dx * dx + dy * dy <= (BUTTON / 2.0) * (BUTTON / 2.0)
}

pub struct ControlCenter {
    /// Each tile there is, with its rectangle in the popup and its corners.
    tiles: Vec<(Tile, Rect, f32)>,
    /// The list open, and its rows.
    list: Option<(List, usize)>,
    size: (u32, u32),
}

impl ControlCenter {
    /// The tiles, and the `list` open with its rows, if any.
    pub fn new(list: Option<(List, usize)>) -> ControlCenter {
        let shown: Vec<_> = LAYOUT
            .iter()
            .filter_map(|&(tile, col, row, w, h)| Some((tile?, col, row, w, h)))
            .collect();
        // Rows of tiles not built yet close up.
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
                // A row of one cell is round at its ends; a larger tile has a
                // surface's corners.
                let radius = if h == 1 {
                    rect.h / 2.0
                } else {
                    tokens::RADIUS_SURFACE
                };
                (tile, rect, radius)
            })
            .collect();
        let width = columns * (CELL + GAP) - GAP;
        let mut height = GAP + rows * (CELL + GAP) - GAP;
        // The list below its tile's row, a surface's corners; the rows
        // below move down.
        let list = list.filter(|&(_, rows)| rows > 0);
        if let Some((which, rows)) = list
            && let Some(&(_, owner, _)) = tiles.iter().find(|t| t.0 == which.below())
        {
            let rect = Rect {
                x: 0.0,
                y: owner.y + owner.h + GAP,
                w: width,
                h: rows as f32 * LIST_ROW + 2.0 * tokens::INSET,
            };
            for (_, r, _) in &mut tiles {
                if r.y > owner.y {
                    r.y += rect.h + GAP;
                }
            }
            height += rect.h + GAP;
            tiles.push((Tile::List, rect, tokens::RADIUS_SURFACE));
        }
        ControlCenter {
            tiles,
            list,
            size: (width as u32, height as u32),
        }
    }

    /// The list open, if any.
    pub fn list(&self) -> Option<List> {
        self.list.map(|(which, _)| which)
    }

    /// The centres of the open list's rows, in the popup: where to click,
    /// for the tests.
    pub fn rows(&self) -> Vec<(i32, i32)> {
        let (Some(r), Some((_, rows))) = (self.tile(Tile::List), self.list) else {
            return Vec::new();
        };
        (0..rows)
            .map(|i| {
                let y = r.y + tokens::INSET + (i as f32 + 0.5) * LIST_ROW;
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
    /// the `sound` and `bluetooth` as they are.
    pub fn press(
        &self,
        (x, y): (f64, f64),
        appearance: Appearance,
        sound: Option<&sound::Now>,
        bluetooth: &bluetooth::Now,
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
                let slider = Slider::of(r, sound.outputs.len() > 1);
                if within_button(slider.speaker, at) {
                    Some(Action::Mute(!sound.muted))
                } else if slider.outputs.is_some_and(|o| within_button(o, at)) {
                    Some(Action::Outputs)
                } else {
                    Some(Action::Volume(slider.volume_at(at.0)))
                }
            }
            Tile::List => {
                let row = ((at.1 - r.y - tokens::INSET) / LIST_ROW).floor();
                (row >= 0.0).then_some(Action::Row(row as usize))
            }
            // Without BlueZ there is nothing to switch or list.
            Tile::Bluetooth if bluetooth.power == Power::Unavailable => None,
            Tile::Bluetooth => {
                let margin = ((r.h - BUTTON) / 2.0).round();
                let button = [r.x + margin + BUTTON / 2.0, r.y + r.h / 2.0];
                if within_button(button, at) {
                    Some(Action::BluetoothPower)
                } else {
                    Some(Action::Devices)
                }
            }
            // Its details come with Wi-Fi (ADR 0035, step 4).
            Tile::Network => None,
        }
    }

    /// The volume a drag that began on the slider is at, at `x`.
    pub fn volume_at(&self, x: f64, sound: &sound::Now) -> Option<f32> {
        let r = self.tile(Tile::Sound)?;
        Some(Slider::of(r, sound.outputs.len() > 1).volume_at(x as f32))
    }

    /// The tiles' content for the `network`, the devices' `chain`, the
    /// `sound`, `bluetooth` and the `appearance`; the rest is transparent,
    /// the glass below shows.
    pub fn draw(
        &self,
        text: &mut Text,
        network: Status,
        chain: &Chain,
        (sound, bluetooth): (Option<&sound::Now>, &bluetooth::Now),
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
                    // On: the accent with a white symbol, as macOS' switches.
                    let (disc, symbol, color) = if network.connected {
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
                    let button = (disc, symbol, color);
                    capsule(&mut scene, text, r, button, title, Some(state), appearance);
                }
                // The volume, once the sound server answered with an output.
                Tile::Sound
                    if chain.stage(devices::Kind::Sound) == Some(Stage::Up) && sound.is_some() =>
                {
                    if let Some(sound) = sound {
                        let open = self.list() == Some(List::Outputs);
                        slider(&mut scene, r, sound, open, appearance);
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
                Tile::List => match self.list() {
                    Some(List::Outputs) => {
                        if let Some(sound) = sound {
                            outputs(&mut scene, text, r, sound, appearance);
                        }
                    }
                    Some(List::Devices) => {
                        device_rows(&mut scene, text, r, &bluetooth.rows, appearance);
                    }
                    None => {}
                },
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

/// A round button: disc and symbol.
fn button(scene: &mut Scene, centre: [f32; 2], disc: Color, symbol: &str, color: Color) {
    scene.circle(centre, BUTTON / 2.0, disc);
    let half = SYMBOL as f32 / 2.0;
    scene.symbol(symbol, centre[0] - half, centre[1] - half, SYMBOL, color);
}

/// The volume's row: the speaker (crossed out when muted, its waves by the
/// level), the track filled up to the knob – grey when muted, as macOS' –
/// and the outputs' arrow, down while their list is open.
fn slider(scene: &mut Scene, r: Rect, sound: &sound::Now, open: bool, appearance: Appearance) {
    let p = tokens::palette(appearance);
    let s = Slider::of(r, sound.outputs.len() > 1);
    let speaker = if sound.muted {
        "speaker-x"
    } else if sound.volume == 0.0 {
        "speaker-none"
    } else if sound.volume < 0.5 {
        "speaker-low"
    } else {
        "speaker-high"
    };
    button(scene, s.speaker, p.fill_chosen, speaker, p.ink);
    let t = s.track;
    let knob = t.x + sound.volume * t.w;
    let fill = if sound.muted {
        p.ink_secondary
    } else {
        p.accent
    };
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
        let arrow = if open { "caret-down" } else { "caret-right" };
        button(scene, at, p.fill_chosen, arrow, p.ink);
    }
}

/// The outputs' list: each output, the one playing checked.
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
        let label = text.layout(
            &output.label,
            &style(tokens::TEXT, tokens::REGULAR, p.ink),
            None,
        );
        let left = x + SYMBOL as f32 + tokens::INSET / 2.0;
        scene.text(&label, left, (middle - label.height() / 2.0).round());
    }
}

/// Bluetooth's list: headings, each device with its symbol – the accent's
/// while it is connected –, its name, cut to fit, and at the end what goes
/// on with it or its battery; and lines.
fn device_rows(
    scene: &mut Scene,
    text: &mut Text,
    r: Rect,
    rows: &[bluetooth::Row],
    appearance: Appearance,
) {
    let p = tokens::palette(appearance);
    let x = r.x + tokens::INSET;
    let half = SYMBOL as f32 / 2.0;
    for (i, row) in rows.iter().enumerate() {
        let y = r.y + tokens::INSET + i as f32 * LIST_ROW;
        let middle = y + LIST_ROW / 2.0;
        let (size, weight, ink) = if row.heading {
            (tokens::TEXT_SMALL, tokens::SEMIBOLD, p.ink_secondary)
        } else if row.device.is_some() {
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
    let centre = [r.x + margin + BUTTON / 2.0, r.y + r.h / 2.0];
    button(scene, centre, disc, symbol, color);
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

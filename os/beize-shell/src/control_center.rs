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
//! light/dark below that, then brightness and volume. There are no empty
//! tiles (§5): Bluetooth and volume show when their hardware is there
//! (ADR 0035 §6), and say where its chain breaks – no driver, cannot start
//! (`devices`). Media and brightness come with MPRIS and logind. Rows left
//! empty close up.
//!
//! The volume (ADR 0035 §5) is a slider once the sound server answers: the
//! speaker at its start mutes, a press or drag on it sets the volume, and
//! with more than one output the arrow at its end opens their list below
//! it, as GNOME's quick settings and macOS 26's sound module do. Its looks
//! are the facelift's (Phase D).

use beize_ui::tokens::{self, ON_ACCENT};
use beize_ui::{
    Appearance, Color, Density, Family, Glass, GlassShape, Rect, Scene, Shadow, Style, Text,
};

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
/// A row of the outputs' list: a menu's row (`beize_ui::menu`).
const LIST_ROW: f32 = 7.0 * tokens::GRID;

/// The tiles there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tile {
    Network,
    Bluetooth,
    Appearance,
    /// The volume's row.
    Sound,
    /// The outputs' list, below the volume when opened.
    Outputs,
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
    /// Play on the output of this row.
    Output(usize),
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
    size: (u32, u32),
}

impl ControlCenter {
    /// The tiles for the hardware in `chain`, and the outputs' list with
    /// `outputs` rows when it is open (none: closed).
    pub fn new(chain: &Chain, outputs: usize) -> ControlCenter {
        let there = |tile: Tile| match tile {
            Tile::Network | Tile::Appearance => true,
            Tile::Bluetooth => chain.stage(devices::Kind::Bluetooth).is_some(),
            Tile::Sound => chain.stage(devices::Kind::Sound).is_some(),
            Tile::Outputs => false,
        };
        let shown: Vec<_> = LAYOUT
            .iter()
            .filter_map(|&(tile, col, row, w, h)| {
                Some((tile.filter(|&t| there(t))?, col, row, w, h))
            })
            .collect();
        // Rows without a tile close up.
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
        // The outputs' list below the volume, a surface's corners.
        if outputs > 0
            && let Some(&(_, sound, _)) = tiles.iter().find(|t| t.0 == Tile::Sound)
        {
            let rect = Rect {
                x: sound.x,
                y: height + GAP,
                w: sound.w,
                h: outputs as f32 * LIST_ROW + 2.0 * tokens::INSET,
            };
            height = rect.y + rect.h;
            tiles.push((Tile::Outputs, rect, tokens::RADIUS_SURFACE));
        }
        ControlCenter {
            tiles,
            size: (width as u32, height as u32),
        }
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
    /// the `sound` as it is.
    pub fn press(
        &self,
        (x, y): (f64, f64),
        appearance: Appearance,
        sound: Option<&sound::Now>,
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
            Tile::Outputs => {
                let row = ((at.1 - r.y - tokens::INSET) / LIST_ROW).floor();
                (row >= 0.0).then_some(Action::Output(row as usize))
            }
            // Its details come with Wi-Fi, Bluetooth's with BlueZ (ADR 0035,
            // step 4).
            Tile::Network | Tile::Bluetooth => None,
        }
    }

    /// The volume a drag that began on the slider is at, at `x`.
    pub fn volume_at(&self, x: f64, sound: &sound::Now) -> Option<f32> {
        let r = self.tile(Tile::Sound)?;
        Some(Slider::of(r, sound.outputs.len() > 1).volume_at(x as f32))
    }

    /// The tiles' content for the `network`, the devices' `chain`, the
    /// `sound` and the `appearance`; the rest is transparent, the glass
    /// below shows.
    pub fn draw(
        &self,
        text: &mut Text,
        network: Status,
        chain: &Chain,
        sound: Option<&sound::Now>,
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
                        let open = self.tile(Tile::Outputs).is_some();
                        slider(&mut scene, r, sound, open, appearance);
                    }
                }
                // Until BlueZ, and the volume without its server: the
                // hardware's chain only. Where it breaks the symbol is
                // crossed out, as the network's without a connection.
                Tile::Bluetooth | Tile::Sound => {
                    let (kind, title, symbol, broken) = if tile == Tile::Bluetooth {
                        (
                            devices::Kind::Bluetooth,
                            "Bluetooth",
                            "bluetooth",
                            "bluetooth-x",
                        )
                    } else {
                        (devices::Kind::Sound, "Sound", "speaker-high", "speaker-x")
                    };
                    let stage = chain.stage(kind).unwrap_or(Stage::NoDriver);
                    let symbol = if stage == Stage::Up { symbol } else { broken };
                    let state = (stage != Stage::Up).then(|| stage.words());
                    let button = (p.fill_chosen, symbol, p.ink);
                    capsule(&mut scene, text, r, button, title, state, appearance);
                }
                Tile::Outputs => {
                    if let Some(sound) = sound {
                        outputs(&mut scene, text, r, sound, appearance);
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

/// A capsule's content: its round button – disc, symbol and the symbol's
/// colour – at its left end, the title beside it and the line below, or
/// the title alone in the middle.
fn capsule(
    scene: &mut Scene,
    text: &mut Text,
    r: Rect,
    (disc, symbol, color): (Color, &str, Color),
    title: &str,
    line: Option<&str>,
    appearance: Appearance,
) {
    let p = tokens::palette(appearance);
    let margin = ((r.h - BUTTON) / 2.0).round();
    let centre = [r.x + margin + BUTTON / 2.0, r.y + r.h / 2.0];
    button(scene, centre, disc, symbol, color);
    let x = r.x + margin + BUTTON + tokens::INSET;
    let title = text.layout(title, &style(tokens::TEXT, tokens::SEMIBOLD, p.ink), None);
    let line = line.map(|line| {
        text.layout(
            line,
            &style(tokens::TEXT_SMALL, tokens::REGULAR, p.ink_secondary),
            None,
        )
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

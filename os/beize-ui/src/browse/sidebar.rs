//! The places at a file window's side: names with symbols, in sections.

use beize_draw::tokens;
use beize_draw::{Family, Rect, Scene, Style, Text};

use super::Outcome;
use crate::Appearance;
use crate::button;
use crate::input::{Button, Input, KeyState, Keysym, Pointer};

/// From the picture the owner approved (28.12.2026).
pub const WIDTH: f32 = 176.0;
const ROW: f32 = 32.0;
const INSET: f32 = 10.0;
const SYMBOL: u32 = 18;
const SYMBOL_GAP: f32 = 10.0;
/// A section's name: the space above it, its height, the space below.
const ABOVE: f32 = 14.0;
const TITLE: f32 = 16.0;
const BELOW: f32 = 4.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub symbol: &'static str,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub title: Option<String>,
    pub places: Vec<Place>,
}

/// Each place with where it lies, and each section's title with its top.
type Rows<'a> = (Vec<(&'a Place, Rect)>, Vec<(&'a str, f32)>);

/// The places, counted through all sections.
#[derive(Default)]
pub struct Sidebar {
    sections: Vec<Section>,
    chosen: Option<usize>,
    pointer: Option<(f64, f64)>,
}

impl Sidebar {
    pub fn new(sections: Vec<Section>) -> Sidebar {
        Sidebar {
            sections,
            ..Sidebar::default()
        }
    }

    pub fn chosen(&self) -> Option<usize> {
        self.chosen
    }

    /// Which place the window is at; none for a folder that is no place.
    pub fn choose(&mut self, place: Option<usize>) {
        self.chosen = place;
    }

    fn count(&self) -> usize {
        self.sections.iter().map(|s| s.places.len()).sum()
    }

    fn rows(&self, area: Rect) -> Rows<'_> {
        let (mut rows, mut titles) = (Vec::new(), Vec::new());
        let mut y = area.y;
        for section in &self.sections {
            if let Some(title) = &section.title {
                y += ABOVE;
                titles.push((title.as_str(), y));
                y += TITLE + BELOW;
            }
            for place in &section.places {
                let row = Rect { y, h: ROW, ..area };
                rows.push((place, row));
                y += ROW;
            }
        }
        (rows, titles)
    }

    /// Where the place `i` lies, for a press on it.
    pub fn row(&self, i: usize, area: Rect) -> Option<Rect> {
        self.rows(area).0.get(i).map(|(_, row)| *row)
    }

    /// What `input` does; `focused`: it has the keys.
    pub fn input(&mut self, input: &Input, area: Rect, focused: bool) -> Outcome {
        let to = match input {
            Input::Pointer(Pointer::Enter(x, y) | Pointer::Motion(x, y)) => {
                self.pointer = Some((*x, *y));
                return Outcome::None;
            }
            Input::Pointer(Pointer::Leave) => {
                self.pointer = None;
                return Outcome::None;
            }
            Input::Pointer(Pointer::Button {
                button: Button::Left,
                pressed: true,
            }) => {
                let Some(at) = self.pointer else {
                    return Outcome::None;
                };
                self.rows(area)
                    .0
                    .iter()
                    .position(|(_, row)| button::holds(*row, at))
            }
            Input::Key(key) if focused && key.state != KeyState::Released => {
                let last = self.count().checked_sub(1);
                match (key.sym, self.chosen) {
                    (Keysym::Down, None) => last.map(|_| 0),
                    (Keysym::Down, Some(at)) => last.map(|last| last.min(at + 1)),
                    (Keysym::Up, at) => last.map(|_| at.unwrap_or(0).saturating_sub(1)),
                    _ => None,
                }
            }
            _ => None,
        };
        // A press on the place one is at goes back to it: its folder may
        // have been left for one inside.
        let pressed = matches!(input, Input::Pointer(_));
        match to {
            Some(to) if pressed || self.chosen != Some(to) => {
                self.chosen = Some(to);
                Outcome::Chosen
            }
            _ => Outcome::None,
        }
    }

    pub fn draw(
        &self,
        scene: &mut Scene,
        text: &mut Text,
        area: Rect,
        focused: bool,
        appearance: Appearance,
    ) {
        let palette = tokens::palette(appearance);
        let (rows, titles) = self.rows(area);
        let start = scene.len();
        for (title, y) in titles {
            let style = Style {
                family: Family::Sans,
                size: tokens::TEXT_SMALL,
                weight: tokens::SEMIBOLD,
                color: palette.ink_secondary,
            };
            let layout = text.layout(title, &style, None);
            let y = (y + (TITLE - layout.height()) / 2.0).round();
            scene.text(&layout, area.x + INSET, y);
        }
        for (i, (place, row)) in rows.into_iter().enumerate() {
            let chosen = self.chosen == Some(i);
            if chosen {
                scene.rounded(row, tokens::RADIUS_DETAIL, palette.fill_chosen);
            }
            let size = SYMBOL as f32;
            let y = (row.y + (row.h - size) / 2.0).round();
            scene.symbol(place.symbol, row.x + INSET, y, SYMBOL, palette.ink);
            let style = Style {
                family: Family::Sans,
                size: tokens::TEXT,
                weight: if chosen {
                    tokens::MEDIUM
                } else {
                    tokens::REGULAR
                },
                color: palette.ink,
            };
            let x = row.x + INSET + size + SYMBOL_GAP;
            let name = crate::menu::fitted(text, &place.name, &style, row.x + row.w - INSET - x);
            let layout = text.layout(&name, &style, None);
            scene.text(
                &layout,
                x,
                (row.y + (row.h - layout.height()) / 2.0).round(),
            );
        }
        // More devices than fit end where the side does.
        scene.cut_since(start, area);
        if focused && let Some(row) = self.chosen.and_then(|i| self.row(i, area)) {
            button::focus(scene, row, tokens::RADIUS_DETAIL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Key, Modifiers};

    const AREA: Rect = Rect {
        x: 20.0,
        y: 66.0,
        w: WIDTH,
        h: 473.0,
    };

    fn sidebar() -> Sidebar {
        let place = |name: &str| Place {
            symbol: "clock",
            name: name.to_owned(),
        };
        Sidebar::new(vec![
            Section {
                title: None,
                places: vec![place("Recents")],
            },
            Section {
                title: Some("Your files".to_owned()),
                places: vec![place("Desktop"), place("Documents")],
            },
        ])
    }

    #[test]
    fn a_press_chooses_the_place_below_it() {
        let mut side = sidebar();
        // As approved: Documents' row at 236 to 268 in the picture, the
        // window's corner at 72.
        assert_eq!(
            side.row(2, AREA).map(|r| r.y),
            Some(66.0 + 32.0 + 34.0 + 32.0)
        );
        side.input(&Input::Pointer(Pointer::Enter(60.0, 170.0)), AREA, false);
        let press = Input::Pointer(Pointer::Button {
            button: Button::Left,
            pressed: true,
        });
        assert_eq!(side.input(&press, AREA, false), Outcome::Chosen);
        assert_eq!(side.chosen(), Some(2));
        // Beside the rows nothing happens.
        side.input(&Input::Pointer(Pointer::Motion(60.0, 110.0)), AREA, false);
        assert_eq!(side.input(&press, AREA, false), Outcome::None);
    }

    #[test]
    fn the_arrows_stop_at_the_ends_and_need_the_keys() {
        let mut side = sidebar();
        let key = |sym| {
            Input::Key(Key {
                sym,
                text: None,
                mods: Modifiers::default(),
                state: KeyState::Pressed,
            })
        };
        assert_eq!(side.input(&key(Keysym::Down), AREA, false), Outcome::None);
        for _ in 0..5 {
            side.input(&key(Keysym::Down), AREA, true);
        }
        assert_eq!(side.chosen(), Some(2));
        assert_eq!(side.input(&key(Keysym::Down), AREA, true), Outcome::None);
    }
}

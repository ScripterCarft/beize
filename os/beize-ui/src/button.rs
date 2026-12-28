//! Buttons, as every surface of Beize's has them (ADR 0033 §3): the push
//! button of the dialogs – a capsule in the neutral fill, or the accent for
//! the main action –, one that opens a menu, one with only a symbol, and the
//! outline around what the keyboard is on. Only how they look: what a press
//! means is their surface's.

use beize_draw::tokens::{self, ON_ACCENT};
use beize_draw::{Color, Family, IconFiles, Rect, Scene, Style, Text};

use crate::Appearance;

/// A button's height, from the mock-up the owner approved (15.11.), and the
/// space between two.
pub const HEIGHT: f32 = 35.0;
pub const SPACE: f32 = 8.0;
/// A symbol button's side in a surface's head, its symbol and corners.
pub const SYMBOL_SIDE: f32 = 30.0;
const SYMBOL: u32 = 18;
/// A button that opens a menu: its label's inset, the caret and its inset,
/// the least space between them; a picture before the label.
pub(crate) const LABEL_INSET: f32 = 16.0;
const CARET: u32 = 12;
const CARET_INSET: f32 = 12.0;
const CARET_GAP: f32 = 8.0;
const PICTURE: u32 = 20;
/// How much of a held button shows; of one that waits or cannot be pressed.
const HELD: u8 = 200;
const WAITING: u8 = 128;

/// What a push button is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Neutral,
    /// The one Return presses.
    Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Rest,
    Held,
    /// It does nothing now.
    Waiting,
}

impl Look {
    fn on(self, color: Color) -> Color {
        let by = match self {
            Look::Rest => return color,
            Look::Held => HELD,
            Look::Waiting => WAITING,
        };
        Color {
            a: (u32::from(color.a) * u32::from(by) / 255) as u8,
            ..color
        }
    }
}

fn style(color: Color) -> Style {
    Style {
        family: Family::Sans,
        size: tokens::TEXT,
        weight: tokens::MEDIUM,
        color,
    }
}

/// A push button with `label` across `rect`.
pub fn push(
    scene: &mut Scene,
    text: &mut Text,
    rect: Rect,
    label: &str,
    kind: Kind,
    look: Look,
    appearance: Appearance,
) {
    let palette = tokens::palette(appearance);
    let (fill, ink) = match kind {
        Kind::Neutral => (palette.fill, palette.ink),
        Kind::Action => (palette.accent, ON_ACCENT),
    };
    scene.rounded(rect, rect.h / 2.0, look.on(fill));
    let layout = text.layout(label, &style(ink), None);
    scene.text(
        &layout,
        (rect.x + (rect.w - layout.width()) / 2.0).round(),
        (rect.y + (rect.h - layout.height()) / 2.0).round(),
    );
}

/// How wide a button that opens a menu is for its `label` whole.
pub fn chooser_width(text: &mut Text, label: &str) -> f32 {
    let label = text.layout(label, &style(tokens::LIGHT.ink), None).width();
    (LABEL_INSET + label + CARET_GAP + CARET as f32 + CARET_INSET).ceil()
}

/// A button that opens a menu, with the `label` chosen, its `picture`
/// before it if it has one, and a caret; a label too long is cut.
#[allow(clippy::too_many_arguments)]
pub fn chooser(
    scene: &mut Scene,
    text: &mut Text,
    rect: Rect,
    label: &str,
    picture: Option<&IconFiles>,
    look: Look,
    appearance: Appearance,
) {
    let palette = tokens::palette(appearance);
    let ink = palette.ink;
    scene.rounded(rect, rect.h / 2.0, look.on(palette.fill));
    let centred = |size: f32| (rect.y + (rect.h - size) / 2.0).round();
    let mut x = rect.x + LABEL_INSET;
    if let Some(picture) = picture {
        scene.image(picture, x, centred(PICTURE as f32), PICTURE);
        x += PICTURE as f32 + CARET_GAP;
    }
    let caret = rect.x + rect.w - CARET_INSET - CARET as f32;
    let style = style(ink);
    let label = crate::menu::fitted(text, label, &style, caret - CARET_GAP - x);
    let layout = text.layout(&label, &style, None);
    scene.text(&layout, x.round(), centred(layout.height()));
    scene.symbol("caret-down-bold", caret, centred(CARET as f32), CARET, ink);
}

/// A button that is only `symbol`: `chosen` lies on the fill of a chosen
/// one, one that is not `enabled` is greyed.
pub fn symbol(
    scene: &mut Scene,
    rect: Rect,
    symbol: &str,
    chosen: bool,
    enabled: bool,
    appearance: Appearance,
) {
    let palette = tokens::palette(appearance);
    if chosen {
        scene.rounded(rect, tokens::RADIUS_DETAIL, palette.fill_chosen);
    }
    sign(
        scene,
        rect,
        symbol,
        if enabled {
            palette.ink
        } else {
            palette.ink_disabled
        },
    );
}

/// A push button with `symbol` in place of a label: round, as high as those
/// beside it.
pub fn push_symbol(
    scene: &mut Scene,
    rect: Rect,
    symbol: &str,
    look: Look,
    appearance: Appearance,
) {
    let palette = tokens::palette(appearance);
    scene.rounded(rect, rect.h / 2.0, look.on(palette.fill));
    sign(scene, rect, symbol, palette.ink);
}

fn sign(scene: &mut Scene, rect: Rect, symbol: &str, ink: Color) {
    let size = SYMBOL as f32;
    scene.symbol(
        symbol,
        (rect.x + (rect.w - size) / 2.0).round(),
        (rect.y + (rect.h - size) / 2.0).round(),
        SYMBOL,
        ink,
    );
}

/// The keyboard is on what lies at `rect` with corners of `radius`: the
/// outline around it.
pub fn focus(scene: &mut Scene, rect: Rect, radius: f32) {
    let out = tokens::FOCUS_SPACE + tokens::FOCUS_WIDTH;
    let around = Rect {
        x: rect.x - out,
        y: rect.y - out,
        w: rect.w + 2.0 * out,
        h: rect.h + 2.0 * out,
    };
    scene.ring(around, radius + out, tokens::FOCUS_WIDTH, tokens::FOCUS);
}

/// Whether `rect` holds the point.
pub fn holds(rect: Rect, (x, y): (f64, f64)) -> bool {
    let (x, y) = (x as f32, y as f32);
    x >= rect.x && x < rect.x + rect.w && y >= rect.y && y < rect.y + rect.h
}

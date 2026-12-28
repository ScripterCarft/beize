//! A notification's card (ADR 0040), as the shell has it on the screen and in
//! its list, and the lock screen: its measures and the icon at its left. What
//! is written on it is each one's own.

use beize_draw::{Color, IconFiles, Rect, Scene, icon, tokens};

use crate::AppIcon;
use crate::dialog::Badge;

/// As the mock-ups the owner approved (28.12.): a card's width, what lies in
/// it, and between two of them.
pub const WIDTH: f32 = 360.0;
pub const PADDING: f32 = 14.0;
pub const PADDING_RIGHT: f32 = 16.0;
pub const ICON: u32 = 38;
pub const ICON_GAP: f32 = 12.0;
pub const LINE_GAP: f32 = 2.0;
pub const GAP: f32 = tokens::INSET;

#[derive(Clone, Debug, PartialEq)]
pub enum Icon {
    App(Badge),
    /// A symbol on Beize's blue: its own, and a program without an icon.
    Symbol(&'static str),
}

impl Icon {
    pub fn of(app_id: Option<&str>, files: Option<IconFiles>) -> Icon {
        let own = app_id.and_then(AppIcon::of).map(Badge::Own);
        own.or(files.map(Badge::File))
            .map_or(Icon::Symbol("app-window-fill"), Icon::App)
    }

    pub fn draw(&self, scene: &mut Scene, x: f32, y: f32) {
        const TOP: Color = Color::rgb(0x3b97ff);
        const BOTTOM: Color = Color::rgb(0x0064d2);
        const SYMBOL: u32 = 24;
        match self {
            Icon::App(badge) => badge.draw(scene, x, y, ICON),
            Icon::Symbol(name) => {
                let side = ICON as f32;
                let rect = Rect {
                    x,
                    y,
                    w: side,
                    h: side,
                };
                scene.gradient(rect, side * icon::RADIUS, TOP, BOTTOM);
                let to = (side - SYMBOL as f32) / 2.0;
                scene.symbol(name, x + to, y + to, SYMBOL, tokens::ON_ACCENT);
            }
        }
    }
}

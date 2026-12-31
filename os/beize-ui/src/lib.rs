//! Beize UI: the toolkit of Beize's own apps (ADR 0027 §9) – windows on
//! Wayland, drawn with Vulkan through beize-vulkan as the compositor draws;
//! text, symbols and the title bar of every window (ADR 0028 §2) from
//! beize-draw, which the compositor shares; input from the keyboard and
//! the pointer. Its building blocks: `button`, `field`, `menu`, `dialog`,
//! and what shows files, `browse`.

pub mod ahead;
mod app;
pub mod browse;
pub mod button;
pub mod card;
mod clipboard;
mod damage;
mod desktop;
pub mod dialog;
pub mod field;
pub mod gpu;
pub mod input;
pub mod log;
pub mod menu;
mod minutes;
pub mod offscreen;
mod renderer;
pub mod watchdog;
mod window;

pub use app::{
    Align, App, Dispatched, Edge, Events, Over, Overlay, Panel, Place, Popup, Watch, WindowId,
};
pub use beize_draw::titlebar::DOUBLE_CLICK;
pub use beize_draw::{
    AppIcon, Appearance, Cap, Cells, Color, Family, IconFiles, Motion, Photo, Rect, Scene, Spring,
    Strip, Style, Text, draw, icon, measures, text, tokens,
};
pub use desktop::{
    Density, DesktopPlace, DesktopWindow, DesktopWindowId, Glass, GlassShape, MediaKey, Shadow,
    SwitcherEntry, SwitcherNews, VolumeKey,
};
pub use input::{Input, Key, KeyState, Keysym, Modifiers};
pub use minutes::Minutes;
pub use offscreen::{Offscreen, Way};
/// The pointer's images by name (cursor-shape-v1, the CSS names).
pub use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape as CursorShape;

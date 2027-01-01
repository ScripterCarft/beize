//! Frames for other apps' windows (ADR 0028 §2): an app that asks for a
//! frame over xdg-decoration – Qt, Chromium, Electron – gets Beize's title
//! bar from the compositor, the same Beize UI draws on its own windows
//! (beize-draw): the same text, symbols and buttons, drawn the same way
//! into a picture of its own (`VkRenderer::draw_picture`), so the pixels
//! are the same. KWin draws its frames into textures too. Apps that ask
//! for none, or do not use the protocol (GTK, Beize UI), draw their own.
//!
//! The bar lies above the window's content, which keeps its place in the
//! space: the window's frame is its geometry and the bar (`frame`). It is
//! drawn again only when it changes – the title, the width, active or
//! maximized, the pointer on a button – and otherwise shown as it is.
//! Dragged, it moves the window; a double click maximizes it and back; its
//! buttons maximize and close, each on release over it, as Beize UI's; with
//! Alt the green one switches fullscreen. A fullscreen window shows no bar.

use std::cell::RefCell;
use std::time::Instant;

use crate::render::{VkRenderer, VkTexture};
use beize_draw::titlebar::{self, Appearance, Button, Press};
use beize_draw::{Glyphs, Text, TitleBar};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::texture::{TextureBuffer, TextureRenderElement};
use smithay::desktop::Window;
use smithay::desktop::space::SpaceElement;
use smithay::input::pointer::GrabStartData;
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State as XdgState;
use smithay::utils::{
    Buffer, Logical, Physical, Point, Rectangle, Scale, Serial, Size, Transform,
};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
use smithay::wayland::shell::xdg::{ToplevelSurface, XdgToplevelSurfaceData};
use tracing::warn;

use crate::state::State;

/// The left button (linux/input-event-codes.h): the only one the bar acts on.
const BTN_LEFT: u32 = 0x110;

/// The bar's height, as Beize UI's.
pub const HEIGHT: i32 = titlebar::HEIGHT as i32;

/// What the bars share: the fonts and the glyph atlas, on the GPU as a
/// coverage texture. Made with the first bar.
#[derive(Default)]
pub struct Decorations {
    text: Option<Text>,
    /// The fonts could not be read: said once, no bars are drawn.
    failed: bool,
    glyphs: Glyphs,
    atlas: Option<VkTexture>,
    /// The desktop's, for every bar: what an app draws below it, it does
    /// not tell.
    appearance: Appearance,
}

/// A bar's picture and its size in pixels.
type BarPicture = (TextureBuffer<VkTexture>, Size<i32, Buffer>);

/// A window's bar, in its user data.
#[derive(Default)]
struct Bar {
    bar: TitleBar,
    /// The width it was drawn for, its size in pixels at the scale, and its
    /// picture, which the next drawing reuses.
    width: i32,
    pixels: Size<i32, Buffer>,
    picture: Option<TextureBuffer<VkTexture>>,
    texture: Option<VkTexture>,
    /// The pointer changed it: drawn again.
    stale: bool,
}

impl Bar {
    /// Takes what the bar is to show; whether its picture shows something
    /// else, or was drawn for another size.
    fn shows(
        &mut self,
        (width, pixels): (i32, Size<i32, Buffer>),
        title: String,
        active: bool,
        maximized: bool,
        appearance: Appearance,
    ) -> bool {
        let changed = self.stale
            || self.width != width
            || self.pixels != pixels
            || self.bar.title != title
            || self.bar.active != active
            || self.bar.maximized != maximized
            || self.bar.appearance != appearance;
        self.bar.title = title;
        self.bar.active = active;
        self.bar.maximized = maximized;
        self.bar.appearance = appearance;
        changed
    }
}

/// The bar's picture was the old device's (`State::recover_gpu`).
pub fn forget(window: &Window) {
    with_bar(window, |bar| {
        bar.picture = None;
        bar.texture = None;
        bar.stale = true;
    });
}

fn with_bar<T>(window: &Window, f: impl FnOnce(&mut Bar) -> T) -> T {
    // As `windows::with_place`: borrowed only here.
    let bar = window
        .user_data()
        .get_or_insert(|| RefCell::new(Bar::default()));
    f(&mut bar.borrow_mut())
}

/// The window shows the compositor's frame: it asked for it, and its last
/// commit acknowledged it; not in fullscreen.
pub fn decorated(window: &Window) -> bool {
    window.toplevel().is_some_and(|t| {
        let state = t.current_state();
        state.decoration_mode == Some(Mode::ServerSide)
            && !state.states.contains(XdgState::Fullscreen)
    })
}

/// How much the frame adds above the window's content.
pub fn bar_height(window: &Window) -> i32 {
    if decorated(window) { HEIGHT } else { 0 }
}

/// Where a window's content of `geometry` and its bar lie together.
pub fn frame(window: &Window, geometry: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
    let bar = bar_height(window);
    Rectangle::new(
        (geometry.loc.x, geometry.loc.y - bar).into(),
        (geometry.size.w, geometry.size.h + bar).into(),
    )
}

/// The frame in pixels on a screen of `scale`: from the content's place
/// as its surface lies (`content_on`), the bar above it a whole number of
/// pixels high – so the corners' mask, the bar and the content share their
/// edges at any factor.
pub fn frame_on(
    window: &Window,
    geometry: Rectangle<i32, Logical>,
    scale: Scale<f64>,
) -> Rectangle<i32, Physical> {
    let content = crate::scale::rect(geometry, scale);
    let bar = crate::scale::pixels(bar_height(window), scale);
    Rectangle::new(
        (content.loc.x, content.loc.y - bar).into(),
        (content.size.w, content.size.h + bar).into(),
    )
}

/// What lies under the pointer of a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Content,
    Bar,
}

impl State {
    /// The topmost window under `at`, and whether its content or its bar.
    pub fn window_under(&self, at: Point<f64, Logical>) -> Option<(Window, Hit)> {
        if self.locked() {
            return None;
        }
        self.space
            .elements()
            .rev()
            .find_map(|window| self.hit(window, at).map(|hit| (window.clone(), hit)))
    }

    /// Whether `at` lies on `window`'s content or bar.
    pub fn hit(&self, window: &Window, at: Point<f64, Logical>) -> Option<Hit> {
        let geometry = self.space.element_geometry(window)?;
        if self.bar_at(window, geometry, at).is_some() {
            return Some(Hit::Bar);
        }
        let origin = self.space.element_location(window)? - window.geometry().loc;
        window
            .is_in_input_region(&(at - origin.to_f64()))
            .then_some(Hit::Content)
    }

    /// `at` on the bar of `window` (content at `geometry`), relative to the
    /// bar's top left.
    fn bar_at(
        &self,
        window: &Window,
        geometry: Rectangle<i32, Logical>,
        at: Point<f64, Logical>,
    ) -> Option<(f64, f64)> {
        if !decorated(window) {
            return None;
        }
        let (x, y) = (
            at.x - f64::from(geometry.loc.x),
            at.y - f64::from(geometry.loc.y),
        );
        let inside =
            x >= 0.0 && x < f64::from(geometry.size.w) && (-f64::from(HEIGHT)..0.0).contains(&y);
        inside.then_some((x, y + f64::from(HEIGHT)))
    }

    /// The pointer moved to `at`: the button under it lights up, the others
    /// go out.
    /// Whether a bar looks different now.
    pub fn bar_hover(&mut self, at: Point<f64, Logical>) -> bool {
        let mut changed = false;
        let top = self
            .window_under(at)
            .filter(|(_, hit)| *hit == Hit::Bar)
            .map(|(window, _)| window);
        for window in self.space.elements().filter(|w| decorated(w)) {
            let Some(geometry) = self.space.element_geometry(window) else {
                continue;
            };
            let on = (Some(window) == top.as_ref())
                .then(|| self.bar_at(window, geometry, at))
                .flatten();
            with_bar(window, |bar| {
                if bar.bar.hover(geometry.size.w as f32, on) {
                    bar.stale = true;
                    changed = true;
                }
            });
        }
        changed
    }

    /// A press on `window`'s bar, already active: a drag moves it, a double
    /// click maximizes it or back; on a button, the release decides.
    pub fn bar_press(&mut self, window: &Window, button: u32, serial: Serial) {
        let Some(geometry) = self.space.element_geometry(window) else {
            return;
        };
        let Some((x, y)) = self.bar_at(window, geometry, self.pointer) else {
            return;
        };
        if button != BTN_LEFT {
            return;
        }
        let press = with_bar(window, |bar| {
            bar.stale = true;
            bar.bar.press(geometry.size.w as f32, x, y, Instant::now())
        });
        let Some(toplevel) = window.toplevel().cloned() else {
            return;
        };
        match press {
            Press::Button => {}
            Press::Move => {
                let start = GrabStartData {
                    focus: None,
                    button,
                    location: self.pointer,
                };
                self.move_from_bar(window.clone(), start, serial);
            }
            Press::ToggleMaximized => self.toggle_maximized(&toplevel),
        }
    }

    /// The left button came up: a bar's button acts if it went down on it
    /// and the pointer is still there.
    pub fn bar_release(&mut self, button: u32) {
        if button != BTN_LEFT {
            return;
        }
        let windows: Vec<Window> = self.space.elements().cloned().collect();
        for window in windows {
            let (holding, released) = with_bar(&window, |bar| {
                let holding = bar.bar.holding();
                bar.stale |= holding;
                (holding, holding.then(|| bar.bar.release()).flatten())
            });
            // Drawn as let go, also if the press does nothing.
            if holding {
                self.changed();
            }
            let Some(toplevel) = window.toplevel().cloned() else {
                continue;
            };
            match released {
                Some(Button::Close) => self.close(&window),
                // With Alt (the option key) fullscreen, as Beize UI's.
                Some(Button::Maximize) if self.keyboard.modifier_state().alt => {
                    self.toggle_fullscreen(&toplevel);
                }
                Some(Button::Maximize) => self.toggle_maximized(&toplevel),
                Some(Button::Minimize) => self.minimize(&window),
                None => {}
            }
        }
    }

    pub fn toggle_maximized(&mut self, toplevel: &ToplevelSurface) {
        if toplevel
            .current_state()
            .states
            .contains(XdgState::Maximized)
        {
            self.unmaximize(toplevel, None);
        } else {
            self.maximize(toplevel);
        }
    }
}

impl Decorations {
    /// The bars are drawn in the desktop's `appearance` from now on.
    pub fn set_appearance(&mut self, appearance: crate::backdrop::Appearance) {
        self.appearance = match appearance {
            crate::backdrop::Appearance::Light => Appearance::Light,
            crate::backdrop::Appearance::Dark => Appearance::Dark,
        };
    }

    /// The bars of the windows in `windows` (with their content's
    /// geometry, front to back), drawn where they changed, as elements
    /// for a frame of `scale`. The atlas starting over invalidates the bars
    /// drawn before in this round: they are drawn again in the next.
    ///
    /// Drawn at the factor as Beize UI draws its own (ADR 0034 §5), as
    /// many pixels as `frame_on`'s bar: right on the content.
    pub fn elements(
        &mut self,
        renderer: &mut VkRenderer,
        windows: &[(Window, Rectangle<i32, Logical>)],
        scale: Scale<f64>,
        alpha: f32,
    ) -> Vec<(Window, TextureRenderElement<VkTexture>)> {
        let mut elements = Vec::new();
        let mut drawn = Vec::new();
        for (window, geometry) in windows {
            if !decorated(window) {
                continue;
            }
            let generation = self.glyphs.generation();
            match self.picture(renderer, window, geometry.size.w, scale) {
                Ok(Some((picture, pixels))) => {
                    // On a whole pixel, its pixels the screen's, as large
                    // as the bar in points.
                    let frame = frame_on(window, *geometry, scale);
                    let size = (geometry.size.w, HEIGHT).into();
                    let whole = (f64::from(pixels.w), f64::from(pixels.h));
                    elements.push((
                        window.clone(),
                        TextureRenderElement::from_texture_buffer(
                            frame.loc.to_f64(),
                            &picture,
                            Some(alpha),
                            Some(Rectangle::from_size(whole.into())),
                            Some(size),
                            Kind::Unspecified,
                        ),
                    ));
                }
                Ok(None) => {}
                Err(e) => warn!("drawing a title bar: {e}"),
            }
            if self.glyphs.generation() != generation {
                for earlier in &drawn {
                    with_bar(earlier, |bar: &mut Bar| bar.stale = true);
                }
            }
            drawn.push(window.clone());
        }
        elements
    }

    /// The bar's picture, drawn again if it changed; None without fonts.
    fn picture(
        &mut self,
        renderer: &mut VkRenderer,
        window: &Window,
        width: i32,
        scale: Scale<f64>,
    ) -> crate::error::Result<Option<BarPicture>> {
        // Its size in pixels: as wide as the content, `frame_on`'s height.
        let pixels: Size<i32, Buffer> = (
            crate::scale::pixels(width, scale),
            crate::scale::pixels(HEIGHT, scale),
        )
            .into();
        let Some(toplevel) = window.toplevel() else {
            return Ok(None);
        };
        let states = toplevel.current_state().states;
        let title = with_states(toplevel.wl_surface(), |s| {
            s.data_map
                .get::<XdgToplevelSurfaceData>()
                .and_then(|d| d.lock().ok().and_then(|d| d.title.clone()))
        })
        .map(|title| beize_draw::text::title_line(&title))
        .unwrap_or_default();
        let active = states.contains(XdgState::Activated);
        let maximized = states.contains(XdgState::Maximized);
        let appearance = self.appearance;
        let changed = with_bar(window, |bar| {
            bar.shows((width, pixels), title, active, maximized, appearance)
                || bar.picture.is_none()
        });
        if !changed {
            return Ok(with_bar(window, |bar| bar.picture.clone()).map(|p| (p, pixels)));
        }
        if width <= 0 {
            return Ok(None);
        }
        let Some(text) = self.text() else {
            return Ok(None);
        };
        let scene = with_bar(window, |bar| bar.bar.draw(text, width as f32));
        let atlas = match &self.atlas {
            Some(atlas) => atlas.clone(),
            None => {
                let atlas = renderer.coverage_texture(beize_draw::glyphs::ATLAS_SIZE)?;
                self.atlas = Some(atlas.clone());
                atlas
            }
        };
        let quads = scene
            .quads(
                &mut self.glyphs,
                beize_draw::Atlases {
                    coverage: atlas.slot(),
                    colour: None,
                },
                scale.x as f32,
            )
            .ok_or_else(|| crate::error::error("the bar's glyphs do not fit"))?;
        for (placed, coverage) in self.glyphs.take_uploads() {
            let rect = Rectangle::new(
                (placed.x as i32, placed.y as i32).into(),
                (placed.w as i32, placed.h as i32).into(),
            );
            renderer.write_coverage(&atlas, rect, &coverage)?;
        }
        let size = pixels;
        let old = with_bar(window, |bar| bar.texture.clone());
        let texture = renderer.draw_picture(size, quads, scene.blend().to_vec(), old)?;
        // Opaque: the bar fills its rectangle (round corners come with b4).
        let picture = TextureBuffer::from_texture(
            renderer,
            texture.clone(),
            1,
            Transform::Normal,
            Some(vec![Rectangle::from_size(size)]),
        );
        with_bar(window, |bar| {
            bar.width = width;
            bar.pixels = pixels;
            bar.stale = false;
            bar.picture = Some(picture.clone());
            bar.texture = Some(texture);
        });
        Ok(Some((picture, pixels)))
    }

    fn text(&mut self) -> Option<&mut Text> {
        if self.text.is_none() && !self.failed {
            match Text::new() {
                Ok(text) => self.text = Some(text),
                Err(e) => {
                    warn!("the fonts for title bars: {e}; drawing none");
                    self.failed = true;
                }
            }
        }
        self.text.as_mut()
    }
}

/// Apps that ask get the compositor's frame; one that leaves the choice to
/// it gets it too, as KWin decides. Beize UI and GTK ask for none (they do
/// not use the protocol) and draw their own.
impl XdgDecorationHandler for State {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        self.set_decoration(&toplevel, Mode::ServerSide);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: Mode) {
        self.set_decoration(&toplevel, mode);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.set_decoration(&toplevel, Mode::ServerSide);
    }
}

impl State {
    fn set_decoration(&mut self, toplevel: &ToplevelSurface, mode: Mode) {
        let (area, all) = (self.window_area(), self.maximized_area());
        let bar = if mode == Mode::ServerSide { HEIGHT } else { 0 };
        toplevel.with_pending_state(|state| {
            state.decoration_mode = Some(mode);
            // What is left for the content, below the bar.
            state.bounds = Some((area.size.w, area.size.h - bar).into());
            if state.states.contains(XdgState::Maximized) {
                state.size = Some((all.size.w, all.size.h - bar).into());
            }
        });
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_is_drawn_again_for_each_thing_it_shows() {
        type Shows = (i32, i32, &'static str, bool, bool, Appearance);
        fn shows(bar: &mut Bar, what: Shows) -> bool {
            let (width, high, title, active, maximized, appearance) = what;
            let size = (width, Size::from((width, high)));
            bar.shows(size, title.to_owned(), active, maximized, appearance)
        }
        let first = (300, 36, "Notes", true, false, Appearance::Light);
        let drawn = || {
            let mut bar = Bar::default();
            (bar.width, bar.pixels) = (300, Size::from((300, 36)));
            assert!(shows(&mut bar, first), "never drawn");
            assert!(!shows(&mut bar, first), "nothing changed");
            bar
        };
        for other in [
            (301, 36, "Notes", true, false, Appearance::Light),
            (300, 54, "Notes", true, false, Appearance::Light),
            (300, 36, "Mail", true, false, Appearance::Light),
            (300, 36, "Notes", false, false, Appearance::Light),
            (300, 36, "Notes", true, true, Appearance::Light),
            (300, 36, "Notes", true, false, Appearance::Dark),
        ] {
            assert!(shows(&mut drawn(), other), "{other:?}");
        }
        let mut touched = drawn();
        touched.stale = true;
        assert!(shows(&mut touched, first), "the pointer changed it");
    }
}

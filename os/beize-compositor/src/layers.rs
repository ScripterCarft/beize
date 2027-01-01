//! Panels of Beize's shell (wlr-layer-shell, ADR 0028 §1): the menu bar,
//! later the dock. Only the shell gets the protocol (`trust`). Panels lie
//! above the windows (layers top and overlay) or below them (background,
//! bottom); a panel's exclusive zone keeps windows out of its strip, so
//! windows fill what is left of the screen.
//!
//! An overlay (a dialog, the window switcher) lies above all and is not a
//! band. One that takes the keyboard has it when it opens, and again after a
//! click on it; a click on a window takes it (`State::focus`), so typing
//! never reaches a dialog behind what looks active (macOS' alerts).
//!
//! With a fullscreen window in front, the panels above the windows hide
//! and their strips stay where they are (no window moves); the pointer at
//! the screen's top or bottom edge shows the panels along it until it
//! leaves their strip, as macOS shows its menu bar and dock (`reveal`).
//! With a maximized window on the screen the dock alone does so, and the
//! window reaches the screen's bottom (ADR 0028 §2); at the first pixel of the
//! edge and without a delay, for who throws the pointer down to click.
//!
//! When the shell fails, its panels stay as last drawn until a new shell
//! is ready (`State::keep_panels`).

use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::delegate_layer_shell;
use smithay::desktop::{LayerSurface, WindowSurfaceType, layer_map_for_output};
use smithay::output::Output;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::{wl_output::WlOutput, wl_surface::WlSurface};
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::wlr_layer::{
    Layer, LayerSurface as WlrLayerSurface, LayerSurfaceData, WlrLayerShellHandler,
    WlrLayerShellState,
};
use smithay::wayland::shell::xdg::PopupSurface;
use tracing::{info, warn};

use crate::state::State;

/// On a surface: a panel of the shell's, not the lock screen's.
struct OfShell;

impl WlrLayerShellHandler for State {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell
    }

    fn new_layer_surface(
        &mut self,
        surface: WlrLayerSurface,
        _output: Option<WlOutput>,
        layer: Layer,
        namespace: String,
    ) {
        // One screen: a panel goes there, whichever it named.
        let Some(output) = self.output.clone() else {
            surface.send_close();
            return;
        };
        info!("panel {namespace} ({layer:?})");
        // Kept with the surface: once its client is gone, nothing else says
        // whose it was (`layer_destroyed`).
        if !crate::lock::is_locks(surface.wl_surface()) {
            with_states(surface.wl_surface(), |states| {
                states.data_map.insert_if_missing(|| OfShell);
            });
        }
        let mut map = layer_map_for_output(&output);
        if let Err(e) = map.map_layer(&LayerSurface::new(surface, namespace)) {
            warn!("a panel: {e}");
        }
    }

    /// A menu of the shell's: placed now that its parent, the panel, is
    /// known (`get_popup` comes after the popup was made).
    fn new_popup(&mut self, _parent: WlrLayerSurface, popup: PopupSurface) {
        crate::shell::unconstrain(self, &popup);
    }

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        let gone = surface.wl_surface();
        let locks = self.lock_surface_gone(gone);
        self.overlay_done(gone);
        let Some(output) = self.output.clone() else {
            return;
        };
        // The shell failed: its connection is gone before its objects
        // (wayland-backend), its panels stay until a new one is ready. Not
        // for a lock screen, one sent away while not locked either: no new
        // shell comes for it, its panels lay twice for `SHELL_WAIT`.
        let shells = with_states(gone, |states| states.data_map.get::<OfShell>().is_some());
        if shells && !locks && self.display.get_client(gone.id()).is_err() {
            self.keep_panels();
        }
        // A dialog goes as its picture, while its buffer is there.
        if let Some(place) = place_of(self, gone) {
            self.close_dialog_picture(gone, place);
        }
        {
            let mut map = layer_map_for_output(&output);
            let gone = map
                .layers()
                .find(|l| l.layer_surface() == &surface)
                .cloned();
            if let Some(gone) = gone {
                map.unmap_layer(&gone);
            }
        }
        self.arrange_windows();
        self.changed();
        // It may have lain under the pointer, which is over what is there now.
        crate::input::refresh_pointer(self);
    }
}

delegate_layer_shell!(State);

/// After a commit: the first configure of a new panel, which the protocol
/// wants only after the client's initial commit, and the panels' places –
/// which may change the room left for windows.
pub fn committed(state: &mut State, surface: &WlSurface) {
    let Some(output) = state.output.clone() else {
        return;
    };
    let (zone_changed, new) = {
        let mut map = layer_map_for_output(&output);
        if map
            .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
            .is_none()
        {
            return;
        }
        let before = map.non_exclusive_zone();
        map.arrange();
        let initial_sent = with_states(surface, |states| {
            states
                .data_map
                .get::<LayerSurfaceData>()
                .and_then(|data| data.lock().ok().map(|d| d.initial_configure_sent))
                .unwrap_or(true)
        });
        let asked_anew = asked_anew(surface);
        // The first configure; and an answer to every new request (size,
        // anchor, margin), also one that changes nothing – a size larger
        // than the screen is cut to it, as it was –, so the client knows
        // which of its requests the size it has answers (Smithay's arrange
        // configures only a changed size).
        if (!initial_sent || asked_anew)
            && let Some(layer) = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
        {
            layer.layer_surface().send_configure();
        }
        (map.non_exclusive_zone() != before, !initial_sent)
    };
    if zone_changed {
        state.arrange_windows();
    }
    match (takes_keyboard_now(&output, surface), new) {
        (Some(true), _) => state.give_overlay_keyboard(surface.clone()),
        (Some(false), false) => state.overlay_done(surface),
        _ => {}
    }
    panel_shown(&output, surface);
    overlay_opened(state, &output, surface);
}

/// What a panel's client asked for last: its size, anchor and margin.
type Asked = (
    smithay::utils::Size<i32, Logical>,
    smithay::wayland::shell::wlr_layer::Anchor,
    (i32, i32, i32, i32),
);

/// What a panel's client asked for, as last seen (`asked_anew`).
struct LastAsked(std::sync::Mutex<Option<Asked>>);

/// Whether the panel's client asked for something new with this commit;
/// the first commit counts as new.
fn asked_anew(surface: &WlSurface) -> bool {
    use smithay::wayland::shell::wlr_layer::LayerSurfaceCachedState;
    with_states(surface, |states| {
        let asked = {
            let mut cached = states.cached_state.get::<LayerSurfaceCachedState>();
            let c = cached.current();
            (
                c.size,
                c.anchor,
                (c.margin.top, c.margin.right, c.margin.bottom, c.margin.left),
            )
        };
        states
            .data_map
            .insert_if_missing_threadsafe(|| LastAsked(std::sync::Mutex::new(None)));
        let Some(Ok(mut last)) = states.data_map.get::<LastAsked>().map(|l| l.0.lock()) else {
            return true;
        };
        let anew = last.as_ref() != Some(&asked);
        *last = Some(asked);
        anew
    })
}

/// Marks a panel whose first picture came.
struct PanelShown;

/// A panel's first picture: from now on it is on the screen and takes
/// clicks – a shell started anew replaces the old panels so. Said once, for
/// the tests' waits (`panel shown <namespace>`), with the picture's size and
/// the panel's place, in points: a test reads where it first showed from
/// this line, without taking pictures of the screen.
fn panel_shown(output: &Output, surface: &WlSurface) {
    let Some(drawn) = with_renderer_surface_state(surface, |s| s.surface_size()).flatten() else {
        return;
    };
    if !with_states(surface, |s| s.data_map.insert_if_missing(|| PanelShown)) {
        return;
    }
    let map = layer_map_for_output(output);
    if let Some(layer) = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL) {
        let place = map.layer_geometry(layer).unwrap_or_default();
        info!(
            "panel shown {} {}x{} at {},{} in {}x{}",
            layer.namespace(),
            drawn.w,
            drawn.h,
            place.loc.x,
            place.loc.y,
            place.size.w,
            place.size.h,
        );
    }
}

/// Marks an overlay that showed, so its first showing counts once.
struct Opened;

/// Whether `surface` is an overlay that takes the keyboard. It has it as
/// soon as its client asked for it, before its first picture: a key right
/// after the click that opened a dialog is meant for the dialog, not for
/// what lies behind it (22.12.: Escape after the lock screen's "Shut Down…"
/// was lost). As macOS, where such a key waits for the new key window.
fn takes_keyboard(output: &Output, surface: &WlSurface) -> bool {
    layer_map_for_output(output)
        .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
        .is_some_and(|l| l.layer() == Layer::Overlay && l.can_receive_keyboard_focus())
}

/// The overlays that want the keyboard, the one that has it last.
pub struct Overlays<T>(Vec<T>);

impl<T> Default for Overlays<T> {
    fn default() -> Overlays<T> {
        Overlays(Vec::new())
    }
}

impl<T: PartialEq> Overlays<T> {
    pub fn top(&self) -> Option<&T> {
        self.0.last()
    }

    fn takes(&mut self, overlay: T) {
        self.0.retain(|o| *o != overlay);
        self.0.push(overlay);
    }

    /// `overlay` wants it no more; whether it had it.
    fn done(&mut self, overlay: &T) -> bool {
        let had = self.top() == Some(overlay);
        self.0.retain(|o| o != overlay);
        had
    }

    /// The person went to a window.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Whether an overlay took the keyboard, as last seen.
struct TookKeyboard(std::sync::atomic::AtomicBool);

/// `takes_keyboard`, if that is new.
fn takes_keyboard_now(output: &Output, surface: &WlSurface) -> Option<bool> {
    let takes = takes_keyboard(output, surface);
    let took = with_states(surface, |states| {
        let took = states
            .data_map
            .get_or_insert_threadsafe(|| TookKeyboard(false.into()));
        took.0.swap(takes, std::sync::atomic::Ordering::Relaxed)
    });
    (takes != took).then_some(takes)
}

/// An overlay's first showing: the pointer is over it now, so a click goes
/// to it and not to what it hides.
fn overlay_opened(state: &mut State, output: &Output, surface: &WlSurface) {
    let overlay = layer_map_for_output(output)
        .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
        .is_some_and(|l| l.layer() == Layer::Overlay);
    let shows = with_renderer_surface_state(surface, |s| s.buffer().is_some()).unwrap_or(false);
    if !overlay || !shows {
        return;
    }
    let first = with_states(surface, |states| {
        states.data_map.insert_if_missing_threadsafe(|| Opened)
    });
    if first {
        // A dialog of the shell's appears (ADR 0032).
        if crate::animation::is_dialog(surface) && state.shows() {
            state.animations.appear(surface);
        }
        // The switcher (since 0.5.131, the owner), the level display.
        if crate::animation::fades(surface).is_some() && state.shows() {
            state.animations.fade_in(surface);
        }
        crate::input::refresh_pointer(state);
    }
}

/// The edge of the screen a panel lies along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Bottom,
}

/// Which edge of `screen` a panel at `place` lies along: the nearer one.
pub fn side(screen: Rectangle<i32, Logical>, place: Rectangle<i32, Logical>) -> Side {
    if place.loc.y + place.size.h / 2 < screen.loc.y + screen.size.h / 2 {
        Side::Top
    } else {
        Side::Bottom
    }
}

impl State {
    /// The overlay `surface` has the keyboard. Under a menu of the shell's, it gets it
    /// when the grab ends (`popup_grab_ended`).
    pub fn give_overlay_keyboard(&mut self, surface: WlSurface) {
        if !crate::lock::is_locks(&surface) {
            self.overlay_keyboard.takes(surface.clone());
            self.end_apps_menus();
        } else if self.locked() {
            self.lock_screen_takes_keyboard(&surface);
        } else {
            // On its way out.
            return;
        }
        self.set_keyboard(Some(surface));
    }

    /// The overlay `surface` has done with the keyboard, or is gone: back to the one
    /// below it, and only without any to the window. An app that has Beize ask for its
    /// microphone over the dialog for the password, and then no more, would read the
    /// rest of that.
    fn overlay_done(&mut self, surface: &WlSurface) {
        if !self.overlay_keyboard.done(surface) {
            return;
        }
        if let Some(below) = self.overlay_keyboard.top().cloned() {
            self.set_keyboard(Some(below));
        } else {
            let active = self.active_window();
            self.focus(active);
        }
    }

    /// A press at `at` on an overlay that takes the keyboard gives it back.
    pub fn press_on_overlay(&mut self, at: Point<f64, Logical>) {
        let Some(output) = self.output.clone() else {
            return;
        };
        let surface = {
            let map = layer_map_for_output(&output);
            map.layers_on(Layer::Overlay).rev().find_map(|panel| {
                let place = map.layer_geometry(panel)?;
                (place.to_f64().contains(at) && panel.can_receive_keyboard_focus())
                    .then(|| panel.wl_surface().clone())
            })
        };
        if let Some(surface) = surface {
            self.give_overlay_keyboard(surface);
        }
    }

    /// Whether the topmost window is fullscreen: the panels above the
    /// windows show only when revealed.
    pub fn fullscreen_in_front(&self) -> bool {
        self.space
            .elements()
            .last()
            .is_some_and(crate::windows::fullscreen)
    }

    /// Whether a maximized window is on the screen, whatever lies over it: a
    /// dialog brings no dock.
    pub fn maximized_shows(&self) -> bool {
        self.space.elements().any(crate::windows::maximized)
    }

    /// Whether the panels above the windows along `edge` show only when
    /// revealed.
    fn hides(&self, edge: Side) -> bool {
        self.fullscreen_in_front() || edge == Side::Bottom && self.maximized_shows()
    }

    /// Whether the dock is out of the way whether `window` is on the screen or
    /// not: another one keeps it there.
    pub fn dock_away_beside(&self, window: &smithay::desktop::Window) -> bool {
        let others = || self.space.elements().filter(|w| *w != window);
        self.revealed != Some(Side::Bottom)
            && (others().any(crate::windows::maximized)
                || others().next_back().is_some_and(crate::windows::fullscreen))
    }

    /// Whether the panels above the windows along `edge` show now.
    pub fn edge_shown(&self, edge: Side) -> bool {
        !self.hides(edge) || self.revealed == Some(edge)
    }

    /// Whether a panel above the windows at `place` shows now.
    pub fn panel_shown(&self, place: Rectangle<i32, Logical>) -> bool {
        self.edge_shown(side(self.screen_area(), place))
    }

    /// The strip the panels above the windows along `edge` take, from the
    /// screen's edge across; None without such panels.
    pub fn band(&self, edge: Side) -> Option<Rectangle<i32, Logical>> {
        if let Some(kept) = self.kept_band(edge) {
            return kept;
        }
        let output = self.output.as_ref()?;
        let screen = self.screen_area();
        let map = layer_map_for_output(output);
        let mut band: Option<Rectangle<i32, Logical>> = None;
        for panel in map.layers_on(Layer::Top) {
            let Some(place) = map.layer_geometry(panel) else {
                continue;
            };
            if side(screen, place) != edge {
                continue;
            }
            let strip = match edge {
                Side::Top => Rectangle::new(
                    screen.loc,
                    (screen.size.w, place.loc.y + place.size.h - screen.loc.y).into(),
                ),
                Side::Bottom => Rectangle::new(
                    (screen.loc.x, place.loc.y).into(),
                    (screen.size.w, screen.loc.y + screen.size.h - place.loc.y).into(),
                ),
            };
            band = Some(band.map_or(strip, |b| b.merge(strip)));
        }
        band
    }

    /// Where the panels hide (`hides`): the pointer at the screen's top or
    /// bottom edge shows those along it, until it leaves their strip – not
    /// with a button held, which drags a window or marks text down there. True
    /// if what shows changed.
    pub fn reveal(&mut self) -> bool {
        let edges = [Side::Top, Side::Bottom];
        let hiding = edges.map(|edge| self.hides(edge));
        let hides = |edge: &Side| hiding[*edge as usize];
        let at = self.pointer;
        let screen = self.screen_area().to_f64();
        // An open menu keeps the panels it belongs to, until it closes (as
        // macOS' menu bar over a fullscreen window).
        let menu_open = self.popup_grab.as_ref().is_some_and(|g| !g.has_ended());
        let inside = |edge| menu_open || self.band(edge).is_some_and(|b| b.to_f64().contains(at));
        // On the edge's row of pixels: a mouse stops at its last pixel, an
        // absolute device (tablet, remote desktop) lands within it.
        let at_edge = if at.y < screen.loc.y + 1.0 {
            Some(Side::Top)
        } else if at.y >= screen.loc.y + screen.size.h - 1.0 {
            Some(Side::Bottom)
        } else {
            None
        };
        let held = self
            .seat
            .get_pointer()
            .is_some_and(|pointer| pointer.is_grabbed());
        let revealed = self
            .revealed
            .filter(|edge| hides(edge) && inside(*edge))
            .or_else(|| {
                // The window just came – a click in the dock brought it: the
                // panels under the pointer stay.
                let new = |edge: &Side| hides(edge) && !self.hiding[*edge as usize];
                edges.into_iter().find(|edge| new(edge) && inside(*edge))
            })
            .or(at_edge.filter(|edge| hides(edge) && !held));
        self.hiding = hiding;
        if revealed == self.revealed {
            return false;
        }
        self.revealed = revealed;
        info!("panels at an edge: {revealed:?}");
        self.changed();
        true
    }
}

/// Where the panel with the surface `surface` lies, if it is one.
pub fn place_of(state: &State, surface: &WlSurface) -> Option<Rectangle<i32, Logical>> {
    let map = layer_map_for_output(state.output.as_ref()?);
    let panel = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)?;
    map.layer_geometry(panel)
}

/// The panel surface under `at` on `layers`, front to back, and where that
/// surface lies; only panels `shown` at their place. A panel's popups – the
/// shell's menus – reach beyond its place and lie in front of it.
pub fn surface_under(
    output: &Output,
    layers: &[Layer],
    at: Point<f64, Logical>,
    shown: impl Fn(&LayerSurface, Rectangle<i32, Logical>) -> bool,
) -> Option<(WlSurface, Point<f64, Logical>)> {
    let map = layer_map_for_output(output);
    layers.iter().find_map(|&layer| {
        map.layers_on(layer).rev().find_map(|panel| {
            let place = map.layer_geometry(panel)?;
            if !shown(panel, place) {
                return None;
            }
            let within = at - place.loc.to_f64();
            panel
                .surface_under(within, WindowSurfaceType::POPUP)
                .or_else(|| {
                    place.to_f64().contains(at).then(|| {
                        panel.surface_under(
                            within,
                            WindowSurfaceType::TOPLEVEL | WindowSurfaceType::SUBSURFACE,
                        )
                    })?
                })
                .map(|(surface, offset)| (surface, (offset + place.loc).to_f64()))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyboard_goes_back_to_the_dialog_below() {
        let mut overlays = Overlays::default();
        overlays.takes("password");
        overlays.takes("question");
        assert_eq!(overlays.top(), Some(&"question"));
        assert!(overlays.done(&"question"));
        assert_eq!(overlays.top(), Some(&"password"));
        // One below goes: the one above has it still, and no window after it.
        overlays.takes("question");
        assert!(!overlays.done(&"password"));
        assert_eq!(overlays.top(), Some(&"question"));
        // Clicked again it is on top, once.
        overlays.takes("password");
        overlays.takes("question");
        assert!(overlays.done(&"question") && overlays.done(&"password"));
        assert_eq!(overlays.top(), None);
        overlays.takes("password");
        overlays.clear();
        assert!(overlays.top().is_none() && !overlays.done(&"password"));
    }
}

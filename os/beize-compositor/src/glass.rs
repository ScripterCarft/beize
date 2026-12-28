//! Where clients want Beize glass (beize-app-v1, `beize_glass_v1`; ADR 0033
//! §6): rounded rectangles below parts of a panel, of a popup or of a
//! dialog's window (`window_has`), at one of
//! three densities, with a shadow or not, as macOS' WindowServer draws a
//! material below a view for any app. Shapes, density and shadow are the
//! surface's double-buffered state, applied with its commit (Smithay's
//! cached state); the glass itself is drawn by `backdrop`.
//!
//! An app's glass stays inside its own surface (`confined`). Shapes are
//! limited for every client.

use std::cell::RefCell;

use beize_protocols::app::server::beize_glass_manager_v1::{self, BeizeGlassManagerV1};
use beize_protocols::app::server::beize_glass_v1::{self, BeizeGlassV1};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::compositor::{Cacheable, get_role, with_states};
use smithay::wayland::shell::xdg::XDG_TOPLEVEL_ROLE;

use crate::state::{ClientState, State};

/// A glass: in the surface's coordinates, with round corners, whether a
/// rim of light runs along it, and how much of it shows, 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub rect: Rectangle<i32, Logical>,
    pub radius: f32,
    pub rim: bool,
    pub opacity: f32,
}

/// What a glass shows: Beize glass at one of its densities
/// (`beize_glass_v1.density`), or the snap preview's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Material {
    /// The menu bar's.
    #[default]
    Thin,
    /// The dock's.
    Medium,
    /// Menus, dialogs, Alt+Tab, the control center.
    Dense,
    /// The place a dragged window would snap to (`Backdrop::snap_preview`); no
    /// client asks for it.
    Preview,
}

/// The shadow below a glass's shapes (`beize_glass_v1.shadow`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Height {
    #[default]
    None,
    Floating,
    Resting,
}

/// The most shapes a glass has: more than the control center's tiles, so a
/// client cannot make a frame's glass as long as it likes.
const MAX_SHAPES: usize = 32;

/// Offers the glass to every client.
pub fn offer(display: &DisplayHandle) {
    display.create_global::<State, BeizeGlassManagerV1, _>(1, ());
}

fn send_appearance(manager: &BeizeGlassManagerV1, appearance: crate::backdrop::Appearance) {
    manager.appearance(match appearance {
        crate::backdrop::Appearance::Light => beize_glass_manager_v1::Appearance::Light,
        crate::backdrop::Appearance::Dark => beize_glass_manager_v1::Appearance::Dark,
    });
}

impl State {
    /// Every app hears the new appearance (`shell_v1::set_appearance`).
    pub fn tell_appearance(&mut self) {
        self.glass_managers.retain(Resource::is_alive);
        for manager in &self.glass_managers {
            send_appearance(manager, self.appearance);
        }
    }
}

/// Whether `client` is an app, not the shell or the lock screen (`trust`).
fn is_app(client: &Client) -> bool {
    !client
        .get_data::<ClientState>()
        .is_some_and(ClientState::beizes)
}

/// Whether `client` is an app in a sandbox: its windows cannot look like
/// Beize's own dialogs, which ask the person for something.
fn is_sandboxed(client: &Client) -> bool {
    client
        .get_data::<ClientState>()
        .is_some_and(|data| data.sandboxed.is_some())
}

/// Refuses the window with `surface` if an app in a sandbox ordered glass for
/// it before it was one: after, `get_glass` refuses it.
pub fn refuse_window(surface: &WlSurface) {
    if !surface.client().is_some_and(|client| is_sandboxed(&client)) {
        return;
    }
    let glass = with_states(surface, |states| {
        let has = states.data_map.get::<HasGlass>()?;
        has.0.borrow().clone().filter(Resource::is_alive)
    });
    if let Some(glass) = glass {
        glass.post_error(
            beize_glass_manager_v1::Error::BadSurface,
            "an app in a sandbox gets no glass below its windows",
        );
    }
}

/// Whether the window with `surface` lies on glass of its own: a dialog of
/// one of Beize's programs. The glass is its frame, with its corners and its
/// shadow, and it comes and goes as the shell's dialogs do.
pub fn window_has(surface: &WlSurface) -> bool {
    surface.is_alive()
        && with_states(surface, |states| {
            !states
                .cached_state
                .get::<GlassState>()
                .current()
                .shapes
                .is_empty()
        })
}

impl GlobalDispatch<BeizeGlassManagerV1, ()> for State {
    fn bind(
        state: &mut State,
        _: &DisplayHandle,
        _: &Client,
        resource: New<BeizeGlassManagerV1>,
        _: &(),
        data_init: &mut DataInit<'_, State>,
    ) {
        let manager = data_init.init(resource, ());
        send_appearance(&manager, state.appearance);
        state.glass_managers.push(manager);
    }
}

/// The glass object a surface has, so a second is refused.
struct HasGlass(RefCell<Option<BeizeGlassV1>>);

impl Dispatch<BeizeGlassManagerV1, ()> for State {
    fn request(
        _: &mut State,
        client: &Client,
        manager: &BeizeGlassManagerV1,
        request: beize_glass_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        if let beize_glass_manager_v1::Request::GetGlass { id, surface } = request {
            if is_sandboxed(client) && get_role(&surface) == Some(XDG_TOPLEVEL_ROLE) {
                manager.post_error(
                    beize_glass_manager_v1::Error::BadSurface,
                    "an app in a sandbox gets no glass below its windows",
                );
                return;
            }
            let taken = with_states(&surface, |states| {
                states
                    .data_map
                    .insert_if_missing(|| HasGlass(RefCell::new(None)));
                states
                    .data_map
                    .get::<HasGlass>()
                    .is_some_and(|has| has.0.borrow().as_ref().is_some_and(Resource::is_alive))
            });
            if taken {
                manager.post_error(
                    beize_glass_manager_v1::Error::AlreadyConstructed,
                    "the surface has a glass already",
                );
                return;
            }
            set_pending(&surface, |state| state.confined = is_app(client));
            let glass = data_init.init(id, surface.clone());
            with_states(&surface, |states| {
                if let Some(has) = states.data_map.get::<HasGlass>() {
                    *has.0.borrow_mut() = Some(glass);
                }
            });
        }
    }
}

/// A surface's glass, double-buffered: its shapes (none: no glass), what
/// it shows and the shadow each shape casts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlassState {
    pub shapes: Vec<Shape>,
    pub material: Material,
    pub shadow: Height,
    /// What lies behind this rectangle, and around it, blurred and by so
    /// much shaded (`Backdrop::smoke`); never an app's.
    pub smoke: Option<(Rectangle<i32, Logical>, f32)>,
    /// An app's: its shapes are cut to its surface when drawn.
    pub confined: bool,
    /// The last set_shape or add_shape described a shape: set_opacity is
    /// its.
    pub last_kept: bool,
}

impl Cacheable for GlassState {
    fn commit(&mut self, _dh: &DisplayHandle) -> GlassState {
        self.clone()
    }

    fn merge_into(self, into: &mut GlassState, _dh: &DisplayHandle) {
        *into = self;
    }
}

/// Changes the glass `surface` gets with its next commit.
fn set_pending(surface: &WlSurface, change: impl FnOnce(&mut GlassState)) {
    if !surface.is_alive() {
        return;
    }
    with_states(surface, |states| {
        change(states.cached_state.get::<GlassState>().pending());
    });
}

impl Dispatch<BeizeGlassV1, WlSurface> for State {
    fn request(
        _: &mut State,
        _: &Client,
        _: &BeizeGlassV1,
        request: beize_glass_v1::Request,
        surface: &WlSurface,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        // `destroy` ends in `destroyed`.
        let shape = |x, y, width, height, radius: f64, rim| {
            (width > 0 && height > 0).then(|| Shape {
                rect: Rectangle::new((x, y).into(), (width, height).into()),
                radius: (radius as f32).max(0.0),
                rim: rim != 0,
                opacity: 1.0,
            })
        };
        match request {
            beize_glass_v1::Request::SetShape {
                x,
                y,
                width,
                height,
                radius,
                rim,
            } => {
                let shape = shape(x, y, width, height, radius, rim);
                set_pending(surface, |state| {
                    state.last_kept = shape.is_some();
                    state.shapes = shape.into_iter().collect();
                });
            }
            beize_glass_v1::Request::AddShape {
                x,
                y,
                width,
                height,
                radius,
                rim,
            } => {
                let shape = shape(x, y, width, height, radius, rim);
                set_pending(surface, |state| {
                    state.last_kept = shape.is_some() && state.shapes.len() < MAX_SHAPES;
                    if state.shapes.len() < MAX_SHAPES {
                        state.shapes.extend(shape);
                    }
                });
            }
            beize_glass_v1::Request::SetDensity { density } => {
                let material = match density {
                    WEnum::Value(beize_glass_v1::Density::Medium) => Material::Medium,
                    WEnum::Value(beize_glass_v1::Density::Dense) => Material::Dense,
                    _ => Material::Thin,
                };
                set_pending(surface, |state| state.material = material);
            }
            beize_glass_v1::Request::SetOpacity { opacity } => {
                let opacity = if opacity.is_finite() {
                    (opacity as f32).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                set_pending(surface, |state| {
                    if state.last_kept
                        && let Some(last) = state.shapes.last_mut()
                    {
                        last.opacity = opacity;
                    }
                });
            }
            beize_glass_v1::Request::SetShadow { shadow } => {
                let shadow = match shadow {
                    WEnum::Value(beize_glass_v1::Shadow::Floating) => Height::Floating,
                    WEnum::Value(beize_glass_v1::Shadow::Resting) => Height::Resting,
                    _ => Height::None,
                };
                set_pending(surface, |state| state.shadow = shadow);
            }
            beize_glass_v1::Request::SetSmoke {
                x,
                y,
                width,
                height,
                shade,
            } => {
                let smoke = (width > 0 && height > 0).then(|| {
                    let rect = Rectangle::new((x, y).into(), (width, height).into());
                    (rect, (shade as f32).clamp(0.0, 1.0))
                });
                set_pending(surface, |state| {
                    state.smoke = smoke.filter(|_| !state.confined);
                });
            }
            _ => {}
        }
    }

    fn destroyed(
        _: &mut State,
        _: smithay::reexports::wayland_server::backend::ClientId,
        _: &BeizeGlassV1,
        surface: &WlSurface,
    ) {
        set_pending(surface, |state| {
            *state = GlassState {
                confined: state.confined,
                ..GlassState::default()
            };
        });
    }
}

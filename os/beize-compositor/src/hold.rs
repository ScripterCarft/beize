//! An app holds the pointer (pointer-constraints) and hears its bare movement
//! (relative-pointer): a game in the browser turns with the mouse, a map or a
//! number field is dragged without end. As in KWin and Mutter only the active
//! window may, only while the pointer is on it, and Beize's own keys go on
//! working: whatever takes the keyboard away gives the pointer back.

use smithay::input::pointer::{ClickGrab, PointerHandle, RelativeMotionEvent};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};
use smithay::wayland::compositor::get_parent;
use smithay::wayland::pointer_constraints::{
    PointerConstraint, PointerConstraintsHandler, with_pointer_constraint,
};
use smithay::{delegate_pointer_constraints, delegate_relative_pointer};

use crate::state::State;

/// What the app's hold lets a movement do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    None,
    /// The pointer stays within the surface, or a part of it.
    Within,
    /// It stays where it is.
    Still,
}

fn root(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}

impl State {
    /// The surface under the pointer, and the pointer on it.
    fn held_surface(&self) -> Option<(WlSurface, Point<f64, Logical>)> {
        let (surface, at) = self.pointer_under.clone()?;
        Some((surface, self.pointer - at))
    }

    /// Whether `surface`'s window is the one with the keyboard.
    fn has_keyboard(&self, surface: &WlSurface) -> bool {
        self.keyboard
            .current_focus()
            .is_some_and(|focus| root(&focus) == root(surface))
    }

    /// The hold on the pointer, given now if an app waits for it.
    pub fn hold(&self) -> Hold {
        let (Some(pointer), Some((surface, on))) = (self.seat.get_pointer(), self.held_surface())
        else {
            return Hold::None;
        };
        // A button held on the window changes nothing: one shoots while one
        // turns. A window that is dragged, a file or an open menu does.
        let elsewhere = pointer.with_grab(|_, grab| !grab.as_any().is::<ClickGrab<State>>());
        if elsewhere == Some(true) || pointer.current_focus().as_ref() != Some(&surface) {
            return Hold::None;
        }
        let may = self.has_keyboard(&surface);
        with_pointer_constraint(&surface, &pointer, |constraint| {
            let Some(constraint) = constraint else {
                return Hold::None;
            };
            if !constraint.is_active() {
                let inside = constraint
                    .region()
                    .is_none_or(|region| region.contains(on.to_i32_floor()));
                if !may || !inside {
                    return Hold::None;
                }
                constraint.activate();
            }
            match &*constraint {
                PointerConstraint::Locked(_) => Hold::Still,
                PointerConstraint::Confined(_) => Hold::Within,
            }
        })
    }

    /// Whether the app that keeps the pointer `Within` lets it go to `to`.
    pub fn hold_allows(&self, to: Point<f64, Logical>) -> bool {
        let (Some(pointer), Some((surface, _))) = (self.seat.get_pointer(), self.held_surface())
        else {
            return true;
        };
        let Some((under, at)) = self.surface_under(to) else {
            return false;
        };
        under == surface
            && with_pointer_constraint(&surface, &pointer, |constraint| {
                constraint.is_none_or(|constraint| {
                    constraint
                        .region()
                        .is_none_or(|region| region.contains((to - at).to_i32_floor()))
                })
            })
    }

    /// The keyboard went elsewhere: whoever held the pointer lets go of it.
    pub fn hold_ends_without_keyboard(&self) {
        let (Some(pointer), Some((surface, _))) = (self.seat.get_pointer(), self.held_surface())
        else {
            return;
        };
        if self.has_keyboard(&surface) {
            return;
        }
        with_pointer_constraint(&surface, &pointer, |constraint| {
            if let Some(constraint) = constraint.filter(|c| c.is_active()) {
                constraint.deactivate();
            }
        });
    }

    /// Tells the surface under the pointer how far the mouse moved.
    pub fn moved_by(&mut self, delta: Point<f64, Logical>, bare: Point<f64, Logical>, utime: u64) {
        let under = self.pointer_under.clone();
        if let Some(pointer) = self.seat.get_pointer() {
            pointer.relative_motion(
                self,
                under,
                &RelativeMotionEvent {
                    delta,
                    delta_unaccel: bare,
                    utime,
                },
            );
        }
    }
}

impl PointerConstraintsHandler for State {
    fn new_constraint(&mut self, _surface: &WlSurface, _pointer: &PointerHandle<State>) {
        // At once if it may, else with the next movement.
        self.hold();
    }

    /// Where the app shows a pointer of its own while it holds this one: here
    /// it is when the app lets go.
    fn cursor_position_hint(
        &mut self,
        surface: &WlSurface,
        pointer: &PointerHandle<State>,
        location: Point<f64, Logical>,
    ) {
        let holds = with_pointer_constraint(surface, pointer, |constraint| {
            constraint.is_some_and(|constraint| constraint.is_active())
        });
        let Some((under, at)) = self.pointer_under.clone() else {
            return;
        };
        let to = at + location;
        // On itself only: no app moves the pointer onto another.
        if holds
            && under == *surface
            && self
                .surface_under(to)
                .is_some_and(|(there, _)| there == *surface)
        {
            self.pointer = to;
            pointer.set_location(to);
            self.pointer_moved();
        }
    }
}

delegate_pointer_constraints!(State);
delegate_relative_pointer!(State);

//! A window's life: mapped with its first commit, its commits, unmapped
//! and destroyed.

use super::grabs::left_edge;
use super::states::one_size;
use super::*;

impl State {
    /// A new window, before its first commit: it hears its bounds with the
    /// first configure and is placed once it has content (`committed`).
    pub fn new_window(&mut self, toplevel: ToplevelSurface) {
        let area = self.window_area();
        toplevel.with_pending_state(|state| {
            state.bounds = Some(area.size);
            set_tiled(state, None);
        });
        self.unmapped.push(Window::new_wayland_window(toplevel));
    }

    /// The window with `surface` as its toplevel, placed or not yet.
    pub fn window_for(&self, surface: &WlSurface) -> Option<Window> {
        self.space
            .elements()
            .chain(&self.unmapped)
            .find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == surface))
            .cloned()
    }

    /// The window with `surface` as its toplevel, wherever it is: minimized
    /// too.
    pub fn any_window(&self, surface: &WlSurface) -> Option<Window> {
        self.window_for(surface).or_else(|| {
            self.off_screen
                .iter()
                .find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == surface))
                .cloned()
        })
    }

    /// After a window's commit: places a new one that has content, and
    /// moves one whose new size calls for a new place.
    pub fn window_committed(&mut self, window: &Window) {
        let Some(toplevel) = window.toplevel() else {
            return;
        };
        if let Some(i) = self.unmapped.iter().position(|w| w == window) {
            let size = window.geometry().size;
            if size.w <= 0 || size.h <= 0 {
                return;
            }
            let window = self.unmapped.remove(i);
            // A game or player may ask for fullscreen before its first frame.
            let at = if fullscreen(&window) {
                with_place(&window, |place| place.unplaced = true);
                self.screen_area().loc
            } else if maximized(&window) {
                // As a browser closed so: it fills the dock's strip too.
                self.maximized_area().loc + Point::from((0, bar_height(&window)))
            } else {
                let fits = self.fit(&window, size);
                self.place_anew(&window, fits)
            };
            info!(
                "window {} {}x{} at {},{}",
                app_id(&window),
                size.w,
                size.h,
                at.x,
                at.y
            );
            with_place(&window, |place| place.bar = bar_height(&window));
            self.space.map_element(window.clone(), at, false);
            // It grows in, out of its app's symbol if the dock started it,
            // but for fullscreen (ADR 0032 §5).
            let grows_out =
                crate::activation::take_from_dock(&window) && self.come_out(&window, true);
            let glass = window
                .toplevel()
                .map(|t| t.wl_surface().clone())
                .filter(crate::glass::window_has);
            let listed = glass.is_none();
            if let Some(surface) = glass {
                // A dialog of one of Beize's programs, as the shell's: no
                // window of its own in the dock and Alt+Tab.
                crate::animation::mark_dialog(&surface);
                if self.shows() {
                    self.animations.appear(&surface);
                }
            } else if !grows_out && !fullscreen(&window) && self.shows() {
                self.animations.open(&window, app_id(&window));
            }
            if listed {
                self.list_window(&window);
                self.switcher_window_new(&window);
            }
            let active = self.active_window();
            if self.takes_forward(&window, active.as_ref()) {
                self.focus(Some(window));
            } else if let Some(active) = active {
                // It went on top by being mapped: the active one stays in front.
                self.raise(&active, true);
                self.waits_behind(&window);
                self.changed();
            } else {
                // Nothing to stay in front: it is the active one, and has the
                // keyboard when Beize lets go of it (`forward`).
                window.set_activated(true);
                if let Some(toplevel) = window.toplevel() {
                    toplevel.send_pending_configure();
                }
                self.changed();
            }
            // It may have opened under the pointer.
            crate::input::refresh_pointer(self);
            return;
        }
        let Some(location) = self.space.element_location(window) else {
            return;
        };
        let maximized = toplevel
            .current_state()
            .states
            .contains(XdgState::Maximized);
        let resizing = toplevel.current_state().states.contains(XdgState::Resizing);
        let cut_off = !maximized && !fullscreen(window) && reaches_past_surface(window);
        name_again(window, toplevel, cut_off);
        let size = window.geometry().size;
        let bar = bar_height(window);
        let to = with_place(window, |place| {
            if fullscreen(window) {
                return Some(self.screen_area().loc);
            }
            if maximized {
                return Some(self.window_area().loc + Point::from((0, bar)));
            }
            if let Some(half) = snapped(toplevel) {
                return Some(half_place(self.window_area(), half, size, bar));
            }
            let unplaced = std::mem::take(&mut place.unplaced);
            let barred = std::mem::replace(&mut place.bar, bar) != bar;
            // A bar new since then lies above that place.
            let in_reach = |at| constrain_content(self.window_area(), window, size, at);
            let dragged_to = place.unmaximized_at.take();
            if unplaced {
                // The app chose its size itself: named back, as Mutter does with
                // each configure. Without it Chromium kept a window geometry
                // larger than its content.
                let size = self.fit(window, size);
                toplevel.with_pending_state(|state| state.size = Some(size));
                toplevel.send_pending_configure();
                let at = match (dragged_to, place.grip.take()) {
                    (Some(at), Some(grip)) => in_reach((left_edge(grip, size.w), at.y).into()),
                    (Some(at), None) => in_reach(at),
                    (None, _) => self.place_anew(window, size),
                };
                info!("window {} placed at {},{}", app_id(window), at.x, at.y);
                return Some(at);
            }
            if let Some(at) = dragged_to {
                return Some(in_reach(at));
            }
            let Some(resize) = place.resize else {
                if !cut_off {
                    keeps_its_size(toplevel, size);
                }
                return barred.then(|| in_reach(location));
            };
            if let Some(released) = resize.released
                && !resizing
            {
                place.resize = None;
                keeps_its_size(toplevel, size);
                // How long the window took to settle: a client that
                // drew each size the pointer asked for lags behind it.
                info!(
                    "resized {} to {}x{}, {} ms after the button was released",
                    app_id(window),
                    size.w,
                    size.h,
                    released.elapsed().as_millis()
                );
            }
            // The edges opposite those dragged stay where they were.
            let mut at = location;
            if has(resize.edges, ResizeEdge::Left) {
                at.x = resize.initial.loc.x + resize.initial.size.w - size.w;
            }
            if has(resize.edges, ResizeEdge::Top) {
                at.y = resize.initial.loc.y + resize.initial.size.h - size.h;
            }
            Some(at)
        });
        if let Some(to) = to
            && to != location
        {
            self.move_where_it_lies(window, to);
        }
        // Snapped, maximized or back: from this commit its frame springs
        // to its new place (ADR 0032 §5).
        if self.animations.reshaping(window)
            && let Some(geometry) = self.space.element_geometry(window)
        {
            let acked = with_states(toplevel.wl_surface(), |states| {
                states
                    .data_map
                    .get::<XdgToplevelSurfaceData>()
                    .and_then(|data| data.lock().ok()?.current_serial)
            });
            let frame = crate::decorations::frame_on(window, geometry, self.scale());
            self.animations.placed(window, frame, acked);
        }
    }

    /// The size a new window of `size` opens at: one larger than the window
    /// area is asked once to fit it, as KWin does (`keepInArea`) – GTK 3
    /// and Chromium do not heed the bounds, and a file dialog's buttons lay
    /// below the screen. One that has a single size keeps it.
    fn fit(&self, window: &Window, size: Size<i32, Logical>) -> Size<i32, Logical> {
        let Some(toplevel) = window.toplevel() else {
            return size;
        };
        let area = self.window_area().size;
        let fits = Size::from((size.w.min(area.w), size.h.min(area.h - bar_height(window))));
        if fits == size || one_size(toplevel) {
            return size;
        }
        toplevel.with_pending_state(|state| state.size = Some(fits));
        toplevel.send_pending_configure();
        fits
    }

    /// Where a window of `size` opens among the others.
    fn place_anew(&self, window: &Window, size: Size<i32, Logical>) -> Point<i32, Logical> {
        let taken: Vec<_> = self
            .space
            .elements()
            .filter(|w| *w != window)
            .filter_map(|w| Some(frame(w, self.space.element_geometry(w)?).loc))
            .collect();
        let bar = bar_height(window);
        let size = (size.w, size.h + bar).into();
        let at = self
            .dialog_place(window, size)
            .unwrap_or_else(|| initial_place(self.window_area(), size, &taken));
        at + Point::from((0, bar))
    }

    /// A window that is gone, placed, minimized or not yet placed.
    pub fn window_destroyed(&mut self, surface: &WlSurface) {
        let window = self.any_window(surface);
        if let Some(window) = &window {
            self.animations.stop(window);
            self.switcher_window_gone(window);
            self.unlist_window(window);
            self.space.unmap_elem(window);
        }
        let other = |w: &Window| w.toplevel().is_some_and(|t| t.wl_surface() != surface);
        self.unmapped.retain(other);
        self.off_screen.retain(other);
        // The pointer may have been over it: what lies there now has it,
        // with its image, without waiting for the pointer to move.
        if window.is_some() {
            crate::input::refresh_pointer(self);
        }
    }

    /// `window` committed no buffer: off the screen and out of the lists
    /// until it maps again; if it was active, the one below takes over.
    pub fn unmap_window(&mut self, window: &Window) {
        let active = self.active_window().as_ref() == Some(window);
        info!("unmapped {}", app_id(window));
        self.animations.stop(window);
        self.switcher_window_gone(window);
        self.unlist_window(window);
        self.space.unmap_elem(window);
        self.off_screen.retain(|w| w != window);
        // Mapped again it is a window anew, not one of a hidden app or a
        // minimized one (as Mutter drops those states on unmap).
        super::forget_off_screen(window);
        window.set_activated(false);
        self.unmapped.push(window.clone());
        if active {
            self.activate_next();
            let goes = self.goes_by_itself(window);
            self.front_went(goes);
        }
        crate::input::refresh_pointer(self);
        self.changed();
    }
}

/// Whether the frame `window` names (its window geometry) reaches past what
/// it drew, which the protocol cuts it to.
fn reaches_past_surface(window: &Window) -> bool {
    let Some(surface) = window.toplevel().map(|t| t.wl_surface().clone()) else {
        return false;
    };
    let named = with_states(&surface, |states| {
        states
            .cached_state
            .get::<SurfaceCachedState>()
            .current()
            .geometry
    });
    named.is_some_and(|named| !window.bbox().contains_rect(named))
}

/// Names a window that is `cut_off` its size once more. Off its maximized
/// place Chromium draws for the edges it had there but names its frame with
/// those it has now: it lacks 18 of its pixels to the right and below, and
/// the shadow lies that far off, until the next configure, at which it adds
/// up. Mutter names a size with each change; an app that stays so is not
/// asked twice, one that chose its size itself is told it anyway (`unplaced`).
fn name_again(window: &Window, toplevel: &ToplevelSurface, cut_off: bool) {
    let before = with_place(window, |place| {
        std::mem::replace(&mut place.named_again, cut_off)
    });
    if cut_off && !before && toplevel.current_state().size.is_some() {
        toplevel.send_configure();
        info!(
            "{} drew less than its frame: its size again",
            app_id(window)
        );
    }
}

/// Every configure names a size, a change of focus too: for a window that
/// floats the one it has. The one it was once given would take back what its
/// app chose since – a dialog that grew. As Mutter, which names the window's
/// own size each time.
fn keeps_its_size(toplevel: &ToplevelSurface, size: Size<i32, Logical>) {
    let heard = toplevel.current_state().size;
    toplevel.with_pending_state(|state| {
        let floats = !state.states.contains(XdgState::Maximized)
            && !state.states.contains(XdgState::Fullscreen)
            && half_in(state).is_none();
        if floats && state.size.is_some() && state.size == heard {
            state.size = Some(size);
        }
    });
}

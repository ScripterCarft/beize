//! Windows (xdg-shell): floating, placed, moved and resized as `windows`
//! has it (ADR 0028 §2), the newest on top and active, with the keyboard.
//! Popups (menus) open where the client asks, kept on the screen.
//!
//! A menu may grab the pointer and keyboard (`xdg_popup.grab`): it closes
//! on a click elsewhere, which still goes where it was aimed – a window's
//! content (Smithay's `PopupPointerGrab`), its title bar or edge
//! (`State::press_ends_popup_grab`); then the keyboard goes back to the
//! active window (`State::popup_grab_ended`). A minimized window comes back through the
//! shell (`windows`, `shell_v1`).

use std::cell::Cell;

use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::{
    PopupKeyboardGrab, PopupKind, PopupPointerGrab, PopupUngrabStrategy, find_popup_root_surface,
    get_popup_toplevel_coords,
};
use smithay::input::Seat;
use smithay::input::pointer::Focus;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::{
    self, State as XdgState,
};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::{
    wl_output::WlOutput, wl_seat, wl_surface::WlSurface,
};
use smithay::utils::Serial;
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
};
use tracing::{info, warn};

use crate::state::{ClientState, State};

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        crate::glass::refuse_window(surface.wl_surface());
        self.new_window(surface);
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        let active = surface.with_pending_state(|s| s.states.contains(XdgState::Activated));
        let window = self.window_for(surface.wl_surface());
        let goes = window.as_ref().and_then(|w| self.goes_by_itself(w));
        // Its picture while its buffers are there (`animation`).
        if let Some(window) = self.window_for(surface.wl_surface()) {
            info!("destroyed {}", crate::windows::app_id(&window));
            self.close_picture(&window);
        }
        self.window_destroyed(surface.wl_surface());
        // The window leaves the space with its surface (`Space::refresh`);
        // if it was the active one, the one below takes over.
        self.space.refresh();
        if active {
            self.activate_next();
            self.front_went(goes);
        }
    }

    fn move_request(&mut self, surface: ToplevelSurface, _seat: wl_seat::WlSeat, serial: Serial) {
        self.start_move(&surface, serial);
    }

    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        _seat: wl_seat::WlSeat,
        serial: Serial,
        edges: xdg_toplevel::ResizeEdge,
    ) {
        self.start_resize(&surface, serial, edges);
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            self.minimize(&window);
        }
    }

    fn app_id_changed(&mut self, _surface: ToplevelSurface) {
        self.listing_changed();
    }

    fn title_changed(&mut self, _surface: ToplevelSurface) {
        self.listing_changed();
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        self.answered(&surface, |state| state.maximize(&surface));
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        self.answered(&surface, |state| state.unmaximize(&surface, None));
    }

    /// One screen: the window gets it, whichever output it named.
    fn fullscreen_request(&mut self, surface: ToplevelSurface, _output: Option<WlOutput>) {
        self.answered(&surface, |state| state.fullscreen(&surface));
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        self.answered(&surface, |state| state.unfullscreen(&surface));
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        surface.with_pending_state(|state| state.geometry = positioner.get_geometry());
        unconstrain(self, &surface);
        if let Err(e) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            warn!("a popup: {e}");
        }
    }

    /// A menu goes: it fades out as its picture (ADR 0032 §5).
    fn popup_destroyed(&mut self, surface: PopupSurface) {
        self.close_menu_picture(&surface);
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        unconstrain(self, &surface);
        surface.send_repositioned(token);
        with_states(surface.wl_surface(), |s| {
            s.data_map.insert_if_missing(|| MenuShown(Cell::new(true)));
            if let Some(m) = s.data_map.get::<MenuShown>() {
                m.0.set(true);
            }
        });
    }

    /// A menu that closes on a click elsewhere: the pointer and keyboard
    /// stay with it until then, as Smithay's anvil and niri grab. Declined
    /// – the popup closes at once – unless the click that opened it still
    /// holds the pointer (`serial`), or the keyboard's grab is the parent
    /// menu's (a submenu).
    fn grab(&mut self, surface: PopupSurface, seat: wl_seat::WlSeat, serial: Serial) {
        // A grab declined dismisses the popup (xdg-shell).
        let Some(seat) = Seat::<State>::from_resource(&seat) else {
            surface.send_popup_done();
            return;
        };
        let kind = PopupKind::Xdg(surface.clone());
        let Ok(root) = find_popup_root_surface(&kind) else {
            surface.send_popup_done();
            return;
        };
        if !self.may_grab(&root, &surface) {
            return;
        }
        // An app's menu answers input it got itself, named by that event's
        // serial, or opens from its menu already grabbing (a submenu), as
        // Mutter's `meta_wayland_seat_can_popup`. Having the keyboard is not
        // enough: no menu that takes the keys without the user asking. Nor is a
        // press of before, the person at work in another app since. The
        // shell's may follow a press long past (from menu to menu in the bar).
        let shell = root
            .client()
            .and_then(|c| c.get_data::<ClientState>().map(ClientState::beizes))
            .unwrap_or(false);
        let client = root.client().map(|c| c.id());
        let answers = [&self.last_key, &self.last_release, &self.last_button]
            .into_iter()
            .flatten()
            .any(|(input, whose)| *input == serial && Some(whose) == client.as_ref());
        let submenu = self.popup_grab.as_ref().is_some_and(|grab| {
            !grab.has_ended()
                && grab
                    .current_grab()
                    .and_then(|menu| menu.client().map(|c| c.id()))
                    == client
        });
        let in_front = self
            .active_window()
            .and_then(|w| Some(w.toplevel()?.wl_surface().client()?.id()));
        // Nor beside a dialog of Beize's that has the keyboard.
        let may = self.overlay_keyboard.top().is_none() && in_front == client;
        if !shell && !(may && (answers || submenu)) {
            surface.send_popup_done();
            return;
        }
        // A menu closed by its app just before – the Beize menu, when the
        // same click opens the control center – still holds the pointer
        // until its next event: let it go first.
        self.popups.cleanup();
        if self.popup_grab.as_ref().is_some_and(|g| g.has_ended()) {
            self.popup_grab = None;
            if let Some(pointer) = seat.get_pointer() {
                pointer.unset_grab(self, serial, self.time_msec());
            }
            if let Some(keyboard) = seat.get_keyboard() {
                keyboard.unset_grab(self);
            }
        }
        let mut grab = match self.popups.grab_popup(root.clone(), kind, &seat, serial) {
            Ok(grab) => grab,
            Err(e) => {
                warn!("a popup's grab: {e}");
                surface.send_popup_done();
                return;
            }
        };
        let earlier = grab.previous_serial().unwrap_or(serial);
        if let Some(keyboard) = seat.get_keyboard()
            && keyboard.is_grabbed()
            && !(keyboard.has_grab(serial) || keyboard.has_grab(earlier))
        {
            grab.ungrab(PopupUngrabStrategy::All);
            return;
        }
        // Both looked at before either is taken: a menu refused for the
        // pointer kept the keyboard for as long as its app did not close it.
        if let Some(pointer) = seat.get_pointer() {
            if pointer.is_grabbed()
                && !(pointer.has_grab(serial)
                    || pointer.has_grab(grab.previous_serial().unwrap_or_else(|| grab.serial())))
            {
                grab.ungrab(PopupUngrabStrategy::All);
                return;
            }
            pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
        }
        if let Some(keyboard) = seat.get_keyboard() {
            keyboard.set_focus(self, grab.current_grab(), serial);
            keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        }
        self.popup_grab = Some(grab);
        // A panel's menu opened by a key, over a fullscreen window: its panel
        // shows with it, and stays while it is open (`reveal`).
        if let Some(place) = crate::layers::place_of(self, &root)
            && self.fullscreen_in_front()
        {
            let edge = crate::layers::side(self.screen_area(), place);
            if self.revealed != Some(edge) {
                self.revealed = Some(edge);
                self.changed();
            }
        }
    }
}

impl State {
    /// A press outside the menu's app closes the menu and lets go of the
    /// pointer before the press is looked at, so it does what it does
    /// without a menu: a title bar drags, an edge resizes, the window comes
    /// forward (owner, 28.10.). Smithay's `PopupPointerGrab::button` closes
    /// the menu too and hands the press on, but past the pointer's own
    /// handling: no click grab, so the compositor's title bar never saw it
    /// and an app's own was refused its move (`windows::grab_for`).
    ///
    /// A press outside a popup the shell holds (`hold_outside`: the control
    /// center with a module open) keeps it and goes to the shell instead:
    /// true, the press is taken.
    pub fn press_ends_popup_grab(&mut self) -> bool {
        let Some(mut grab) = self.popup_grab.take() else {
            return false;
        };
        // What the menu's app takes itself: the shell all its surfaces, each
        // of which closes its menus (a press on the bar); an app the menus
        // of this grab – its own window's content or title bar closes them
        // and does what it does without a menu.
        let under = self
            .seat
            .get_pointer()
            .and_then(|pointer| pointer.current_focus());
        let ours = under
            .as_ref()
            .zip(grab.current_grab())
            .is_some_and(|(under, menu)| {
                let shell = under
                    .client()
                    .and_then(|c| c.get_data::<ClientState>().map(ClientState::beizes))
                    .unwrap_or(false);
                under.client() == menu.client()
                    && (shell || self.popups.find_popup(under).is_some())
            });
        let held = !ours
            && !grab.has_ended()
            && grab
                .current_grab()
                .is_some_and(|menu| crate::shell_v1::holds_outside(&menu));
        if held {
            self.popup_grab = Some(grab);
            self.pressed_outside();
            return true;
        }
        if !ours || grab.has_ended() {
            // Which press ended it, and over what: a menu that closed under
            // a click meant for it shows here (0.5.138, the sound module).
            if !grab.has_ended() {
                let at = self.seat.get_pointer().map(|p| p.current_location());
                info!(
                    "popup grab: a press outside ended it at {at:?}, over {}",
                    if under.is_some() {
                        "a surface"
                    } else {
                        "nothing"
                    }
                );
            }
            grab.ungrab(PopupUngrabStrategy::All);
            // Back to the surface under the pointer, which the grab hid.
            self.let_go_of(&grab);
        }
        // It ends once the app has destroyed its menus
        // (`popup_grab_ended`).
        self.popup_grab = Some(grab);
        false
    }
}

/// After a commit: the first configure of a new window or popup, which the
/// protocol wants only after the client's initial commit.
pub fn committed(state: &mut State, surface: &WlSurface) {
    // No buffer any more: the window is unmapped, and starts over with a new
    // initial commit (xdg_surface: "a null buffer to a mapped surface").
    if let Some(window) = state.any_window(surface)
        && !state.unmapped.contains(&window)
        && with_renderer_surface_state(surface, |s| s.buffer().is_none()).unwrap_or(true)
    {
        state.unmap_window(&window);
    }
    if let Some(window) = state.window_for(surface) {
        if let Some(toplevel) = window.toplevel()
            && !toplevel.is_initial_configure_sent()
        {
            toplevel.send_configure();
        }
        state.window_committed(&window);
        return;
    }
    let Some(PopupKind::Xdg(popup)) = state.popups.find_popup(surface) else {
        return;
    };
    if !popup.is_initial_configure_sent() {
        if let Err(e) = popup.send_configure() {
            warn!("configuring a popup: {e}");
        }
        return;
    }
    // A menu's first picture, or its first at a new place: from now on it
    // is shown there and takes the pointer. Said once each, for the tests'
    // waits (`menu shown`), in place of a pause that guesses when a menu is
    // there.
    let has_picture =
        with_renderer_surface_state(surface, |s| s.buffer().is_some()).unwrap_or(false);
    let due = with_states(surface, |s| {
        s.data_map.insert_if_missing(|| MenuShown(Cell::new(true)));
        s.data_map
            .get::<MenuShown>()
            .is_some_and(|m| has_picture && m.0.replace(false))
    });
    if due {
        // And where: the tests add a row's place in it (`menu rows`, said
        // by the menu's app).
        match state.popup_place(&popup) {
            Some(place) => info!("menu shown at {},{}", place.loc.x, place.loc.y),
            None => warn!("menu shown, but nowhere on the screen"),
        }
    }
}

/// Whether a popup's next picture is the first at its place (`committed`);
/// a move makes it so again (`reposition_request`).
struct MenuShown(Cell<bool>);

/// Moves the popup so it stays on the screen, as far as its positioner
/// allows; its root is a window or a panel (the shell's menus, whose
/// parent comes later: `layers`).
pub fn unconstrain(state: &State, popup: &PopupSurface) {
    let kind = PopupKind::Xdg(popup.clone());
    let Ok(root) = find_popup_root_surface(&kind) else {
        return;
    };
    let window_area = state
        .space
        .elements()
        .find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == &root))
        .and_then(|window| state.space.element_geometry(window));
    let Some(root_at) = window_area
        .map(|area| area.loc)
        .or_else(|| crate::layers::place_of(state, &root).map(|place| place.loc))
    else {
        return;
    };
    // On the windows' area, clear of the panels, which lie in front of a
    // window's popups; a maximized window has the dock's strip, a fullscreen
    // one and the shell's menus the screen. The positioner works relative to
    // the popup's parent.
    let window = state
        .space
        .elements()
        .find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == &root));
    let mut target = match window {
        Some(w) if crate::windows::maximized(w) => state.maximized_area(),
        Some(w) if !crate::windows::fullscreen(w) => state.window_area(),
        _ => state.screen_area(),
    };
    target.loc -= get_popup_toplevel_coords(&kind);
    target.loc -= root_at;
    popup.with_pending_state(|s| {
        s.geometry = s.positioner.get_unconstrained_geometry(target);
    });
}

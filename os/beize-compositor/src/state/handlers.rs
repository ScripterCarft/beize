//! Smithay's handler traits for `State` and their delegates: what the
//! protocols call into (commits, buffers, seat, selection, idle inhibit).

use std::os::fd::OwnedFd;

use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::wayland::compositor::with_states;
use smithay::wayland::selection::{SelectionSource, SelectionTarget};

use super::*;

impl ClientData for ClientState {
    fn initialized(&self, _client: ClientId) {}
    fn disconnected(&self, _client: ClientId, _reason: DisconnectReason) {
        if let Some(ended) = &self.ended {
            // The event loop is gone only with the compositor.
            let _ = ended.send(self.ready.load(Ordering::Relaxed));
        }
    }
}

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        syncobj::watch(surface);
        crate::timing::watch(surface);
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        // Every client is inserted with ClientState (`insert_client`); the
        // fallback only keeps a bug from being a crash.
        static NONE: LazyLock<CompositorClientState> = LazyLock::new(Default::default);
        client
            .get_data::<ClientState>()
            .map_or(&*NONE, |state| &state.compositor)
    }

    fn commit(&mut self, surface: &WlSurface) {
        if self.unconfigured_buffer(surface) {
            return;
        }
        // A window's commit without a buffer closes it (`shell::committed`):
        // its picture first, while the renderer still has its buffer.
        if let Some(window) = self.window_for(surface)
            && self.space.element_geometry(&window).is_some()
            && with_states(surface, |states| {
                matches!(
                    states
                        .cached_state
                        .get::<SurfaceAttributes>()
                        .current()
                        .buffer,
                    Some(smithay::wayland::compositor::BufferAssignment::Removed)
                )
            })
        {
            self.close_picture(&window);
        }
        if let Some(gpu) = &self.gpu {
            let replaced = syncobj::applied(gpu.renderer_ref(), surface);
            let submission = gpu.renderer_ref().submitted();
            self.holds.add(submission, replaced);
        }
        on_commit_buffer_handler::<State>(surface);
        super::frame::committed(surface);
        // Each surface hears the screen's scale, a subsurface too.
        self.tell_scale(surface);
        if !is_sync_subsurface(surface) {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            // Also minimized: `bring_back` places it by this geometry.
            if let Some(window) = self.any_window(&root) {
                window.on_commit();
            }
        }
        self.popups.commit(surface);
        self.grown_committed(surface);
        crate::shell::committed(self, surface);
        crate::layers::committed(self, surface);
        self.cursor.committed(surface);
        if let Some((icon, at)) = &mut self.dragged
            && icon == surface
        {
            // The app says with each picture where it lies to the pointer.
            *at += with_states(surface, |states| {
                states
                    .cached_state
                    .get::<SurfaceAttributes>()
                    .current()
                    .buffer_delta
                    .take()
                    .unwrap_or_default()
            });
        }
        self.changed();
    }
}

impl State {
    /// A buffer on a window, popup or panel before the client acknowledged
    /// its first configure: a protocol error, posted by Smithay's
    /// `ensure_configured` (what xdg-shell calls `unconfigured_buffer`), and
    /// the client is disconnected, as Mutter and KWin do. The buffer would be drawn at
    /// a size and place the surface does not have yet – the level display
    /// flashed so (0.5.141).
    fn unconfigured_buffer(&self, surface: &WlSurface) -> bool {
        use smithay::wayland::compositor::BufferAssignment;
        let attached = with_states(surface, |states| {
            matches!(
                states
                    .cached_state
                    .get::<SurfaceAttributes>()
                    .current()
                    .buffer,
                Some(BufferAssignment::NewBuffer(_))
            )
        });
        if !attached {
            return false;
        }
        let configured = if let Some(layer) = self
            .layer_shell
            .layer_surfaces()
            .find(|l| l.wl_surface() == surface)
        {
            layer.ensure_configured()
        } else if let Some(toplevel) = self
            .xdg_shell
            .toplevel_surfaces()
            .iter()
            .find(|t| t.wl_surface() == surface)
        {
            toplevel.ensure_configured()
        } else if let Some(popup) = self
            .xdg_shell
            .popup_surfaces()
            .iter()
            .find(|p| p.wl_surface() == surface)
        {
            popup.ensure_configured()
        } else {
            true
        };
        if !configured {
            warn!("a client drew before its first configure: disconnected");
        }
        !configured
    }
}

impl DrmSyncobjHandler for State {
    fn drm_syncobj_state(&mut self) -> Option<&mut DrmSyncobjState> {
        self.syncobj.as_mut()
    }
}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _buffer: &WlBuffer) {}
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf
    }

    fn dmabuf_imported(
        &mut self,
        _global: &DmabufGlobal,
        dmabuf: Dmabuf,
        notifier: ImportNotifier,
    ) {
        // Imported once, when the client makes it, and kept with it (Smithay's
        // anvil; Weston imports at creation too): its first frame finds it.
        let client = notifier.client();
        let share = client.as_ref().and_then(super::share);
        let imported = match self.gpu.as_mut() {
            Some(gpu) => {
                let held = share.map(|share| gpu.renderer().room(&share));
                if let (Some(client), Some(None)) = (&client, &held) {
                    super::holds_too_much(client, &self.display);
                    notifier.failed();
                    return;
                }
                gpu.renderer().import_dmabuf(&dmabuf, None).map(|texture| {
                    if let Some(held) = held.flatten() {
                        texture.count(held);
                    }
                })
            }
            None => Err(error("no GPU")),
        };
        match imported {
            Ok(()) => {
                let _ = notifier.successful::<State>();
            }
            // Said, or the client's protocol error is all that shows (0.5.105).
            Err(e) => {
                warn!("a client's dmabuf cannot be shown: {e}");
                notifier.failed();
            }
        }
    }
}

impl SeatHandler for State {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<State> {
        &mut self.seat_state
    }

    fn focus_changed(&mut self, seat: &Seat<State>, focused: Option<&WlSurface>) {
        let client = focused.and_then(|surface| self.display.get_client(surface.id()).ok());
        self.pasting
            .focused(client.as_ref().map(Client::id).as_ref());
        set_data_device_focus(&self.display, seat, client);
    }

    fn cursor_image(&mut self, _seat: &Seat<State>, image: CursorImageStatus) {
        let now = self.clock.now().into();
        self.cursor.set(image, now);
        self.changed();
    }

    fn led_state_changed(&mut self, _seat: &Seat<State>, leds: LedState) {
        for keyboard in &mut self.keyboards {
            keyboard.led_update(leds.into());
        }
    }
}

impl SelectionHandler for State {
    type SelectionUserData = ();

    fn new_selection(
        &mut self,
        ty: SelectionTarget,
        source: Option<SelectionSource>,
        seat: Seat<State>,
    ) {
        if ty == SelectionTarget::Clipboard {
            self.clipboard_set(source.as_ref(), &seat);
        }
    }

    fn can_receive(
        &mut self,
        source: Option<&SelectionSource>,
        _mime_type: &str,
        client: &Client,
    ) -> bool {
        self.may_read(source, client)
    }

    fn send_selection(
        &mut self,
        ty: SelectionTarget,
        _mime_type: String,
        fd: OwnedFd,
        _seat: Seat<State>,
        _user_data: &(),
    ) {
        self.clipboard_send(ty, fd);
    }
}

impl DataDeviceHandler for State {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device
    }
}

impl ClientDndGrabHandler for State {
    /// The picture of what is dragged goes with the pointer.
    fn started(
        &mut self,
        _source: Option<WlDataSource>,
        icon: Option<WlSurface>,
        _seat: Seat<State>,
    ) {
        self.dragged = icon.map(|surface| (surface, Point::default()));
        self.changed();
    }

    fn dropped(&mut self, _target: Option<WlSurface>, _validated: bool, _seat: Seat<State>) {
        self.dragged = None;
        self.changed();
    }
}

impl ServerDndGrabHandler for State {}

impl OutputHandler for State {}

impl IdleInhibitHandler for State {
    fn inhibit(&mut self, surface: WlSurface) {
        self.inhibitors.push(surface);
    }

    /// Destroyed by its client: shown until now, if it was. Inhibitors of
    /// a client that ends go without this (`look_at_inhibitors`).
    fn uninhibit(&mut self, surface: WlSurface) {
        self.look_at_inhibitors();
        if let Some(i) = self.inhibitors.iter().position(|s| *s == surface) {
            self.inhibitors.swap_remove(i);
        }
    }
}

impl IdleNotifierHandler for State {
    fn idle_notifier_state(&mut self) -> &mut IdleNotifierState<State> {
        &mut self.idle_notifier
    }
}

/// cursor-shape-v1 also names tablet tools' images; Beize has no tablets
/// yet, so nothing is needed of it.
impl TabletSeatHandler for State {}

delegate_compositor!(State);
delegate_shm!(State);
delegate_dmabuf!(State);
delegate_drm_syncobj!(State);
delegate_seat!(State);
delegate_data_device!(State);
delegate_output!(State);
delegate_xdg_shell!(State);
delegate_xdg_decoration!(State);
delegate_cursor_shape!(State);
delegate_presentation!(State);
delegate_fifo!(State);
delegate_idle_inhibit!(State);
delegate_idle_notify!(State);
delegate_commit_timing!(State);
delegate_viewporter!(State);
delegate_fractional_scale!(State);

impl smithay::wayland::fractional_scale::FractionalScaleHandler for State {
    /// Before its first commit: its first frame can be drawn at the scale.
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        self.tell_scale(&surface);
    }
}

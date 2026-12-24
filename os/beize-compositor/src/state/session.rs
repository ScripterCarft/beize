//! The session and its screens: activating and pausing (VT switch),
//! the first screen, rescans, the shell becoming ready or ending, and the
//! globals offered per screen and GPU.

use super::*;

impl State {
    /// The session became active: the screen, taken the first time.
    pub fn activate(&mut self) -> Result<()> {
        self.take_input()?;
        match &mut self.gpu {
            Some(gpu) => {
                gpu.resume()?;
                // Its buffers are new, and the screen showed another's: the
                // mark is drawn and left once more.
                if let Some(down) = &mut self.down {
                    down.left = false;
                }
                // The screens may have changed meanwhile; prepared in the
                // background, the screen is taken only now. What it was
                // prepared for is a moment old: the screens are asked again
                // (36 ms on the owner's PC) only if udev told of a change.
                let changed = std::mem::take(&mut self.screens_changed);
                self.look_at_screens(changed || self.opening != Opening::Prepared);
                match self.opening {
                    // Switched to once prepared: once its first frame shows,
                    // it fades in and beize-login hears (`first_shown`).
                    Opening::Prepared => {
                        self.lock_if_slept();
                        self.opening = Opening::Taken;
                        self.shown_again = true;
                        self.pointer_stays();
                        self.take_over();
                    }
                    // In front before it was ready (found starting by a
                    // beize-login that restarted): black until it is, and
                    // `show_desktop` tells.
                    Opening::Waiting { .. } => {}
                    // The desktop of someone already signed in, whom the
                    // greeter let back in: as the first time.
                    _ => {
                        self.shown_again = true;
                        self.pointer_stays();
                        if !self.locked() {
                            self.opening = Opening::Taken;
                            self.take_over();
                        }
                    }
                }
            }
            None => self.start(true)?,
        }
        // Coming back to the session is use: a screen gone off comes on.
        self.input_came();
        self.redraw = true;
        self.schedule_render();
        Ok(())
    }

    /// Takes the seat's input devices. The first time libinput hears of the
    /// seat: told while another session is in front, it would ask logind for
    /// each device, be refused, and ask again here (0.17 s of a sign-in on
    /// the owner's PC).
    fn take_input(&mut self) -> Result<()> {
        if !self.seated {
            self.libinput
                .udev_assign_seat(&self.session.seat())
                .map_err(|()| error("libinput: no seat"))?;
            self.seated = true;
        } else if self.libinput.resume().is_err() {
            warn!("libinput could not take the input devices");
        }
        Ok(())
    }

    /// Fades in from what the session before left on the screen, the
    /// greeter as it stood or the desktop (ADR 0036 §1.4), so that all moves
    /// at once and as one; what cannot be read is black, as at the start.
    fn take_over(&mut self) {
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        match gpu.standing() {
            Ok(picture) => {
                info!("fades in from the picture that stands");
                self.standing = Some(picture);
            }
            Err(e) => info!("fades in from black: {e}"),
        }
        self.arrive_after_greeter();
    }

    /// The desktop comes to the front: its panels land, the background
    /// settles.
    fn arrive_after_greeter(&mut self) {
        if !crate::login::greeter() {
            let about = crate::animation::centre(self.screen_area(), self.scale());
            self.animations.arrive_after_greeter(about);
        }
    }

    /// The first frame since the session is in front shows, at `time`: what
    /// it began with moves from here on, and the greeter may go.
    fn first_shown(&mut self, time: Option<Duration>) {
        if self.opening == Opening::Taken {
            self.opening = Opening::fading(time.unwrap_or_else(|| self.clock.now().into()));
        }
        self.animations.first_shown();
        crate::login::tell_shown();
    }

    /// Another session took the screen and the input devices.
    pub fn pause(&mut self) {
        self.switcher_end();
        self.libinput.suspend();
        if let Some(gpu) = &mut self.gpu {
            gpu.pause();
        }
        // What waits for a frame that comes no more.
        self.frame_done_later();
    }

    /// Takes the GPU and the screen, and offers the screen to clients.
    /// Without `take` – the session is not in front – it prepares: the GPU
    /// and what the screen is, for clients and the shell, the screen itself
    /// once beize-login switches (ADR 0036 §1.4, "erst vorbereiten").
    pub fn start(&mut self, take: bool) -> Result<()> {
        let Some((mut gpu, info, events)) = gpu::open(&mut self.session, take)? else {
            // lavapipe without /dev/udmabuf (`gpu::preparable`): the GPU,
            // the screen and the shell come once in front, as without
            // preparing; there is nothing to wait for.
            info!(
                "prepared: beize-login may switch to it (the GPU only once in front: lavapipe \
                 needs /dev/udmabuf, the session's in front)"
            );
            crate::login::tell_prepared_now();
            return Ok(());
        };
        self.handle
            .insert_source(events, |event, metadata, state| match event {
                // One of a screen that went says nothing of this one's frame.
                DrmEvent::VBlank(crtc) if !state.gpu.as_ref().is_some_and(|g| g.is_on(crtc)) => {}
                DrmEvent::VBlank(crtc) => {
                    state.flip_came(crtc);
                    let sequence = metadata.as_ref().map_or(0, |m| m.sequence);
                    let time = state
                        .gpu
                        .as_mut()
                        .and_then(|gpu| gpu.vblank(crtc, metadata.take()));
                    state.presented(time, sequence);
                    if std::mem::take(&mut state.shown_again) {
                        state.first_shown(time);
                    }
                    // `presented` took the frame that showed.
                    state.release_read();
                    state.frame_done(time);
                    if state.redraw {
                        state.schedule_render();
                    }
                    state.watch_pacing();
                }
                DrmEvent::Error(e) => error!("DRM: {e}"),
            })
            .map_err(|e| error(format!("DRM events: {}", e.error)))?;
        let (wake, woken) =
            smithay::reexports::calloop::ping::make_ping().context("waking the event loop")?;
        self.handle
            .insert_source(woken, |(), _, state| state.frame_drawn())
            .map_err(|e| error(format!("frames drawn: {}", e.error)))?;
        gpu.wake_with(wake);
        // Screens that come and go, and links that break, are changes of
        // the GPU's udev device (ADR 0029 §2).
        let device = gpu.device_id();
        let monitor = gpu_events::monitor().context("udev")?;
        let monitor = Generic::new(monitor, Interest::READ, Mode::Level);
        self.handle
            .insert_source(monitor, move |_, monitor, state| {
                for event in gpu_events::waiting(monitor, device) {
                    match event {
                        GpuEvent::Screens => state.rescan(),
                        // Gone – the firmware's picture when a GPU's driver came
                        // after all (it removes it), or a GPU unplugged: nothing is
                        // left to show on. Ended, the session ends with it, and
                        // beize-login brings the greeter back on what is there now;
                        // a loop that went on would be a black screen nothing ends
                        // (its watchdog is fed).
                        GpuEvent::Gone => state.fail(error("the GPU is gone")),
                    }
                }
                Ok(PostAction::Continue)
            })
            .map_err(|e| error(format!("udev events: {}", e.error)))?;
        let node = gpu.node();
        self.gpu = Some(gpu);
        self.offer_dmabuf(node);
        self.offer_syncobj();
        match info {
            Some(info) if take => self.first_screen(&info),
            Some(info) => self.prepare_screen(&info),
            None => {
                info!("no screen connected: the desktop starts once one is");
                crate::login::tell_no_screen();
                if !take {
                    // Nothing to prepare: switched to, it waits for a screen
                    // as one started in front (the greeter's NoScreen says
                    // the same to beize-login).
                    crate::login::tell_prepared();
                }
                Ok(())
            }
        }
    }

    /// The first screen of a session not in front: offered to clients, the
    /// shell starts, nothing is drawn – the screen shows another session
    /// until beize-login switches, once the shell is ready (`show_desktop`).
    fn prepare_screen(&mut self, info: &Info) -> Result<()> {
        info!("preparing in the background: the screen is taken once beize-login switches");
        self.offer_output(info);
        self.pointer_starts();
        self.wait_for_shell()?;
        crate::notify_ready();
        Ok(())
    }

    /// The first screen: offered to clients, the desktop's start begins
    /// (`opening`) and the compositor tells systemd it is ready – only now,
    /// so that the shell and apps start when there is a screen to show
    /// them on; without one, nothing is drawn or started, as there is
    /// nothing to see.
    pub(super) fn first_screen(&mut self, info: &Info) -> Result<()> {
        self.offer_output(info);
        self.pointer_starts();
        // Black at once sets the mode: the monitor locks on to it while the
        // shell starts and the next frames draw the background behind the
        // black.
        let now = self.wait_for_shell()?;
        let screen = crate::scale::size(self.screen_area().size, self.scale());
        let black = scene::veil_over(&self.veil_id, self.veil_commit, screen, 1.0);
        let scale = self.scale();
        if let Some(gpu) = &mut self.gpu {
            gpu.set_scale(scale.x);
            gpu.render(&[black], None, now, now, Parts::default())?;
        }
        self.watch_flip();
        crate::notify_ready();
        Ok(())
    }

    /// The first screen is known, in front or behind (until 22.12. only in
    /// front: a desktop prepared behind began in the corner).
    fn pointer_starts(&mut self) {
        self.pointer = crate::input::start(self.screen_area());
        self.pointer_rests = !crate::login::greeter();
        info!(
            "the pointer starts at {}, {}",
            self.pointer.x, self.pointer.y
        );
    }

    /// The pointer goes on where the session before left it: the plane still
    /// shows it (the owner, 24.12.). Both sessions draw the same arrow at the
    /// same scale, so its hotspot is known. Where none stands, a screen that
    /// was off say, it stays where it is.
    ///
    /// A desktop shows it as it moves, as the greeter hid it when its person
    /// typed: moved while the input devices change hands, it would stand
    /// still, then jump. Signed out with a click, it stays in sight.
    fn pointer_stays(&mut self) {
        self.pointer_rests = !crate::login::greeter();
        let Some(corner) = self.gpu.as_ref().and_then(Gpu::cursor_stands) else {
            return;
        };
        let scale = self.scale();
        self.cursor.set_scale(scale.x);
        let hotspot = self
            .cursor
            .image(self.clock.now().into())
            .map_or((0, 0), |image| image.hotspot);
        let at = (corner + Point::from(hotspot)).to_f64().to_logical(scale);
        let Some(at) = crate::input::on_screen(self.screen_area().to_f64(), at) else {
            return;
        };
        self.pointer = at;
        info!("the pointer stays at {:.0}, {:.0}", at.x, at.y);
        crate::input::refresh_pointer(self);
    }

    /// The desktop shows once the shell is ready, at most SHELL_WAIT from
    /// now (`opening`); returns now.
    fn wait_for_shell(&mut self) -> Result<Duration> {
        let now: Duration = self.clock.now().into();
        self.screen_at = Some(now);
        if self.opening == (Opening::Waiting { shell: true }) {
            self.show_desktop(now, true);
        } else {
            let token = self
                .handle
                .insert_source(Timer::from_duration(SHELL_WAIT), |_, _, state| {
                    state.wait_timer = None;
                    if matches!(state.opening, Opening::Waiting { .. }) {
                        warn!(
                            "desktop shown without the shell: none was ready within {SHELL_WAIT:?}"
                        );
                        let now = state.clock.now().into();
                        state.show_desktop(now, false);
                    }
                    TimeoutAction::Drop
                })
                .map_err(|e| error(format!("waiting for the shell: {}", e.error)))?;
            self.wait_timer = Some(token);
        }
        Ok(now)
    }

    /// The GPU changed (udev): its screens are looked at anew (ADR 0029).
    /// A screen that went leaves the windows as they are and clients hear
    /// "frame done" as hidden ones do; one that came is drawn in full.
    pub(super) fn rescan(&mut self) {
        if self.session.is_active() {
            self.look_at_screens(true);
        } else {
            // `activate` looks.
            self.screens_changed = true;
        }
    }

    /// Looks at the GPU's screens anew (`Gpu::scan`).
    fn look_at_screens(&mut self, probe: bool) {
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        match gpu.scan(probe) {
            Ok(Change::None) => {}
            Ok(Change::Gone) => {
                info!("no screen: windows keep their places until one comes");
                // Its last frame will not show.
                if let Some(shown) = self.presenting.take() {
                    self.never_shown(shown);
                }
                self.release_read();
                self.frame_done_later();
            }
            Ok(Change::Retrained) => self.changed(),
            Ok(Change::New(info)) if self.output.is_none() => {
                if let Err(e) = self.first_screen(&info) {
                    self.fail(e);
                }
            }
            Ok(Change::New(info)) => {
                self.offer_output(&info);
                // Without a screen left the pointer stays where it was.
                if let Some(pointer) =
                    crate::input::on_screen(self.screen_area().to_f64(), self.pointer)
                {
                    self.pointer = pointer;
                }
                self.arrange_windows();
                self.changed();
            }
            Err(e) => warn!("looking at the screens: {e}"),
        }
    }

    /// The shell's panels are drawn (`beize_shell_v1.ready`): the desktop
    /// shows, or a new shell's panels replace those kept of the old.
    pub fn shell_ready(&mut self) {
        let now: Duration = self.clock.now().into();
        let greeters_first = crate::login::screen_ready();
        if let Some(kept) = self.kept.take() {
            crate::sources::retire(&self.handle, kept.timer);
            info!(
                "a new shell is ready {} ms after the old one failed: its panels replace the kept ones",
                now.saturating_sub(kept.since).as_millis()
            );
            self.arrange_windows();
            self.changed();
        }
        if matches!(self.opening, Opening::Waiting { .. }) {
            if self.screen_at.is_some() {
                self.show_desktop(now, true);
            } else {
                self.opening = Opening::Waiting { shell: true };
            }
        } else if greeters_first {
            // It came after SHELL_WAIT: now there is a password field.
            if self.opening == Opening::Prepared {
                crate::login::tell_prepared();
            } else {
                crate::login::tell_shown();
            }
        }
    }

    /// The desktop fades in from black, with the shell's panels or – it
    /// failed or was not ready in time – without them.
    pub(super) fn show_desktop(&mut self, now: Duration, with_shell: bool) {
        if let Some(timer) = self.wait_timer.take() {
            crate::sources::retire(&self.handle, timer);
        }
        if with_shell {
            let after = now.saturating_sub(self.screen_at.unwrap_or(now));
            info!(
                "desktop shown with the shell, {} ms after the screen",
                after.as_millis()
            );
        }
        if !self.session.is_active() {
            // Ready in the background: beize-login switches to it now, and
            // it fades in once it is in front (`activate`).
            info!("prepared: beize-login may switch to it");
            self.opening = Opening::Prepared;
            // It fades in from what stands on the screen then.
            self.light = None;
            crate::login::tell_prepared();
            return;
        }
        self.opening = Opening::fading(now);
        self.changed();
        // The first frame that is not black: the greeter may go (ADR 0036
        // §1.4).
        crate::login::tell_shown();
    }

    /// The shell's connection ended, after it was `ready` or before. A
    /// shell that ends before it is ready failed to start: the desktop
    /// shows without it, and the panels kept of the shell before go – a
    /// new one is not coming to replace them. Waiting out SHELL_WAIT is
    /// left to a shell that hangs.
    pub(super) fn shell_ended(&mut self, ready: bool) {
        if ready {
            return;
        }
        if let Some(kept) = self.kept.take() {
            crate::sources::retire(&self.handle, kept.timer);
            warn!("a new shell ended before it was ready: the kept panels go");
            self.arrange_windows();
            self.changed();
        }
        if matches!(self.opening, Opening::Waiting { .. }) && self.screen_at.is_some() {
            warn!("desktop shown without the shell: it ended before it was ready");
            let now = self.clock.now().into();
            self.show_desktop(now, false);
        }
    }

    /// The shell failed (its connection is gone): its panels stay as the
    /// last frame drew them, with the room they took from the windows,
    /// until a new shell is ready – at most SHELL_WAIT –, as macOS keeps
    /// the desktop while its Dock starts again. Kept, they no longer
    /// change: their glass stays as it was.
    pub fn keep_panels(&mut self) {
        // Locked, the last frame showed none of its panels.
        if self.locked() || self.kept.is_some() || self.panels_last.is_empty() {
            return;
        }
        let area = self.window_area();
        let mut panels = std::mem::take(&mut self.panels_last);
        // A dialog or the switcher goes with the shell that asked for it.
        panels.retain(|panel| !panel.overlay);
        for panel in &mut panels {
            for element in &mut panel.elements {
                if let Element::Glass(glass) = element {
                    glass.freeze();
                }
            }
        }
        let timer = self
            .handle
            .insert_source(Timer::from_duration(SHELL_WAIT), |_, _, state| {
                if state.kept.take().is_some() {
                    warn!("no new shell was ready within {SHELL_WAIT:?}: its panels go");
                    state.arrange_windows();
                    state.changed();
                }
                TimeoutAction::Drop
            });
        let timer = match timer {
            Ok(timer) => timer,
            Err(e) => {
                warn!("kept panels: {}", e.error);
                return;
            }
        };
        info!(
            "the shell failed: its {} panels stay until a new one is ready",
            panels.len()
        );
        self.kept = Some(Kept {
            panels,
            area,
            since: self.clock.now().into(),
            timer,
        });
    }

    /// The screen for clients: the one they have in its new mode, or – a
    /// different connector – a new wl_output that takes over the panels.
    pub(super) fn offer_output(&mut self, info: &Info) {
        let (w, h) = info.mode.size();
        let mode = OutputMode {
            size: (i32::from(w), i32::from(h)).into(),
            refresh: i32::try_from(beize_screen::millihertz(&info.mode)).unwrap_or(i32::MAX),
        };
        let scale = OutputScale::Fractional(crate::scale::chosen(
            (i32::from(w), i32::from(h)),
            info.size_mm,
        ));
        if let Some(output) = &self.output
            && output.name() == info.name
        {
            let before = output.current_mode();
            output.change_current_state(Some(mode), None, Some(scale), None);
            output.set_preferred(mode);
            if let Some(before) = before.filter(|b| *b != mode) {
                output.delete_mode(before);
            }
            // The panels hear the new size, every surface the scale.
            layer_map_for_output(output).arrange();
            self.tell_scales();
            return;
        }
        let output = WlOutput::new(
            info.name.clone(),
            PhysicalProperties {
                size: info.size_mm.into(),
                subpixel: Subpixel::Unknown,
                make: "Unknown".into(),
                model: info.name.clone(),
            },
        );
        let global = output.create_global::<State>(&self.display);
        output.change_current_state(
            Some(mode),
            Some(Transform::Normal),
            Some(scale),
            Some((0, 0).into()),
        );
        output.set_preferred(mode);
        self.space.map_output(&output, (0, 0));
        let before = self.output.replace(output.clone());
        let before_global = self.output_global.replace(global);
        let (Some(before), Some(before_global)) = (before, before_global) else {
            return;
        };
        info!("{} replaces {} for clients", info.name, before.name());
        // One screen: the panels go where they went, whichever they named.
        let panels: Vec<LayerSurface> = layer_map_for_output(&before).layers().cloned().collect();
        for panel in panels {
            layer_map_for_output(&before).unmap_layer(&panel);
            if let Err(e) = layer_map_for_output(&output).map_layer(&panel) {
                warn!("a panel: {e}");
            }
        }
        layer_map_for_output(&output).arrange();
        self.tell_scales();
        self.space.unmap_output(&before);
        self.display.disable_global::<State>(before_global.clone());
        let removed =
            self.handle
                .insert_source(Timer::from_duration(GLOBAL_GRACE), move |_, _, state| {
                    state.display.remove_global::<State>(before_global.clone());
                    TimeoutAction::Drop
                });
        if let Err(e) = removed {
            warn!("the replaced screen's global stays: {}", e.error);
        }
    }

    /// linux-dmabuf with the formats the renderer imports, the GPU as the
    /// main device (feedback, version 4).
    pub(super) fn offer_dmabuf(&mut self, node: DrmNode) {
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        let formats = gpu.renderer().dmabuf_formats();
        match DmabufFeedbackBuilder::new(node.dev_id(), formats).build() {
            Ok(feedback) => {
                self.dmabuf
                    .create_global_with_default_feedback::<State>(&self.display, &feedback);
            }
            Err(e) => warn!("no linux-dmabuf for clients: {e}"),
        }
    }

    /// linux-drm-syncobj, with the GPU importing the clients' timelines (as
    /// anvil): only if its driver signals an eventfd from a syncobj point,
    /// or no commit could wait for its acquire point.
    pub(super) fn offer_syncobj(&mut self) {
        let Some(gpu) = &self.gpu else {
            return;
        };
        let device = gpu.device_fd().clone();
        if supports_syncobj_eventfd(&device) {
            self.syncobj = Some(DrmSyncobjState::new::<State>(&self.display, device));
            info!("explicit sync for clients (linux-drm-syncobj)");
        } else {
            info!("no explicit sync: the GPU's driver has no syncobj eventfd");
        }
    }

    /// localed changed the layout.
    /// Only a layout other than the last: localed's one write is two
    /// events (its file linked over the old one, then closed), and it too
    /// writes only what differs.
    pub fn reload_layout(&mut self) {
        let layout = Layout::current();
        if layout == self.layout {
            return;
        }
        let keyboard = self.keyboard.clone();
        match keyboard.set_xkb_config(self, layout.xkb()) {
            Ok(()) => info!("keyboard layout {layout}"),
            Err(e) => warn!("keyboard layout {layout}: {e:?}; keeping the previous one"),
        }
        self.layout = layout;
    }
}

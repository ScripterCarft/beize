//! The shell's control center, as one turn handles it (`Shell::turn`): the
//! devices' chain, the sound, Bluetooth, the module open over the grid, and a
//! press or drag in it. Its tiles and how they are drawn: `control_center`.

use super::*;

/// A module grows out of its tile as a window opens in place (ADR 0032
/// §5: 0.25 s, no bounce).
const MODULE_OPENS: f64 = 0.25;
/// A dragged slider's value fades in above its knob and out when let go,
/// as fast as Alt+Tab's switcher and a menu's fading (ADR 0032).
const BUBBLE_IN: f64 = 0.1;
/// Back into its tile: faster than it grew, as every closing (ADR 0032) –
/// and faster than the 0.2 s of 0.5.139, which the owner found much too
/// slow: it took 0.3 s until the grid was back, empty tile and all.
const MODULE_CLOSES: f64 = 0.15;
const BUBBLE_OUT: f64 = 0.15;
/// A slider whose level changed elsewhere glides to it, as a module grows
/// (ADR 0032 §5: 0.25 s, no bounce) – the owner, 12.12.: not a jump.
const GLIDE: f64 = 0.25;

impl Shell {
    /// The devices' chain as the device service sends it: the control center
    /// gets the tiles for the hardware there. Until the service answers
    /// again (`beize_varlink::follow`) the chain stays as it was; the
    /// journal says why.
    pub(super) fn devices_changed(&mut self) {
        let first = !self.devices.delivered();
        let now = match self.devices.take() {
            Ok(Some(now)) => now,
            Ok(None) => return,
            Err(e) => {
                crate::unfollowed("the device service", self.devices.failing(), &e);
                return;
            }
        };
        if now == self.chain && !first {
            return;
        }
        info!("devices: {now}");
        self.chain = now;
        self.control_center_changed();
    }

    /// What libpulse heard this turn, and the volume keys: the control
    /// center shows the sound as it is now. While a drag sets the volume,
    /// the journal hears the sound only once it is let go.
    pub(super) fn sound_changed(&mut self, turn: &Turn) {
        let (start, count) = turn.sound_at;
        let ready: Vec<usize> = turn
            .ready
            .iter()
            .filter(|&&i| i >= start && i < start + count)
            .map(|&i| i - start)
            .collect();
        self.sound.dispatch(&ready);
        // The keys show the volume themselves, at its end too (100 % and
        // louder), as macOS; a change the user asked for elsewhere – an app,
        // the headphones' own buttons – once PipeWire says so
        // (`Sound::take_wanted`): never one restored, never a first level,
        // nor Beize's own slider under the finger. Shown a moment, gliding
        // from where it was (`hud`).
        let mut show = false;
        for key in self.app.take_volume_keys() {
            info!("volume key {key:?}");
            // Without an output, nothing to show.
            show |= self.sound.key(key);
        }
        if self.sound.take_wanted() && self.drag.is_none() {
            info!("volume: changed by the user");
            show = true;
        }
        if show {
            self.show_hud(Level::Volume);
        }
        let Some(now) = self.sound.take_changed() else {
            return;
        };
        if now == self.sound_said {
            return;
        }
        // Not while a slider is dragged – the control center's or the level
        // display's: once let go.
        let dragged =
            self.drag == Some(Level::Volume) || (self.hud_drag && self.hud_level == Level::Volume);
        match &now {
            Some(now) if !dragged => info!("sound: {now}"),
            None => info!("sound: none"),
            Some(_) => {}
        }
        // The input on a line of its own: `sound:` says the output.
        let input = |now: &Option<sound::Now>| {
            now.as_ref().map(|n| {
                let chosen = n.input.and_then(|i| n.inputs.get(i));
                let label = chosen.map_or("none", |o| o.label.as_str());
                format!("{label} of {}", n.inputs.len())
            })
        };
        if let Some(said) = input(&now)
            && input(&self.sound_said).as_ref() != Some(&said)
        {
            info!("sound input: {said}");
        }
        let module = self.shown_module();
        // Another output's level is set where it is, not glided to from the
        // one before (`sound::same_output`).
        let known = sound::same_output(self.sound_said.as_ref(), now.as_ref());
        let volume = now.as_ref().map(|n| n.volume);
        self.sound_said = now;
        self.glide_or_set(Level::Volume, known, volume);
        // The level display shows mute as the server confirms it.
        self.redraw_hud |= self.hud.is_some() && self.hud_level == Level::Volume;
        if self.shown_module() != module {
            self.control_center_changed();
        } else {
            self.redraw_open |= self.open.is_some_and(|(o, _)| o == Open::ControlCenter);
        }
    }

    /// What BlueZ said and the answer to its question: the control center
    /// shows Bluetooth as it is now. A question closes the control center:
    /// its dialog takes the keyboard, as polkit's.
    pub(super) fn bluetooth_changed(&mut self, turn: &mut Turn) {
        let ready = turn.bluetooth_at.iter().any(|i| turn.ready.contains(i));
        let asking = self.bluetooth.window().is_some();
        let changed = self
            .bluetooth
            .handle(&mut self.app, ready, turn.bluetooth.take());
        if !asking && self.bluetooth.window().is_some() {
            self.close_menu();
        }
        if changed {
            self.bluetooth_shown();
        }
    }

    /// The control center shows Bluetooth as it is now: also at once after a
    /// press, which changes what the model shows (Connecting…) before BlueZ
    /// answers.
    fn bluetooth_shown(&mut self) {
        let now = self.bluetooth.now();
        if now == self.bluetooth_now {
            return;
        }
        if now.to_string() != self.bluetooth_now.to_string() {
            info!("bluetooth: {now}");
        }
        let module = self.shown_module();
        self.bluetooth_now = now;
        if self.shown_module() != module {
            self.control_center_changed();
        } else {
            self.redraw_open |= self.open.is_some_and(|(o, _)| o == Open::ControlCenter);
        }
    }

    /// What the brightness service said: the control center has its slider
    /// or has it not, at the level it is now.
    pub(super) fn brightness_changed(&mut self, turn: &Turn) {
        let ready = turn.brightness_at.iter().any(|i| turn.ready.contains(i));
        let had = self.brightness.level().is_some();
        if !self.brightness.handle(ready) {
            return;
        }
        self.glide_or_set(Level::Brightness, had, self.brightness.level());
        if self.brightness.level().is_some() != had {
            self.control_center_changed();
        } else {
            self.redraw_open |= self.open.is_some_and(|(o, _)| o == Open::ControlCenter);
        }
    }

    /// What the media players said, and the media keys: the control center
    /// shows what plays now.
    pub(super) fn media_changed(&mut self, turn: &Turn) {
        for key in self.app.take_media_keys() {
            info!("media key {key:?}");
            self.media.key(key);
        }
        let ready = turn.media_at.iter().any(|i| turn.ready.contains(i));
        if !self.media.handle(ready) {
            return;
        }
        let known = &mut self.known;
        let now = self.media.now(|id| names(known, id).icon);
        if now == self.media_now {
            return;
        }
        let said = |now: &Option<media::Now>| now.as_ref().map(ToString::to_string);
        if said(&now) != said(&self.media_now) {
            info!("media: {}", said(&now).as_deref().unwrap_or("none"));
        }
        self.media_now = now;
        self.redraw_open |= self.open.is_some_and(|(o, _)| o == Open::ControlCenter);
    }

    /// What the Wi-Fi service said and the password dialog's input: the
    /// control center shows Wi-Fi as it is now. The dialog closes the
    /// control center: it takes the keyboard, as polkit's.
    pub(super) fn wifi_changed(&mut self, turn: &mut Turn) {
        let ready = turn.wifi_at.iter().any(|i| turn.ready.contains(i));
        let changed = self.wifi.handle(&mut self.app, ready, turn.wifi.take());
        if self.wifi.window().is_some() && self.open.is_some_and(|(o, _)| o == Open::ControlCenter)
        {
            self.close_menu();
        }
        if changed {
            self.wifi_shown();
        }
    }

    /// As `bluetooth_shown`, for Wi-Fi (Joining…).
    fn wifi_shown(&mut self) {
        let now = self.wifi.now();
        if now == self.wifi_now {
            return;
        }
        if now.to_string() != self.wifi_now.to_string() {
            info!("wifi: {now}");
        }
        let module = self.shown_module();
        self.wifi_now = now;
        if self.shown_module() != module {
            self.control_center_changed();
        } else {
            self.redraw_open |= self.open.is_some_and(|(o, _)| o == Open::ControlCenter);
        }
    }

    /// The module as shown, with its rows: none while it is closed, or the
    /// sound's while the sound server has neither outputs nor inputs. The
    /// network's always: Wi-Fi's networks – or why there is no Wi-Fi –, and
    /// the cable.
    pub(super) fn shown_module(&self) -> Option<Opened> {
        let which = self.module_open?;
        let (title, rows, switch) = match which {
            Module::Outputs => {
                let now = self.sound.now()?;
                let rows = control_center::sound_rows(&now);
                if rows.is_empty() {
                    return None;
                }
                ("Sound", rows, None)
            }
            Module::Devices => {
                let now = &self.bluetooth_now;
                let switch = (now.power != bluetooth::Power::Unavailable)
                    .then_some(now.power == bluetooth::Power::On);
                ("Bluetooth", now.rows.clone(), switch)
            }
            Module::Networks => {
                let wifi = &self.wifi_now;
                let mut rows = if wifi.present {
                    wifi.rows.clone()
                } else {
                    // Where the hardware's chain breaks, as the tiles say.
                    let why = match self.chain.stage(beize_devices::Kind::WiFi) {
                        Some(beize_devices::Stage::NoDriver) => "Wi-Fi has no driver.",
                        Some(beize_devices::Stage::CannotStart) => "Wi-Fi can't start.",
                        Some(beize_devices::Stage::Starting) => "Wi-Fi is starting.",
                        Some(beize_devices::Stage::Up) => "Wi-Fi is not available.",
                        None => "No Wi-Fi.",
                    };
                    vec![control_center::heading("Wi-Fi"), control_center::line(why)]
                };
                rows.extend(control_center::cable(self.network));
                let title = if wifi.present { "Wi-Fi" } else { "Network" };
                (title, rows, wifi.present.then_some(wifi.powered))
            }
        };
        Some(Opened {
            which,
            title,
            rows,
            switch,
        })
    }

    /// Opens `module` over the grid, growing out of its tile. A press beside
    /// the control center or Escape takes it back into its tile, the
    /// opening backwards, and the grid shows again; a second one closes the
    /// control center, as macOS 26's.
    pub(super) fn open_module(&mut self, module: Module) {
        self.module_open = Some(module);
        self.module_closing = false;
        if let Some((Open::ControlCenter, id)) = self.open {
            self.app.hold_outside(id, true);
        }
        info!("control center: module {module:?}");
        let spring = Spring::new(MODULE_OPENS * self.slower, 0.0);
        self.module_grows.jump(0.0);
        self.module_grows.to(1.0, spring, self.since.elapsed());
        self.module_growing = true;
        self.hover = None;
        self.control_center_changed();
    }

    /// Back from the open module to the grid: it shrinks into its tile as
    /// it grew out, a little faster (`MODULE_CLOSES`), then the grid shows (`draw`). From
    /// then a press beside the control center closes it.
    pub(super) fn back_from_module(&mut self) {
        let Some(module) = self.module_open else {
            return;
        };
        if let Some((Open::ControlCenter, id)) = self.open {
            self.app.hold_outside(id, false);
        }
        if self.module_closing {
            return;
        }
        info!("control center: module {module:?} goes back");
        let spring = Spring::new(MODULE_CLOSES * self.slower, 0.0);
        self.module_grows.to(0.0, spring, self.since.elapsed());
        self.module_growing = true;
        self.module_closing = true;
        // A slider let go with it: its value goes too.
        self.drag = None;
        self.bubble_of = None;
        self.bubble_shows.jump(0.0);
        self.hover = None;
        self.redraw_open = true;
    }

    /// The control center anew, for the hardware there and the module open;
    /// open, it takes its new size where it is, drawn once the compositor
    /// configures it.
    pub(super) fn control_center_changed(&mut self) {
        // What a module shows went (the sound server): back to the grid.
        if self.shown_module().is_none() {
            self.module_open = None;
        }
        let brightness = self.brightness.level().is_some();
        let control_center = ControlCenter::new(self.shown_module().as_ref(), brightness);
        let resized = control_center.size() != self.control_center.size();
        self.control_center = control_center;
        let Some((Open::ControlCenter, id)) = self.open else {
            return;
        };
        if resized {
            let (_, anchor, align) = self.buttons.control_center_opens();
            let popup = Popup {
                anchor,
                size: self.control_center.size(),
                align,
                above: false,
            };
            if !self.app.move_popup(id, &popup) {
                self.close_menu();
                return;
            }
        }
        self.app.set_input(id, Some(&self.control_center.input()));
        self.redraw_open = true;
        // The rows moved or changed under the pointer.
        self.hovered();
    }

    /// A press, a drag or a release in the open control center: the
    /// appearance, the brightness and the sound – a slider follows the finger
    /// at once, before the service's answer (ADR 0035 §5).
    pub(super) fn control_center_input(&mut self, input: &Input) {
        match input {
            Input::Pointer(Pointer::Button {
                button: Button::Left,
                pressed: true,
            }) => {
                // Going back into its tile, the module takes no press.
                let Some(at) = self.on_menu.filter(|_| !self.module_closing) else {
                    return;
                };
                let sound = self.sound.now();
                let action = self.control_center.press(
                    at,
                    self.appearance,
                    control_center::Shown {
                        network: self.network,
                        chain: &self.chain,
                        failing: self.failing,
                        sound: sound.as_ref(),
                        bluetooth: &self.bluetooth_now,
                        wifi: &self.wifi_now,
                        media: self.media_now.as_ref(),
                        brightness: self.brightness.level(),
                        quiet: self.notes.quiet,
                    },
                );
                match action {
                    Some(control_center::Action::Appearance(chosen)) => {
                        info!("control center: appearance {chosen:?}");
                        self.app.choose_appearance(chosen);
                    }
                    Some(control_center::Action::Quiet(quiet)) => {
                        info!("control center: do not disturb {quiet}");
                        self.notes.quiet = quiet;
                        self.redraw_open = true;
                    }
                    Some(control_center::Action::Mute(muted)) => {
                        info!("control center: muted {muted}");
                        self.sound.set_muted(muted);
                    }
                    Some(control_center::Action::Slide(level, to)) => {
                        self.drag = Some(level);
                        self.bubble_of = Some(level);
                        let spring = Spring::new(BUBBLE_IN * self.slower, 0.0);
                        self.bubble_shows.to(1.0, spring, self.since.elapsed());
                        // Drawn now, even if the level stays: a press on
                        // the knob, held, changes nothing, and the value
                        // waited for the first move (0.5.139).
                        self.redraw_open = true;
                        self.slide(level, to);
                    }
                    Some(control_center::Action::Media(press)) => self.media.press(press),
                    Some(control_center::Action::Outputs) => self.open_module(Module::Outputs),
                    Some(control_center::Action::Devices) => self.open_module(Module::Devices),
                    Some(control_center::Action::Networks) => self.open_module(Module::Networks),
                    Some(control_center::Action::BluetoothPower) => {
                        if let Some(on) = self.bluetooth.toggle() {
                            self.wifi.switch(beize_wireless::Radio::Bluetooth, on);
                        }
                    }
                    Some(control_center::Action::WifiPower) => {
                        let on = !self.wifi_now.powered;
                        self.wifi.switch(beize_wireless::Radio::Wifi, on);
                    }
                    Some(control_center::Action::Row(i)) => match self.control_center.module() {
                        Some(Module::Outputs) => {
                            let target = self.control_center.module_rows().get(i);
                            let target = target.and_then(|r| r.target.as_deref());
                            let (kind, at) = target
                                .and_then(|t| t.split_once(' '))
                                .and_then(|(kind, at)| Some((kind, at.parse::<usize>().ok()?)))
                                .unwrap_or_default();
                            let now = self.sound.now();
                            let now = now.as_ref();
                            match kind {
                                "output" => {
                                    if let Some(output) =
                                        now.and_then(|n| n.outputs.get(at)).cloned()
                                    {
                                        info!("control center: output {}", output.label);
                                        self.sound.choose(&output);
                                    }
                                }
                                "input" => {
                                    if let Some(input) = now.and_then(|n| n.inputs.get(at)).cloned()
                                    {
                                        info!("control center: input {}", input.label);
                                        self.sound.choose_input(&input);
                                    }
                                }
                                _ => {}
                            }
                        }
                        Some(Module::Devices) => {
                            if let Some(row) = self.bluetooth_now.rows.get(i).cloned() {
                                self.bluetooth.press(&row);
                                self.bluetooth_shown();
                            }
                        }
                        // Wi-Fi's rows come first; the cable's take no press.
                        Some(Module::Networks) if self.wifi_now.present => {
                            if let Some(row) = self.wifi_now.rows.get(i).cloned() {
                                self.wifi.press(&mut self.app, &row);
                                self.wifi_shown();
                            }
                        }
                        Some(Module::Networks) | None => {}
                    },
                    Some(control_center::Action::AskAgain) => {
                        info!("control center: asked the services again");
                        self.ask_again();
                    }
                    None => {}
                }
            }
            Input::Pointer(Pointer::Motion(x, _)) => {
                if let Some(level) = self.drag
                    && let Some(to) = self.control_center.level_at(level, *x)
                {
                    self.slide(level, to);
                }
                self.hovered();
            }
            Input::Pointer(Pointer::Enter(..) | Pointer::Leave) => self.hovered(),
            Input::Pointer(Pointer::Button {
                button: Button::Left,
                pressed: false,
            }) => {
                // The value fades out where the knob was let go.
                if self.drag.is_some() {
                    let spring = Spring::new(BUBBLE_OUT * self.slower, 0.0);
                    self.bubble_shows.to(0.0, spring, self.since.elapsed());
                    self.redraw_open = true;
                }
                match self.drag.take() {
                    Some(Level::Volume) => {
                        self.sound_said = self.sound.now();
                        if let Some(now) = &self.sound_said {
                            info!("sound: {now}");
                        }
                        self.redraw_open = true;
                    }
                    Some(Level::Brightness) => {
                        info!("brightness: {}", self.brightness);
                        self.redraw_open = true;
                    }
                    None => {}
                }
            }
            _ => {}
        }
    }

    /// The module's row under the pointer, lit; none while a slider is
    /// dragged.
    fn hovered(&mut self) {
        let (hover, tile) = match self.drag {
            None => (
                self.control_center.hovered(self.on_menu),
                self.control_center.tile_at(self.on_menu),
            ),
            Some(_) => (None, None),
        };
        if hover != self.hover {
            self.hover = hover;
            self.redraw_open = true;
        }
        // Another tile: its line waits again, the one before back at its
        // start.
        if tile != self.tile_hover.map(|(t, _)| t) {
            self.tile_hover = tile.map(|t| (t, self.since.elapsed()));
            self.scroll_due = tile.is_some();
            self.redraw_open = true;
        }
    }

    /// How long until the line under the pointer may scroll.
    pub(super) fn scroll_timeout(&self) -> Option<std::time::Duration> {
        let (_, since) = self.tile_hover.filter(|_| self.scroll_due)?;
        Some((since + SCROLL_AFTER).saturating_sub(self.since.elapsed()))
    }

    /// The services asked at once, as the control center opens and when a
    /// tile greyed for one that does not answer is pressed.
    pub(super) fn ask_again(&mut self) {
        self.sound.again();
        self.devices.ask_now();
        self.bluetooth.ask_now();
        self.media.ask_now();
        self.wifi.ask_now();
        self.network_watch.ask_now();
    }

    /// The services that do not answer, once each time that changes: the
    /// control center greys their tiles.
    pub(super) fn failing_changed(&mut self) {
        let now = control_center::Failing {
            devices: self.devices.failing(),
            sound: self.sound.failing(),
            bluetooth: self.bluetooth.failing(),
            network: self.network_watch.failing(),
            wifi: self.wifi.failing(),
        };
        if now == self.failing {
            return;
        }
        info!("not responding: {now}");
        self.failing = now;
        self.redraw_open |= self.open.is_some_and(|(o, _)| o == Open::ControlCenter);
    }

    /// What changes from frame to frame: the row lit, the slider dragged,
    /// how far the module has grown.
    pub(super) fn live(&mut self) -> control_center::Live {
        control_center::Live {
            hover: self.hover,
            drag: self.drag,
            grown: self.module_grows.at(self.since.elapsed()) as f32,
            bubble: self
                .bubble_of
                .map(|level| (level, self.bubble_shows.at(self.since.elapsed()) as f32)),
            scroll: self.tile_hover.and_then(|(tile, since)| {
                let since = since + SCROLL_AFTER;
                let now = self.since.elapsed();
                (now >= since).then(|| (tile, (now - since).as_secs_f32()))
            }),
        }
    }

    /// A slider's level is `to` now: shown there at once while dragged or
    /// while the control center is closed, else it glides there from where
    /// it shows (macOS 26's sound slider, moved by the keys); the level
    /// display's too once it is on the screen – before, it comes with the
    /// level as it is: one movement after the other (owner, 0.5.140).
    pub(super) fn glide(&mut self, level: Level, to: Option<f32>) {
        let Some(to) = to.map(f64::from) else {
            return;
        };
        let center = self.open.is_some_and(|(o, _)| o == Open::ControlCenter);
        let hud = self.hud_seen() && self.hud_level == level;
        let at_once = !(center || hud) || self.drag == Some(level);
        let (spring, now) = (Spring::new(GLIDE * self.slower, 0.0), self.since.elapsed());
        let shown = self.level_shown(level);
        if at_once {
            shown.jump(to);
        } else if shown.target() != to {
            shown.to(to, spring, now);
            self.redraw_open = true;
            self.redraw_hud |= hud && !center;
        }
    }

    /// As `glide`, but a level not known before – the first the service
    /// says – is set where it is: nothing glides up from nothing.
    fn glide_or_set(&mut self, level: Level, known: bool, to: Option<f32>) {
        match to {
            Some(to) if !known => self.level_shown(level).jump(f64::from(to)),
            _ => self.glide(level, to),
        }
    }

    /// Where `level`'s slider shows, and glides.
    pub(super) fn level_shown(&mut self, level: Level) -> &mut Motion {
        match level {
            Level::Volume => &mut self.volume_shown,
            Level::Brightness => &mut self.brightness_shown,
        }
    }

    /// The level a press or drag on a slider chose.
    fn slide(&mut self, level: Level, to: f32) {
        match level {
            // Heard again, as macOS' and GNOME's slider.
            Level::Volume => {
                if to > 0.0 && self.sound.now().is_some_and(|n| n.muted) {
                    self.sound.set_muted(false);
                }
                self.set_volume(to);
            }
            Level::Brightness => {
                self.redraw_open |= self.brightness.set(to);
                self.glide(Level::Brightness, self.brightness.level());
            }
        }
    }

    /// The volume a press or drag chose: out at once, and shown.
    pub(super) fn set_volume(&mut self, volume: f32) {
        // The model takes it at once, before the server's answer.
        self.sound.set_volume(volume);
        self.redraw_open = true;
        self.glide(Level::Volume, self.sound.now().map(|n| n.volume));
    }
}

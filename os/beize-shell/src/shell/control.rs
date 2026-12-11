//! The shell's control center, as one turn handles it (`Shell::turn`): the
//! devices' chain, the sound, Bluetooth, the module open over the grid, and a
//! press or drag in it. Its tiles and how they are drawn: `control_center`.

use super::*;

impl Shell {
    /// The devices' chain as the device service sends it: the control center
    /// gets the tiles for the hardware there. A subscription the service
    /// ended is asked again if it had worked (`beize_varlink::follow`); one
    /// that never answered is broken (the journal says why), and the chain
    /// stays as it was.
    pub(super) fn devices_changed(&mut self, turn: &Turn) {
        let Some(watch) = &mut self.devices else {
            return;
        };
        if !turn.devices_at.is_some_and(|i| turn.ready.contains(&i)) {
            return;
        }
        let first = !watch.delivered();
        let now = match watch.take() {
            Ok(Some(now)) => now,
            Ok(None) => return,
            Err(e) => {
                warn!("the device service: {e}");
                if watch.fd().is_none() {
                    self.devices = None;
                }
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
        for key in self.app.take_volume_keys() {
            info!("volume key {key:?}");
            self.sound.key(key);
        }
        let Some(now) = self.sound.take_changed() else {
            return;
        };
        if now == self.sound_now {
            return;
        }
        match &now {
            Some(now) if !self.volume_drag => info!("sound: {now}"),
            None => info!("sound: none"),
            Some(_) => {}
        }
        let module = self.shown_module();
        self.sound_now = now;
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
        if !changed {
            return;
        }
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
        if !changed {
            return;
        }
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
    /// outputs' while the sound server has none, Wi-Fi's without a device.
    pub(super) fn shown_module(&self) -> Option<(Module, usize)> {
        match self.module_open? {
            Module::Outputs => match &self.sound_now {
                Some(now) if !now.outputs.is_empty() => Some((Module::Outputs, now.outputs.len())),
                _ => None,
            },
            Module::Devices => Some((Module::Devices, self.bluetooth_now.rows.len())),
            Module::Networks => self
                .wifi_now
                .present
                .then_some((Module::Networks, self.wifi_now.rows.len())),
        }
    }

    /// Opens `module` over the grid; it closes with the control center, as
    /// macOS 26's.
    pub(super) fn open_module(&mut self, module: Module) {
        self.module_open = Some(module);
        info!("control center: module {module:?}");
        self.control_center_changed();
    }

    /// The control center anew, for the hardware there and the module open;
    /// open, it takes its new size where it is, drawn once the compositor
    /// configures it.
    pub(super) fn control_center_changed(&mut self) {
        let control_center = ControlCenter::new(self.shown_module());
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
            self.open_moved = true;
        }
        self.app.set_input(id, Some(&self.control_center.input()));
        self.redraw_open = true;
    }

    /// A press, a drag or a release in the open control center: the
    /// appearance, and the sound – the volume follows the finger at once,
    /// before the server's answer (ADR 0035 §5).
    pub(super) fn control_center_input(&mut self, input: &Input) {
        match input {
            Input::Pointer(Pointer::Button {
                button: Button::Left,
                pressed: true,
            }) => {
                let Some(at) = self.on_menu else {
                    return;
                };
                let action = self.control_center.press(
                    at,
                    self.appearance,
                    control_center::Shown {
                        sound: self.sound_now.as_ref(),
                        bluetooth: &self.bluetooth_now,
                        wifi: &self.wifi_now,
                        media: self.media_now.as_ref(),
                    },
                );
                match action {
                    Some(control_center::Action::Appearance(chosen)) => {
                        info!("control center: appearance {chosen:?}");
                        self.app.choose_appearance(chosen);
                    }
                    Some(control_center::Action::Mute(muted)) => {
                        info!("control center: muted {muted}");
                        self.sound.set_muted(muted);
                    }
                    Some(control_center::Action::Volume(volume)) => {
                        self.volume_drag = true;
                        self.set_volume(volume);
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
                            let output = self.sound_now.as_ref().and_then(|n| n.outputs.get(i));
                            if let Some(output) = output.cloned() {
                                info!("control center: output {}", output.label);
                                self.sound.choose(&output);
                            }
                        }
                        Some(Module::Devices) => {
                            if let Some(row) = self.bluetooth_now.rows.get(i).cloned() {
                                self.bluetooth.press(&row);
                            }
                        }
                        Some(Module::Networks) => {
                            if let Some(row) = self.wifi_now.rows.get(i).cloned() {
                                self.wifi.press(&mut self.app, &row);
                            }
                        }
                        None => {}
                    },
                    None => {}
                }
            }
            Input::Pointer(Pointer::Motion(x, _)) if self.volume_drag => {
                if let Some(volume) = self.control_center.volume_at(*x) {
                    self.set_volume(volume);
                }
            }
            Input::Pointer(Pointer::Button {
                button: Button::Left,
                pressed: false,
            }) if self.volume_drag => {
                self.volume_drag = false;
                if let Some(now) = &self.sound_now {
                    info!("sound: {now}");
                }
            }
            _ => {}
        }
    }

    /// The volume a press or drag chose: out at once, and shown.
    pub(super) fn set_volume(&mut self, volume: f32) {
        self.sound.set_volume(volume);
        if let Some(now) = &mut self.sound_now
            && now.volume != volume
        {
            now.volume = volume;
            self.redraw_open = true;
        }
    }
}

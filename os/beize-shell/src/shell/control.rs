//! The shell's control center, as one turn handles it (`Shell::turn`): the
//! devices' chain, the sound, Bluetooth, the list open below a tile, and a
//! press or drag in it. Its tiles and how they are drawn: `control_center`.

use super::*;

impl Shell {
    /// The devices' chain as the device service sends it: the control center
    /// gets the tiles for the hardware there. If the service
    /// ends a subscription that worked (it was stopped), the shell asks once
    /// more; one that ends before its first answer is broken (the journal
    /// says why), and the chain stays as it was.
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
                self.devices = if watch.delivered() {
                    beize_devices::Watch::new()
                        .inspect_err(|e| warn!("the device service: {e}"))
                        .ok()
                } else {
                    None
                };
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
        let list = self.shown_list();
        self.sound_now = now;
        if self.shown_list() != list {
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
        let list = self.shown_list();
        self.bluetooth_now = now;
        if self.shown_list() != list {
            self.control_center_changed();
        } else {
            self.redraw_open |= self.open.is_some_and(|(o, _)| o == Open::ControlCenter);
        }
    }

    /// The list as shown, with its rows: none while it is closed, or the
    /// outputs' while there is no choice.
    pub(super) fn shown_list(&self) -> Option<(List, usize)> {
        match self.list_open? {
            List::Outputs => match &self.sound_now {
                Some(now) if now.outputs.len() > 1 => Some((List::Outputs, now.outputs.len())),
                _ => None,
            },
            List::Devices => Some((List::Devices, self.bluetooth_now.rows.len())),
        }
    }

    /// Opens `list` below its tile, or closes it if it is open; one at a
    /// time.
    pub(super) fn toggle_list(&mut self, list: List) {
        self.list_open = if self.list_open == Some(list) {
            None
        } else {
            Some(list)
        };
        info!("control center: list {:?}", self.list_open);
        self.control_center_changed();
    }

    /// The control center anew, for the hardware there and the list open;
    /// open, it takes its new size where it is, drawn once the compositor
    /// configures it.
    pub(super) fn control_center_changed(&mut self) {
        let control_center = ControlCenter::new(self.shown_list());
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
                    self.sound_now.as_ref(),
                    &self.bluetooth_now,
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
                    Some(control_center::Action::Outputs) => self.toggle_list(List::Outputs),
                    Some(control_center::Action::Devices) => self.toggle_list(List::Devices),
                    Some(control_center::Action::BluetoothPower) => self.bluetooth.toggle(),
                    Some(control_center::Action::Row(i)) => match self.control_center.list() {
                        Some(List::Outputs) => {
                            let output = self.sound_now.as_ref().and_then(|n| n.outputs.get(i));
                            if let Some(output) = output.cloned() {
                                info!("control center: output {}", output.label);
                                self.sound.choose(&output);
                            }
                        }
                        Some(List::Devices) => {
                            if let Some(row) = self.bluetooth_now.rows.get(i).cloned() {
                                self.bluetooth.press(&row);
                            }
                        }
                        None => {}
                    },
                    None => {}
                }
            }
            Input::Pointer(Pointer::Motion(x, _)) if self.volume_drag => {
                let volume = self
                    .sound_now
                    .as_ref()
                    .and_then(|now| self.control_center.volume_at(*x, now));
                if let Some(volume) = volume {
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

//! The level shown a moment when it changes with the control center
//! closed (`control_center::Hud`): at the top right, where the control
//! center opens, as macOS 26's. The compositor fades it in with its first
//! frame and out as it goes (`App::mark_fades`), so that frame is complete
//! and in its place; it stays while the level changes and a little after
//! – no window, no frame while nothing changes. Meanwhile the control center's button is lit and holds
//! the device's symbol. With the pointer over it its knob shows and a press
//! or drag sets the level; it stays while the pointer is there. The control
//! center opening takes its place at once.

use super::*;
use control_center::Hud;

/// The knob and the button's symbol come as fast as a slider's value, and
/// go as fast as the display (ADR 0032).
const HUD_IN: f64 = 0.1;
const HUD_OUT: f64 = 0.15;
/// How long it stays after the last change, or after the pointer left:
/// long enough to read the number, short enough not to cover what lies
/// below for long.
const HUD_STAYS: std::time::Duration = std::time::Duration::from_millis(1500);

impl Shell {
    /// `level` changed from elsewhere: shown, or shown longer.
    pub(super) fn show_hud(&mut self, level: Level) {
        if self.open.is_some_and(|(o, _)| o == Open::ControlCenter) {
            return;
        }
        let now = self.since.elapsed();
        // The other level's gives way at once.
        if self.hud.is_some() && self.hud_level != level {
            self.hide_hud(false);
        }
        if self.hud.is_none() {
            let overlay = Overlay {
                namespace: "level",
                size: Hud::size(),
                keyboard: false,
                at: Place::BelowPanels(bar::MARGIN as u32),
            };
            match self.app.overlay(&overlay) {
                Ok(id) => {
                    info!("level display: {level:?} shown");
                    // Its tile takes the pointer; beside it, what lies below.
                    self.app.set_input(id, Some(&[Hud::tile()]));
                    self.app.mark_fades(id, true);
                    self.hud = Some(id);
                    self.hud_level = level;
                    self.hud_hover = false;
                    self.hud_drag = false;
                    self.hud_knob.jump(0.0);
                }
                Err(e) => {
                    warn!("the level's display: {e}");
                    return;
                }
            }
        }
        // Shown, or shown longer: the control center's button lit with the
        // device's symbol. Its time runs from its first frame on the screen
        // (`hud_turn`) – a frame late on a slow machine still shows as long.
        let spring = Spring::new(HUD_IN * self.slower, 0.0);
        self.bar_symbol = self.hud_symbol();
        if self.bar_level.target() < 1.0 {
            self.bar_level.to(1.0, spring, now);
            self.redraw_bar = true;
        }
        if self.hud_until.is_some() {
            self.hud_until = Some(now + HUD_STAYS);
        }
        self.redraw_hud = true;
    }

    /// Whether it is on the screen: its first frame shown.
    pub(super) fn hud_seen(&self) -> bool {
        self.hud.is_some() && self.hud_until.is_some()
    }

    /// It goes: the compositor fades it out, or with `fading` false it is
    /// gone at once (the control center taking its place); the button goes
    /// out with it.
    fn hide_hud(&mut self, fading: bool) {
        let Some(id) = self.hud.take() else {
            return;
        };
        self.hud_until = None;
        if !fading {
            self.app.mark_fades(id, false);
        }
        self.app.close(id);
        info!("level display gone");
        self.redraw_hud = false;
        self.hud_drag = false;
        self.hud_hover = false;
        let spring = Spring::new(HUD_OUT * self.slower, 0.0);
        self.bar_level.to(0.0, spring, self.since.elapsed());
        self.redraw_bar = true;
    }

    /// What it shows the level of: the output's name and symbol, or the
    /// screen's.
    fn hud_device(&self) -> (String, &'static str) {
        match self.hud_level {
            Level::Volume => self
                .sound
                .now()
                .and_then(|n| n.chosen.and_then(|i| n.outputs.get(i)).cloned())
                .map_or(("Sound".to_owned(), "speaker-high"), |o| {
                    (o.label.clone(), o.symbol(false))
                }),
            Level::Brightness => ("Display".to_owned(), "sun"),
        }
    }

    fn hud_symbol(&self) -> &'static str {
        self.hud_device().1
    }

    /// The pointer on it, its time running out, the control center
    /// opening: it goes.
    pub(super) fn hud_turn(&mut self, turn: &Turn) {
        if self.hud.is_none() {
            return;
        }
        let now = self.since.elapsed();
        if let Some(events) = &turn.hud {
            self.redraw_hud |= events.configured;
            for input in &events.input {
                let Input::Pointer(pointer) = input else {
                    continue;
                };
                match *pointer {
                    Pointer::Enter(x, _) | Pointer::Motion(x, _) => {
                        self.hud_hover = true;
                        self.hud_x = x;
                        if self.hud_drag {
                            self.hud_slide(x);
                        }
                    }
                    Pointer::Leave => {
                        self.hud_hover = false;
                        self.hud_let_go();
                    }
                    Pointer::Button {
                        button: Button::Left,
                        pressed,
                    } => {
                        if pressed {
                            self.hud_drag = true;
                            self.hud_slide(self.hud_x);
                        } else {
                            self.hud_let_go();
                        }
                    }
                    _ => {}
                }
            }
            let knob = if self.hud_hover { 1.0 } else { 0.0 };
            if self.hud_knob.target() != knob {
                let spring = Spring::new(HUD_IN * self.slower, 0.0);
                self.hud_knob.to(knob, spring, now);
                self.redraw_hud = true;
            }
            // The number above the knob while dragged, as the control
            // center's.
            let bubble = if self.hud_drag { 1.0 } else { 0.0 };
            if self.hud_bubble.target() != bubble {
                let spring = Spring::new(HUD_IN * self.slower, 0.0);
                self.hud_bubble.to(bubble, spring, now);
                self.redraw_hud = true;
            }
        }
        // Its time starts with its first frame on the screen, and runs
        // again while the pointer is on it.
        let shown = self.hud.is_some_and(|id| self.app.frames(id).1 > 0);
        if shown && (self.hud_until.is_none() || self.hud_hover) {
            self.hud_until = Some(now + HUD_STAYS);
        }
        let center = self.open.is_some_and(|(o, _)| o == Open::ControlCenter);
        if center {
            self.hide_hud(false);
        } else if self.hud_until.is_some_and(|until| now >= until) {
            self.hide_hud(true);
        }
    }

    /// Its slider let go: the journal hears the sound once, as after the
    /// control center's (`control_center_input`).
    fn hud_let_go(&mut self) {
        if !std::mem::take(&mut self.hud_drag) || self.hud_level != Level::Volume {
            return;
        }
        self.sound_said = self.sound.now();
        if let Some(now) = &self.sound_said {
            info!("sound: {now}");
        }
    }

    /// A press or drag on it at `x`: the level there, as the control
    /// center's slider sets it.
    fn hud_slide(&mut self, x: f64) {
        let to = Hud::level_at(x);
        match self.hud_level {
            Level::Volume => {
                if to > 0.0 && self.sound.now().is_some_and(|n| n.muted) {
                    self.sound.set_muted(false);
                }
                self.sound.set_volume(to);
                self.volume_shown.jump(f64::from(to));
            }
            Level::Brightness => {
                self.brightness.set(to);
                let level = self.brightness.level().unwrap_or(to);
                self.brightness_shown.jump(f64::from(level));
            }
        }
        self.redraw_hud = true;
    }

    /// When its time runs out: the turn must look then.
    pub(super) fn hud_timeout(&self) -> Option<std::time::Duration> {
        self.hud_until
            .map(|until| until.saturating_sub(self.since.elapsed()))
    }

    pub(super) fn draw_hud(&mut self) -> Result<(), String> {
        let Some(id) = self.hud else {
            return Ok(());
        };
        if !self.redraw_hud || !self.app.ready(id) {
            return Ok(());
        }
        let now = self.since.elapsed();
        let knob = self.hud_knob.at(now) as f32;
        let bubble = self.hud_bubble.at(now) as f32;
        let (value, muted, gliding) = match self.hud_level {
            Level::Volume => (
                self.volume_shown.at(now) as f32,
                self.sound.now().is_some_and(|n| n.muted),
                self.volume_shown.moving(),
            ),
            Level::Brightness => (
                self.brightness_shown.at(now) as f32,
                false,
                self.brightness_shown.moving(),
            ),
        };
        let (name, _) = self.hud_device();
        self.app.set_glass(id, Some(Hud::glass()));
        let scene = Hud::draw(
            self.app.text(),
            (self.hud_level, &name),
            (value, muted),
            (knob, bubble),
            self.appearance,
        );
        self.app.draw(id, &scene).map_err(|e| e.to_string())?;
        // Moving: again once it is ready.
        self.redraw_hud = self.hud_knob.moving() || self.hud_bubble.moving() || gliding;
        Ok(())
    }
}

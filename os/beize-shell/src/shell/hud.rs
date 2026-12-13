//! The level shown a moment when it changes with the control center
//! closed (`control_center::Hud`): at the top right, where the control
//! center opens, as macOS 26's; it fades in, stays while the level changes
//! and a little after, fades out and goes – no window, no frame while
//! nothing changes. Meanwhile the control center's button is lit and holds
//! the device's symbol. With the pointer over it its knob shows and a press
//! or drag sets the level; it stays while the pointer is there. The control
//! center opening takes its place at once.

use super::*;
use control_center::Hud;

/// It fades in as fast as a slider's value, and out as that (ADR 0032);
/// the knob and the button's symbol as fast.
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
        if self.hud.is_some()
            && self.hud_level != level
            && let Some(id) = self.hud.take()
        {
            self.app.close(id);
        }
        if self.hud.is_none() {
            let overlay = Overlay {
                namespace: "level",
                size: Hud::size(),
                keyboard: false,
                right: Some(bar::MARGIN as u32),
            };
            match self.app.overlay(&overlay) {
                Ok(id) => {
                    info!("level display: {level:?} shown");
                    // Its tile takes the pointer; beside it, what lies below.
                    self.app.set_input(id, Some(&[Hud::tile()]));
                    self.hud = Some(id);
                    self.hud_level = level;
                    self.hud_shows.jump(0.0);
                    self.hud_hover = false;
                    self.hud_drag = false;
                    self.hud_knob.jump(0.0);
                    self.hud_entering = true;
                    self.hud_glide = None;
                }
                Err(e) => {
                    warn!("the level's display: {e}");
                    return;
                }
            }
        }
        self.redraw_hud = true;
        // New, it starts with its first frame (`draw_hud`): fading in from
        // the request, it would show up half faded in, the compositor's
        // answer and the frame having taken that long.
        if !self.hud_entering {
            self.hud_appears(now);
        }
    }

    /// It fades in or stays shown, the control center's button lit with
    /// the device's symbol, its time starting now.
    fn hud_appears(&mut self, now: std::time::Duration) {
        let spring = Spring::new(HUD_IN * self.slower, 0.0);
        self.hud_shows.to(1.0, spring, now);
        self.bar_symbol = self.hud_symbol();
        if self.bar_level.target() < 1.0 {
            self.bar_level.to(1.0, spring, now);
            self.redraw_bar = true;
        }
        self.hud_until = now + HUD_STAYS;
        self.redraw_hud = true;
    }

    /// What it shows the level of: the output's name and symbol, or the
    /// screen's.
    fn hud_device(&self) -> (String, &'static str) {
        match self.hud_level {
            Level::Volume => self
                .sound_now
                .as_ref()
                .and_then(|n| n.chosen.and_then(|i| n.outputs.get(i)))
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
    /// opening: it fades out, and goes once faded.
    pub(super) fn hud_turn(&mut self, turn: &Turn) {
        let Some(id) = self.hud else {
            return;
        };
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
                        self.hud_drag = false;
                    }
                    Pointer::Button {
                        button: Button::Left,
                        pressed,
                    } => {
                        self.hud_drag = pressed;
                        if pressed {
                            self.hud_slide(self.hud_x);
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
        // It stays while the pointer is on it, and a while after.
        if self.hud_hover && self.hud_shows.target() > 0.0 {
            self.hud_until = now + HUD_STAYS;
        }
        let center = self.open.is_some_and(|(o, _)| o == Open::ControlCenter);
        if center {
            self.hud_shows.jump(0.0);
            self.hud_entering = false;
        } else if self.hud_entering {
            // Not drawn yet: its time has not started.
            return;
        } else if self.hud_shows.target() > 0.0 && now >= self.hud_until {
            let spring = Spring::new(HUD_OUT * self.slower, 0.0);
            self.hud_shows.to(0.0, spring, now);
            self.redraw_hud = true;
        }
        if self.hud_shows.target() == 0.0 && self.bar_level.target() > 0.0 {
            let spring = Spring::new(HUD_OUT * self.slower, 0.0);
            self.bar_level.to(0.0, spring, now);
            self.redraw_bar = true;
        }
        if self.hud_shows.target() == 0.0 && !self.hud_shows.moving() {
            // A glide it held back: the slider is there at once.
            if let Some(to) = self.hud_glide.take() {
                let level = self.hud_level;
                self.level_shown(level).jump(to);
            }
            self.app.close(id);
            info!("level display gone");
            self.hud = None;
            self.redraw_hud = false;
        }
    }

    /// A press or drag on it at `x`: the level there, as the control
    /// center's slider sets it.
    fn hud_slide(&mut self, x: f64) {
        let to = Hud::level_at(x);
        self.hud_glide = None;
        match self.hud_level {
            Level::Volume => {
                if to > 0.0 && self.sound_now.as_ref().is_some_and(|n| n.muted) {
                    self.sound.set_muted(false);
                }
                self.sound.set_volume(to);
                if let Some(now) = &mut self.sound_now {
                    now.volume = to;
                }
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
        (self.hud.is_some() && !self.hud_entering && self.hud_shows.target() > 0.0)
            .then(|| self.hud_until.saturating_sub(self.since.elapsed()))
    }

    pub(super) fn draw_hud(&mut self) -> Result<(), String> {
        let Some(id) = self.hud else {
            return Ok(());
        };
        if !self.redraw_hud || !self.app.ready(id) {
            return Ok(());
        }
        let now = self.since.elapsed();
        // Its first frame: now it fades in, and its time starts.
        let first = self.hud_entering;
        if first {
            self.hud_entering = false;
            self.hud_appears(now);
        }
        let shown = self.hud_shows.at(now) as f32;
        if first {
            info!("level display: first frame, faded in {shown:.2}");
        }
        // Faded in: the level glides to where it changed to (`glide`).
        if self.hud_glide.is_some() && self.hud_shows.target() == 1.0 && !self.hud_shows.moving() {
            self.glide_held();
        }
        let knob = self.hud_knob.at(now) as f32;
        let bubble = self.hud_bubble.at(now) as f32;
        let (value, muted, gliding) = match self.hud_level {
            Level::Volume => (
                self.volume_shown.at(now) as f32,
                self.sound_now.as_ref().is_some_and(|n| n.muted),
                self.volume_shown.moving(),
            ),
            Level::Brightness => (
                self.brightness_shown.at(now) as f32,
                false,
                self.brightness_shown.moving(),
            ),
        };
        let (name, _) = self.hud_device();
        self.app.set_glass(id, Some(Hud::glass(shown)));
        let scene = Hud::draw(
            self.app.text(),
            (self.hud_level, &name),
            (value, muted),
            (shown, knob, bubble),
            self.appearance,
        );
        self.app.draw(id, &scene).map_err(|e| e.to_string())?;
        // Fading or gliding: again once it is ready.
        self.redraw_hud = self.hud_shows.moving()
            || self.hud_knob.moving()
            || self.hud_bubble.moving()
            || self.hud_glide.is_some()
            || gliding;
        Ok(())
    }
}

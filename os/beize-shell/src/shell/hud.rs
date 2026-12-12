//! The level shown a moment when it changes with the control center
//! closed (`control_center::Hud`): at the top right, where the control
//! center opens, as macOS 26's; it fades in, stays while the level changes
//! and a little after, fades out and goes – no window, no frame while
//! nothing changes. The control center opening takes its place at once.

use super::*;
use control_center::Hud;

/// It fades in as fast as a slider's value, and out as that (ADR 0032).
const HUD_IN: f64 = 0.1;
const HUD_OUT: f64 = 0.15;
/// How long it stays after the last change: long enough to read the
/// number, short enough not to cover what lies below for long.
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
                    // Clicks go through it to what lies below.
                    self.app.set_input(id, Some(&[]));
                    info!("level display: {level:?} shown");
                    self.hud = Some(id);
                    self.hud_level = level;
                    self.hud_shows.jump(0.0);
                }
                Err(e) => {
                    warn!("the level's display: {e}");
                    return;
                }
            }
        }
        self.hud_shows
            .to(1.0, Spring::new(HUD_IN * self.slower, 0.0), now);
        self.hud_until = now + HUD_STAYS;
        self.redraw_hud = true;
    }

    /// Its time ran out, or the control center opened: it fades out, and
    /// goes once faded.
    pub(super) fn hud_turn(&mut self, turn: &Turn) {
        let Some(id) = self.hud else {
            return;
        };
        if let Some(events) = &turn.hud {
            self.redraw_hud |= events.configured;
        }
        let now = self.since.elapsed();
        let center = self.open.is_some_and(|(o, _)| o == Open::ControlCenter);
        if center {
            self.hud_shows.jump(0.0);
        } else if self.hud_shows.target() > 0.0 && now >= self.hud_until {
            self.hud_shows
                .to(0.0, Spring::new(HUD_OUT * self.slower, 0.0), now);
            self.redraw_hud = true;
        }
        if self.hud_shows.target() == 0.0 && !self.hud_shows.moving() {
            self.app.close(id);
            info!("level display gone");
            self.hud = None;
            self.redraw_hud = false;
        }
    }

    /// When its time runs out: the turn must look then.
    pub(super) fn hud_timeout(&self) -> Option<std::time::Duration> {
        (self.hud.is_some() && self.hud_shows.target() > 0.0)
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
        let shown = self.hud_shows.at(now) as f32;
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
        self.app.set_glass(id, Some(Hud::glass(shown)));
        let scene = Hud::draw(
            self.app.text(),
            (self.hud_level, value, muted),
            shown,
            self.appearance,
        );
        self.app.draw(id, &scene).map_err(|e| e.to_string())?;
        // Fading or gliding: again once it is ready.
        self.redraw_hud = self.hud_shows.moving() || gliding;
        Ok(())
    }
}

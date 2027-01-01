//! Who hears or films (`crate::in_use`) on the screen: its surface above all windows,
//! the pointer on it, its menu, and what stops an app.

use super::*;
use crate::in_use::{self, Did};

impl Shell {
    /// Who hears or films, over every window: nothing an app does hides it.
    pub(super) fn in_use_changes(&mut self, turn: &Turn) {
        let now = self.since.elapsed();
        let has = self.questions.in_use(&self.sound);
        for what in self.questions.take_allowed() {
            self.in_use.allowed(&what);
        }
        let open = self.in_use.open();
        let changed = self.in_use.turn(now, &has, self.sound.wishes().known());
        if changed {
            let said: Vec<String> = self
                .in_use
                .iter()
                .map(|(id, right)| format!("{id} {}", right.name()))
                .collect();
            let said = if said.is_empty() {
                "nothing".to_owned()
            } else {
                said.join(", ")
            };
            info!("in use: {said}");
        }
        if changed || self.in_use.open() != open || self.in_use.moving() {
            self.redraw_in_use = true;
        }
        self.redraw_bar |= self.in_use.room(now).1;
        if let Some(events) = &turn.in_use {
            self.redraw_in_use |= events.configured;
            if events.closed
                && let Some(id) = self.in_use_over.take()
            {
                self.app.close(id);
            }
        }
        self.in_use_menu_changes(now);
        if !self.in_use.shown() {
            self.in_use_again = None;
            if let Some(id) = self.in_use_over.take() {
                info!("in use: nothing to be seen");
                self.app.close(id);
                self.in_use_pointer[1] = None;
                self.in_use_said = "";
            }
            return;
        }
        if self.in_use_over.is_some() || self.in_use_again.is_some_and(|again| now < again) {
            return;
        }
        self.in_use_again = None;
        let overlay = Overlay {
            namespace: "in-use",
            size: in_use::SIZE,
            keyboard: false,
            at: Place::Corner(0),
        };
        match self.app.overlay(&overlay) {
            Ok(id) => {
                self.app.set_input(id, Some(&[]));
                self.in_use_takes = None;
                self.in_use_over = Some(id);
            }
            Err(e) => {
                warn!("who hears or films: {e}");
                self.in_use_again = Some(now + Duration::from_secs(1));
            }
        }
    }

    /// The menu's rows follow who hears or films; after the last it closes.
    fn in_use_menu_changes(&mut self, now: Duration) {
        let Some((Open::InUse, id)) = self.open else {
            return;
        };
        if self.in_use.menu_done(now) {
            self.close_menu();
            return;
        }
        let known = &mut self.known;
        self.in_use.menu_named(&mut |id: &str| names(known, id));
        let Some(menu) = self.in_use.menu() else {
            return;
        };
        self.redraw_open |= std::mem::take(&mut menu.changed);
        if std::mem::take(&mut menu.grew) {
            let size = menu.size();
            info!("menu rows: {}", menu.places_said());
            let popup = self.in_use_popup(size);
            self.app.move_popup(id, &popup);
        }
    }

    /// Where its menu opens: below it, a little off the screen's edge, and out of its
    /// middle.
    pub(super) fn in_use_popup(&self, size: (u32, u32)) -> Popup {
        let width = self.app.size(self.in_use_parent()).0 as f32;
        Popup {
            anchor: Rect {
                x: width - 2.0 * in_use::MIDDLE + 4.0,
                y: 0.0,
                w: 2.0 * in_use::MIDDLE - 8.0,
                h: 2.0 * in_use::MIDDLE,
            },
            size,
            align: Align::Right,
            above: false,
        }
    }

    /// Whose click opened its menu: the bar's, or over a fullscreen window its own.
    pub(super) fn in_use_parent(&self) -> WindowId {
        self.in_use_over
            .filter(|_| self.in_use_by_itself)
            .unwrap_or(self.bar)
    }

    /// The pointer on it. Where the bar is, it is the bar's pointer: its own surface
    /// lets everything through. Over a fullscreen window only the capsule takes a click:
    /// the dot would take one meant for the window.
    pub(super) fn in_use_input(&mut self, turn: &Turn, was: Option<Open>, opening: &mut Opening) {
        let now = self.since.elapsed();
        let widths = [self.app.size(self.bar).0, in_use::SIZE.0].map(f64::from);
        let none = Vec::new();
        let own = turn.in_use.as_ref().map_or(&none, |events| &events.input);
        for (i, inputs) in [&turn.bar.input, own].into_iter().enumerate() {
            for input in inputs {
                let Input::Pointer(pointer) = input else {
                    continue;
                };
                match *pointer {
                    Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                        self.in_use_pointer[i] = Some((widths[i] - x, y));
                    }
                    Pointer::Leave => self.in_use_pointer[i] = None,
                    Pointer::Button {
                        button: Button::Left,
                        pressed: true,
                    } => {
                        let on = self.in_use_pointer[i].is_some_and(|at| self.in_use.holds(at));
                        // Its own button again: closed already, it stays closed.
                        if on && was != Some(Open::InUse) {
                            self.in_use_by_itself = i == 1;
                            *opening = Some((Open::InUse, Rect::default(), Align::Right));
                        }
                    }
                    _ => {}
                }
            }
        }
        let [bar, own] = self.in_use_pointer;
        let open = self.in_use.open();
        self.in_use.pointer(now, own.or(bar));
        self.redraw_in_use |= self.in_use.open() != open;

        let Some(id) = self.in_use_over else {
            return;
        };
        let takes =
            (self.app.menu_bar_covered() && self.in_use.open()).then(|| self.in_use.place());
        if self.in_use_takes != takes {
            self.in_use_takes = takes;
            let place = takes.map(|(w, h)| Rect {
                x: in_use::SIZE.0 as f32 - w,
                y: 0.0,
                w,
                h,
            });
            self.app.set_input(id, Some(place.as_slice()));
            if place.is_none() {
                self.in_use_pointer[1] = None;
            }
            // It holds from the next frame on.
            self.redraw_in_use = true;
        }
    }

    /// What the person did in its menu; whether that closes it.
    pub(super) fn in_use_menu_input(&mut self, input: &Input) -> bool {
        let Some(menu) = self.in_use.menu() else {
            return true;
        };
        let did = menu.input(input);
        self.redraw_open |= std::mem::take(&mut menu.changed);
        match did {
            Did::Nothing => false,
            Did::Shut => true,
            Did::Stop(app) => {
                let now = self.since.elapsed();
                for right in self.in_use.of(&app) {
                    self.questions.stop(now, &mut self.sound, &app, right);
                    self.in_use.stopped(&(app.clone(), right));
                }
                false
            }
        }
    }

    pub(super) fn draw_in_use(&mut self) -> Result<(), String> {
        let Some(id) = self.in_use_over else {
            return Ok(());
        };
        if !(self.redraw_in_use && self.app.ready(id)) {
            return Ok(());
        }
        let (w, h) = self.app.size(id);
        let mut scene = Scene::new();
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w: w as f32,
            h: h as f32,
        });
        self.in_use.draw(&mut scene, w as f32, self.since.elapsed());
        self.redraw_in_use = self.in_use.moving();
        self.app.draw(id, &scene).map_err(|e| e.to_string())?;
        let said = if self.in_use.open() {
            "in use: a capsule"
        } else {
            "in use: a dot"
        };
        if !self.redraw_in_use && self.in_use_said != said {
            info!("{said}");
            self.in_use_said = said;
        }
        Ok(())
    }
}

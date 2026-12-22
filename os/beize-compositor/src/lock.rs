//! The session locked (ADR 0036 §1.5): at once, before the lock screen is
//! there, only the background shows, and nothing of the desktop is seen,
//! gets a key or feels the pointer until the lock screen says the password
//! was right. That is a cover of the program in `beize-lock.service`, known
//! by its unit as the shell is (`trust`): what draws the greeter draws it.
//! Gone without unlocking, it is started again and the session stays
//! locked.
//!
//! Everything that gives out the keyboard goes through `set_keyboard`;
//! what lies under the pointer is asked in `surface_under`, `window_under`
//! and `edge_under`, which know no window while locked.

use beize_systemd::login::Lock;
use smithay::reexports::calloop::{LoopHandle, channel};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::SERIAL_COUNTER;
use smithay::wayland::shell::xdg::PopupSurface;
use tracing::{info, warn};

use crate::apps::LockScreen;
use crate::state::{ClientState, State};

/// How many times in a row the lock screen may end without unlocking
/// before the greeter unlocks instead (ADR 0036 §1.5).
const LOCK_FAILURES: u32 = 5;

/// Whether `surface` is the lock screen's.
pub fn is_locks(surface: &WlSurface) -> bool {
    surface
        .client()
        .and_then(|c| c.get_data::<ClientState>().map(|d| d.lock))
        .unwrap_or(false)
}

/// Locks when logind says so: before sleep, and for `loginctl
/// lock-session`.
pub fn follow_logind(handle: &LoopHandle<'static, State>) {
    let Ok(session) = std::env::var("XDG_SESSION_ID") else {
        return;
    };
    if crate::login::greeter() {
        return;
    }
    let (says, said) = channel::channel();
    let heard = handle.insert_source(said, |event, _, state| {
        if let channel::Event::Msg(word) = event {
            state.lock();
            if let Lock::BeforeSleep(held) = word {
                state.sleep_waits = Some(held);
                // At once if nothing is to be drawn.
                state.sleep_may_come();
            }
        }
    });
    if let Err(e) = heard {
        warn!("logind's word to lock: {}", e.error);
        return;
    }
    let follows = std::thread::Builder::new()
        .name("logind".into())
        .spawn(move || {
            if let Err(e) =
                beize_systemd::login::follow_locks(&session, |word| says.send(word).is_ok())
            {
                warn!("logind's word to lock is not heard: {e}");
            }
        });
    if let Err(e) = follows {
        warn!("logind's word to lock: {e}");
    }
}

impl State {
    /// The computer may sleep once the screen shows the lock: what it
    /// shows as it wakes is what it showed last.
    pub fn sleep_may_come(&mut self) {
        // Drawn, it may still wait for the GPU or its vblank.
        let on_its_way = self.gpu.as_ref().is_some_and(|g| g.flip_since().is_some());
        let to_come = self.on_screen() && (self.redraw || on_its_way);
        if !to_come && self.sleep_waits.take().is_some() {
            info!("locked before sleep");
        }
    }

    /// Super+L, the Beize menu, the screen gone off. Locked without a lock
    /// screen, as after a start that failed, it is asked for once more.
    pub fn lock(&mut self) {
        if crate::login::greeter() {
            return;
        }
        if self.locked {
            if self.lock_surface.is_none() {
                crate::apps::lock_screen(LockScreen::Start);
            }
            return;
        }
        info!("locked");
        self.switcher_end();
        // A menu, a drag: whatever holds the pointer or the keyboard.
        if let Some(mut grab) = self.popup_grab.take() {
            grab.ungrab(smithay::desktop::PopupUngrabStrategy::All);
            self.let_go_of(&grab);
        }
        if let Some(pointer) = self.seat.get_pointer()
            && pointer.is_grabbed()
        {
            pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), self.time_msec());
        }
        let keyboard = self.keyboard.clone();
        if keyboard.is_grabbed() {
            keyboard.unset_grab(self);
        }
        self.set_snap_preview(None);
        self.locked = true;
        self.lock_starts = 0;
        self.unlock_asked = false;
        self.lock_period += 1;
        // Of the lock before, on its way out (restarted below).
        self.lock_surface = None;
        self.lock_dialog = None;
        self.set_keyboard(None);
        crate::input::refresh_pointer(self);
        crate::apps::lock_screen(LockScreen::Anew);
        self.changed();
    }

    /// The lock screen says the password was right: the desktop is back,
    /// its panels land.
    pub fn unlock(&mut self) {
        if !std::mem::take(&mut self.locked) {
            return;
        }
        info!("unlocked");
        let back = self.overlay_keyboard.clone().or_else(|| {
            self.active_window()
                .and_then(|w| w.toplevel().map(|t| t.wl_surface().clone()))
        });
        self.set_keyboard(back);
        let about = crate::animation::centre(self.screen_area(), self.scale());
        self.animations.arrive(about);
        crate::input::refresh_pointer(self);
        self.changed();
    }

    /// The keyboard goes to `surface` – locked, to the lock screen, whatever
    /// was asked: to its dialog while one is open, else to its cover.
    pub fn set_keyboard(&mut self, surface: Option<WlSurface>) {
        let to = if self.locked {
            self.lock_dialog
                .clone()
                .or_else(|| self.lock_surface.clone())
        } else {
            surface
        };
        let keyboard = self.keyboard.clone();
        keyboard.set_focus(self, to, SERIAL_COUNTER.next_serial());
    }

    /// The lock screen's `surface` takes the keyboard: its first is its
    /// cover, any other lies over that, its dialog (Shut Down… asks first).
    pub fn lock_screen_takes_keyboard(&mut self, surface: &WlSurface) {
        match &self.lock_surface {
            None => self.lock_surface = Some(surface.clone()),
            Some(cover) if cover == surface => {}
            Some(_) => self.lock_dialog = Some(surface.clone()),
        }
    }

    /// A lock screen connected. Each one while locked after the first means
    /// the one before ended without unlocking; after `LOCK_FAILURES` in a
    /// row the greeter unlocks instead (ADR 0036 §1.5, "Rückweg"), as
    /// KWin gives up on its locker after repeated crashes – there with a
    /// note to unlock from a console, here with the greeter's password
    /// field. The lock screens go on starting meanwhile: one that comes
    /// back unlocks as well.
    pub fn lock_screen_connected(&mut self) {
        if !self.locked {
            return;
        }
        self.lock_starts += 1;
        let failures = self.lock_starts - 1;
        if failures < LOCK_FAILURES || self.unlock_asked {
            return;
        }
        warn!("the lock screen failed {failures} times in a row: the greeter unlocks");
        self.unlock_asked = true;
        crate::login::ask_greeter_to_unlock(&self.handle, self.lock_period);
    }

    /// The greeter took this account's password (`ask_greeter_to_unlock`),
    /// or it could not be asked: the next failure asks again.
    pub fn greeter_unlocked(&mut self, period: u64, unlocked: bool) {
        if period != self.lock_period {
            return;
        }
        if unlocked {
            info!("unlocked by the greeter");
            self.unlock();
        } else {
            self.unlock_asked = false;
        }
    }

    /// Whether a menu from `root` may hold the pointer and the keyboard:
    /// locked, the lock screen's alone. One that may not is dismissed.
    pub fn may_grab(&self, root: &WlSurface, menu: &PopupSurface) -> bool {
        let may = !self.locked || is_locks(root);
        if !may {
            menu.send_popup_done();
        }
        may
    }

    /// `surface` is gone; whether it was the lock screen's cover. Still
    /// locked, systemd starts it again (its unit's Restart=). After its
    /// dialog the cover has the keyboard back.
    pub fn lock_surface_gone(&mut self, surface: &WlSurface) -> bool {
        if self.lock_dialog.take_if(|s| s == surface).is_some() {
            self.set_keyboard(None);
        }
        let was = self.lock_surface.take_if(|s| s == surface).is_some();
        if was && self.locked {
            info!("the lock screen went without unlocking");
        }
        was
    }

    /// A lock screen came to a session that is not locked – crashed as it
    /// left, systemd started it again –: it goes, or it would lie over the
    /// desktop.
    pub fn lock_screen_unasked(&mut self) {
        info!("a lock screen came while not locked: stopped");
        crate::apps::lock_screen(LockScreen::Stop);
    }

    /// Unlocked and passed by, the lock screen may end: it hears that its
    /// surface is closed.
    pub fn lock_screen_leaves(&mut self) {
        if self.locked || self.lock_surface.is_none() || self.animations.cover_moves() {
            return;
        }
        let (Some(surface), Some(output)) = (self.lock_surface.take(), &self.output) else {
            return;
        };
        let map = smithay::desktop::layer_map_for_output(output);
        if let Some(layer) =
            map.layer_for_surface(&surface, smithay::desktop::WindowSurfaceType::TOPLEVEL)
        {
            layer.layer_surface().send_close();
        }
    }
}

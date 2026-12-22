//! The session locked (ADR 0036 §1.5): at once, before the lock screen is
//! there, only the background shows, and nothing of the desktop is seen,
//! gets a key or feels the pointer until the lock screen says the password
//! was right. That is a cover of the program in `beize-lock.service`, known
//! by its unit as the shell is (`trust`): what draws the greeter draws it.
//! Gone without unlocking, it is started again and the session stays
//! locked. What is decided is in `logic`, what it does to the screen here.
//!
//! Everything that gives out the keyboard goes through `set_keyboard`;
//! what lies under the pointer is asked in `surface_under`, `window_under`
//! and `edge_under`, which know no window while locked.

use beize_systemd::login::Lock as Word;
use smithay::reexports::calloop::{LoopHandle, channel};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::SERIAL_COUNTER;
use smithay::wayland::shell::xdg::PopupSurface;
use tracing::{info, warn};

pub use self::logic::Do;
use crate::state::{ClientState, State};

/// How many times in a row the lock screen may end without unlocking
/// before the greeter unlocks instead (ADR 0036 §1.5).
const LOCK_FAILURES: u32 = 5;

mod logic;

pub type Lock = logic::Lock<WlSurface, ClientId>;

/// Not locked.
pub fn unlocked() -> Lock {
    Lock::new(LOCK_FAILURES)
}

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
            if let Word::BeforeSleep(held) = word {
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
        if self.locked() {
            let what = self.lock.lock();
            self.lock_does(what);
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
        let what = self.lock.lock();
        self.lock_does(what);
        self.set_keyboard(None);
        crate::input::refresh_pointer(self);
        self.changed();
    }

    pub fn locked(&self) -> bool {
        self.lock.locked()
    }

    /// Does what the lock decided.
    fn lock_does(&self, what: Option<Do>) {
        match what {
            Some(Do::AskGreeter(period)) => {
                warn!("the lock screen failed {LOCK_FAILURES} times in a row: the greeter unlocks");
                crate::login::ask_greeter_to_unlock(&self.handle, period);
            }
            Some(job) => crate::apps::lock_screen(job),
            None => {}
        }
    }

    /// `client`, a lock screen, says the password was right.
    pub fn unlock(&mut self, client: &ClientId) {
        if self.lock.unlock(client) {
            info!("unlocked");
            self.desktop_back();
        }
    }

    /// Unlocked: the desktop is back, its panels land.
    fn desktop_back(&mut self) {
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
        let to = if self.locked() {
            self.lock.keyboard().cloned()
        } else {
            surface
        };
        let keyboard = self.keyboard.clone();
        keyboard.set_focus(self, to, SERIAL_COUNTER.next_serial());
    }

    /// The lock screen's `surface` asks for the keyboard.
    pub fn lock_screen_takes_keyboard(&mut self, surface: &WlSurface) {
        if let Some(client) = surface.client() {
            self.lock.takes_keyboard(&client.id(), surface.clone());
        }
    }

    /// A lock screen connected. After `LOCK_FAILURES` that ended in a row
    /// without unlocking, the greeter unlocks instead (ADR 0036 §1.5,
    /// "Rückweg"), as KWin gives up on its locker after repeated crashes –
    /// there with a note to unlock from a console, here with the greeter's
    /// password field. The lock screens go on starting meanwhile: one that
    /// comes back unlocks as well.
    pub fn lock_screen_connected(&mut self, client: ClientId) {
        let what = self.lock.connected(client);
        if what == Some(Do::Stop) {
            info!("a lock screen came while not locked: stopped");
        }
        self.lock_does(what);
    }

    /// The greeter took this account's password (`ask_greeter_to_unlock`),
    /// or it could not be asked.
    pub fn greeter_unlocked(&mut self, period: u64, unlocked: bool) {
        if self.lock.greeter_said(period, unlocked) {
            info!("unlocked by the greeter");
            self.desktop_back();
        }
    }

    /// Whether a menu from `root` may hold the pointer and the keyboard:
    /// locked, the lock screen's alone. One that may not is dismissed.
    pub fn may_grab(&self, root: &WlSurface, menu: &PopupSurface) -> bool {
        let may = !self.locked() || is_locks(root);
        if !may {
            menu.send_popup_done();
        }
        may
    }

    /// `surface` is gone; whether it was the lock screen's cover. Still
    /// locked, systemd starts it again (its unit's Restart=). After its
    /// dialog the cover has the keyboard back.
    pub fn lock_surface_gone(&mut self, surface: &WlSurface) -> bool {
        let before = self.lock.keyboard().cloned();
        let was = self.lock.gone(surface);
        if self.locked() {
            if was {
                info!("the lock screen went without unlocking");
            }
            if self.lock.keyboard() != before.as_ref() {
                self.set_keyboard(None);
            }
        }
        was
    }

    /// Unlocked and passed by, the lock screen ends – also one that systemd
    /// is starting again: it would lie over the desktop.
    pub fn lock_screen_leaves(&mut self) {
        if self.locked() || self.animations.cover_moves() {
            return;
        }
        let what = self.lock.passed();
        self.lock_does(what);
    }
}

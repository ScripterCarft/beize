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

use std::os::fd::OwnedFd;
use std::time::Duration;

use beize_systemd::login::{self, Lock as Word};
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::reexports::calloop::{LoopHandle, channel};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::SERIAL_COUNTER;
use smithay::wayland::shell::xdg::PopupSurface;
use tracing::{info, warn};

pub use self::logic::Do;
use crate::light::{Down, Unlit};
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

/// Whether `surface` has drawn something.
fn has_picture(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |state| state.buffer().is_some()).unwrap_or(false)
}

/// Whether what is to be seen last is on the screen: its frame is `drawn` and
/// no longer `on_its_way` – it may still wait for the GPU or its vblank – and
/// the lock screen has its picture, where there is to be one (`covered`).
/// Without a screen there is nothing to wait for.
fn last_shows(on_screen: bool, drawn: bool, covered: bool, on_its_way: bool) -> bool {
    !on_screen || drawn && covered && !on_its_way
}

/// The bus went away: how long until it is tried again.
pub const BUS_AGAIN: Duration = Duration::from_secs(5);

/// What the thread that listens to logind tells the desktop's.
enum Heard {
    Word(Word),
    /// The computer goes down (`Word::GoesDown`), and the picture for it.
    GoesDown(Option<OwnedFd>, Unlit),
}

/// Locks when logind says so: before sleep, and for `loginctl
/// lock-session`. The greeter, which has nothing to lock, hears of sleep too:
/// a password half typed goes, and waking turns its screen on.
pub fn follow_logind(handle: &LoopHandle<'static, State>) {
    let Ok(session) = std::env::var("XDG_SESSION_ID") else {
        return;
    };
    let (says, said) = channel::channel();
    let heard = handle.insert_source(said, |event, _, state| {
        let word = match event {
            channel::Event::Msg(Heard::GoesDown(held, mark)) => {
                let now = state.now();
                state.stays_up();
                state.down = Some(Down::new(now, &mark, held));
                state.input_came();
                state.changed();
                // At once if nothing is to be drawn.
                state.may_go_down();
                return;
            }
            channel::Event::Msg(Heard::Word(word)) => word,
            channel::Event::Closed => return,
        };
        match word {
            Word::Asked => state.lock(),
            Word::BeforeSleep(held) => {
                let (now, open) = (state.now(), !state.locked());
                // Again while the last one still wakes.
                let from = state.rest.as_mut().map_or(0.0, |rest| rest.at(now));
                state.rest = Some(crate::light::Rest::new(now, from, held, open));
                state.lock();
                state.keyboard_rests();
                // Nor is there anything to point at.
                state.pointer_rests = true;
                // Behind the black there is nothing to arrive for.
                state.animations.cover_at_once(true);
                state.changed();
                // At once if nothing is to be drawn.
                state.sleep_may_come();
            }
            // Whoever woke the computer wants to see it: the screen comes on,
            // and the time until it goes off starts anew.
            Word::Awake => {
                info!("the sleep is over");
                state.awake();
                state.input_came();
            }
            Word::StaysUp => {
                info!("the computer stays up");
                state.stays_up();
            }
            // Comes with its picture, above.
            Word::GoesDown(_) => {}
        }
    });
    if let Err(e) = heard {
        warn!("logind's word to lock: {}", e.error);
        return;
    }
    let follows = std::thread::Builder::new()
        .name("logind".into())
        .spawn(move || {
            let delays = !crate::login::greeter();
            let mut asleep = false;
            let mut heard = login::slept_at_sign_in();
            while let Err(e) = login::follow_locks(&session, delays, &mut heard, |word| {
                match word {
                    Word::BeforeSleep(_) => asleep = true,
                    Word::Awake => asleep = false,
                    _ => {}
                }
                let word = match word {
                    Word::GoesDown(held) => Heard::GoesDown(held, Unlit::new()),
                    word => Heard::Word(word),
                };
                says.send(word).is_ok()
            }) {
                warn!("logind's word to lock is not heard, tried again: {e}");
                // Nor its word that the sleep is over: the black would stay.
                if std::mem::take(&mut asleep) && says.send(Heard::Word(Word::Awake)).is_err() {
                    return;
                }
                std::thread::sleep(BUS_AGAIN);
            }
        });
    if let Err(e) = follows {
        warn!("logind's word to lock: {e}");
    }
}

impl State {
    /// The computer slept since this session's password was given: whoever
    /// woke it signs in. Asked as the session starts and as it comes to the
    /// front the first time; `follow_logind` finds the same, but on a thread.
    pub fn lock_if_slept(&mut self) {
        if login::slept_since(login::slept_at_sign_in()) {
            info!("the computer slept since the password was given");
            self.lock();
        }
    }

    /// The computer may sleep once the screen is black and the lock screen
    /// has its picture: what it shows as it wakes is what it showed last, and
    /// the lock screen comes with the first frame after. Until 24.12. its
    /// program came only after waking, and what was typed meanwhile was lost.
    /// As GNOME's shell, which lets go of its delay once its lock dialog shows
    /// (`_syncInhibitor`). One that does not come holds sleep up no longer than
    /// logind allows (5 s).
    pub fn sleep_may_come(&mut self) {
        let on_its_way = self.gpu.as_ref().is_some_and(|g| g.flip_since().is_some());
        let on_screen = self.on_screen();
        let covered = crate::login::greeter() || self.lock.cover().is_some_and(has_picture);
        if let Some(rest) = &mut self.rest
            && last_shows(on_screen, rest.drawn, covered, on_its_way)
            && rest.let_go()
        {
            info!("locked before sleep");
        }
    }

    /// A frame was drawn: whether it is the one sleep or the end waits for.
    /// Asked of the frame, not of what is still to draw: an app that draws
    /// without a pause always has something, behind it all.
    pub fn drawn_before_rest(&mut self, dark: bool, all_black: bool) {
        if let Some(rest) = &mut self.rest {
            rest.drawn = dark;
        }
        if let Some(down) = &mut self.down {
            down.drawn = all_black;
        }
    }

    /// The end does not come, or anew: what was left on the screen is no
    /// longer this program's, and its buffers are made anew.
    fn stays_up(&mut self) {
        if self.down.take().is_some_and(|down| down.left)
            && let Some(gpu) = &mut self.gpu
        {
            gpu.new_buffers();
        }
        self.changed();
    }

    /// The mark shows, all of it: it stays on the screen when this ends
    /// (`beize_screen::leave_all`), and the computer may go down.
    pub fn may_go_down(&mut self) {
        let on_its_way = self.gpu.as_ref().is_some_and(|g| g.flip_since().is_some());
        let on_screen = self.on_screen();
        let Some(down) = &mut self.down else {
            return;
        };
        if down.left || !last_shows(on_screen, down.drawn, true, on_its_way) {
            return;
        }
        down.left = on_screen;
        let waited = down.shown();
        if let Some(gpu) = self.gpu.as_ref().filter(|_| on_screen)
            && let Err(e) = gpu.leave_picture()
        {
            warn!("leaving the picture on the screen: {e}");
        }
        if waited {
            info!("the mark shows: the computer may go down");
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
        self.lock_apps();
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
        // Nothing to point at until someone does, as GNOME's.
        self.pointer_rests = true;
        // Locked, the screen goes off sooner (`idle`).
        self.idle_locked(true);
        self.tell_locked();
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
    /// Whether `client` is the lock screen that would unlock.
    pub fn is_lock_screen(&self, client: &ClientId) -> bool {
        self.lock.is_screen(client)
    }

    pub fn unlock(&mut self, client: &ClientId) {
        if self.lock.unlock(client) {
            info!("unlocked");
            self.desktop_back();
        }
    }

    /// The sleep is over: the next input, or this word itself, wakes the
    /// screen.
    pub fn awake(&mut self) {
        if let Some(rest) = &mut self.rest {
            rest.awake();
        }
        self.animations.cover_at_once(false);
    }

    /// The computer goes to sleep, or sleeps still.
    pub fn sleeps(&self) -> bool {
        self.rest.as_ref().is_some_and(crate::light::Rest::sleeps)
    }

    /// Unlocked: the desktop is back, its panels land. Not in its sleep: who
    /// typed the password and then sent the computer to sleep has gone, and
    /// whoever wakes it signs in.
    fn desktop_back(&mut self) {
        if self.sleeps() {
            info!("the computer sleeps: locked again");
            return self.lock();
        }
        let back = self.overlay_keyboard.top().cloned().or_else(|| {
            self.active_window()
                .and_then(|w| w.toplevel().map(|t| t.wl_surface().clone()))
        });
        self.set_keyboard(back);
        // Typed a password: it shows as it moves, as after signing in
        // (`State::pointer_stays`).
        self.pointer_rests = true;
        self.idle_locked(false);
        self.tell_locked();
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
        self.hold_ends_without_keyboard();
    }

    /// Before sleep, and as the screen goes off: the window with the keyboard
    /// loses it, and a password field empties itself (`beize-login-ui`), as
    /// no one is there to finish it. `input_came` gives it back.
    pub fn keyboard_rests(&mut self) {
        if let Some(had) = self.keyboard.current_focus() {
            self.keyboard_rested = Some(had);
            let keyboard = self.keyboard.clone();
            keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial());
        }
    }

    /// Someone is there again: the keyboard goes back.
    pub fn keyboard_returns(&mut self) {
        if let Some(had) = self.keyboard_rested.take()
            && self.keyboard.current_focus().is_none()
        {
            self.set_keyboard(Some(had).filter(Resource::is_alive));
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A VM sleeps too slowly to show it: there the lock screen is there
    /// before the black is (`desktop-lock` was green without the wait).
    #[test]
    fn the_computer_sleeps_once_all_of_it_shows() {
        assert!(last_shows(true, true, true, false));
        assert!(!last_shows(true, false, true, false), "not yet black");
        assert!(!last_shows(true, true, false, false), "no lock screen yet");
        assert!(!last_shows(true, true, true, true), "not yet shown");
        assert!(last_shows(false, false, false, true), "no screen");
    }
}

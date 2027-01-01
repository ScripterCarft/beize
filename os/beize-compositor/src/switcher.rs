//! Alt+Tab (ADR 0028 §7): the compositor keeps the keys – the release of Alt
//! ends it, which a client's keyboard could miss, as KWin and GNOME keep them
//! – and the shell shows the windows (`shell_v1`), drawing an overlay with
//! their tiles; the compositor draws each window's live picture into it
//! (`Thumbnails`, as DwmRegisterThumbnail gives a window another's).
//!
//! The order is the windows' from front to back, then the minimized ones, the
//! last minimized first. It starts on the first one not active. Nothing is
//! raised until the choice. A quick Alt+Tab shows nothing: the shell hears of
//! it after `SHOW_AFTER`. Without a shell the keys still switch. A window that
//! opens meanwhile joins the end, as KWin's list follows the windows
//! (`TabBox::handleWindowAdded`); the selection stays on its window.
//!
//! Only keys that are no modifiers are kept from the window with the
//! keyboard: a modifier's press or release stays whole for it, so none stays
//! held when the keyboard moves on.

use std::time::Duration;

use smithay::desktop::{PopupUngrabStrategy, Window};
use smithay::input::keyboard::Keycode;
use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::compositor::{Cacheable, with_states};
use tracing::{info, warn};

use crate::state::State;

/// KWin's (`TabBox::reconfigure`, DelayTime). gnome-shell waits 150 ms
/// (switcherPopup.js) and shows it whole; here it fades in after, and until
/// 0.5.168 with that wait it was there only 0.3 s after the key.
const SHOW_AFTER: Duration = Duration::from_millis(90);

/// Tab, or an arrow, held goes through the windows by itself: after
/// `HELD_AFTER`, longer than a tap, then faster and faster (`sooner`), from
/// `HELD_FIRST`, at which one sees where it goes, to `HELD_EVERY` (20 windows
/// in 2.2 s).
const HELD_AFTER: Duration = Duration::from_millis(300);
const HELD_FIRST: Duration = Duration::from_millis(200);
const HELD_EVERY: Duration = Duration::from_millis(80);

/// The time to the step after one that took `pause`.
fn sooner(pause: Duration) -> Duration {
    (pause * 4 / 5).max(HELD_EVERY)
}

pub struct Switcher {
    pub entries: Vec<Window>,
    pub selected: usize,
    /// The shell was told.
    pub shown: bool,
    timer: Option<RegistrationToken>,
    /// The key held that goes on by itself.
    held: Option<(Keycode, RegistrationToken)>,
}

/// What a key does while the switcher is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitcherKey {
    Step(isize),
    Choose,
    Cancel,
}

/// The windows' pictures the shell wants on a surface of its own: which by
/// their number (`shell_v1`) and where. Double-buffered, applied with the
/// surface's commit, so tile and picture show together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thumbnails(pub Vec<(u64, Rectangle<i32, Logical>)>);

impl Cacheable for Thumbnails {
    fn commit(&mut self, _dh: &DisplayHandle) -> Thumbnails {
        self.clone()
    }

    fn merge_into(self, into: &mut Thumbnails, _dh: &DisplayHandle) {
        *into = self;
    }
}

/// Changes the pictures `surface` gets with its next commit.
pub fn set_pending(surface: &WlSurface, change: impl FnOnce(&mut Thumbnails)) {
    if surface.is_alive() {
        with_states(surface, |states| {
            change(states.cached_state.get::<Thumbnails>().pending());
        });
    }
}

/// The pictures `surface` shows.
pub fn current(surface: &WlSurface) -> Vec<(u64, Rectangle<i32, Logical>)> {
    with_states(surface, |states| {
        states.cached_state.get::<Thumbnails>().current().0.clone()
    })
}

/// `selected` moved by `by`, round.
fn stepped(selected: usize, by: isize, count: usize) -> usize {
    (selected as isize + by).rem_euclid(count.max(1) as isize) as usize
}

impl State {
    /// Alt+Tab, or Alt+Shift+Tab (`by` -1).
    pub fn switcher_start(&mut self, by: isize) {
        let entries: Vec<Window> = self
            .space
            .elements()
            .rev()
            .chain(self.off_screen.iter().rev())
            // A dialog comes with its window, as the shell knows it.
            .filter(|w| !crate::windows::on_glass(w))
            .cloned()
            .collect();
        let active = self.active_window().map(|w| self.asked_by(&w));
        let first = entries
            .iter()
            .position(|w| Some(w) != active.as_ref())
            .filter(|_| !entries.is_empty());
        let Some(first) = first else {
            return;
        };
        // A menu open keeps the keyboard from what comes to the front.
        if let Some(mut grab) = self.popup_grab.take() {
            grab.ungrab(PopupUngrabStrategy::All);
            self.let_go_of(&grab);
            self.popup_grab = Some(grab);
        }
        let selected = if by < 0 {
            stepped(0, by, entries.len())
        } else {
            first
        };
        let timer = self
            .handle
            .insert_source(Timer::from_duration(SHOW_AFTER), |_, _, state| {
                state.switcher_show();
                TimeoutAction::Drop
            });
        let timer = match timer {
            Ok(timer) => Some(timer),
            Err(e) => {
                warn!("the switcher's timer: {}", e.error);
                None
            }
        };
        self.switcher = Some(Switcher {
            entries,
            selected,
            shown: false,
            timer,
            held: None,
        });
    }

    /// `code`, which goes `by`, is held from now on.
    pub fn switcher_held(&mut self, code: Keycode, by: isize) {
        self.switcher_let_go(None);
        if self.switcher.is_none() {
            return;
        }
        let mut next = HELD_FIRST;
        let timer =
            self.handle
                .insert_source(Timer::from_duration(HELD_AFTER), move |_, _, state| {
                    state.switcher_key(SwitcherKey::Step(by));
                    let pause = next;
                    next = sooner(pause);
                    TimeoutAction::ToDuration(pause)
                });
        match (timer, &mut self.switcher) {
            (Ok(timer), Some(switcher)) => switcher.held = Some((code, timer)),
            (Ok(timer), None) => crate::sources::retire(&self.handle, timer),
            (Err(e), _) => warn!("the switcher's held key: {}", e.error),
        }
    }

    /// `code` was let go, or whichever was held.
    pub fn switcher_let_go(&mut self, code: Option<Keycode>) {
        let held = self
            .switcher
            .as_mut()
            .and_then(|s| s.held.take_if(|(held, _)| code.is_none_or(|c| c == *held)));
        if let Some((_, timer)) = held {
            crate::sources::retire(&self.handle, timer);
        }
    }

    /// The shell hears of it now, unless it is over already.
    fn switcher_show(&mut self) {
        let Some(switcher) = &mut self.switcher else {
            return;
        };
        switcher.timer = None;
        switcher.shown = true;
        let (entries, selected) = (switcher.entries.clone(), switcher.selected);
        info!("switcher shown");
        self.tell_switcher_show(&entries, &entries[selected]);
    }

    /// A key while it is open.
    pub fn switcher_key(&mut self, key: SwitcherKey) {
        match key {
            SwitcherKey::Step(by) => {
                let Some(switcher) = &self.switcher else {
                    return;
                };
                let to = stepped(switcher.selected, by, switcher.entries.len());
                self.switcher_select(to);
            }
            SwitcherKey::Choose => self.switcher_choose(),
            SwitcherKey::Cancel => self.switcher_end(),
        }
    }

    fn switcher_select(&mut self, to: usize) {
        let Some(switcher) = &mut self.switcher else {
            return;
        };
        if switcher.selected == to {
            return;
        }
        switcher.selected = to;
        if switcher.shown {
            let window = switcher.entries[to].clone();
            info!("switcher selected {to}");
            self.tell_switcher_select(&window);
        } else {
            info!("switcher selected {to}");
        }
    }

    /// The pointer over a window's tile (`shell_v1`).
    pub fn switcher_hover(&mut self, window: &Window) {
        let to = self
            .switcher
            .as_ref()
            .and_then(|s| s.entries.iter().position(|w| w == window));
        if let Some(to) = to {
            self.switcher_select(to);
        }
    }

    /// A click on a window's tile (`shell_v1`).
    pub fn switcher_click(&mut self, window: &Window) {
        self.switcher_hover(window);
        self.switcher_choose();
    }

    /// The selected window comes to the front (Alt let go, Return, a click).
    pub fn switcher_choose(&mut self) {
        let chosen = self
            .switcher
            .as_ref()
            .and_then(|s| s.entries.get(s.selected).cloned());
        self.switcher_end();
        if let Some(window) = chosen {
            info!("switcher chose {}", crate::windows::app_id(&window));
            self.went_to(&window);
            self.bring_back(window);
        }
    }

    /// It is over, with no window chosen unless `switcher_choose` says.
    pub fn switcher_end(&mut self) {
        self.switcher_let_go(None);
        let Some(switcher) = self.switcher.take() else {
            return;
        };
        if let Some(timer) = switcher.timer {
            crate::sources::retire(&self.handle, timer);
        }
        if switcher.shown {
            info!("switcher hidden");
            self.tell_switcher_end();
        }
        // A window that opened while it held the keys with none active is
        // the active one now (`forward`): it has them, nothing chosen or not.
        if self.keyboard.current_focus().is_none() && self.overlay_keyboard.top().is_none() {
            let active = self.active_window();
            if active.is_some() {
                self.focus(active);
            }
        }
    }

    /// `window` opened: it joins the end of the list.
    pub fn switcher_window_new(&mut self, window: &Window) {
        let Some(switcher) = &mut self.switcher else {
            return;
        };
        switcher.entries.push(window.clone());
        let shown = switcher.shown;
        info!("switcher gained {}", crate::windows::app_id(window));
        if shown {
            self.tell_switcher_add(window);
        }
    }

    /// `window` is gone: off the list; the shell hears that from the window.
    pub fn switcher_window_gone(&mut self, window: &Window) {
        let Some(switcher) = &mut self.switcher else {
            return;
        };
        let Some(i) = switcher.entries.iter().position(|w| w == window) else {
            return;
        };
        switcher.entries.remove(i);
        if switcher.entries.is_empty() {
            self.switcher_end();
            return;
        }
        let selected = match switcher.selected {
            s if s > i => s - 1,
            s if s >= switcher.entries.len() => 0,
            s => s,
        };
        let moved = selected != switcher.selected || i == switcher.selected;
        switcher.selected = selected;
        if moved && switcher.shown {
            let window = switcher.entries[selected].clone();
            self.tell_switcher_select(&window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_it_goes_faster_and_faster() {
        let mut pause = HELD_FIRST;
        let mut all = HELD_AFTER;
        for _ in 0..18 {
            all += pause;
            assert!(sooner(pause) <= pause && sooner(pause) >= HELD_EVERY);
            pause = sooner(pause);
        }
        assert_eq!(pause, HELD_EVERY);
        // 20 windows: the press, then 19 by themselves.
        assert!(all < Duration::from_millis(2300), "{all:?}");
    }

    #[test]
    fn steps_go_round() {
        assert_eq!(stepped(0, 1, 3), 1);
        assert_eq!(stepped(2, 1, 3), 0);
        assert_eq!(stepped(0, -1, 3), 2);
    }
}

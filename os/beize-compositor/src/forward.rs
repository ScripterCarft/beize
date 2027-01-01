//! Whether a new window comes to the front with the keyboard (ADR 0030).
//!
//! One of a program outside of a sandbox always does, as Mutter's: 1Password's
//! `op` in the terminal is made for it. An app in a sandbox could take with it what
//! the person types or pastes just then, so its window comes forward only
//!   * if the app is in front already, or nothing is;
//!   * if the person just started it, or asked for it in the dock or a
//!     notification, and has not gone on elsewhere since ([`Asked`]);
//!   * the same if the app in front gave it a token (`activation`), as a link does;
//!   * if its recipe says so (`X-Beize-Comes-Forward`): 1Password's window to
//!     unlock opens for another program, without a token.
//!
//! Else it opens behind, and the dock shows that it waits ([`waits`]).
//!
//! What still needs a token (`activation`): an existing window coming back
//! to the front, as a link opened in the browser's window, or one asking for
//! the whole screen. One without it stays where it is.
//!
//! The front always has the keyboard (owner, 1.11.): a window in front that
//! the keys did not reach would take a password typed into the terminal
//! behind it. So a new window opens behind the active one, too, while Beize
//! itself holds the keyboard - a menu of the shell, Alt+Tab, an overlay of
//! the shell - not to take it from there; then it is not active either.
//! With no window active it becomes the active one, and has the keyboard
//! once Beize lets go of it (`popup_grab_ended`, `layer_destroyed`). An
//! app's own menu holds nothing back: the new window's focus ends it, as
//! Mutter's and niri's.

use std::cell::Cell;
use std::sync::Arc;

use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use tracing::info;

use crate::state::{ClientState, State};

/// The apps the person waits for: started, asked for, or given a token by the app in
/// front, as a link's. Going on elsewhere – a key, a press in a window, choosing
/// another one – ends it for all. No clock: an app may take as long as it needs, and
/// show a picture first and its window then.
#[derive(Default)]
pub struct Asked {
    apps: Vec<Waited>,
    /// How often the person went on.
    times: u64,
}

struct Waited {
    app: Arc<str>,
    /// A window of it was in front already.
    came: bool,
}

impl Asked {
    /// The most kept: more than anybody starts at once.
    const MOST: usize = 8;

    pub fn asked(&mut self, app: &str) {
        self.add(app, false);
    }

    /// The window of `app` in front is gone, by itself: the next, which the person
    /// waits for as it was in front, is to come.
    pub fn left(&mut self, app: &str) {
        self.add(app, true);
    }

    fn add(&mut self, app: &str, came: bool) {
        self.apps.retain(|a| *a.app != *app);
        if self.apps.len() == Self::MOST {
            self.apps.remove(0);
        }
        self.apps.push(Waited {
            app: app.into(),
            came,
        });
    }

    /// The person works in a window.
    pub fn went_on(&mut self) {
        self.went_to(None);
    }

    /// The person chose a window, of `app`: that one may still show its next.
    pub fn went_to(&mut self, app: Option<&str>) {
        self.times += 1;
        self.apps.retain(|a| Some(&*a.app) == app);
    }

    pub fn times(&self) -> u64 {
        self.times
    }

    /// Whether the person waits for `app`.
    pub fn for_app(&self, app: &str) -> bool {
        self.apps.iter().any(|a| *a.app == *app)
    }

    /// A window of `app` comes that nobody asked for, as the one to unlock 1Password:
    /// nothing else covers it, not what was started just before either.
    pub fn uninvited(&mut self, app: &str) {
        self.apps.retain(|a| *a.app == *app);
    }

    /// A window comes to the front, of `app` in a sandbox or of none: those that were
    /// there before had their time, or one of them would take what is typed into this.
    pub fn comes(&mut self, app: Option<&str>) {
        for a in &mut self.apps {
            a.came |= Some(&*a.app) == app;
        }
        self.apps.retain(|a| !a.came || Some(&*a.app) == app);
    }
}

/// The app in whose sandbox `window` is, by its connection.
pub fn sandboxed(window: &Window) -> Option<Arc<str>> {
    app_of(window.toplevel()?.wl_surface())
}

/// The app in whose sandbox the client of `surface` is.
pub fn app_of(surface: &WlSurface) -> Option<Arc<str>> {
    let client = surface.client()?;
    let data = client.get_data::<ClientState>()?;
    Some(data.sandboxed.as_ref()?.app.clone())
}

/// A window the person closed, and how often they had gone on then (`Asked::times`):
/// one that asks whether to save, and stays, is as any other after that.
struct Closed(Cell<u64>);

/// A window behind that would have come forward.
struct Waits(Cell<bool>);

fn set_waits(window: &Window, waits: bool) {
    let data = window.user_data();
    data.insert_if_missing(|| Waits(Cell::new(false)));
    if let Some(w) = data.get::<Waits>() {
        w.0.set(waits);
    }
}

/// Whether the person has not been to `window`'s app since it opened behind, or
/// wanted to come forward.
pub fn waits(window: &Window) -> bool {
    window.user_data().get::<Waits>().is_some_and(|w| w.0.get())
}

impl State {
    /// The app in a sandbox that `window` is of, or that had it opened: Beize's file
    /// dialog is a window of its own program over the app's. Raised, it takes the
    /// app's window along, which has the keyboard once the dialog closes.
    pub fn on_behalf_of(&self, window: &Window) -> Option<Arc<str>> {
        // By the surface it is over, which stays when the app takes its window away for
        // the moment in which the dialog opens.
        let over = |w: &Window| app_of(&w.toplevel()?.parent()?);
        sandboxed(window)
            .or_else(|| over(window))
            .or_else(|| self.parents(window).iter().find_map(over))
    }

    /// Whether `window`, new, comes to the front with the keyboard, before
    /// which `active` was in front.
    pub fn takes_forward(&mut self, window: &Window, active: Option<&Window>) -> bool {
        if self.beize_holds_keyboard() {
            info!(
                "{} opens behind: Beize holds the keyboard",
                crate::windows::app_id(window)
            );
            return false;
        }
        let app = self.on_behalf_of(window);
        if let Some(app) = &app
            && !self.asked.for_app(app)
            && active.is_some_and(|active| self.on_behalf_of(active).as_ref() != Some(app))
        {
            if !self.app_keys.comes_forward(app) {
                info!("{app} opens behind: the person is elsewhere");
                return false;
            }
            self.asked.uninvited(app);
        }
        self.asked.comes(app.as_deref());
        true
    }

    /// The person chose `window`, in the dock or with Alt+Tab.
    pub fn went_to(&mut self, window: &Window) {
        let app = self.on_behalf_of(window);
        self.asked.went_to(app.as_deref());
    }

    /// `window` would be in front and is not: the dock shows it, unless the person is
    /// in its app.
    pub fn waits_behind(&mut self, window: &Window) {
        let window = self.asked_by(window);
        let app = crate::windows::named(&window);
        let active = self.active_window().map(|w| self.asked_by(&w));
        if active.is_none_or(|active| crate::windows::named(&active) != app) {
            set_waits(&window, true);
            self.listing_changed();
        }
    }

    /// Whether `window` waits, or the one it is a dialog of.
    pub fn waits_with(&self, window: &Window) -> bool {
        waits(window) || waits(&self.asked_by(window))
    }

    /// Asks `window` to close, for the person: what its app shows then nobody waits for.
    pub fn close(&mut self, window: &Window) {
        // Who closes an app's window does not wait for its next.
        self.asked.went_on();
        let data = window.user_data();
        data.insert_if_missing(|| Closed(Cell::new(0)));
        if let Some(closed) = data.get::<Closed>() {
            closed.0.set(self.asked.times());
        }
        if let Some(toplevel) = window.toplevel() {
            toplevel.send_close();
        }
    }

    /// The app of `window`, in front and going by itself (`front_went`).
    pub fn goes_by_itself(&self, window: &Window) -> Option<Arc<str>> {
        let closed = window.user_data().get::<Closed>().map(|c| c.0.get());
        sandboxed(window).filter(|_| closed != Some(self.asked.times()))
    }

    /// The window in front, of `app`, went and nobody closed it: a picture shown as it
    /// starts, a window to sign in at. Its next one is waited for.
    pub fn front_went(&mut self, app: Option<Arc<str>>) {
        let active = self.active_window();
        if let Some(app) = app
            && active.is_none_or(|w| self.on_behalf_of(&w).as_ref() != Some(&app))
        {
            self.asked.left(&app);
        }
    }

    /// The person came to `window`: nothing of its app waits any more.
    pub fn came_to(&mut self, window: &Window) {
        let app = crate::windows::named(&self.asked_by(window));
        for other in self.space.elements().chain(&self.off_screen) {
            if waits(other) && crate::windows::named(other) == app {
                set_waits(other, false);
            }
        }
    }

    /// Beize itself has the keys: an overlay of the shell, Alt+Tab, or a
    /// menu of the shell still grabbing.
    pub fn beize_holds_keyboard(&self) -> bool {
        self.overlay_keyboard.top().is_some() || self.switcher.is_some() || self.shell_menu_grabs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_is_waited_for_until_the_person_goes_on() {
        let mut asked = Asked::default();
        asked.asked("brave");
        // A picture as it starts, then its window.
        asked.comes(Some("brave"));
        assert!(!asked.for_app("other") && asked.for_app("brave"));
        asked.went_on();
        assert!(!asked.for_app("brave"));
        // Another comes: the one that was there had its time, one still to come not.
        for (other, app) in [(Some("other"), "other"), (None, "brave")] {
            asked.asked("brave");
            asked.asked("late");
            asked.comes(Some("brave"));
            asked.comes(other);
            assert!(!asked.for_app("brave") && asked.for_app("late"), "{app}");
        }
        // Nor one still to come over a window that nobody asked for.
        asked.asked("late");
        asked.uninvited("password");
        assert!(!asked.for_app("late"));
        // Chosen while it loads, it is waited for still, and others are not.
        asked.asked("late");
        asked.asked("brave");
        asked.went_to(Some("brave"));
        assert!(asked.for_app("brave") && !asked.for_app("late"));
        // Its window went by itself; another one's ends that, too.
        asked.left("brave");
        assert!(asked.for_app("brave"));
        asked.comes(None);
        assert!(!asked.for_app("brave"));
        for i in 0..=Asked::MOST {
            asked.asked(&i.to_string());
        }
        assert!(!asked.for_app("0") && asked.for_app("1"));
    }
}

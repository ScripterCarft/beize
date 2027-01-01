//! An app asks for one of its windows to become active (xdg-activation),
//! with a token another app – or itself – made for it: a link clicked in
//! the terminal opens in the browser's window, a second launch shows the
//! first one's. Only the active app makes tokens that count, from an input
//! event or its focus (the serial), and only while that focus lasts: once
//! the keyboard went elsewhere, the user moved on and an older token
//! activates nothing (niri's and anvil's rule, Mutter's user time). No
//! clock: what ends a token is the focus moving, as macOS lets only the
//! active app hand on activation (cooperative activation, macOS 14).
//!
//! The shell's tokens count too: its dock starts an app with one in the
//! app's environment (`XDG_ACTIVATION_TOKEN`, `beize_systemd::apps`), as
//! GNOME's shell makes its own startup sequences (ADR 0032 §4). The app's
//! first window shows with it and grows out of the app's symbol in the
//! dock. They last until used, the newest `SHELL_TOKENS` of them: an app
//! that never uses its token leaves nothing behind for long. `beize-app` in
//! the terminal makes such a one, too. It brings a window of an app in a
//! sandbox to the front only while the person waits for the app
//! (`forward::Asked`): one kept for later is no way there.
//!
//! A link of an app in a sandbox that gave no token of its own (1Password gives none for
//! an address in an item) has one of `beize-app`'s, which says whose link it is
//! ([`LinkFrom`]). It counts if that app is in front, as one of its own would, or if the
//! person waits for it, whose next window would come, too: one to search in goes before
//! the app opens what was chosen there. And only until the person goes on.
//!
//! None takes the keyboard from Beize itself: while the dialog asks for a password, the
//! window waits behind.
//!
//! A refused request leaves the window where it is, and the dock shows that it
//! waits; not for a token that did not count as it was made: Smithay forgets it.

use std::cell::Cell;
use std::sync::Arc;

use beize_systemd::apps::LINK_FROM;
use smithay::delegate_xdg_activation;
use smithay::desktop::Window;
use smithay::input::Seat;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};
use tracing::info;

use crate::state::{ClientState, State};

/// The most tokens of the shell's kept unused: more than apps a user starts
/// from the dock at once.
const SHELL_TOKENS: usize = 8;

/// Whether the shell made the token: its dock's (`trust` knows the shell).
fn shells(data: &XdgActivationTokenData) -> bool {
    data.surface
        .as_ref()
        .and_then(|surface| surface.client())
        .is_some_and(|client| {
            Some(client.id()) == data.client_id
                && client.get_data::<ClientState>().is_some_and(|c| c.shell)
        })
}

/// On a token of a program outside of a sandbox that starts an app and says which:
/// `beize-app`, run in the terminal. It may be gone when the token is used.
struct Starts;

/// On a token of a program outside of a sandbox for a link of this app, in one.
struct LinkFrom(Arc<str>);

/// On every token: how often the person had gone on when it was made (`Asked::times`).
struct MadeAt(u64);

/// Whether the token is one to start an app with, not to hand on what the active one
/// has.
fn starts(data: &XdgActivationTokenData) -> bool {
    shells(data) || data.user_data.get::<Starts>().is_some()
}

/// A window not yet shown that asked for activation with the shell's
/// token: it grows out of its app's symbol when it shows
/// (`State::window_committed`), once.
struct FromDock(Cell<bool>);

fn mark_from_dock(window: &Window) {
    let data = window.user_data();
    data.insert_if_missing(|| FromDock(Cell::new(false)));
    if let Some(from) = data.get::<FromDock>() {
        from.0.set(true);
    }
}

/// Whether `window`, showing now, grows out of its app's symbol: once.
pub fn take_from_dock(window: &Window) -> bool {
    window
        .user_data()
        .get::<FromDock>()
        .is_some_and(|from| from.0.replace(false))
}

impl State {
    /// The app in whose sandbox this client is.
    fn sandbox_of(&self, client: Option<&ClientId>) -> Option<String> {
        let display = self.display.backend_handle();
        let data = display.get_client_data(client?.clone()).ok()?;
        let data = data.downcast_ref::<ClientState>()?;
        Some(data.sandboxed.as_ref()?.app.to_string())
    }

    /// Whether this client is there and in no sandbox.
    fn outside(&self, client: Option<&ClientId>) -> bool {
        let display = self.display.backend_handle();
        client
            .and_then(|id| display.get_client_data(id.clone()).ok())
            .and_then(|data| Some(data.downcast_ref::<ClientState>()?.sandboxed.is_none()))
            .unwrap_or(false)
    }

    /// Why a token does not count now, if it does not.
    fn refusal(&self, data: &XdgActivationTokenData) -> Option<&'static str> {
        if shells(data) {
            return None;
        }
        if let Some(LinkFrom(app)) = data.user_data.get() {
            return self.link_refusal(app, data);
        }
        let Some((serial, seat)) = &data.serial else {
            return Some("no event's serial");
        };
        if Seat::<State>::from_resource(seat).as_ref() != Some(&self.seat) {
            return Some("another seat");
        }
        let focus = self.keyboard.current_focus();
        if focus.as_ref().and_then(|s| s.client()).map(|c| c.id()) != data.client_id {
            return Some("not from the active app");
        }
        match self.keyboard.last_enter() {
            Some(entered) if serial.is_no_older_than(&entered) => None,
            _ => Some("the focus moved since"),
        }
    }

    /// The same for one of a link of `app`, which has no event of the app's.
    fn link_refusal(&self, app: &str, data: &XdgActivationTokenData) -> Option<&'static str> {
        if self.went_on_since(data) {
            return Some("the person went on since");
        }
        let focus = self.keyboard.current_focus();
        let in_front = focus.and_then(|surface| crate::forward::app_of(&surface));
        (in_front.as_deref() != Some(app) && !self.asked.for_app(app))
            .then_some("not from the active app")
    }

    /// Whether the person went on since the token was made.
    fn went_on_since(&self, data: &XdgActivationTokenData) -> bool {
        data.user_data.get::<MadeAt>().map(|made| made.0) != Some(self.asked.times())
    }
}

impl XdgActivationHandler for State {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.activation
    }

    /// Tokens that cannot count are dropped at once; so are those the focus
    /// left behind, which never will again, a link's once the person went on, and those that start an app
    /// (`starts`) beyond the newest `SHELL_TOKENS`.
    fn token_created(&mut self, _: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        let entered = self.keyboard.last_enter();
        let times = self.asked.times();
        let mut shell_tokens: Vec<_> = self
            .activation
            .tokens()
            .filter(|(_, d)| starts(d))
            .map(|(_, d)| d.timestamp)
            .collect();
        shell_tokens.sort_unstable();
        let oldest_kept = shell_tokens
            .len()
            .checked_sub(SHELL_TOKENS - 1)
            .and_then(|drop| shell_tokens.get(drop).copied());
        self.activation.retain_tokens(|_, d| {
            if starts(d) {
                return oldest_kept.is_none_or(|oldest| d.timestamp >= oldest);
            }
            if d.user_data.get::<LinkFrom>().is_some() {
                return d.user_data.get::<MadeAt>().map(|made| made.0) == Some(times);
            }
            d.serial
                .as_ref()
                .zip(entered)
                .is_some_and(|((serial, _), entered)| serial.is_no_older_than(&entered))
        });
        data.user_data.insert_if_missing(|| MadeAt(times));
        let mut of = None;
        if let Some(app) = &data.app_id
            && (shells(&data) || self.outside(data.client_id.as_ref()))
        {
            of = Some(app.clone());
            if let Some(from) = app.strip_prefix(LINK_FROM) {
                data.user_data.insert_if_missing(|| LinkFrom(from.into()));
            } else {
                data.user_data.insert_if_missing(|| Starts);
                self.asked.asked(app);
            }
        }
        let refusal = self.refusal(&data).filter(|_| !starts(&data));
        // Smithay forgets it: when it is used, nobody would hear of it. Once until the
        // person goes on: an app may ask without end.
        if let Some(why) = refusal {
            let of = of.or_else(|| self.sandbox_of(data.client_id.as_ref()));
            let of = of.as_deref().unwrap_or("an app");
            let said = format!("a token does not count ({of}): {why}");
            if self.token_refused.0 != times {
                self.token_refused = (times, Vec::new());
            }
            // A program outside a sandbox may make up any number of names.
            if self.token_refused.1.len() < 32 && !self.token_refused.1.contains(&said) {
                info!("{said}");
                self.token_refused.1.push(said);
            }
        }
        refusal.is_none()
    }

    fn request_activation(
        &mut self,
        token: XdgActivationToken,
        data: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        // A token is spent once used, as niri does.
        self.activation.remove_token(&token);
        // A minimized one too: a link opens in a browser put away.
        let Some(window) = self.any_window(&surface) else {
            return;
        };
        let app = crate::windows::app_id(&window);
        // For an app in a sandbox the start counts, below; others are as ever.
        let sandboxed = crate::forward::sandboxed(&window);
        let started = starts(&data) && sandboxed.is_some();
        // The person typed on in the app that gave it: as with one started (`Asked`).
        let late = (sandboxed.is_some() && self.went_on_since(&data))
            .then_some("the person went on since");
        if let Some(why) = self.refusal(&data).or(late).filter(|_| !started) {
            info!("activation of {app} refused: {why}");
            if self.active_window().as_ref() != Some(&window) {
                self.waits_behind(&window);
            }
            return;
        }
        let placed = self.space.elements().any(|w| *w == window);
        let put_away = self.off_screen.contains(&window);
        // One new is as any other then (`takes_forward`).
        if (placed || put_away) && self.beize_holds_keyboard() {
            info!("{app} stays behind: Beize holds the keyboard");
            self.waits_behind(&window);
            return;
        }
        info!("activated {app}");
        if shells(&data) && !put_away {
            // Not yet shown: it grows out of its symbol when it is. Just
            // shown, its growing in place not yet under way: out of its
            // symbol instead.
            if !placed {
                mark_from_dock(&window);
            } else if self.animations.opens_next(&window) {
                self.come_out(&window, true);
            }
        }
        // One not yet placed comes forward when it is (`forward`).
        if !(placed || put_away) {
            // For a window of its own, the app in front needs none.
            let active = self.active_window();
            if !started
                && let Some(app) = sandboxed
                && active.is_none_or(|w| self.on_behalf_of(&w).as_ref() != Some(&app))
            {
                self.asked.asked(&app);
            }
        } else if !started || sandboxed.is_some_and(|app| self.asked.for_app(&app)) {
            let app = self.on_behalf_of(&window);
            self.asked.comes(app.as_deref());
            self.bring_back(window);
        } else if self.active_window().as_ref() != Some(&window) {
            info!("{app} stays behind: the person is elsewhere");
            self.waits_behind(&window);
        }
    }
}

delegate_xdg_activation!(State);

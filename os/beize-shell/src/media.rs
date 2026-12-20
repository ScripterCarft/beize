//! The media player in the control center and the media keys (ADR 0035 §5):
//! MPRIS through `beize_systemd::mpris`, on the shell's loop.
//!
//! The journal: whether something plays and in which app, never what.

use std::fmt;
use std::os::fd::BorrowedFd;
use std::time::Duration;

use beize_systemd::mpris::{Mpris, Playback, Press};
use beize_ui::{IconFiles, MediaKey};
use beize_varlink::retry::Retry;
use tracing::{info, warn};

/// What plays, as the control center shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Now {
    pub playing: bool,
    /// The app's name, its symbol if its desktop file has one.
    app: String,
    pub icon: Option<IconFiles>,
    /// The song's title – the app's name for one without – and artist.
    pub title: String,
    pub artist: String,
    pub can_play_pause: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

#[cfg(test)]
impl Now {
    /// A player that takes every button.
    pub fn with_every_button() -> Now {
        Now {
            playing: true,
            app: "Player".to_owned(),
            icon: None,
            title: "Song".to_owned(),
            artist: String::new(),
            can_play_pause: true,
            can_next: true,
            can_previous: true,
        }
    }
}

impl fmt::Display for Now {
    /// For the journal and the tests: `playing in Firefox`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = if self.playing { "playing" } else { "paused" };
        write!(f, "{state} in {}", self.app)
    }
}

pub struct Media {
    /// The players on the session bus; none while the bus is not there,
    /// asked again by Beize's rule for services (`beize_varlink::retry`).
    mpris: Option<Mpris>,
    retry: Retry,
}

impl Media {
    /// The players followed, from the first turn; without the session bus
    /// nothing plays until it comes, which the journal says.
    pub fn new() -> Media {
        Media {
            mpris: None,
            retry: Retry::new(),
        }
    }

    /// The bus, to wait on: until it can be read, and written while it
    /// wants to.
    pub fn fd(&self) -> Option<(BorrowedFd<'_>, bool)> {
        let mpris = self.mpris.as_ref()?;
        Some((mpris.fd()?, mpris.wants_write()))
    }

    /// When the bus must be looked at even if nothing arrives.
    pub fn timeout(&self) -> Option<Duration> {
        match &self.mpris {
            Some(mpris) => mpris.timeout(),
            None => self.retry.timeout(),
        }
    }

    /// The control center opens: without the bus, asked at once.
    pub fn ask_now(&mut self) {
        self.retry.ask_now();
    }

    /// What the players said, if `ready` or due (as `Bluetooth::handle`):
    /// whether what is shown may have changed.
    pub fn handle(&mut self, ready: bool) -> bool {
        if self.mpris.is_none() {
            if !self.retry.due() {
                return false;
            }
            return match Mpris::new() {
                Ok(mpris) => {
                    self.mpris = Some(mpris);
                    self.retry.began();
                    self.retry.answered();
                    true
                }
                Err(e) => {
                    warn!("media: {e}{}", self.retry.failed());
                    false
                }
            };
        }
        let due = self.timeout().is_some_and(|t| t.is_zero());
        let Some(mpris) = self.mpris.as_mut().filter(|_| ready || due) else {
            return false;
        };
        mpris.process().unwrap_or_else(|e| {
            // The session bus is gone, and the players with it.
            match self.retry.ended(true) {
                Ok(()) => warn!("media: {e}; asked again"),
                Err(pause) => warn!("media: {e}{pause}"),
            }
            self.mpris = None;
            true
        })
    }

    /// What plays now; `icon` finds an app's by its desktop file's id.
    pub fn now(&self, icon: impl FnOnce(&str) -> Option<IconFiles>) -> Option<Now> {
        let player = self.mpris.as_ref()?.now()?;
        let app = player.identity.clone();
        Some(Now {
            playing: player.playback == Playback::Playing,
            icon: player.desktop_entry.as_deref().and_then(icon),
            title: if player.title.is_empty() {
                app.clone()
            } else {
                player.title.clone()
            },
            app,
            artist: player.artist.clone(),
            can_play_pause: player.can(Press::PlayPause),
            can_next: player.can(Press::Next),
            can_previous: player.can(Press::Previous),
        })
    }

    /// Presses a button of what plays.
    pub fn press(&mut self, press: Press) {
        let done = self.mpris.as_mut().is_some_and(|m| m.press(press));
        info!(
            "media: {press:?}{}",
            if done { "" } else { ", not possible" }
        );
    }

    /// A media key. Keyboards have one for play and pause, which the
    /// layout calls play (as GNOME takes it).
    pub fn key(&mut self, key: MediaKey) {
        self.press(match key {
            MediaKey::Play => Press::PlayPause,
            MediaKey::Pause => Press::Pause,
            MediaKey::Stop => Press::Stop,
            MediaKey::Next => Press::Next,
            MediaKey::Previous => Press::Previous,
        });
    }
}

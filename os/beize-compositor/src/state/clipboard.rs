//! The clipboard outlives the app that copied (as Mutter's
//! `MetaClipboardManager`): what an app puts on it as plain text, up to
//! `LIMIT`, the compositor reads at once; once the app ends, it offers
//! that itself. Smithay forgets a selection whose app went – and only once
//! it next sends one – so the app is remembered as it copied, and is looked
//! for after each round of requests (`main.rs`).
//!
//! Not kept: a password, anything but text, and a clipboard an app cleared
//! itself. A password is what an app marks as one
//! (`x-kde-passwordManagerHint`, as KDE's and other password managers do),
//! and all that an app with the right `clipboard` copies: 1Password, whether
//! it marks it or not. Who may read the clipboard: `pasting`.

use std::fs::File;
use std::io::Write as _;
use std::os::fd::OwnedFd;
use std::sync::Arc;

use smithay::input::Seat;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, Mode, PostAction, RegistrationToken};
use smithay::reexports::wayland_server::Client;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::wayland::selection::data_device::{
    request_data_device_client_selection, set_data_device_selection,
};
use smithay::wayland::selection::{SelectionSource, SelectionTarget};
use tracing::{info, warn};

use super::pasting::Read;
use super::{ClientState, State};
use crate::sandbox::Sandboxed;

/// Text types, the one read first.
const TEXT: [&str; 5] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
    "TEXT",
];

/// What marks a password (KDE's Klipper, KeePassXC and others).
const SECRET: &str = "x-kde-passwordManagerHint";

/// More is not kept: as Mutter.
const LIMIT: usize = 4 * 1024 * 1024;

/// Who offers what was copied.
#[derive(PartialEq)]
pub enum From {
    App(SelectionSource),
    /// The compositor, once the app ended.
    Kept,
}

#[derive(Default)]
pub struct Clipboard {
    /// The app whose selection it is, while it runs.
    owner: Option<ClientId>,
    /// The text types it offered and what it gave, once read.
    kept: Option<(Vec<String>, Arc<Vec<u8>>)>,
    /// The read under way.
    reading: Option<RegistrationToken>,
}

/// Whether what `source` offers is a password.
fn is_secret(source: &SelectionSource) -> bool {
    source.mime_types().iter().any(|t| t == SECRET)
        || source
            .client()
            .as_ref()
            .and_then(sandboxed)
            .is_some_and(|app| app.clipboard)
}

fn sandboxed(client: &Client) -> Option<&Sandboxed> {
    client.get_data::<ClientState>()?.sandboxed.as_ref()
}

impl State {
    /// `client` reads what `source` offers, or what the compositor kept
    /// (`SelectionHandler::can_receive`). A program outside a sandbox may: it
    /// has all the person's rights; and an app what it copied itself.
    pub(super) fn may_read(&mut self, source: Option<&SelectionSource>, client: &Client) -> bool {
        let Some(app) = sandboxed(client) else {
            return true;
        };
        let by = source.and_then(SelectionSource::client);
        let own = by
            .as_ref()
            .and_then(sandboxed)
            .is_some_and(|by| by.app == app.app);
        if app.clipboard || own {
            return true;
        }
        let from = source.map_or(From::Kept, |source| From::App(source.clone()));
        match self.pasting.read(&from, &client.id(), &app.app) {
            Read::Yes => true,
            Read::No => false,
            Read::Say => {
                info!("clipboard: kept back from {}", app.app);
                let app = app.app.clone();
                self.tell_paste_needs_keys(&app);
                false
            }
        }
    }

    /// An app set the clipboard (`SelectionHandler::new_selection`).
    pub(super) fn clipboard_set(&mut self, source: Option<&SelectionSource>, seat: &Seat<State>) {
        if let Some(reading) = self.clipboard.reading.take() {
            crate::sources::retire(&self.handle, reading);
        }
        self.clipboard.kept = None;
        self.clipboard.owner = None;
        self.pasting.copied(source.cloned().map(From::App));
        let Some(source) = source else {
            return;
        };
        if is_secret(source) {
            return;
        }
        let offered = source.mime_types();
        let types: Vec<String> = TEXT
            .iter()
            .filter(|t| offered.iter().any(|o| o == *t))
            .map(|t| (*t).to_owned())
            .collect();
        let Some(first) = types.first().cloned() else {
            return;
        };
        self.clipboard.owner = source.client().map(|client| client.id());
        // Smithay tells before it holds the selection itself: read once it does.
        // By then it may hold another, a password perhaps, which is not kept.
        let (seat, from) = (seat.clone(), From::App(source.clone()));
        self.handle.insert_idle(move |state| {
            if state.pasting.is_now(&from) {
                state.clipboard_read(&seat, first, types);
            }
        });
    }

    /// Reads the clipboard's text in `first` of `types`, without waiting.
    fn clipboard_read(&mut self, seat: &Seat<State>, first: String, types: Vec<String>) {
        // An app that sets one source twice is read twice. Left alone, the first read
        // could end whenever the app likes, and put its text in place of a later copy.
        if let Some(reading) = self.clipboard.reading.take() {
            crate::sources::retire(&self.handle, reading);
        }
        let pipe = rustix::pipe::pipe_with(
            rustix::pipe::PipeFlags::CLOEXEC | rustix::pipe::PipeFlags::NONBLOCK,
        );
        let (read, write) = match pipe {
            Ok(pipe) => pipe,
            Err(e) => {
                warn!("clipboard: no pipe: {e}");
                return;
            }
        };
        if let Err(e) = request_data_device_client_selection(seat, first, write) {
            warn!("clipboard: reading it: {e}");
            return;
        }
        let mut text = Vec::new();
        let source = Generic::new(read, Interest::READ, Mode::Level);
        let registered = self.handle.insert_source(source, move |_, read, state| {
            let mut chunk = [0u8; 64 * 1024];
            loop {
                match rustix::io::read(&*read, &mut chunk) {
                    Ok(0) => {
                        state.clipboard.reading = None;
                        state.clipboard.kept =
                            Some((types.clone(), Arc::new(std::mem::take(&mut text))));
                        // The app may have ended before its last byte came.
                        state.keep_clipboard();
                        return Ok(PostAction::Remove);
                    }
                    Ok(n) if text.len() + n > LIMIT => {
                        state.clipboard.reading = None;
                        state.keep_clipboard();
                        return Ok(PostAction::Remove);
                    }
                    Ok(n) => text.extend_from_slice(&chunk[..n]),
                    Err(rustix::io::Errno::AGAIN) => return Ok(PostAction::Continue),
                    Err(rustix::io::Errno::INTR) => {}
                    Err(e) => {
                        warn!("clipboard: reading it: {e}");
                        state.clipboard.reading = None;
                        state.keep_clipboard();
                        return Ok(PostAction::Remove);
                    }
                }
            }
        });
        match registered {
            Ok(token) => self.clipboard.reading = Some(token),
            Err(e) => warn!("clipboard: reading it: {}", e.error),
        }
    }

    /// After a round of requests, and when a read ends: if the app whose
    /// clipboard it is ended, the compositor offers what it kept. An app
    /// that wrote its text and ended at once may be gone before the read
    /// came to its end: then the end of the read offers it.
    pub fn keep_clipboard(&mut self) {
        let Some(owner) = &self.clipboard.owner else {
            return;
        };
        if self
            .display
            .backend_handle()
            .get_client_data(owner.clone())
            .is_ok()
            || self.clipboard.reading.is_some()
        {
            return;
        }
        self.clipboard.owner = None;
        let Some((types, text)) = &self.clipboard.kept else {
            return;
        };
        info!("clipboard: kept {} bytes of an app that ended", text.len());
        self.pasting.moved(From::Kept);
        set_data_device_selection(&self.display, &self.seat, types.clone(), ());
    }

    /// An app reads what the compositor kept (`SelectionHandler::send_selection`).
    pub(super) fn clipboard_send(&mut self, ty: SelectionTarget, fd: OwnedFd) {
        let Some((_, text)) = self
            .clipboard
            .kept
            .as_ref()
            .filter(|_| ty == SelectionTarget::Clipboard)
        else {
            return;
        };
        let text = Arc::clone(text);
        // Up to 4 MB into a pipe the reader empties at its pace.
        let spawned = std::thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || {
                if let Err(e) = File::from(fd).write_all(&text) {
                    info!("clipboard: an app stopped reading: {e}");
                }
            });
        if let Err(e) = spawned {
            warn!("clipboard: no thread: {e}");
        }
    }
}

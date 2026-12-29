//! A paste on its way into a field: the clipboard's text comes through a pipe,
//! in as many parts as its owner likes.

use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use beize_ui::App;
use tracing::warn;
use zeroize::Zeroizing;

/// The most of it that is read: more than any field takes.
const BYTES: usize = 4096;

pub struct Paste {
    pipe: OwnedFd,
    text: Zeroizing<Vec<u8>>,
}

impl Paste {
    /// Asks for the clipboard's text; none if it holds none.
    pub fn ask(app: &mut App) -> Option<Paste> {
        let pipe = app.paste().unwrap_or_else(|e| {
            warn!("pasting: {e}");
            None
        })?;
        Some(Paste {
            pipe,
            text: Zeroizing::new(Vec::with_capacity(BYTES)),
        })
    }

    pub fn fd(&self) -> BorrowedFd<'_> {
        self.pipe.as_fd()
    }

    /// Reads what came; all of it, once it is there.
    pub fn receive(&mut self) -> Option<Zeroizing<String>> {
        let mut chunk = Zeroizing::new([0u8; 512]);
        loop {
            match rustix::io::read(&self.pipe, &mut chunk[..]) {
                Ok(0) => break,
                Ok(n) => {
                    let room = BYTES - self.text.len();
                    self.text.extend_from_slice(&chunk[..n.min(room)]);
                    // A source that never ends gives no more than fits.
                    if self.text.len() == BYTES {
                        break;
                    }
                }
                Err(rustix::io::Errno::AGAIN) => return None,
                Err(rustix::io::Errno::INTR) => {}
                Err(e) => {
                    warn!("reading the clipboard: {e}");
                    self.text.clear();
                    break;
                }
            }
        }
        let text = String::from_utf8_lossy(&self.text).into_owned();
        Some(Zeroizing::new(text))
    }
}

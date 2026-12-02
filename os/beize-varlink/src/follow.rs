//! Subscriptions (`more`) between Beize's services and their clients, one
//! way on both sides – the device service and the Wi-Fi service, the shell
//! following both.
//!
//! The client ([`Following`]) keeps one subscription open on its own loop:
//! readable when an answer came, the newest one taken. A service that ends
//! a subscription that worked was stopped (an update, a restart) and is
//! asked again at once; one that ends before its first answer is broken,
//! and asking again would only repeat that – it stays ended, and the caller
//! says why.
//!
//! The service ([`subscriber_left`]): a subscriber sends nothing while it
//! is followed, so whatever its connection shows ends the subscription – it
//! went (end of file), or it broke the protocol.

use std::io::{self, Read};
use std::os::fd::BorrowedFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use crate::Replies;

/// How a reply reads: what it carries, and whether more follow
/// (`continues`); an error for one the client does not know.
pub type Reader<T> = fn(&str) -> Result<(T, bool), String>;

/// A subscription a client follows, asked again when it was stopped.
pub struct Following<T> {
    socket: PathBuf,
    call: String,
    max: usize,
    read: Reader<T>,
    /// None once it ended for good.
    replies: Option<Replies>,
    delivered: bool,
}

impl<T> Following<T> {
    /// Subscribes with `call` at `socket`; replies of at most `max` bytes.
    pub fn new(
        socket: impl Into<PathBuf>,
        call: String,
        max: usize,
        read: Reader<T>,
    ) -> io::Result<Following<T>> {
        let socket = socket.into();
        let replies = Replies::send(&socket, &call, max)?;
        Ok(Following {
            socket,
            call,
            max,
            read,
            replies: Some(replies),
            delivered: false,
        })
    }

    /// Readable when something came; None once it ended for good.
    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.replies.as_ref().map(Replies::fd)
    }

    /// Whether it gave anything yet: the first answer is news even if it
    /// equals what the caller assumed.
    pub fn delivered(&self) -> bool {
        self.delivered
    }

    /// The newest of what came, if a reply ended. An error says why the
    /// subscription ended – it is asked again if it had worked (`fd` then
    /// gives the new one), else it stays ended (`fd` None).
    pub fn take(&mut self) -> Result<Option<T>, String> {
        let Some(replies) = &mut self.replies else {
            return Ok(None);
        };
        let ended = match replies.take() {
            Ok((replies, closed)) => {
                let mut newest = None;
                let mut ended = closed;
                for reply in replies {
                    match (self.read)(reply.expose()) {
                        Ok((now, continues)) => {
                            newest = Some(now);
                            ended |= !continues;
                        }
                        Err(e) => return Err(self.end(e)),
                    }
                }
                if newest.is_some() {
                    self.delivered = true;
                    // An end that came with it shows on the next turn: the
                    // fd stays readable.
                    return Ok(newest);
                }
                if !ended {
                    return Ok(None);
                }
                "the service ended the subscription".to_owned()
            }
            Err(e) => e.to_string(),
        };
        Err(self.end(ended))
    }

    /// The subscription ended for `why`: asked again if it had worked.
    fn end(&mut self, why: String) -> String {
        self.replies = None;
        if !self.delivered {
            return format!("{why}; not asked again, it never answered");
        }
        self.delivered = false;
        match Replies::send(&self.socket, &self.call, self.max) {
            Ok(replies) => {
                self.replies = Some(replies);
                format!("{why}; asked again")
            }
            Err(e) => format!("{why}; asking again: {e}"),
        }
    }
}

/// A subscriber's connection became readable: it went (end of file), or
/// it sent a call while followed – a protocol error. Either ends the
/// subscription; the error says which, unless it simply went.
pub fn subscriber_left(stream: &mut UnixStream) -> Result<(), String> {
    let mut byte = [0u8; 1];
    loop {
        return match stream.read(&mut byte) {
            Ok(0) => Ok(()),
            Ok(_) => Err("a call while followed".into()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            // Reset: gone just the same.
            Err(e) if e.kind() == io::ErrorKind::ConnectionReset => Ok(()),
            Err(e) => Err(e.to_string()),
        };
    }
}

/// The connection systemd passed a service as stdin: one process per
/// connection (socket activation, `Accept=yes`, `StandardInput=socket`).
pub fn accepted() -> UnixStream {
    use std::os::fd::FromRawFd;
    // SAFETY: systemd passes the accepted connection as stdin; nothing else
    // in a Varlink service of Beize uses fd 0.
    unsafe { UnixStream::from_raw_fd(0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    fn read(text: &str) -> Result<(String, bool), String> {
        let (body, continues) = match text.strip_suffix('+') {
            Some(body) => (body, true),
            None => (text, false),
        };
        if body == "odd" {
            return Err("an odd reply".into());
        }
        Ok((body.to_owned(), continues))
    }

    fn answer(stream: &mut UnixStream, text: &str) {
        crate::write_message(stream, text).unwrap();
    }

    #[test]
    fn asks_again_only_a_subscription_that_worked() {
        let dir = std::env::temp_dir().join(format!("beize-follow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("io.beize.Test");
        let listener = UnixListener::bind(&socket).unwrap();

        let mut following = Following::new(&socket, "watch".into(), 1024, read).unwrap();
        let (mut service, _) = listener.accept().unwrap();
        crate::read_message(&mut service, 64).unwrap().unwrap();
        assert_eq!(following.take(), Ok(None));
        answer(&mut service, "one+");
        answer(&mut service, "two+");
        assert_eq!(following.take(), Ok(Some("two".into())));
        assert!(following.delivered());
        // Stopped after it worked: asked again, at once.
        drop(service);
        let why = following.take().unwrap_err();
        assert!(why.ends_with("asked again"), "{why}");
        let (mut service, _) = listener.accept().unwrap();
        assert_eq!(
            crate::read_message(&mut service, 64)
                .unwrap()
                .unwrap()
                .expose(),
            "watch"
        );
        assert!(following.fd().is_some() && !following.delivered());
        // Ends before its first answer: broken, not asked again.
        drop(service);
        let why = following.take().unwrap_err();
        assert!(why.ends_with("never answered"), "{why}");
        assert!(following.fd().is_none());
        assert_eq!(following.take(), Ok(None));

        // A reply it does not know ends it as well.
        let mut following = Following::new(&socket, "watch".into(), 1024, read).unwrap();
        let (mut service, _) = listener.accept().unwrap();
        answer(&mut service, "odd");
        assert!(following.take().unwrap_err().starts_with("an odd reply"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_subscriber_that_speaks_or_goes_is_done() {
        let (mut ours, mut theirs) = UnixStream::pair().unwrap();
        std::io::Write::write_all(&mut theirs, b"x").unwrap();
        assert!(subscriber_left(&mut ours).is_err());
        drop(theirs);
        assert_eq!(subscriber_left(&mut ours), Ok(()));
    }
}

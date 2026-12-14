//! Subscriptions (`more`) between Beize's services and their clients, one
//! way on both sides – the device, Wi-Fi and brightness services, the shell
//! following them.
//!
//! The client ([`Following`]) keeps one subscription open on its own loop
//! and never gives up on it: it is asked again by Beize's rule for
//! services ([`crate::retry`]). The caller waits on [`Following::fd`] and at
//! most [`Following::timeout`], and calls [`Following::take`] each turn: it
//! reads without blocking, and asks again when the pause is over.
//!
//! The service ([`subscriber_left`]): a subscriber sends nothing while it
//! is followed, so whatever its connection shows ends the subscription – it
//! went (end of file), or it broke the protocol.

use std::io::{self, Read};
use std::os::fd::BorrowedFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::Replies;
use crate::retry::Retry;

/// How a reply reads: what it carries, and whether more follow
/// (`continues`); an error for one the client does not know.
pub type Reader<T> = fn(&str) -> Result<(T, bool), String>;

/// A subscription a client follows, asked again whenever it ended.
pub struct Following<T> {
    socket: PathBuf,
    call: String,
    max: usize,
    read: Reader<T>,
    /// The subscription; none while it waits to ask again.
    replies: Option<Replies>,
    retry: Retry,
    delivered: bool,
}

impl<T> Following<T> {
    /// Subscribes with `call` at `socket`; replies of at most `max` bytes.
    /// It asks with the first `take`, which says why if that failed.
    pub fn new(
        socket: impl Into<PathBuf>,
        call: String,
        max: usize,
        read: Reader<T>,
    ) -> Following<T> {
        Following {
            socket: socket.into(),
            call,
            max,
            read,
            replies: None,
            retry: Retry::new(),
            delivered: false,
        }
    }

    /// Readable when something came; none while it waits to ask again.
    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.replies.as_ref().map(Replies::fd)
    }

    /// How long until it asks again, while it waits to.
    pub fn timeout(&self) -> Option<Duration> {
        self.retry.timeout()
    }

    #[cfg(test)]
    fn timeout_at(&self, now: Instant) -> Option<Duration> {
        self.retry.timeout_at(now)
    }

    /// Asks again with the next `take` if it waits to, as something the
    /// person did may have brought the service; the pause stays as it was.
    pub fn ask_now(&mut self) {
        self.retry.ask_now();
    }

    /// Whether the service fails: from a failure until it answers again
    /// ([`Retry::failing`]).
    pub fn failing(&self) -> bool {
        self.retry.failing()
    }

    /// Whether it gave anything since it last asked: the first answer is
    /// news even if it equals what the caller assumed.
    pub fn delivered(&self) -> bool {
        self.delivered
    }

    /// The newest of what came, if a reply ended. An error says why there
    /// is no subscription now, and when it is asked again.
    pub fn take(&mut self) -> Result<Option<T>, String> {
        self.take_at(Instant::now())
    }

    fn take_at(&mut self, now: Instant) -> Result<Option<T>, String> {
        let Some(replies) = &mut self.replies else {
            if !self.retry.due_at(now) {
                return Ok(None);
            }
            return self.ask(now, String::new()).map(|()| None);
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
                        Err(e) => return Err(self.end(now, e)),
                    }
                }
                if newest.is_some() {
                    self.delivered = true;
                    self.retry.answered();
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
        Err(self.end(now, ended))
    }

    /// Subscribes; `why` the one before ended, if it did.
    fn ask(&mut self, now: Instant, why: String) -> Result<(), String> {
        match Replies::send(&self.socket, &self.call, self.max) {
            Ok(replies) => {
                self.replies = Some(replies);
                self.retry.began_at(now);
                Ok(())
            }
            Err(e) if why.is_empty() => Err(format!("{e}{}", self.retry.failed_at(now))),
            Err(e) => Err(format!(
                "{why}; asking again: {e}{}",
                self.retry.failed_at(now)
            )),
        }
    }

    /// The subscription ended for `why`: asked again at once if it had
    /// worked a while, else after the pause.
    fn end(&mut self, now: Instant, why: String) -> String {
        self.replies = None;
        let worked = std::mem::take(&mut self.delivered);
        if let Err(pause) = self.retry.ended_at(now, worked) {
            return format!("{why}{pause}");
        }
        match self.ask(now, why.clone()) {
            Ok(()) => format!("{why}; asked again"),
            Err(said) => said,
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
    fn asks_again_until_the_service_answers() {
        let dir = std::env::temp_dir().join(format!("beize-follow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("io.beize.Test");
        // No service yet: it waits a second, then two, and asks again.
        let mut following = Following::new(&socket, "watch".into(), 1024, read);
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        assert!(!following.failing());
        let why = following.take_at(at(0)).unwrap_err();
        assert!(why.ends_with("asked again in 1 s"), "{why}");
        assert!(following.fd().is_none() && following.failing());
        assert_eq!(following.timeout_at(at(0)), Some(Duration::from_secs(1)));
        assert_eq!(following.take_at(at(0)), Ok(None));
        let why = following.take_at(at(1)).unwrap_err();
        assert!(why.ends_with("asked again in 2 s"), "{why}");

        // The service comes, works a while, and is stopped: asked again at
        // once.
        let listener = UnixListener::bind(&socket).unwrap();
        assert_eq!(following.take_at(at(3)), Ok(None));
        assert!(following.fd().is_some() && following.timeout_at(at(3)).is_none());
        let (mut service, _) = listener.accept().unwrap();
        crate::read_message(&mut service, 64).unwrap().unwrap();
        assert_eq!(following.take_at(at(3)), Ok(None));
        // Connected, no answer yet: it still fails.
        assert!(following.failing());
        answer(&mut service, "one+");
        answer(&mut service, "two+");
        assert_eq!(following.take_at(at(3)), Ok(Some("two".into())));
        assert!(following.delivered() && !following.failing());
        drop(service);
        let why = following.take_at(at(13)).unwrap_err();
        assert!(why.ends_with("asked again"), "{why}");
        // A stop is no failure.
        assert!(!following.failing());
        assert!(following.fd().is_some() && !following.delivered());
        let (service, _) = listener.accept().unwrap();

        // Ends before its first answer (a service that fails at once): the
        // pause starts at a second again, as it had worked.
        drop(service);
        let why = following.take_at(at(13)).unwrap_err();
        assert!(
            why.ends_with("before its first answer; asked again in 1 s"),
            "{why}"
        );
        assert_eq!(following.take_at(at(13)), Ok(None));
        assert_eq!(following.take_at(at(14)), Ok(None));
        let (mut service, _) = listener.accept().unwrap();
        crate::read_message(&mut service, 64).unwrap().unwrap();

        // Ends soon after it answered (a service that dies after each
        // answer): a failure as well, not asked again at once.
        answer(&mut service, "three+");
        assert_eq!(following.take_at(at(14)), Ok(Some("three".into())));
        drop(service);
        let why = following.take_at(at(15)).unwrap_err();
        assert!(
            why.ends_with("soon after it answered; asked again in 2 s"),
            "{why}"
        );

        // The control center opens: asked at once, the pause kept.
        following.ask_now();
        assert_eq!(following.timeout_at(at(15)), Some(Duration::ZERO));
        assert_eq!(following.take_at(at(15)), Ok(None));
        let (mut service, _) = listener.accept().unwrap();
        crate::read_message(&mut service, 64).unwrap().unwrap();

        // A reply it does not know ends it as well, and so on: the pause
        // grows up to a minute.
        answer(&mut service, "odd");
        let why = following.take_at(at(15)).unwrap_err();
        assert!(why.starts_with("an odd reply"), "{why}");
        assert!(why.ends_with("asked again in 4 s"), "{why}");
        drop(listener);
        std::fs::remove_file(&socket).unwrap();
        let mut now = 19;
        let mut pauses = Vec::new();
        for _ in 0..6 {
            let why = following.take_at(at(now)).unwrap_err();
            let pause: u64 = why.rsplit(' ').nth(1).unwrap().parse().unwrap();
            pauses.push(pause);
            now += pause;
        }
        assert_eq!(pauses, [8, 16, 32, 60, 60, 60]);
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

//! Varlink (https://varlink.org) for Beize's own services: systemd's IPC –
//! JSON messages, each ended by a NUL byte, over a Unix socket. Every service
//! runs one process per connection (socket activation with Accept=yes).
//!
//! Shared by the account service (ADR 0019) and the updater (ADR 0020).

pub mod client;
pub mod follow;
pub mod json;
pub mod retry;
mod secret;

use std::io::{self, Read, Write};

pub use secret::{Secret, wipe};

/// Reads one message of at most `max` bytes; `None` at the end of the
/// connection. A message may carry secrets: it is a [`Secret`], and what is
/// read of a refused one is erased.
pub fn read_message(stream: &mut impl Read, max: usize) -> io::Result<Option<Secret>> {
    // Room for the longest message at once: growing the buffer would leave
    // copies of its start in freed memory.
    let mut message = Vec::with_capacity(max);
    let mut byte = [0u8; 1];
    loop {
        if stream.read(&mut byte)? == 0 {
            return if message.is_empty() {
                Ok(None)
            } else {
                wipe(&mut message);
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "message cut off",
                ))
            };
        }
        if byte[0] == 0 {
            break;
        }
        if message.len() == max {
            wipe(&mut message);
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "message too long",
            ));
        }
        message.push(byte[0]);
    }
    match String::from_utf8(message) {
        Ok(text) => Ok(Some(Secret::new(text))),
        Err(error) => {
            wipe(&mut error.into_bytes());
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "message not UTF-8",
            ))
        }
    }
}

/// Writes one message.
pub fn write_message(stream: &mut impl Write, text: &str) -> io::Result<()> {
    stream.write_all(text.as_bytes())?;
    stream.write_all(&[0])?;
    stream.flush()
}

/// A call whose replies are read without waiting, for a client with its
/// own loop (the shell): it waits on [`fd`](Replies::fd) until readable,
/// then [`take`](Replies::take)s what came. One per call, as sd-varlink's
/// asynchronous client; a subscription (`more`) keeps it open.
pub struct Replies {
    stream: std::os::unix::net::UnixStream,
    /// What came of a reply not yet ended.
    buffer: Vec<u8>,
    /// The longest reply taken.
    max: usize,
}

impl Replies {
    /// Connects to `socket` and sends `message`. A call is short and the
    /// socket empty: it is written at once.
    pub fn send(socket: &std::path::Path, message: &str, max: usize) -> io::Result<Replies> {
        Replies::on(
            std::os::unix::net::UnixStream::connect(socket)?,
            message,
            max,
        )
    }

    /// As `send`, on a connection made already.
    pub fn on(
        mut stream: std::os::unix::net::UnixStream,
        message: &str,
        max: usize,
    ) -> io::Result<Replies> {
        write_message(&mut stream, message)?;
        stream.set_nonblocking(true)?;
        Ok(Replies {
            stream,
            // Room for the longest reply at once: growing would leave
            // copies of what came in freed memory (as `read_message`).
            buffer: Vec::with_capacity(max),
            max,
        })
    }

    /// Another call on the connection, once the one before was answered:
    /// the socket is empty again, it is written at once.
    pub fn call(&mut self, message: &str) -> io::Result<()> {
        write_message(&mut self.stream, message)
    }

    /// Readable when something came.
    pub fn fd(&self) -> std::os::fd::BorrowedFd<'_> {
        use std::os::fd::AsFd;
        self.stream.as_fd()
    }

    /// The replies that ended since, and whether the service closed the
    /// connection after them.
    pub fn take(&mut self) -> io::Result<(Vec<Secret>, bool)> {
        let mut chunk = [0u8; 4096];
        let taken = self.read_into(&mut chunk);
        wipe(&mut chunk);
        taken
    }

    /// `take`, reading through `chunk`: never more than the buffer's room,
    /// each reply taken out as it ends, which makes room for the next.
    fn read_into(&mut self, chunk: &mut [u8]) -> io::Result<(Vec<Secret>, bool)> {
        let mut replies = Vec::new();
        loop {
            let room = (self.max - self.buffer.len()).min(chunk.len());
            if room == 0 {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "reply too long"));
            }
            match self.stream.read(&mut chunk[..room]) {
                Ok(0) => return Ok((replies, true)),
                Ok(n) => {
                    self.buffer.extend_from_slice(&chunk[..n]);
                    self.ended(&mut replies)?;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok((replies, false)),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// Moves the replies that ended in the buffer to `replies`.
    fn ended(&mut self, replies: &mut Vec<Secret>) -> io::Result<()> {
        while let Some(end) = self.buffer.iter().position(|&b| b == 0) {
            // One allocation of the reply's size (the drain knows its length).
            let mut message: Vec<u8> = self.buffer.drain(..=end).collect();
            message.pop();
            match String::from_utf8(message) {
                Ok(text) => replies.push(Secret::new(text)),
                Err(error) => {
                    wipe(&mut error.into_bytes());
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "reply not UTF-8",
                    ));
                }
            }
        }
        Ok(())
    }
}

impl Drop for Replies {
    fn drop(&mut self) {
        // All of the room: taking replies moved what followed them forward
        // and left its old place behind the length.
        self.buffer.resize(self.buffer.capacity(), 0);
        wipe(&mut self.buffer);
    }
}

/// A method call: `{"method":"<interface>.<method>","parameters":{<params>}}`,
/// `params` already JSON (without braces).
pub fn call_message(interface: &str, method: &str, params: &str) -> Secret {
    Secret::concat(&[
        "{\"method\":\"",
        interface,
        ".",
        method,
        "\",\"parameters\":{",
        params,
        "}}",
    ])
}

/// The method a request calls on `interface`, without the interface's name:
/// `Create` of `{"method":"io.beize.Accounts.Create",…}`.
pub fn method<'a>(request: json::Object<'a>, interface: &str) -> Option<&'a str> {
    request
        .str("method")?
        .strip_prefix(interface)?
        .strip_prefix('.')
        // A method's name is one word (Varlink's grammar).
        .filter(|method| !method.contains('.'))
}

/// Parameters the services read from requests.
const REQUEST_KEYS: [&str; 17] = [
    "name",
    "realName",
    "password",
    "administrator",
    "auth",
    "current",
    "new",
    "source",
    "version",
    "than",
    "ranges",
    "fresh",
    "bytes",
    "due",
    "id",
    "path",
    "sha256",
];

/// What a caller controls before a service looks at who it is: messages
/// from `bytes`, their JSON, method and parameters, read as the services
/// read them. For the fuzzers (fuzz/) and their regression test; panics only
/// on a bug.
#[doc(hidden)]
pub fn fuzz_request(bytes: &[u8]) {
    let mut stream = bytes;
    while let Ok(Some(message)) = read_message(&mut stream, 64 * 1024) {
        let Ok(request) = json::Json::parse(message.expose(), true) else {
            continue;
        };
        let request = request.object();
        let _ = method(request, "io.beize.Accounts");
        if let Some(params) = request.object("parameters") {
            for key in REQUEST_KEYS {
                let _ = (params.str(key), params.bool(key), params.unsigned(key));
                let _ = (params.first_str(key), params.object(key));
            }
        }
    }
}

/// An error reply: `<interface>.<error>`, with `reason` for the person.
pub fn error_message(interface: &str, error: &str, reason: &str) -> String {
    format!(
        "{{\"error\":\"{interface}.{error}\",\"parameters\":{{\"reason\":{}}}}}",
        json::string(reason)
    )
}

/// The user ID of the process at the other end of `stream`, from the kernel
/// (SO_PEERCRED): no client can claim to be someone else.
pub fn peer_uid(stream: &std::os::unix::net::UnixStream) -> io::Result<u32> {
    use std::os::fd::AsRawFd;
    use std::os::raw::{c_int, c_void};

    const SOL_SOCKET: c_int = 1;
    const SO_PEERCRED: c_int = 17;
    #[repr(C)]
    struct Ucred {
        pid: i32,
        uid: u32,
        gid: u32,
    }
    unsafe extern "C" {
        fn getsockopt(
            fd: c_int,
            level: c_int,
            name: c_int,
            value: *mut c_void,
            len: *mut u32,
        ) -> c_int;
    }
    let mut cred = Ucred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut len = std::mem::size_of::<Ucred>() as u32;
    // SAFETY: a valid socket and an out buffer of the given length.
    let r = unsafe {
        getsockopt(
            stream.as_raw_fd(),
            SOL_SOCKET,
            SO_PEERCRED,
            (&raw mut cred).cast(),
            &mut len,
        )
    };
    if r != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(cred.uid)
}

/// The process at the other end of `stream` as a pidfd, from the kernel
/// (SO_PEERPIDFD, Linux 6.5): it names that process for as long as it is
/// held, never another that later gets its PID. polkit takes a caller so
/// (`beize_systemd::polkit::Check`).
pub fn peer_pidfd(stream: &std::os::unix::net::UnixStream) -> io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::raw::{c_int, c_void};

    const SOL_SOCKET: c_int = 1;
    const SO_PEERPIDFD: c_int = 77;
    unsafe extern "C" {
        fn getsockopt(
            fd: c_int,
            level: c_int,
            name: c_int,
            value: *mut c_void,
            len: *mut u32,
        ) -> c_int;
    }
    let mut pidfd: c_int = -1;
    let mut len = std::mem::size_of::<c_int>() as u32;
    // SAFETY: a valid socket and an out buffer of the given length.
    let r = unsafe {
        getsockopt(
            stream.as_raw_fd(),
            SOL_SOCKET,
            SO_PEERPIDFD,
            (&raw mut pidfd).cast(),
            &mut len,
        )
    };
    if r != 0 || pidfd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a new descriptor the kernel just gave us, owned from here.
    Ok(unsafe { OwnedFd::from_raw_fd(pidfd) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_come_as_they_end() {
        use std::os::unix::net::UnixStream;
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let mut replies = Replies::on(ours, "{\"method\":\"a.B\"}", 64).unwrap();
        assert_eq!(
            read_message(&mut theirs, 64).unwrap().unwrap().expose(),
            "{\"method\":\"a.B\"}"
        );
        // Nothing yet, then one and a half.
        assert!(replies.take().unwrap().0.is_empty());
        theirs.write_all(b"{\"a\":1}\0{\"b\"").unwrap();
        let (got, closed) = replies.take().unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].expose(), "{\"a\":1}");
        assert!(!closed);
        theirs.write_all(b":2}\0").unwrap();
        drop(theirs);
        let (got, closed) = replies.take().unwrap();
        assert_eq!(got[0].expose(), "{\"b\":2}");
        assert!(closed);
        // A reply longer than allowed.
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let mut replies = Replies::on(ours, "{}", 4).unwrap();
        theirs.write_all(b"{\"long\":true").unwrap();
        assert!(replies.take().is_err());
    }

    #[test]
    fn messages_end_with_a_nul_byte() {
        let mut wire = Vec::new();
        write_message(&mut wire, "{\"a\":1}").unwrap();
        write_message(&mut wire, "{}").unwrap();
        assert_eq!(wire, b"{\"a\":1}\0{}\0");
        let mut reader = &wire[..];
        assert_eq!(
            read_message(&mut reader, 64).unwrap().unwrap().expose(),
            "{\"a\":1}"
        );
        assert_eq!(
            read_message(&mut reader, 64).unwrap().unwrap().expose(),
            "{}"
        );
        assert!(read_message(&mut reader, 64).unwrap().is_none());
        assert!(read_message(&mut &b"{\"cut"[..], 64).is_err());
        assert!(read_message(&mut &b"{\"long\"}\0"[..], 4).is_err());
    }

    #[test]
    fn the_peer_is_the_process_at_the_other_end() {
        let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        assert_eq!(peer_uid(&ours).unwrap(), own_uid());
        // The pidfd names this very process: its fdinfo says whose it is.
        let pidfd = peer_pidfd(&ours).unwrap();
        use std::os::fd::AsRawFd;
        let info =
            std::fs::read_to_string(format!("/proc/self/fdinfo/{}", pidfd.as_raw_fd())).unwrap();
        let pid = format!("Pid:\t{}", std::process::id());
        assert!(info.lines().any(|l| l == pid), "{info}");
    }

    /// This process' user, from /proc.
    fn own_uid() -> u32 {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let line = status.lines().find(|l| l.starts_with("Uid:")).unwrap();
        line.split_whitespace().nth(1).unwrap().parse().unwrap()
    }

    #[test]
    fn names_the_method_of_the_interface() {
        let call = call_message("io.beize.X", "Do", "");
        let json = json::Json::parse(call.expose(), false).unwrap();
        assert_eq!(method(json.object(), "io.beize.X"), Some("Do"));
        assert_eq!(method(json.object(), "io.beize.Y"), None);
        assert_eq!(method(json.object(), "io.beize"), None);
    }

    /// Every input the fuzzers keep (fuzz/corpus, and what once crashed in
    /// fuzz/regressions) runs on every test, without a fuzzer.
    #[test]
    fn fuzz_inputs_still_pass() {
        let fuzz = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz");
        let mut inputs = 0;
        for dir in ["corpus/varlink_request", "regressions/varlink_request"] {
            for entry in std::fs::read_dir(fuzz.join(dir)).into_iter().flatten() {
                fuzz_request(&std::fs::read(entry.unwrap().path()).unwrap());
                inputs += 1;
            }
        }
        assert!(inputs > 0);
    }

    #[test]
    fn writes_calls_and_errors() {
        assert_eq!(
            call_message("io.beize.X", "Do", "\"a\":1").expose(),
            "{\"method\":\"io.beize.X.Do\",\"parameters\":{\"a\":1}}"
        );
        let error = error_message("io.beize.X", "Failed", "a \"b\"");
        let json = json::Json::parse(&error, false).unwrap();
        assert_eq!(json.object().str("error"), Some("io.beize.X.Failed"));
        assert_eq!(
            json.object()
                .object("parameters")
                .and_then(|p| p.str("reason")),
            Some("a \"b\"")
        );
    }
}

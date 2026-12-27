//! A minimal HTTP server for the guest: serves the files of one directory,
//! as a release server would. QEMU's user network forwards the guest's
//! connections to the slirp gateway to the host's loopback, so the guest
//! reaches it at `http://10.0.2.2:<port>/`.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};

use super::machine::SLIRP_GATEWAY;

/// How a server answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    /// Parts of files as asked for, as GitHub's.
    Ranges,
    /// Whole files whatever was asked for: HTTP lets a server do so.
    WholeFiles,
    /// As `Ranges`, but the first answer longer than this many bytes ends
    /// there, as when the network goes.
    CutOnce(u64),
}

pub(super) struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
    sent: Arc<AtomicU64>,
    cut: Arc<Mutex<Option<Cut>>>,
}

/// Where `Way::CutOnce` ended an answer.
#[derive(Clone, Debug)]
pub(super) struct Cut {
    pub(super) file: String,
    pub(super) at: u64,
    /// Whether the file was asked for from there on since.
    pub(super) resumed: bool,
}

impl Server {
    /// Serves the files in `dir` until dropped.
    pub(super) fn start(dir: &Path) -> Result<Self> {
        Self::answering(dir, Way::Ranges)
    }

    pub(super) fn answering(dir: &Path, mut way: Way) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let sent = Arc::new(AtomicU64::new(0));
        let counted = Arc::clone(&sent);
        let cut = Arc::new(Mutex::new(None));
        let cuts = Arc::clone(&cut);
        let dir = dir.to_owned();
        thread::spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(stream) = stream {
                    let _ = answer(stream, &dir, &mut way, &counted, &cuts);
                }
            }
        });
        Ok(Self {
            port,
            stop,
            sent,
            cut,
        })
    }

    /// How many bytes of files it sent.
    pub(super) fn sent(&self) -> u64 {
        self.sent.load(Ordering::SeqCst)
    }

    /// Where it cut an answer short, once it did.
    pub(super) fn cut(&self) -> Option<Cut> {
        self.cut.lock().ok()?.clone()
    }

    /// The server's address as the guest sees it.
    pub(super) fn url(&self) -> String {
        format!("http://{SLIRP_GATEWAY}:{}/", self.port)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the accept loop so it sees the flag.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

/// The bytes the guest writes to the file `send` is told, one bash opens as a
/// connection (`/dev/tcp/…`). For anything larger than a screen of text: the
/// serial port costs the guest an exit a byte, and its interrupts come back
/// to back – a picture of 1.2 MB as text held one of the guest's CPUs in
/// the port's interrupt handler for over 21 s (#41).
pub(super) fn receive(send: impl FnOnce(&str) -> Result<()>) -> Result<Vec<u8>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let taken = thread::spawn(move || -> io::Result<Vec<u8>> {
        let (mut stream, _) = listener.accept()?;
        stream.set_read_timeout(Some(Duration::from_secs(60)))?;
        let mut data = Vec::new();
        stream.read_to_end(&mut data)?;
        Ok(data)
    });
    let sent = send(&format!("/dev/tcp/{SLIRP_GATEWAY}/{port}"));
    // Ends the wait if the guest never connected.
    let _ = TcpStream::connect(("127.0.0.1", port));
    let data = taken
        .join()
        .ok()
        .context("the thread receiving from the guest panicked")?;
    sent?;
    data.context("receiving from the guest")
}

/// The part of a file of `len` bytes a request's `Range:` names – one, as
/// the updater asks –: its first byte and how many; none if it has none.
fn range_of(header: &str, len: u64) -> Option<(u64, u64)> {
    let (name, value) = header.split_once(':')?;
    if !name.eq_ignore_ascii_case("range") {
        return None;
    }
    let (first, last) = value.trim().strip_prefix("bytes=")?.split_once('-')?;
    let first: u64 = first.parse().ok()?;
    let last = last.parse().map_or(len, |last: u64| (last + 1).min(len));
    Some((first, last.saturating_sub(first)))
}

/// Answers one GET request with the file it names or the part of it, or 404.
fn answer(
    stream: TcpStream,
    dir: &Path,
    way: &mut Way,
    sent: &AtomicU64,
    cut: &Mutex<Option<Cut>>,
) -> io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? <= 2 {
            break;
        }
        headers.push(header);
    }
    let mut stream = reader.into_inner();
    let path = file_of(&request, dir);
    let name = path.as_ref().and_then(|p| p.file_name());
    match path.as_ref().and_then(|path| File::open(path).ok()) {
        Some(mut file) => {
            let all = file.metadata()?.len();
            let part = headers
                .iter()
                .find_map(|h| range_of(h, all))
                .filter(|_| *way != Way::WholeFiles);
            let (first, len) = part.unwrap_or((0, all));
            let name = name.unwrap_or_default().to_string_lossy();
            if let Ok(mut cut) = cut.lock()
                && let Some(cut) = cut.as_mut()
            {
                cut.resumed |= cut.file == name && cut.at == first;
            }
            let status = match part {
                Some((_, 0)) => "416 Range Not Satisfiable\r\n".to_owned(),
                Some(_) => format!(
                    "206 Partial Content\r\nContent-Range: bytes {first}-{}/{all}\r\n",
                    first + len - 1
                ),
                None => "200 OK\r\n".to_owned(),
            };
            write!(
                stream,
                "HTTP/1.1 {status}Content-Length: {len}\r\nConnection: close\r\n\r\n"
            )?;
            file.seek(SeekFrom::Start(first))?;
            let len = match *way {
                Way::CutOnce(at) if len > at => {
                    *way = Way::Ranges;
                    if let Ok(mut cut) = cut.lock() {
                        *cut = Some(Cut {
                            file: name.into_owned(),
                            at: first + at,
                            resumed: false,
                        });
                    }
                    at
                }
                _ => len,
            };
            sent.fetch_add(
                io::copy(&mut file.take(len), &mut stream)?,
                Ordering::SeqCst,
            );
        }
        None => write!(
            stream,
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )?,
    }
    stream.flush()
}

/// The file a request line names: plain names below `dir`, nothing else.
fn file_of(request: &str, dir: &Path) -> Option<PathBuf> {
    let path = request.strip_prefix("GET /")?.split(' ').next()?;
    let plain = path.split('/').all(|name| {
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            && !name.starts_with('.')
    });
    plain.then(|| dir.join(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn serves_plain_names_only() {
        let dir = Path::new("/srv");
        assert_eq!(
            file_of("GET /SHA256SUMS HTTP/1.1\r\n", dir),
            Some(dir.join("SHA256SUMS"))
        );
        for bad in [
            "GET /../x HTTP/1.1",
            "GET / HTTP/1.1",
            "GET /a//b HTTP/1.1",
            "GET /a/../b HTTP/1.1",
            "PUT /x HTTP/1.1",
        ] {
            assert_eq!(file_of(bad, dir), None, "{bad}");
        }
    }

    #[test]
    fn answers_with_the_part_asked_for() {
        assert_eq!(range_of("Range: bytes=2-4\r\n", 7), Some((2, 3)));
        assert_eq!(range_of("range: bytes=5-\r\n", 7), Some((5, 2)));
        assert_eq!(range_of("Range: bytes=9-\r\n", 7), Some((9, 0)));
        assert_eq!(range_of("Host: x\r\n", 7), None);
        let dir = std::env::temp_dir().join(format!("bz-serve-part-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("file"), "content").unwrap();
        let ask = |server: &Server| {
            let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
            stream
                .write_all(b"GET /file HTTP/1.1\r\nRange: bytes=2-4\r\n\r\n")
                .unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).unwrap();
            reply
        };
        let server = Server::start(&dir).unwrap();
        let reply = ask(&server);
        assert!(
            reply.starts_with("HTTP/1.1 206 ") && reply.contains("bytes 2-4/7"),
            "{reply}"
        );
        assert!(reply.ends_with("\r\n\r\nnte"), "{reply}");
        assert_eq!(server.sent(), 3);
        let whole = ask(&Server::answering(&dir, Way::WholeFiles).unwrap());
        assert!(whole.ends_with("\r\n\r\ncontent"), "{whole}");
        let cut = Server::answering(&dir, Way::CutOnce(1)).unwrap();
        assert!(ask(&cut).ends_with("\r\n\r\nn"));
        assert!(ask(&cut).ends_with("\r\n\r\nnte"));
        // Asked for from its start again, not from where it was cut.
        let cut = cut.cut().unwrap();
        assert!(cut.file == "file" && cut.at == 3 && !cut.resumed, "{cut:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn answers_a_request() {
        let dir = std::env::temp_dir().join(format!("bz-serve-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("file"), "content").unwrap();
        let server = Server::start(&dir).unwrap();
        let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        stream
            .write_all(b"GET /file HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 200 OK\r\n"), "{reply}");
        assert!(reply.ends_with("\r\n\r\ncontent"), "{reply}");
        drop(server);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

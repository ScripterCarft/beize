//! `beize-update-fetch` – fetches a release for beize-updated (ADR 0020).
//! One process per request (beize-update-fetch.socket, Accept=yes), as a
//! user without privileges (DynamicUser): it can reach the network and write
//! its cache, nothing else.
//!
//! - `List` source, than → version: the list and its signature, checked with
//!   the update key; if it is newer than `than`, the files' block lists too,
//!   as far as the source has them. What the cache holds of another version
//!   goes.
//! - `Get` source, name, ranges, fresh: ranges of a file of that list – or
//!   all of it, with no range named – into `blocks::part_name`. What is there
//!   of them already stays, unless `fresh`: a download cut short goes on. It
//!   tells its progress.
//! - `Clear`: empties the cache.
//!
//! A source is a directory (a USB stick, a share) or an http(s):// URL.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use beize_service::http::{self, Miss};
use beize_update::blocks::{self, Range};
use beize_update::list::{List, MAX_LIST, MAX_SIGNATURE, valid_version};
use beize_update::{
    CACHE, Caller, FETCH_INTERFACE, LIST, Refused, SIGNATURE, check_list, error, read_limited,
    running_variant, version_reply,
};
use beize_varlink::json::Object;

/// How much arrives between two tellings of the progress.
const STEP: u64 = 1024 * 1024;
/// So many pieces of a file come at once, as browsers do it: each takes
/// 0.1 s to GitHub and back, however small, and an update is up to 256 of them
/// (0.5.162: 33 s for 50 MB, one after the other).
const AT_ONCE: usize = 6;
/// The largest piece: each is held in memory until those before it are
/// written.
const PIECE: u64 = 1024 * 1024;
/// A piece whose connection does not come about is asked for again after each of these:
/// an update takes up to 256 connections, and one refused for a moment ended all of it.
const AGAIN: [Duration; 2] = [Duration::from_millis(300), Duration::from_secs(2)];

fn main() -> ExitCode {
    beize_update::serve(FETCH_INTERFACE, |method, params, caller| match method {
        "List" => list(params),
        "Get" => get(params, caller).map(|()| String::new()),
        "Clear" => clear(|_| false).map(|()| String::new()),
        _ => Err(Refused::failed(format!("no method {method:?}"))),
    })
}

/// What servers hear of who asks.
const AGENT: &std::ffi::CStr = c"beize-update";

/// Where a release comes from.
enum Source {
    Directory(String),
    Url(String, http::Client),
}

impl Source {
    fn parse(text: &str) -> Result<Self, Refused> {
        if text.starts_with("https://") || text.starts_with("http://") {
            let base = text.trim_end_matches('/').to_owned();
            Ok(Self::Url(base, http::Client::new(AGENT)?))
        } else if text.starts_with('/') {
            Ok(Self::Directory(text.to_owned()))
        } else {
            Err(Refused::failed(format!(
                "{text:?} is neither a directory nor an http(s):// URL"
            )))
        }
    }

    /// Reads `name` from byte `start` on into `out`: `len` bytes, or to its
    /// end, which may be `max` bytes away at most.
    fn read(
        &mut self,
        name: &str,
        start: u64,
        len: Option<u64>,
        max: u64,
        out: &mut dyn Write,
    ) -> Result<(), Miss> {
        let mut out = Counted { out, bytes: 0 };
        match self {
            Self::Directory(dir) => {
                let path = Path::new(dir).join(name);
                let failed = |e| Refused::failed(format!("{}: {e}", path.display()));
                let mut file = match File::open(&path) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Miss::Absent),
                    file => file.map_err(failed)?,
                };
                file.seek(SeekFrom::Start(start)).map_err(failed)?;
                // One more than allowed shows that it is larger; a range ends
                // where it ends.
                let take = len.unwrap_or(max.saturating_add(1));
                std::io::copy(&mut file.take(take), &mut out).map_err(failed)?;
            }
            Self::Url(base, client) => {
                client.get(&format!("{base}/{name}"), start, len, max, &mut out)?;
            }
        }
        let came = out.bytes;
        match len {
            Some(len) if came < len => Err(Refused::failed(format!("{name} ended early")).into()),
            None if came > max => {
                Err(Refused(error::UNTRUSTED, format!("{name} is larger than allowed")).into())
            }
            _ => Ok(()),
        }
    }

    fn small(&mut self, name: &str, max: u64) -> Result<Vec<u8>, Miss> {
        let mut data = Vec::new();
        self.read(name, 0, None, max, &mut data)?;
        Ok(data)
    }
}

struct Counted<'a> {
    out: &'a mut dyn Write,
    bytes: u64,
}

impl Write for Counted<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let written = self.out.write(data)?;
        self.bytes += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

fn cache(name: &str) -> std::path::PathBuf {
    Path::new(CACHE).join(name)
}

fn source(params: Object) -> Result<Source, Refused> {
    Source::parse(params.str("source").unwrap_or(""))
}

fn list(params: Object) -> Result<String, Refused> {
    let mut source = source(params)?;
    let than = params.str("than").unwrap_or("");
    if !valid_version(than) {
        return Err(Refused::failed("no version to compare with"));
    }
    let mut needed = |name: &str, max: u64| {
        source.small(name, max).map_err(|miss| match miss {
            // A place without a release has no update; that is no fault.
            Miss::Absent => Refused(error::NO_UPDATE, format!("the source has no {name}")),
            Miss::NoRanges => Refused::failed("the server sent a part of the file"),
            Miss::Refused(refused) => refused,
        })
    };
    let list = needed(LIST, MAX_LIST)?;
    let signature = needed(SIGNATURE, MAX_SIGNATURE)?;
    let release = check_list(&list, &signature, than)?;
    let write = |name: &str, data: &[u8]| {
        fs::write(cache(name), data).map_err(|e| Refused::failed(format!("{name}: {e}")))
    };
    // What came of these files before a download was cut short stays.
    clear(|name| release.entries.iter().any(|e| name.starts_with(&e.name)))?;
    write(LIST, &list)?;
    write(SIGNATURE, &signature)?;
    for entry in &release.entries {
        let name = format!("{}{}", entry.name, blocks::SUFFIX);
        match source.small(&name, blocks::max_size(entry.kind.max_size())) {
            Ok(blocks) => write(&name, &blocks)?,
            // Without its block list all of a file is fetched.
            Err(miss) => {
                eprintln!("no {name}: {miss:?}");
                let _ = fs::remove_file(cache(&name));
                if let Miss::Refused(
                    refused @ Refused(error::UNREACHABLE | error::SERVER_FAULT, _),
                ) = miss
                {
                    return Err(refused);
                }
            }
        }
    }
    Ok(version_reply(&release.version))
}

fn get(params: Object, caller: &Caller) -> Result<(), Refused> {
    let mut source = source(params)?;
    let name = params.str("name").unwrap_or("");
    // Only a file of the list this service checked itself.
    let list = File::open(cache(LIST))
        .map_err(|e| Refused::failed(format!("{LIST}: {e}")))
        .and_then(|file| read_limited(file, MAX_LIST, LIST).map_err(Refused::failed))?;
    let list = String::from_utf8_lossy(&list);
    let release = running_variant()
        .and_then(|variant| List::parse(&list, &variant))
        .map_err(Refused::failed)?;
    let max = release
        .entries
        .iter()
        .find(|e| e.name == name)
        .map(|e| e.kind.max_size())
        .ok_or_else(|| Refused::failed(format!("{name:?} is not in the list")))?;
    let ranges =
        blocks::from_text(params.str("ranges").unwrap_or(""), max).map_err(Refused::failed)?;
    let part = cache(&blocks::part_name(name, &ranges));
    if params.bool("fresh") == Some(true) {
        let _ = fs::remove_file(&part);
    }
    fetch(&mut source, name, &ranges, max, &part, &mut |bytes| {
        caller.progress(bytes)
    })
}

/// Fetches what `part` does not have yet. `tell` gets how much is there and
/// says whether anyone still wants it.
fn fetch(
    source: &mut Source,
    name: &str,
    ranges: &[Range],
    max: u64,
    part: &Path,
    tell: &mut dyn FnMut(u64) -> bool,
) -> Result<(), Refused> {
    let failed = |e: std::io::Error| Refused::failed(format!("{}: {e}", part.display()));
    let mut file = File::options()
        .create(true)
        .append(true)
        .open(part)
        .map_err(failed)?;
    let mut have = file.metadata().map_err(failed)?.len();
    // More than asked for is not of this request.
    let all: u64 = ranges.iter().map(|r| r.len).sum();
    if !ranges.is_empty() && have > all || have > max {
        file.set_len(0).map_err(failed)?;
        have = 0;
    }
    if have > 0 {
        eprintln!("{name}: going on after {have} bytes");
    }
    let refused = |miss: Miss| match miss {
        Miss::Absent => Refused::failed(format!("the source has no {name}")),
        Miss::NoRanges => Refused(error::NO_RANGES, format!("{name}: whole files only")),
        Miss::Refused(refused) => refused,
    };
    if ranges.is_empty() {
        let mut out = Telling::new(&mut file, have, tell);
        let more = source.read(name, have, None, max - have, &mut out);
        return match more {
            // From the start, as the server has no other way.
            Err(Miss::NoRanges) if have > 0 => {
                file.set_len(0).map_err(failed)?;
                let mut out = Telling::new(&mut file, 0, tell);
                source.read(name, 0, None, max, &mut out).map_err(refused)
            }
            more => more.map_err(refused),
        };
    }
    let mut out = Telling::new(&mut file, have, tell);
    let pieces = pieces(ranges, have);
    let Source::Url(base, client) = source else {
        for piece in pieces {
            source
                .read(name, piece.start, Some(piece.len), piece.len, &mut out)
                .map_err(refused)?;
        }
        return Ok(());
    };
    at_once(&format!("{base}/{name}"), client, &pieces, &mut out).map_err(refused)
}

/// What is missing of `ranges` after their first `have` bytes, in order, no
/// piece longer than `PIECE`.
fn pieces(ranges: &[Range], have: u64) -> Vec<Range> {
    let mut skip = have;
    let mut pieces = Vec::new();
    for range in ranges {
        let there = skip.min(range.len);
        skip -= there;
        let (mut start, end) = (range.start + there, range.start + range.len);
        while start < end {
            let len = PIECE.min(end - start);
            pieces.push(Range { start, len });
            start += len;
        }
    }
    pieces
}

/// A piece on its way: what came of it, and nothing more once nobody wants it.
struct Piece<'a> {
    data: Vec<u8>,
    ended: &'a AtomicBool,
}

impl Write for Piece<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.ended.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("nobody wants it any more"));
        }
        self.data.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What came of `piece`, and how that ended. Only one of which nothing came is asked for
/// again: one cut short ends the download, which goes on from there the next time.
fn piece_of<'a>(
    url: &str,
    client: &mut http::Client,
    piece: &Range,
    ended: &'a AtomicBool,
) -> (Piece<'a>, Result<(), Miss>) {
    let mut waits = AGAIN.iter();
    loop {
        let data = Vec::new();
        let mut came = Piece { data, ended };
        let done = client.get(url, piece.start, Some(piece.len), piece.len, &mut came);
        let refused = matches!(&done, Err(Miss::Refused(Refused(error::UNREACHABLE, _))));
        if !refused || !came.data.is_empty() || ended.load(Ordering::Relaxed) {
            return (came, done);
        }
        let Some(wait) = waits.next() else {
            return (came, done);
        };
        if let Err(Miss::Refused(Refused(_, why))) = &done {
            eprintln!("once more: {why}");
        }
        std::thread::sleep(*wait);
    }
}

/// Fetches `pieces` of `url`, `AT_ONCE` at a time, and writes them in their
/// order: `out` holds what was asked for from its start on without a gap, so
/// that a download cut short goes on. Each of the connections has every
/// `AT_ONCE`th piece and waits with it until those before are written.
fn at_once(
    url: &str,
    client: &mut http::Client,
    pieces: &[Range],
    out: &mut dyn Write,
) -> Result<(), Miss> {
    let Some((first, rest)) = pieces.split_first() else {
        return Ok(());
    };
    // Alone: it shows the others the way, and whether there are ranges.
    let mut out = Counted { out, bytes: 0 };
    client.get(url, first.start, Some(first.len), first.len, &mut out)?;
    let early = || Miss::from(Refused::failed(format!("{url} ended early")));
    if out.bytes < first.len {
        return Err(early());
    }
    let mut clients = Vec::new();
    for _ in 0..AT_ONCE.min(rest.len()) {
        let mut one = http::Client::new(AGENT)?;
        one.follow(client);
        clients.push(one);
    }
    let ended = &AtomicBool::new(false);
    std::thread::scope(|scope| {
        let (count, mut come) = (clients.len(), Vec::new());
        for (i, mut client) in clients.into_iter().enumerate() {
            let (sender, receiver) = std::sync::mpsc::sync_channel(0);
            come.push(receiver);
            scope.spawn(move || {
                for piece in rest.iter().skip(i).step_by(count) {
                    let (came, done) = piece_of(url, &mut client, piece, ended);
                    let all = came.data.len() as u64 == piece.len;
                    let done = done.and_then(|()| all.then_some(()).ok_or_else(early));
                    let failed = done.is_err();
                    if sender.send((came.data, done)).is_err() || failed {
                        break;
                    }
                }
            });
        }
        let mut written = Ok(());
        for (i, _) in rest.iter().enumerate() {
            // What came of a piece that failed is kept as well.
            written = match come[i % count].recv() {
                Ok((data, done)) => out
                    .write_all(&data)
                    .map_err(|e| Refused::failed(e.to_string()).into())
                    .and(done),
                Err(_) => Err(Refused::failed("a connection ended without a word").into()),
            };
            if written.is_err() {
                break;
            }
        }
        ended.store(true, Ordering::Relaxed);
        written
    })
}

/// The part as it grows, telling how far it is.
struct Telling<'a> {
    file: &'a mut File,
    have: u64,
    told: u64,
    tell: &'a mut dyn FnMut(u64) -> bool,
}

impl<'a> Telling<'a> {
    fn new(file: &'a mut File, have: u64, tell: &'a mut dyn FnMut(u64) -> bool) -> Self {
        Telling {
            file,
            have,
            told: have,
            tell,
        }
    }
}

impl Write for Telling<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let written = self.file.write(data)?;
        self.have += written as u64;
        if self.have - self.told >= STEP {
            self.told = self.have;
            if !(self.tell)(self.have) {
                return Err(std::io::Error::other("nobody waits for it any more"));
            }
        }
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Empties the cache but for the names to `keep`.
fn clear(keep: impl Fn(&str) -> bool) -> Result<(), Refused> {
    let entries = fs::read_dir(CACHE).map_err(|e| Refused::failed(format!("{CACHE}: {e}")))?;
    for entry in entries {
        let entry = entry.map_err(|e| Refused::failed(e.to_string()))?;
        if entry.file_name().to_str().is_some_and(&keep) {
            continue;
        }
        let path = entry.path();
        // Of a directory too: nothing in here may stay for good.
        let gone = match entry.file_type() {
            Ok(kind) if kind.is_dir() => fs::remove_dir_all(&path),
            _ => fs::remove_file(&path),
        };
        gone.map_err(|e| Refused::failed(format!("{}: {e}", path.display())))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    #[test]
    fn takes_directories_and_http_urls_only() {
        assert!(matches!(
            Source::parse("/run/media/stick/"),
            Ok(Source::Directory(_))
        ));
        assert!(
            matches!(Source::parse("https://example.org/beize/"), Ok(Source::Url(u, _)) if u == "https://example.org/beize")
        );
        for bad in ["ftp://x/", "file:///x", "relative/dir", ""] {
            assert!(Source::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_directory_source_keeps_the_limit() {
        let dir = std::env::temp_dir().join(format!("beize-fetch-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("big"), vec![0u8; 100]).unwrap();
        let mut source = Source::Directory(dir.display().to_string());
        assert!(source.small("big", 99).is_err());
        assert_eq!(source.small("big", 100).unwrap().len(), 100);
        assert!(matches!(source.small("none", 100), Err(Miss::Absent)));
        let mut out = Vec::new();
        source.read("big", 90, Some(5), 5, &mut out).unwrap();
        assert_eq!(out.len(), 5, "a range ends where it ends");
        assert!(source.read("big", 90, Some(11), 11, &mut out).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A server of one file. `ranges`: whether it knows them; `moved`: how
    /// often its redirect's target answers before it is refused.
    fn server(
        file: Vec<u8>,
        ranges: bool,
        moved: usize,
    ) -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (told, asked) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut left = moved;
            for stream in listener.incoming() {
                let mut reader = BufReader::new(stream.unwrap());
                let (mut line, mut range, mut path) = (String::new(), None, String::new());
                while reader.read_line(&mut line).unwrap() > 2 {
                    if let Some(rest) = line.strip_prefix("GET ") {
                        path = rest.split(' ').next().unwrap().to_owned();
                    }
                    if let Some(rest) = line.strip_prefix("Range: bytes=") {
                        let (a, b) = rest.trim().split_once('-').unwrap();
                        range = Some((a.parse().unwrap(), b.parse().unwrap_or(file.len() - 1)));
                    }
                    line.clear();
                }
                let mut stream = reader.into_inner();
                let _ = told.send(path.clone());
                let head = |status: &str, len: usize| {
                    format!("HTTP/1.1 {status}\r\nContent-Length: {len}\r\nConnection: close\r\n")
                };
                let mut answer = |status: &str, body: &[u8]| {
                    write!(stream, "{}\r\n", head(status, body.len())).unwrap();
                    let _ = stream.write_all(body);
                };
                match (path.as_str(), range) {
                    ("/file", _) => {
                        left = moved;
                        write!(
                            stream,
                            "{}Location: /there?key\r\n\r\n",
                            head("302 Found", 0)
                        )
                        .unwrap();
                    }
                    ("/there?key", _) if left == 0 => answer("403 Forbidden", b""),
                    ("/there?key", Some((a, _))) if ranges && a >= file.len() => {
                        answer("416 Range Not Satisfiable", b"");
                    }
                    ("/there?key", Some((a, b))) if ranges => {
                        left -= 1;
                        answer("206 Partial Content", &file[a..=b]);
                    }
                    ("/there?key", _) => {
                        left -= 1;
                        answer("200 OK", &file);
                    }
                    _ => answer("404 Not Found", b""),
                }
            }
        });
        (base, asked)
    }

    fn part(name: &str, has: &[u8]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("beize-part-{name}-{}", std::process::id()));
        fs::write(&path, has).unwrap();
        path
    }

    const RANGES: [Range; 3] = [
        Range { start: 10, len: 20 },
        Range {
            start: 100,
            len: 50,
        },
        Range {
            start: 900,
            len: 100,
        },
    ];

    fn file() -> Vec<u8> {
        (0..1000u32).map(|i| (i % 251) as u8).collect()
    }

    fn wanted() -> Vec<u8> {
        let file = file();
        [&file[10..30], &file[100..150], &file[900..]].concat()
    }

    #[test]
    fn ranges_go_on_where_they_were_cut_short() {
        // Its redirect is refused after two: asked for again.
        let (base, asked) = server(file(), true, 2);
        for there in [0, 7, 20, 60, 170] {
            let part = part(&format!("ranges-{there}"), &wanted()[..there]);
            let mut source = Source::parse(&base).unwrap();
            fetch(&mut source, "file", &RANGES, 1000, &part, &mut |_| true).unwrap();
            assert_eq!(fs::read(&part).unwrap(), wanted(), "after {there}");
            fs::remove_file(&part).unwrap();
        }
        let asked: Vec<_> = asked.try_iter().collect();
        let first = [
            "/file",
            "/there?key",
            "/there?key",
            "/there?key",
            "/file",
            "/there?key",
        ];
        assert_eq!(
            asked[..6],
            first,
            "the redirect is asked for only when it must be"
        );
    }

    /// A server that answers a connection's requests one by one and different
    /// connections at once, the later of a file's pieces sooner; from
    /// `breaks` on it hangs up in the middle. How many it answered at once.
    fn many(file: Vec<u8>, breaks: usize) -> (String, std::sync::Arc<[AtomicUsize; 2]>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let counts = std::sync::Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
        let told = counts.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (file, counts) = (file.clone(), counts.clone());
                std::thread::spawn(move || {
                    let mut stream = BufReader::new(stream.unwrap());
                    let (mut line, mut range) = (String::new(), (0, 0));
                    while stream.read_line(&mut line).unwrap_or(0) > 0 {
                        if let Some(rest) = line.strip_prefix("Range: bytes=") {
                            let (a, b) = rest.trim().split_once('-').unwrap();
                            range = (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap());
                        }
                        if line == "\r\n" {
                            let now = counts[0].fetch_add(1, Ordering::SeqCst) + 1;
                            counts[1].fetch_max(now, Ordering::SeqCst);
                            let body = &file[range.0..=range.1];
                            let late = 30 - 30 * range.0 / file.len();
                            std::thread::sleep(std::time::Duration::from_millis(late as u64));
                            counts[0].fetch_sub(1, Ordering::SeqCst);
                            let head = format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\n\r\n",
                                body.len()
                            );
                            let body = if range.0 >= breaks { &body[..3] } else { body };
                            let _ = stream
                                .get_mut()
                                .write_all(&[head.as_bytes(), body].concat());
                            if range.0 >= breaks {
                                return;
                            }
                        }
                        line.clear();
                    }
                });
            }
        });
        (base, told)
    }

    #[test]
    fn pieces_come_at_once_and_lie_in_their_order() {
        let file: Vec<u8> = (0..60_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let ranges: Vec<Range> = (0..50)
            .map(|i| Range {
                start: i * 1200,
                len: 100 + i,
            })
            .collect();
        let wanted: Vec<u8> = ranges
            .iter()
            .flat_map(|r| &file[r.start as usize..][..r.len as usize])
            .copied()
            .collect();
        let part = part("at-once", b"");
        // Hung up on in the middle, it keeps what lies there without a gap.
        let (base, _) = many(file.clone(), 30 * 1200);
        let mut source = Source::parse(&base).unwrap();
        assert!(fetch(&mut source, "file", &ranges, 9000, &part, &mut |_| true).is_err());
        let there = fs::read(&part).unwrap();
        let before: u64 = ranges[..30].iter().map(|r| r.len).sum();
        assert_eq!(there.len() as u64, before + 3);
        assert_eq!(there, wanted[..there.len()]);
        // And goes on there.
        let (base, counts) = many(file, usize::MAX);
        let mut source = Source::parse(&base).unwrap();
        fetch(&mut source, "file", &ranges, 9000, &part, &mut |_| true).unwrap();
        assert_eq!(fs::read(&part).unwrap(), wanted);
        let most = counts[1].load(Ordering::SeqCst);
        assert!((2..=AT_ONCE).contains(&most), "{most} at once");
        // Nobody wants it any more: it ends instead of fetching on.
        struct Unwanted;
        impl Write for Unwanted {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("unwanted"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut client = http::Client::new(AGENT).unwrap();
        let url = format!("{base}/file");
        assert!(at_once(&url, &mut client, &ranges, &mut Unwanted).is_err());
        fs::remove_file(&part).unwrap();
    }

    /// Answers each request on a connection of its own, and hangs up on the `bad`
    /// connections from the second on without a word. How many came.
    fn hangs_up(file: Vec<u8>, bad: usize) -> (String, std::sync::Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let count = std::sync::Arc::new(AtomicUsize::new(0));
        let told = count.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let n = count.fetch_add(1, Ordering::SeqCst);
                let (mut line, mut range) = (String::new(), (0, 0));
                while stream.read_line(&mut line).unwrap_or(0) > 2 {
                    if let Some(rest) = line.strip_prefix("Range: bytes=") {
                        let (a, b) = rest.trim().split_once('-').unwrap();
                        range = (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap());
                    }
                    line.clear();
                }
                if (1..=bad).contains(&n) {
                    continue;
                }
                let body = &file[range.0..=range.1];
                let head = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream
                    .get_mut()
                    .write_all(&[head.as_bytes(), body].concat());
            }
        });
        (base, told)
    }

    #[test]
    fn one_connection_that_fails_does_not_end_the_download() {
        let (base, count) = hangs_up(file(), 1);
        let mut source = Source::parse(&base).unwrap();
        let there = part("hangs-up", b"");
        fetch(&mut source, "file", &RANGES, 1000, &there, &mut |_| true).unwrap();
        assert_eq!(fs::read(&there).unwrap(), wanted());
        assert_eq!(count.load(Ordering::SeqCst), RANGES.len() + 1);
        // A server that is gone ends it, and what came before stays.
        fs::write(&there, b"").unwrap();
        let (base, count) = hangs_up(file(), usize::MAX - 1);
        let mut source = Source::parse(&base).unwrap();
        let gone = fetch(&mut source, "file", &RANGES, 1000, &there, &mut |_| true).unwrap_err();
        assert_eq!(gone.0, error::UNREACHABLE);
        assert_eq!(fs::read(&there).unwrap(), wanted()[..20]);
        assert!(count.load(Ordering::SeqCst) <= 1 + 2 * (1 + AGAIN.len()));
        fs::remove_file(&there).unwrap();
    }

    #[test]
    fn a_long_range_comes_in_pieces() {
        let ranges = [
            Range { start: 5, len: 10 },
            Range {
                start: 100,
                len: 2 * PIECE + 7,
            },
        ];
        let is = |have| -> Vec<(u64, u64)> {
            pieces(&ranges, have)
                .iter()
                .map(|p| (p.start, p.len))
                .collect()
        };
        let (second, third) = (100 + PIECE, 100 + 2 * PIECE);
        assert_eq!(is(0), [(5, 10), (100, PIECE), (second, PIECE), (third, 7)]);
        assert_eq!(is(4), [(9, 6), (100, PIECE), (second, PIECE), (third, 7)]);
        assert_eq!(
            is(12),
            [(102, PIECE), (102 + PIECE, PIECE), (102 + 2 * PIECE, 5)]
        );
        assert_eq!(is(17 + 2 * PIECE), []);
    }

    #[test]
    fn a_server_without_ranges_gives_the_whole_file_only() {
        let (base, _asked) = server(file(), false, 9);
        let mut source = Source::parse(&base).unwrap();
        let part = part("no-ranges", b"");
        let refused = fetch(&mut source, "file", &RANGES, 1000, &part, &mut |_| true).unwrap_err();
        assert_eq!(refused.0, error::NO_RANGES);
        assert_eq!(fs::read(&part).unwrap(), b"");
        // Cut short after three bytes, it begins again.
        fs::write(&part, [0, 1, 2]).unwrap();
        fetch(&mut source, "file", &[], 1000, &part, &mut |_| true).unwrap();
        assert_eq!(fs::read(&part).unwrap(), file());
        assert!(fetch(&mut source, "file", &[], 1000, &part, &mut |_| true).is_ok());
        fs::write(&part, b"").unwrap();
        let larger = fetch(&mut source, "file", &[], 999, &part, &mut |_| true).unwrap_err();
        assert_eq!(larger.0, error::UNTRUSTED);
        fs::remove_file(&part).unwrap();
    }

    #[test]
    fn a_whole_file_goes_on_too() {
        let (base, _asked) = server(file(), true, 9);
        let mut source = Source::parse(&base).unwrap();
        for there in [0, 400, 1000] {
            let part = part(&format!("whole-{there}"), &file()[..there]);
            fetch(&mut source, "file", &[], 2000, &part, &mut |_| true).unwrap();
            assert_eq!(fs::read(&part).unwrap(), file(), "after {there}");
            fs::remove_file(&part).unwrap();
        }
        assert!(matches!(source.small("none", 10), Err(Miss::Absent)));
        let mut gone = Source::parse("http://127.0.0.1:1").unwrap();
        let Err(Miss::Refused(Refused(error::UNREACHABLE, why))) = gone.small("x", 10) else {
            panic!("nobody listens there");
        };
        assert!(why.contains("Connection refused"), "{why}");
    }
}

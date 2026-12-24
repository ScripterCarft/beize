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

use beize_update::blocks::{self, Range};
use beize_update::list::{List, MAX_LIST, MAX_SIGNATURE, valid_version};
use beize_update::{
    CACHE, Caller, FETCH_INTERFACE, LIST, Refused, SIGNATURE, check_list, error, read_limited,
    running_variant, version_reply,
};
use beize_varlink::json::Object;

/// How much arrives between two tellings of the progress.
const STEP: u64 = 1024 * 1024;

fn main() -> ExitCode {
    beize_update::serve(FETCH_INTERFACE, |method, params, caller| match method {
        "List" => list(params),
        "Get" => get(params, caller).map(|()| String::new()),
        "Clear" => clear(|_| false).map(|()| String::new()),
        _ => Err(Refused::failed(format!("no method {method:?}"))),
    })
}

/// Where a release comes from.
enum Source {
    Directory(String),
    Url(String, http::Client),
}

/// Why nothing, or not all, came.
#[derive(Debug)]
enum Miss {
    /// The source has no such file.
    Absent,
    /// The server gives whole files only.
    NoRanges,
    Refused(Refused),
}

impl From<Refused> for Miss {
    fn from(refused: Refused) -> Miss {
        Miss::Refused(refused)
    }
}

impl Source {
    fn parse(text: &str) -> Result<Self, Refused> {
        if text.starts_with("https://") || text.starts_with("http://") {
            let base = text.trim_end_matches('/').to_owned();
            Ok(Self::Url(base, http::Client::new()?))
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
    // How much of the ranges before this one is there.
    let mut skip = have;
    for range in ranges {
        let there = skip.min(range.len);
        skip -= there;
        if there < range.len {
            let len = range.len - there;
            source
                .read(name, range.start + there, Some(len), len, &mut out)
                .map_err(refused)?;
        }
    }
    Ok(())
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

/// Downloads with libcurl: HTTP(S) only, redirects only to HTTP(S), TLS
/// checked against the system's trust store (ca-certificates).
mod http {
    use std::ffi::{CStr, CString, c_char, c_int, c_long, c_void};
    use std::io::Write;
    use std::ptr;

    use beize_update::{Refused, error};

    use super::Miss;

    const CURLOPT_WRITEDATA: c_int = 10001;
    const CURLOPT_URL: c_int = 10002;
    const CURLOPT_RANGE: c_int = 10007;
    const CURLOPT_USERAGENT: c_int = 10018;
    const CURLOPT_PROTOCOLS_STR: c_int = 10318;
    const CURLOPT_REDIR_PROTOCOLS_STR: c_int = 10319;
    const CURLOPT_WRITEFUNCTION: c_int = 20011;
    const CURLOPT_LOW_SPEED_LIMIT: c_int = 19;
    const CURLOPT_LOW_SPEED_TIME: c_int = 20;
    const CURLOPT_FAILONERROR: c_int = 45;
    const CURLOPT_FOLLOWLOCATION: c_int = 52;
    const CURLOPT_MAXREDIRS: c_int = 68;
    const CURLOPT_CONNECTTIMEOUT: c_int = 78;
    const CURLOPT_NOSIGNAL: c_int = 99;
    const CURL_GLOBAL_DEFAULT: c_long = 3;
    const CURLINFO_EFFECTIVE_URL: c_int = 0x10_0001;
    const CURLINFO_RESPONSE_CODE: c_int = 0x20_0002;
    /// The server answered with an error (400 and above).
    const CURLE_HTTP_RETURNED_ERROR: c_int = 22;
    /// Its certificate is not its own, or no trust store is there.
    const CURLE_PEER_FAILED_VERIFICATION: c_int = 60;
    const CURLE_SSL_CACERT_BADFILE: c_int = 77;
    /// The write callback refused more data.
    const CURLE_WRITE_ERROR: c_int = 23;

    #[link(name = "curl")]
    unsafe extern "C" {
        fn curl_global_init(flags: c_long) -> c_int;
        fn curl_easy_init() -> *mut c_void;
        fn curl_easy_setopt(handle: *mut c_void, option: c_int, ...) -> c_int;
        fn curl_easy_getinfo(handle: *mut c_void, info: c_int, ...) -> c_int;
        fn curl_easy_perform(handle: *mut c_void) -> c_int;
        fn curl_easy_cleanup(handle: *mut c_void);
        fn curl_easy_strerror(code: c_int) -> *const c_char;
    }

    /// One connection for all of a request's files, kept as long as the
    /// server does.
    pub struct Client {
        handle: *mut c_void,
        /// A file's address and where its redirect led: GitHub's takes 0.4 s,
        /// and a delta is dozens of ranges of one file.
        led: Option<(String, CString)>,
    }

    /// Where the callback writes, and what it may take.
    struct Sink<'a> {
        handle: *mut c_void,
        out: &'a mut dyn Write,
        left: u64,
        /// Only a part is wanted: the whole file would be wrong.
        part: bool,
        failed: Option<Miss>,
    }

    fn status(handle: *mut c_void) -> c_long {
        let mut code: c_long = 0;
        // SAFETY: the handle is alive, and the info is a long.
        unsafe { curl_easy_getinfo(handle, CURLINFO_RESPONSE_CODE, &raw mut code) };
        code
    }

    extern "C" fn write(
        data: *const c_char,
        size: usize,
        count: usize,
        sink: *mut c_void,
    ) -> usize {
        let len = size * count;
        // SAFETY: `sink` is the Sink passed as CURLOPT_WRITEDATA, alive for
        // the whole transfer; `data` holds `len` bytes.
        let (sink, data) = unsafe {
            (
                &mut *sink.cast::<Sink>(),
                std::slice::from_raw_parts(data.cast::<u8>(), len),
            )
        };
        let refused = if sink.part && status(sink.handle) != 206 {
            Miss::NoRanges
        } else if len as u64 > sink.left {
            Refused(error::UNTRUSTED, "larger than allowed".into()).into()
        } else if let Err(e) = sink.out.write_all(data) {
            Refused::failed(e.to_string()).into()
        } else {
            sink.left -= len as u64;
            return len;
        };
        sink.failed = Some(refused);
        // Fewer than came ends the transfer; none came is no transfer to end.
        0
    }

    impl Client {
        pub fn new() -> Result<Client, Refused> {
            // SAFETY: called once, before any thread; the handle is checked
            // for null and cleaned up once.
            let handle = unsafe {
                if curl_global_init(CURL_GLOBAL_DEFAULT) != 0 {
                    ptr::null_mut()
                } else {
                    curl_easy_init()
                }
            };
            if handle.is_null() {
                return Err(Refused::failed("libcurl did not start"));
            }
            let client = Client { handle, led: None };
            let options: [(c_int, c_long); 7] = [
                (CURLOPT_NOSIGNAL, 1),
                (CURLOPT_FAILONERROR, 1),
                (CURLOPT_FOLLOWLOCATION, 1),
                (CURLOPT_MAXREDIRS, 5),
                (CURLOPT_CONNECTTIMEOUT, 30),
                // Give up when less than 1 KiB/s arrives for a minute.
                (CURLOPT_LOW_SPEED_LIMIT, 1024),
                (CURLOPT_LOW_SPEED_TIME, 60),
            ];
            let texts = [
                (CURLOPT_PROTOCOLS_STR, c"http,https"),
                (CURLOPT_REDIR_PROTOCOLS_STR, c"http,https"),
                (CURLOPT_USERAGENT, c"beize-update"),
            ];
            // SAFETY: the handle is alive; libcurl copies the strings; the
            // values have the types it documents (long, char *, callback).
            let ok = unsafe {
                options
                    .iter()
                    .all(|&(option, value)| curl_easy_setopt(handle, option, value) == 0)
                    && texts.iter().all(|&(option, value)| {
                        curl_easy_setopt(handle, option, value.as_ptr()) == 0
                    })
                    && curl_easy_setopt(
                        handle,
                        CURLOPT_WRITEFUNCTION,
                        write as extern "C" fn(*const c_char, usize, usize, *mut c_void) -> usize,
                    ) == 0
            };
            if ok {
                Ok(client)
            } else {
                Err(Refused::failed("libcurl refused an option"))
            }
        }

        /// Reads `url` from byte `start` on, `len` bytes or to its end; more
        /// than `max` is an error.
        pub fn get(
            &mut self,
            url: &str,
            start: u64,
            len: Option<u64>,
            max: u64,
            out: &mut dyn Write,
        ) -> Result<(), Miss> {
            // Where the redirect led is good for a while; then the server
            // refuses it, and the way there is asked for again.
            if let Some((from, to)) = &self.led
                && from == url
            {
                let to = to.clone();
                match self.transfer(&to, start, len, max, out) {
                    Err((Miss::Absent | Miss::Refused(_), 400..)) => self.led = None,
                    done => return done.map_err(|(miss, _)| miss),
                }
            }
            let address =
                CString::new(url).map_err(|_| Refused::failed("a NUL byte in the URL"))?;
            self.transfer(&address, start, len, max, out)
                .map_err(|(miss, _)| miss)?;
            let mut led: *const c_char = ptr::null();
            // SAFETY: the handle is alive; the string is libcurl's until the
            // next transfer, and copied here.
            unsafe {
                curl_easy_getinfo(self.handle, CURLINFO_EFFECTIVE_URL, &raw mut led);
                if !led.is_null() {
                    self.led = Some((url.to_owned(), CStr::from_ptr(led).to_owned()));
                }
            }
            Ok(())
        }

        /// One transfer; if it fails, with the server's answer, 0 for none.
        fn transfer(
            &mut self,
            address: &CStr,
            start: u64,
            len: Option<u64>,
            max: u64,
            out: &mut dyn Write,
        ) -> Result<(), (Miss, c_long)> {
            let part = start > 0 || len.is_some();
            let range = match len {
                Some(len) => format!("{start}-{}", start + len - 1),
                None => format!("{start}-"),
            };
            let range = CString::new(range).unwrap_or_default();
            let mut sink = Sink {
                handle: self.handle,
                out,
                left: max,
                part,
                failed: None,
            };
            // SAFETY: the handle is alive; address, range and sink outlive
            // the transfer, and no other one reads them.
            let code = unsafe {
                let range = if part { range.as_ptr() } else { ptr::null() };
                if curl_easy_setopt(self.handle, CURLOPT_URL, address.as_ptr()) != 0
                    || curl_easy_setopt(self.handle, CURLOPT_RANGE, range) != 0
                    || curl_easy_setopt(
                        self.handle,
                        CURLOPT_WRITEDATA,
                        (&raw mut sink).cast::<c_void>(),
                    ) != 0
                {
                    return Err((Refused::failed("libcurl refused an option").into(), 0));
                }
                curl_easy_perform(self.handle)
            };
            if code == 0 {
                return Ok(());
            }
            let status = status(self.handle);
            if let (CURLE_WRITE_ERROR, Some(miss)) = (code, sink.failed) {
                return Err((miss, 0));
            }
            let address = address.to_string_lossy();
            // Without the query: GitHub's carries a key for the file.
            let address = address.split('?').next().unwrap_or_default();
            let miss = match (code, status) {
                (CURLE_HTTP_RETURNED_ERROR, 404 | 410) => Miss::Absent,
                // Nothing after what is there already: it was all of it.
                (CURLE_HTTP_RETURNED_ERROR, 416) if len.is_none() => return Ok(()),
                (CURLE_HTTP_RETURNED_ERROR, _) => Refused(
                    error::SERVER_FAULT,
                    format!("{address}: the server says {status}"),
                )
                .into(),
                _ => {
                    // SAFETY: libcurl returns a static string for every code.
                    let text = unsafe { CStr::from_ptr(curl_easy_strerror(code)) };
                    let text = text.to_string_lossy();
                    let kind = match code {
                        CURLE_PEER_FAILED_VERIFICATION | CURLE_SSL_CACERT_BADFILE => {
                            error::SERVER_FAULT
                        }
                        _ => error::UNREACHABLE,
                    };
                    Refused(kind, format!("{address}: {text}")).into()
                }
            };
            Err((miss, status))
        }
    }

    impl Drop for Client {
        fn drop(&mut self) {
            // SAFETY: made by `curl_easy_init`, cleaned up only here.
            unsafe { curl_easy_cleanup(self.handle) };
        }
    }
}

#[cfg(test)]
mod tests {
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
        assert!(matches!(
            gone.small("x", 10),
            Err(Miss::Refused(Refused(error::UNREACHABLE, _)))
        ));
    }
}

//! Downloads with libcurl: HTTP(S) only, redirects only to HTTP(S), TLS
//! checked against the system's trust store (ca-certificates).

use std::ffi::{CStr, CString, c_char, c_int, c_long, c_void};
use std::io::Write;
use std::ptr;

use beize_varlink::client::{Refused, error};

/// Why nothing, or not all, came.
#[derive(Debug)]
pub enum Miss {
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
const CURLINFO_OS_ERRNO: c_int = 0x20_0000 + 25;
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

// SAFETY: libcurl lets a handle go from thread to thread, as long as one at a
// time uses it (libcurl-thread(3)); a transfer needs `&mut`, and no reference
// to the handle is ever given out.
unsafe impl Send for Client {}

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

extern "C" fn write(data: *const c_char, size: usize, count: usize, sink: *mut c_void) -> usize {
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
    /// `agent` is what servers hear of who asks.
    pub fn new(agent: &CStr) -> Result<Client, Refused> {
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
            (CURLOPT_USERAGENT, agent),
        ];
        // SAFETY: the handle is alive; libcurl copies the strings; the
        // values have the types it documents (long, char *, callback).
        let ok = unsafe {
            options
                .iter()
                .all(|&(option, value)| curl_easy_setopt(handle, option, value) == 0)
                && texts
                    .iter()
                    .all(|&(option, value)| curl_easy_setopt(handle, option, value.as_ptr()) == 0)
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

    /// Starts where `other`'s redirects led, instead of asking the way again.
    pub fn follow(&mut self, other: &Client) {
        self.led.clone_from(&other.led);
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
        let address = CString::new(url).map_err(|_| Refused::failed("a NUL byte in the URL"))?;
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
                // libcurl's text is the same for every way a connection fails.
                let why = match os_errno(self.handle) {
                    0 => String::new(),
                    errno => format!(" ({})", std::io::Error::from_raw_os_error(errno)),
                };
                Refused(kind, format!("{address}: {text}{why}")).into()
            }
        };
        Err((miss, status))
    }
}

/// Why the system refused the last transfer's connection, 0 if it did not.
fn os_errno(handle: *mut c_void) -> c_int {
    let mut errno: c_long = 0;
    // SAFETY: the handle is alive, and libcurl writes one long.
    unsafe { curl_easy_getinfo(handle, CURLINFO_OS_ERRNO, &raw mut errno) };
    c_int::try_from(errno).unwrap_or(0)
}

impl Drop for Client {
    fn drop(&mut self) {
        // SAFETY: made by `curl_easy_init`, cleaned up only here.
        unsafe { curl_easy_cleanup(self.handle) };
    }
}

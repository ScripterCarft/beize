//! D-Bus over sd-bus for the desktop: messages as values (`Value`), read
//! and written in one place for every caller – logind, polkit, the user's
//! service manager, and the shell's BlueZ, iwd and MPRIS (ADR 0035 §5) –
//! and a connection (`Bus`) that hangs on the shell's event loop: its fd
//! is watched with the compositor's, nothing blocks on a slow service.
//!
//! As GLib's GVariant and Qt's QDBusArgument do for GNOME Shell and KDE: a
//! message is read whole into a tree of values, by the types it says it
//! has (`sd_bus_message_peek_type`), so a caller picks fields by name
//! instead of walking containers. Arrays keep their element type, so an
//! empty one is written with the right signature.
//!
//! Three things arrive (`Event`): the replies to calls made with
//! `call_async`, by the cookie it gave; the signals asked for with
//! `match_signal`; the calls to objects exported with `export` – an agent
//! the services ask (polkit's, BlueZ', iwd's). Each such call is answered
//! once (`Incoming::reply`), or with an error when dropped unanswered, so
//! the service never waits for its timeout.

use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fmt;
use std::os::fd::{BorrowedFd, OwnedFd, RawFd};
use std::ptr;
use std::time::Duration;

use super::{BusError, MessageHandler, c, errno, failure};

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_bus_open_system(ret: *mut *mut c_void) -> c_int;
    fn sd_bus_open_user(ret: *mut *mut c_void) -> c_int;
    fn sd_bus_flush_close_unref(bus: *mut c_void) -> *mut c_void;
    fn sd_bus_get_fd(bus: *mut c_void) -> c_int;
    fn sd_bus_get_events(bus: *mut c_void) -> c_int;
    fn sd_bus_get_timeout(bus: *mut c_void, ret: *mut u64) -> c_int;
    fn sd_bus_process(bus: *mut c_void, r: *mut *mut c_void) -> c_int;
    fn sd_bus_flush(bus: *mut c_void) -> c_int;
    fn sd_bus_wait(bus: *mut c_void, timeout_usec: u64) -> c_int;
    fn sd_bus_get_unique_name(bus: *mut c_void, unique: *mut *const c_char) -> c_int;
    fn sd_bus_add_object(
        bus: *mut c_void,
        slot: *mut *mut c_void,
        path: *const c_char,
        callback: MessageHandler,
        userdata: *mut c_void,
    ) -> c_int;
    fn sd_bus_add_match_async(
        bus: *mut c_void,
        slot: *mut *mut c_void,
        rule: *const c_char,
        callback: MessageHandler,
        install_callback: Option<MessageHandler>,
        userdata: *mut c_void,
    ) -> c_int;
    fn sd_bus_slot_unref(slot: *mut c_void) -> *mut c_void;
    fn sd_bus_match_signal(
        bus: *mut c_void,
        slot: *mut *mut c_void,
        sender: *const c_char,
        path: *const c_char,
        interface: *const c_char,
        member: *const c_char,
        callback: MessageHandler,
        userdata: *mut c_void,
    ) -> c_int;
    fn sd_bus_call(
        bus: *mut c_void,
        m: *mut c_void,
        usec: u64,
        error: *mut BusError,
        reply: *mut *mut c_void,
    ) -> c_int;
    fn sd_bus_call_async(
        bus: *mut c_void,
        slot: *mut *mut c_void,
        m: *mut c_void,
        callback: MessageHandler,
        userdata: *mut c_void,
        usec: u64,
    ) -> c_int;
    fn sd_bus_send(bus: *mut c_void, m: *mut c_void, cookie: *mut u64) -> c_int;

    fn sd_bus_message_new_method_call(
        bus: *mut c_void,
        ret: *mut *mut c_void,
        destination: *const c_char,
        path: *const c_char,
        interface: *const c_char,
        member: *const c_char,
    ) -> c_int;
    fn sd_bus_message_new_signal(
        bus: *mut c_void,
        ret: *mut *mut c_void,
        path: *const c_char,
        interface: *const c_char,
        member: *const c_char,
    ) -> c_int;
    fn sd_bus_message_new_method_return(call: *mut c_void, ret: *mut *mut c_void) -> c_int;
    fn sd_bus_message_sensitive(m: *mut c_void) -> c_int;
    fn sd_bus_message_new_method_error(
        call: *mut c_void,
        ret: *mut *mut c_void,
        e: *const BusError,
    ) -> c_int;
    fn sd_bus_message_ref(m: *mut c_void) -> *mut c_void;
    fn sd_bus_message_unref(m: *mut c_void) -> *mut c_void;
    fn sd_bus_message_get_cookie(m: *mut c_void, cookie: *mut u64) -> c_int;
    fn sd_bus_message_get_reply_cookie(m: *mut c_void, cookie: *mut u64) -> c_int;
    fn sd_bus_message_get_error(m: *mut c_void) -> *const BusError;
    fn sd_bus_message_get_path(m: *mut c_void) -> *const c_char;
    fn sd_bus_message_get_interface(m: *mut c_void) -> *const c_char;
    fn sd_bus_message_get_member(m: *mut c_void) -> *const c_char;
    fn sd_bus_message_get_sender(m: *mut c_void) -> *const c_char;
    fn sd_bus_message_get_expect_reply(m: *mut c_void) -> c_int;
    fn sd_bus_message_append_basic(m: *mut c_void, kind: c_char, value: *const c_void) -> c_int;
    fn sd_bus_message_open_container(
        m: *mut c_void,
        kind: c_char,
        contents: *const c_char,
    ) -> c_int;
    fn sd_bus_message_close_container(m: *mut c_void) -> c_int;
    fn sd_bus_message_peek_type(
        m: *mut c_void,
        kind: *mut c_char,
        contents: *mut *const c_char,
    ) -> c_int;
    fn sd_bus_message_read_basic(m: *mut c_void, kind: c_char, value: *mut c_void) -> c_int;
    fn sd_bus_message_enter_container(
        m: *mut c_void,
        kind: c_char,
        contents: *const c_char,
    ) -> c_int;
    fn sd_bus_message_exit_container(m: *mut c_void) -> c_int;
    fn sd_bus_message_read_array(
        m: *mut c_void,
        kind: c_char,
        items: *mut *const c_void,
        size: *mut usize,
    ) -> c_int;
    fn sd_bus_message_set_destination(m: *mut c_void, destination: *const c_char) -> c_int;
}

/// The values read of one message at most, and the bytes of one array of
/// them: any app may call the shell (ADR 0040), and a value takes many times
/// the room it had in the message. A longer array of bytes – a picture no one
/// here looks at – reads as empty.
const VALUES: usize = 1 << 18;
const BYTES: usize = 1 << 16;

/// sd-bus' default for a call's reply: 25 s (`BUS_DEFAULT_TIMEOUT`).
const DEFAULT_TIMEOUT: u64 = 0;
/// No deadline: sd-bus sets no timer (`calc_elapse`, `USEC_INFINITY`).
const NO_TIMEOUT: u64 = u64::MAX;

/// How long a `call_async` waits for its reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// sd-bus' default, 25 s: for a service that answers at once.
    Default,
    /// As long as the service takes, for a call it ends by its own
    /// deadlines – BlueZ' Pair waits for the user up to its agent's 60 s,
    /// then for the radio. If the service goes, the broker answers for it
    /// (`NoReply`), so nothing waits forever.
    Service,
}

impl Wait {
    /// As sd-bus takes it.
    fn usec(self) -> u64 {
        match self {
            Wait::Default => DEFAULT_TIMEOUT,
            Wait::Service => NO_TIMEOUT,
        }
    }
}
/// `POLLOUT`: sd-bus has a message only partly written.
const POLLOUT: c_int = 4;

/// A D-Bus value, as a message holds it.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Byte(u8),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    Double(f64),
    Str(String),
    /// An object path.
    Path(String),
    Signature(String),
    /// The elements' signature, and the elements: dictionaries are arrays
    /// of `Entry`.
    Array(String, Vec<Value>),
    Struct(Vec<Value>),
    /// A dictionary's entry: key and value.
    Entry(Box<Value>, Box<Value>),
    Variant(Box<Value>),
    /// A file descriptor ('h'), sent only: sd-bus duplicates it when the
    /// message is built, the caller keeps its own until then. polkit takes
    /// a process as its pidfd (`polkit::Check`).
    Fd(RawFd),
}

impl Value {
    /// An `a{sv}` from names and values, as properties and options go.
    pub fn dict(entries: Vec<(&str, Value)>) -> Value {
        Value::Array(
            "{sv}".into(),
            entries
                .into_iter()
                .map(|(k, v)| {
                    Value::Entry(Box::new(Value::Str(k.into())), Box::new(Value::variant(v)))
                })
                .collect(),
        )
    }

    pub fn variant(v: Value) -> Value {
        Value::Variant(Box::new(v))
    }

    pub fn str(s: &str) -> Value {
        Value::Str(s.into())
    }

    pub fn path(s: &str) -> Value {
        Value::Path(s.into())
    }

    /// An `as`.
    pub fn strs(items: &[String]) -> Value {
        Value::Array("s".into(), items.iter().map(|s| Value::str(s)).collect())
    }

    /// Its D-Bus signature.
    pub fn signature(&self) -> String {
        match self {
            Value::Bool(_) => "b".into(),
            Value::Byte(_) => "y".into(),
            Value::I16(_) => "n".into(),
            Value::U16(_) => "q".into(),
            Value::I32(_) => "i".into(),
            Value::U32(_) => "u".into(),
            Value::I64(_) => "x".into(),
            Value::U64(_) => "t".into(),
            Value::Double(_) => "d".into(),
            Value::Str(_) => "s".into(),
            Value::Path(_) => "o".into(),
            Value::Signature(_) => "g".into(),
            Value::Array(element, _) => format!("a{element}"),
            Value::Struct(fields) => {
                format!(
                    "({})",
                    fields.iter().map(Value::signature).collect::<String>()
                )
            }
            Value::Entry(k, v) => format!("{{{}{}}}", k.signature(), v.signature()),
            Value::Variant(_) => "v".into(),
            Value::Fd(_) => "h".into(),
        }
    }

    /// Itself, or what the variant (or variants) hold.
    pub fn plain(&self) -> &Value {
        match self {
            Value::Variant(inner) => inner.plain(),
            v => v,
        }
    }

    /// A string, object path or signature.
    pub fn as_str(&self) -> Option<&str> {
        match self.plain() {
            Value::Str(s) | Value::Path(s) | Value::Signature(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self.plain() {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Any unsigned or non-negative integer that fits.
    pub fn as_u64(&self) -> Option<u64> {
        match *self.plain() {
            Value::Byte(n) => Some(n.into()),
            Value::U16(n) => Some(n.into()),
            Value::U32(n) => Some(n.into()),
            Value::U64(n) => Some(n),
            Value::I16(n) => u64::try_from(n).ok(),
            Value::I32(n) => u64::try_from(n).ok(),
            Value::I64(n) => u64::try_from(n).ok(),
            _ => None,
        }
    }

    /// Any signed integer, or an unsigned one that fits.
    pub fn as_i64(&self) -> Option<i64> {
        match *self.plain() {
            Value::Byte(n) => Some(n.into()),
            Value::I16(n) => Some(n.into()),
            Value::U16(n) => Some(n.into()),
            Value::I32(n) => Some(n.into()),
            Value::U32(n) => Some(n.into()),
            Value::I64(n) => Some(n),
            Value::U64(n) => i64::try_from(n).ok(),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match *self.plain() {
            Value::Double(d) => Some(d),
            _ => None,
        }
    }

    /// A path as D-Bus carries one that need not be UTF-8: bytes with a NUL at
    /// the end (GVariant's bytestring).
    pub fn as_bytestring(&self) -> Option<Vec<u8>> {
        let mut bytes = self
            .items()
            .iter()
            .map(|b| match b {
                Value::Byte(b) => Some(*b),
                _ => None,
            })
            .collect::<Option<Vec<u8>>>()?;
        if bytes.last() == Some(&0) {
            bytes.pop();
        }
        (!bytes.is_empty() && !bytes.contains(&0)).then_some(bytes)
    }

    /// An array's elements, or a struct's fields.
    pub fn items(&self) -> &[Value] {
        match self.plain() {
            Value::Array(_, items) | Value::Struct(items) => items,
            _ => &[],
        }
    }

    /// A dictionary's entries.
    pub fn entries(&self) -> impl Iterator<Item = (&Value, &Value)> {
        self.items().iter().filter_map(|e| match e {
            Value::Entry(k, v) => Some((&**k, &**v)),
            _ => None,
        })
    }

    /// The value for the string or object path `key` in a dictionary.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries()
            .find(|(k, _)| k.as_str() == Some(key))
            .map(|(_, v)| v.plain())
    }

    /// An array of strings or object paths.
    pub fn str_list(&self) -> Vec<String> {
        self.items()
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    }
}

/// A D-Bus error: its name and message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub name: String,
    pub message: String,
}

impl Error {
    fn local(message: String) -> Error {
        Error {
            name: String::new(),
            message,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.name.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.name, self.message)
        }
    }
}

impl From<Error> for String {
    fn from(e: Error) -> String {
        e.to_string()
    }
}

/// A message we hold a reference to.
pub(crate) struct Message(pub(crate) *mut c_void);

impl Drop for Message {
    fn drop(&mut self) {
        // SAFETY: a message we own (or null).
        unsafe { sd_bus_message_unref(self.0) };
    }
}

/// Appends `values` to `m`.
///
/// # Safety
/// `m` is a message being built, not sealed.
pub(crate) unsafe fn append(m: *mut c_void, values: &[Value]) -> Result<(), String> {
    for value in values {
        // SAFETY: as the caller promises.
        unsafe { append_one(m, value) }?;
    }
    Ok(())
}

/// # Safety
/// As `append`.
unsafe fn append_one(m: *mut c_void, value: &Value) -> Result<(), String> {
    let ok = |r: c_int| if r < 0 { Err(errno(r)) } else { Ok(()) };
    let basic = |kind: u8, p: *const c_void| {
        // SAFETY: as the caller promises; `p` points at a value of `kind`
        // (for strings the string itself), which sd-bus copies.
        ok(unsafe { sd_bus_message_append_basic(m, kind as c_char, p) })
    };
    let open = |kind: u8, contents: &str| {
        let contents = c(contents)?;
        // SAFETY: as the caller promises; NUL-terminated signature.
        ok(unsafe { sd_bus_message_open_container(m, kind as c_char, contents.as_ptr()) })
    };
    // SAFETY: closes the container opened last, in a message being built.
    let close = || ok(unsafe { sd_bus_message_close_container(m) });
    let text = |kind: u8, s: &str| {
        let s = c(s)?;
        basic(kind, s.as_ptr().cast())
    };
    match value {
        Value::Bool(b) => {
            // D-Bus' boolean is an int to sd-bus.
            let b = c_int::from(*b);
            basic(b'b', (&raw const b).cast())
        }
        Value::Byte(n) => basic(b'y', (&raw const *n).cast()),
        Value::I16(n) => basic(b'n', (&raw const *n).cast()),
        Value::U16(n) => basic(b'q', (&raw const *n).cast()),
        Value::I32(n) => basic(b'i', (&raw const *n).cast()),
        Value::U32(n) => basic(b'u', (&raw const *n).cast()),
        Value::I64(n) => basic(b'x', (&raw const *n).cast()),
        Value::U64(n) => basic(b't', (&raw const *n).cast()),
        Value::Double(d) => basic(b'd', (&raw const *d).cast()),
        Value::Str(s) => text(b's', s),
        Value::Path(s) => text(b'o', s),
        Value::Signature(s) => text(b'g', s),
        Value::Array(element, items) => {
            open(b'a', element)?;
            for item in items {
                if item.signature() != *element {
                    return Err(format!("{} in an array of {element}", item.signature()));
                }
                // SAFETY: as the caller promises.
                unsafe { append_one(m, item) }?;
            }
            close()
        }
        Value::Struct(fields) => {
            let signature = value.signature();
            open(b'r', &signature[1..signature.len() - 1])?;
            // SAFETY: as the caller promises.
            unsafe { append(m, fields) }?;
            close()
        }
        Value::Entry(k, v) => {
            open(b'e', &format!("{}{}", k.signature(), v.signature()))?;
            // SAFETY: as the caller promises.
            unsafe {
                append_one(m, k)?;
                append_one(m, v)?;
            }
            close()
        }
        Value::Variant(inner) => {
            open(b'v', &inner.signature())?;
            // SAFETY: as the caller promises.
            unsafe { append_one(m, inner) }?;
            close()
        }
        // sd-bus duplicates the descriptor (`sd_bus_message_append_basic`,
        // 'h'): the caller's stays its own.
        Value::Fd(fd) => basic(b'h', (&raw const *fd).cast()),
    }
}

/// Reads what is left of the container `m` is in (the body at first).
///
/// # Safety
/// `m` is a sealed message being read.
pub(crate) unsafe fn read_all(m: *mut c_void) -> Result<Vec<Value>, String> {
    // SAFETY: as the caller promises.
    unsafe { read_within(m, &mut { VALUES }) }
}

/// As `read_all`, no more than `left` values.
///
/// # Safety
/// As `read_all`.
unsafe fn read_within(m: *mut c_void, left: &mut usize) -> Result<Vec<Value>, String> {
    let mut values = Vec::new();
    loop {
        let mut kind: c_char = 0;
        let mut contents: *const c_char = ptr::null();
        // SAFETY: as the caller promises; valid out pointers.
        let r = unsafe { sd_bus_message_peek_type(m, &mut kind, &mut contents) };
        if r < 0 {
            return Err(errno(r));
        }
        if r == 0 {
            return Ok(values);
        }
        let contents = if contents.is_null() {
            None
        } else {
            // SAFETY: a signature inside the message, copied before the
            // next read moves on.
            Some(unsafe { CStr::from_ptr(contents) }.to_owned())
        };
        *left = left.checked_sub(1).ok_or("too many values")?;
        // SAFETY: as the caller promises; `kind` is the next field's type.
        values.push(unsafe { read_one(m, kind as u8, contents.as_deref(), left) }?);
    }
}

/// # Safety
/// `m` is a sealed message being read, its next field of type `kind`, a
/// container with `contents`.
unsafe fn read_one(
    m: *mut c_void,
    kind: u8,
    contents: Option<&CStr>,
    left: &mut usize,
) -> Result<Value, String> {
    macro_rules! basic {
        ($t:ty, $wrap:expr) => {{
            let mut value: $t = Default::default();
            let p: *mut c_void = (&raw mut value).cast();
            // SAFETY: as the caller promises; `value` has the type's size.
            let r = unsafe { sd_bus_message_read_basic(m, kind as c_char, p) };
            if r <= 0 {
                return Err(format!(
                    "reading {}: {}",
                    char::from(kind),
                    errno(r.min(-74))
                ));
            }
            $wrap(value)
        }};
    }
    let text = || -> Result<String, String> {
        let mut value: *const c_char = ptr::null();
        // SAFETY: as the caller promises; the string lives as long as the
        // message and is copied at once.
        unsafe {
            let r = sd_bus_message_read_basic(m, kind as c_char, (&raw mut value).cast());
            if r <= 0 || value.is_null() {
                return Err(format!(
                    "reading {}: {}",
                    char::from(kind),
                    errno(r.min(-74))
                ));
            }
            Ok(CStr::from_ptr(value).to_string_lossy().into_owned())
        }
    };
    let enter = |contents: &CStr| {
        // SAFETY: as the caller promises.
        let r = unsafe { sd_bus_message_enter_container(m, kind as c_char, contents.as_ptr()) };
        if r <= 0 {
            return Err(format!(
                "entering {}: {}",
                char::from(kind),
                errno(r.min(-74))
            ));
        }
        Ok(())
    };
    let exit = || {
        // SAFETY: leaves the container entered last.
        let r = unsafe { sd_bus_message_exit_container(m) };
        if r < 0 { Err(errno(r)) } else { Ok(()) }
    };
    Ok(match kind {
        b'b' => basic!(c_int, |v| Value::Bool(v != 0)),
        b'y' => basic!(u8, Value::Byte),
        b'n' => basic!(i16, Value::I16),
        b'q' => basic!(u16, Value::U16),
        b'i' => basic!(i32, Value::I32),
        b'u' => basic!(u32, Value::U32),
        b'x' => basic!(i64, Value::I64),
        b't' => basic!(u64, Value::U64),
        b'd' => basic!(f64, Value::Double),
        b's' => Value::Str(text()?),
        b'o' => Value::Path(text()?),
        b'g' => Value::Signature(text()?),
        b'a' | b'r' | b'e' | b'v' => {
            let contents = contents.ok_or("a container without its signature")?;
            if kind == b'a' && contents == c"y" {
                let (mut items, mut size) = (ptr::null(), 0);
                // SAFETY: as the caller promises; valid out pointers.
                let r =
                    unsafe { sd_bus_message_read_array(m, b'y' as c_char, &mut items, &mut size) };
                if r < 0 {
                    return Err(errno(r));
                }
                let bytes = if items.is_null() || size > BYTES {
                    &[]
                } else {
                    // SAFETY: the array in the message, copied at once.
                    unsafe { std::slice::from_raw_parts(items.cast::<u8>(), size) }
                };
                let bytes = bytes.iter().map(|&b| Value::Byte(b)).collect();
                return Ok(Value::Array("y".into(), bytes));
            }
            enter(contents)?;
            // SAFETY: inside the container just entered.
            let mut inner = unsafe { read_within(m, left) }?;
            exit()?;
            let signature = contents.to_string_lossy().into_owned();
            match kind {
                b'a' => Value::Array(signature, inner),
                b'r' => Value::Struct(inner),
                b'e' if inner.len() == 2 => {
                    let v = inner.pop().ok_or("an empty entry")?;
                    let k = inner.pop().ok_or("an empty entry")?;
                    Value::Entry(Box::new(k), Box::new(v))
                }
                b'v' if inner.len() == 1 => Value::variant(inner.pop().ok_or("an empty variant")?),
                _ => return Err(format!("a malformed {}", char::from(kind))),
            }
        }
        // File descriptors ('h'): `Bus::call_for_fd`.
        other => return Err(format!("values of type {} are not read", char::from(other))),
    })
}

/// A string field of a message's header (path, interface, member, sender).
fn header(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: a header string of a message alive during the call, copied.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// Calls `member` on `bus` and waits for the reply (sd-bus' default 25 s).
///
/// # Safety
/// `bus` is an open bus, used only from this thread.
pub(crate) unsafe fn call(
    bus: *mut c_void,
    to: (&str, &str, &str),
    member: &str,
    args: &[Value],
) -> Result<Vec<Value>, Error> {
    // SAFETY: as the caller promises.
    unsafe { call_within(bus, to, member, args, Wait::Default) }
}

/// `call`, waiting for the reply within `wait`.
///
/// # Safety
/// As `call`.
unsafe fn call_within(
    bus: *mut c_void,
    to: (&str, &str, &str),
    member: &str,
    args: &[Value],
    wait: Wait,
) -> Result<Vec<Value>, Error> {
    // SAFETY: as the caller promises.
    let reply = unsafe { reply_within(bus, to, member, args, wait) }?;
    // SAFETY: a sealed reply, read from its start.
    unsafe { read_all(reply.0) }.map_err(Error::local)
}

/// The reply itself to `call_within`.
///
/// # Safety
/// As `call`.
unsafe fn reply_within(
    bus: *mut c_void,
    to: (&str, &str, &str),
    member: &str,
    args: &[Value],
    wait: Wait,
) -> Result<Message, Error> {
    // SAFETY: as the caller promises.
    let message = unsafe { method_call(bus, to, member, args) }.map_err(Error::local)?;
    let mut error = BusError {
        name: ptr::null(),
        message: ptr::null(),
        need_free: 0,
    };
    let mut reply = ptr::null_mut();
    // SAFETY: a complete message; the reply is ours (`Message`).
    let r = unsafe { sd_bus_call(bus, message.0, wait.usec(), &mut error, &mut reply) };
    if r < 0 {
        let name = if error.name.is_null() {
            String::new()
        } else {
            header(error.name)
        };
        return Err(Error {
            name,
            message: failure(r, &mut error),
        });
    }
    Ok(Message(reply))
}

/// A method call to `(destination, path, interface)` with `args`.
///
/// # Safety
/// `bus` is an open bus.
unsafe fn method_call(
    bus: *mut c_void,
    (destination, path, interface): (&str, &str, &str),
    member: &str,
    args: &[Value],
) -> Result<Message, String> {
    let (destination, path) = (c(destination)?, c(path)?);
    let (interface, member) = (c(interface)?, c(member)?);
    let mut m = ptr::null_mut();
    // SAFETY: as the caller promises; NUL-terminated names, valid out
    // pointer; the message is ours (`Message`).
    let r = unsafe {
        sd_bus_message_new_method_call(
            bus,
            &mut m,
            destination.as_ptr(),
            path.as_ptr(),
            interface.as_ptr(),
            member.as_ptr(),
        )
    };
    if r < 0 {
        return Err(errno(r));
    }
    let message = Message(m);
    // SAFETY: a new message.
    unsafe { append(m, args) }?;
    Ok(message)
}

/// What arrived on a [`Bus`].
#[derive(Debug)]
pub enum Event {
    /// The reply to the call `call_async` gave this cookie for.
    Reply {
        cookie: u64,
        result: Result<Vec<Value>, Error>,
    },
    Signal(Signal),
    /// A call to an exported object.
    Call(Incoming),
}

/// A signal asked for with `match_signal`.
#[derive(Clone, Debug, PartialEq)]
pub struct Signal {
    /// The sender's unique name.
    pub sender: String,
    pub path: String,
    pub interface: String,
    pub member: String,
    pub args: Vec<Value>,
}

/// A call to an exported object, answered once: `reply` or `fail`; dropped
/// unanswered, it fails (`org.freedesktop.DBus.Error.Failed`).
#[derive(Debug)]
pub struct Incoming {
    call: *mut c_void,
    pub sender: String,
    pub path: String,
    pub interface: String,
    pub member: String,
    pub args: Vec<Value>,
}

impl Incoming {
    /// Answers with `values`.
    pub fn reply(mut self, values: &[Value]) {
        let call = std::mem::replace(&mut self.call, ptr::null_mut());
        // SAFETY: the call we hold a reference to, answered once.
        unsafe { answer(call, Ok(values)) };
    }

    /// Answers with the one string `secret` (a passphrase, as iwd's agent
    /// API asks): the reply is marked sensitive, so sd-bus erases it when
    /// it lets it go (`sd_bus_message_sensitive`, as systemd-homed's
    /// replies), and the copy made for it here is erased too.
    pub fn reply_secret(mut self, secret: &str) {
        let call = std::mem::replace(&mut self.call, ptr::null_mut());
        // SAFETY: as in `reply`.
        unsafe { answer_secret(call, secret) };
    }

    /// Answers with the error `name`.
    pub fn fail(mut self, name: &str, message: &str) {
        let call = std::mem::replace(&mut self.call, ptr::null_mut());
        // SAFETY: as in `reply`.
        unsafe { answer(call, Err((name, message))) };
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        if !self.call.is_null() {
            let call = std::mem::replace(&mut self.call, ptr::null_mut());
            // SAFETY: as in `reply`.
            unsafe {
                answer(
                    call,
                    Err(("org.freedesktop.DBus.Error.Failed", "Not answered")),
                )
            };
        }
    }
}

/// Answers `call` and lets it go. The reply goes on the call's own bus;
/// one that closed drops it.
///
/// # Safety
/// `call` is a method call we hold one reference to, not answered yet.
unsafe fn answer(call: *mut c_void, result: Result<&[Value], (&str, &str)>) {
    let call = Message(call);
    // SAFETY: as the caller promises.
    if unsafe { sd_bus_message_get_expect_reply(call.0) } <= 0 {
        return;
    }
    let mut m = ptr::null_mut();
    let built = match result {
        Ok(values) => {
            // SAFETY: a method call; the reply is ours (`Message`).
            let r = unsafe { sd_bus_message_new_method_return(call.0, &mut m) };
            let reply = Message(m);
            // SAFETY: a new reply, not sealed, if it was made.
            let appended = r >= 0 && unsafe { append(m, values) }.is_ok();
            appended.then_some(reply)
        }
        Err((name, message)) => match (c(name), c(message)) {
            (Ok(name), Ok(message)) => {
                let error = BusError {
                    name: name.as_ptr(),
                    message: message.as_ptr(),
                    need_free: 0,
                };
                // SAFETY: a method call; sd-bus copies the error.
                let r = unsafe { sd_bus_message_new_method_error(call.0, &mut m, &error) };
                (r >= 0).then(|| Message(m))
            }
            _ => None,
        },
    };
    let Some(reply) = built else {
        tracing::warn!("a reply could not be built");
        return;
    };
    // SAFETY: a complete reply; a null bus sends on the message's own.
    let r = unsafe { sd_bus_send(ptr::null_mut(), reply.0, ptr::null_mut()) };
    if r < 0 {
        tracing::warn!("replying: {}", errno(r));
    }
}

/// `answer` for a secret string, sensitive.
///
/// # Safety
/// As `answer`.
unsafe fn answer_secret(call: *mut c_void, secret: &str) {
    let call = Message(call);
    // SAFETY: as the caller promises.
    if unsafe { sd_bus_message_get_expect_reply(call.0) } <= 0 {
        return;
    }
    // The C string in one allocation of its size, erased below.
    let mut text = Vec::with_capacity(secret.len() + 1);
    text.extend_from_slice(secret.as_bytes());
    text.push(0);
    let mut m = ptr::null_mut();
    // SAFETY: a method call; the reply is ours (`Message`).
    let r = unsafe { sd_bus_message_new_method_return(call.0, &mut m) };
    let reply = Message(m);
    let built = r >= 0
        && !secret.contains('\0')
        // SAFETY: a new reply, marked before anything secret is in it.
        && unsafe { sd_bus_message_sensitive(m) } >= 0
        // SAFETY: a new reply, not sealed; a NUL-terminated string, copied.
        && unsafe { sd_bus_message_append_basic(m, b's' as c_char, text.as_ptr().cast()) } >= 0;
    erase(&mut text);
    if !built {
        tracing::warn!("a reply could not be built");
        return;
    }
    // SAFETY: a complete reply; a null bus sends on the message's own.
    let r = unsafe { sd_bus_send(ptr::null_mut(), reply.0, ptr::null_mut()) };
    if r < 0 {
        tracing::warn!("replying: {}", errno(r));
    }
}

/// Overwrites `bytes` with zeros the compiler keeps – `beize_varlink::wipe`,
/// which this crate cannot use: it lies below the compositor, which takes
/// no Varlink (deny.toml).
fn erase(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: a valid, exclusively borrowed byte.
        unsafe { ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// What the callbacks leave for the owner of the bus: what arrived, and
/// which interface each exported path answers.
#[derive(Default)]
struct Inbox {
    events: VecDeque<Event>,
    exports: Vec<(CString, CString)>,
}

/// A connection to the system or the session bus, processed on the
/// caller's thread when its fd is ready (`fd`, `wants_write`, `timeout`).
pub struct Bus {
    bus: *mut c_void,
    /// Reached by the callbacks through a raw pointer while the bus lives;
    /// freed after it in Drop.
    inbox: *mut Inbox,
}

impl Bus {
    pub fn system() -> Result<Bus, String> {
        // SAFETY: the function opens the system bus.
        Self::open(|ret| unsafe { sd_bus_open_system(ret) })
            .map_err(|e| format!("the system bus: {e}"))
    }

    /// The user's session bus.
    pub fn session() -> Result<Bus, String> {
        // SAFETY: the function opens the session bus.
        Self::open(|ret| unsafe { sd_bus_open_user(ret) })
            .map_err(|e| format!("the session bus: {e}"))
    }

    /// Straight to the user's service manager, as `super::Manager`: no bus
    /// has to run for it.
    pub fn manager() -> Result<Bus, String> {
        let address = super::manager_address()?;
        // SAFETY: a valid out pointer, a new bus and a NUL-terminated
        // address sd-bus copies.
        Self::open(|ret| unsafe {
            match super::sd_bus_new(ret) {
                r if r < 0 => r,
                _ => match super::sd_bus_set_address(*ret, address.as_ptr()) {
                    r if r < 0 => r,
                    _ => super::sd_bus_start(*ret),
                },
            }
        })
        .map_err(|e| format!("the user's service manager: {e}"))
    }

    fn open(open: impl FnOnce(*mut *mut c_void) -> c_int) -> Result<Bus, String> {
        let mut bus = Bus {
            bus: ptr::null_mut(),
            inbox: Box::into_raw(Box::default()),
        };
        let r = open(&mut bus.bus);
        if r < 0 {
            return Err(errno(r));
        }
        Ok(bus)
    }

    /// Its unique name.
    pub fn unique_name(&self) -> Result<String, String> {
        let mut name: *const c_char = ptr::null();
        // SAFETY: an open bus, valid out pointer.
        let r = unsafe { sd_bus_get_unique_name(self.bus, &mut name) };
        if r < 0 {
            return Err(errno(r));
        }
        Ok(header(name))
    }

    /// The connection, to wait on until it can be read – and written,
    /// while `wants_write`. None once it is gone (`process` then fails).
    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        // SAFETY: an open bus.
        let fd = unsafe { sd_bus_get_fd(self.bus) };
        // SAFETY: the bus' socket, open as long as the bus (Drop).
        (fd >= 0).then(|| unsafe { BorrowedFd::borrow_raw(fd) })
    }

    /// Whether a message waits to be written (the socket was full).
    pub fn wants_write(&self) -> bool {
        // SAFETY: an open bus.
        let events = unsafe { sd_bus_get_events(self.bus) };
        events > 0 && events & POLLOUT != 0
    }

    /// How long until `process` must run even if nothing arrives: a call
    /// that times out. None: only when the fd is ready.
    pub fn timeout(&self) -> Option<Duration> {
        let mut until = 0u64;
        // SAFETY: an open bus, valid out pointer.
        let r = unsafe { sd_bus_get_timeout(self.bus, &mut until) };
        if r <= 0 || until == u64::MAX {
            return None;
        }
        // CLOCK_MONOTONIC in µs, as sd-bus' own `now()`.
        let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
        let now = now.tv_sec as u64 * 1_000_000 + now.tv_nsec as u64 / 1000;
        Some(Duration::from_micros(until.saturating_sub(now)))
    }

    /// Calls `member` of `interface` at `path` of `destination`, waiting
    /// for the reply. For quick answers only (logind); a service that may
    /// take a while is called with `call_async`.
    pub fn call(
        &self,
        destination: &str,
        path: &str,
        interface: &str,
        member: &str,
        args: &[Value],
    ) -> Result<Vec<Value>, Error> {
        // SAFETY: an open bus of this thread.
        unsafe { call(self.bus, (destination, path, interface), member, args) }
    }

    /// As `call`, for a reply that is one file descriptor: the caller's own.
    pub fn call_for_fd(
        &self,
        to: (&str, &str, &str),
        member: &str,
        args: &[Value],
    ) -> Result<OwnedFd, Error> {
        // SAFETY: an open bus of this thread.
        let reply = unsafe { reply_within(self.bus, to, member, args, Wait::Default) }?;
        let mut fd: c_int = -1;
        // SAFETY: a sealed reply, read from its start; an 'h' is an int.
        let r = unsafe { sd_bus_message_read_basic(reply.0, b'h' as c_char, (&raw mut fd).cast()) };
        if r <= 0 {
            return Err(Error::local(format!(
                "no descriptor: {}",
                errno(r.min(-74))
            )));
        }
        // SAFETY: open as long as the reply, which outlives this.
        unsafe { BorrowedFd::borrow_raw(fd) }
            .try_clone_to_owned()
            .map_err(|e| Error::local(e.to_string()))
    }

    /// Calls `member` without waiting: the reply comes as an
    /// [`Event::Reply`] with the cookie this gives, within `wait`.
    pub fn call_async(
        &mut self,
        (destination, path, interface): (&str, &str, &str),
        member: &str,
        args: &[Value],
        wait: Wait,
    ) -> Result<u64, String> {
        // SAFETY: an open bus.
        let message =
            unsafe { method_call(self.bus, (destination, path, interface), member, args) }?;
        // SAFETY: a complete message; a floating slot, freed with the bus,
        // whose callback reaches the inbox, which outlives the bus (Drop).
        let r = unsafe {
            sd_bus_call_async(
                self.bus,
                ptr::null_mut(),
                message.0,
                on_reply,
                self.inbox.cast(),
                wait.usec(),
            )
        };
        if r < 0 {
            return Err(errno(r));
        }
        let mut cookie = 0;
        // SAFETY: sealed by sd_bus_call_async.
        let r = unsafe { sd_bus_message_get_cookie(message.0, &mut cookie) };
        if r < 0 {
            return Err(errno(r));
        }
        Ok(cookie)
    }

    /// Delivers the signals that match as [`Event::Signal`]; `None` matches
    /// any. For as long as the bus lives.
    pub fn match_signal(
        &mut self,
        sender: Option<&str>,
        path: Option<&str>,
        interface: Option<&str>,
        member: Option<&str>,
    ) -> Result<(), String> {
        self.signal_match(sender, path, interface, member, None)
    }

    /// As `match_signal`, for as long as the [`Match`] is kept: dropped, the
    /// broker forgets the rule – one for each of many short-lived objects
    /// (a unit) does not pile up.
    pub fn follow_signal(
        &mut self,
        sender: Option<&str>,
        path: Option<&str>,
        interface: Option<&str>,
        member: Option<&str>,
    ) -> Result<Match, String> {
        let mut slot = ptr::null_mut();
        self.signal_match(sender, path, interface, member, Some(&mut slot))?;
        Ok(Match(slot))
    }

    fn signal_match(
        &mut self,
        sender: Option<&str>,
        path: Option<&str>,
        interface: Option<&str>,
        member: Option<&str>,
        slot: Option<&mut *mut c_void>,
    ) -> Result<(), String> {
        let owned = |s: Option<&str>| s.map(c).transpose();
        let (sender, path) = (owned(sender)?, owned(path)?);
        let (interface, member) = (owned(interface)?, owned(member)?);
        let p = |s: &Option<CString>| s.as_ref().map_or(ptr::null(), |s| s.as_ptr());
        let slot = slot.map_or(ptr::null_mut(), |slot| slot as *mut *mut c_void);
        // SAFETY: an open bus; NUL-terminated strings or null; a floating
        // slot (null) or one the caller owns (a `Match`), whose callback
        // reaches the inbox (as in `call_async`).
        let r = unsafe {
            sd_bus_match_signal(
                self.bus,
                slot,
                p(&sender),
                p(&path),
                p(&interface),
                p(&member),
                on_signal,
                self.inbox.cast(),
            )
        };
        if r < 0 {
            return Err(errno(r));
        }
        Ok(())
    }

    /// Delivers the signals a match `rule` of D-Bus' own syntax selects as
    /// [`Event::Signal`], for what `match_signal` cannot say: one name's
    /// owner (`arg0`), the objects below a path (`path_namespace`).
    /// Without waiting for the broker (`sd_bus_add_match_async`): a caller
    /// with a frame loop never stops for it. The broker takes the rule
    /// before any later message of this connection – a call made after it
    /// is answered after the rule stands –, and if it refuses the rule,
    /// sd-bus closes the connection (no install callback,
    /// `sd_bus_add_match_async(3)`), which `process` then reports.
    pub fn add_match(&mut self, rule: &str) -> Result<(), String> {
        let rule = c(rule)?;
        // SAFETY: an open bus; a NUL-terminated rule; a floating slot as in
        // `call_async`.
        let r = unsafe {
            sd_bus_add_match_async(
                self.bus,
                ptr::null_mut(),
                rule.as_ptr(),
                on_signal,
                None,
                self.inbox.cast(),
            )
        };
        if r < 0 {
            return Err(errno(r));
        }
        Ok(())
    }

    /// Delivers calls of `interface` on the object at `path` as
    /// [`Event::Call`]; other interfaces there are unknown.
    pub fn export(&mut self, path: &str, interface: &str) -> Result<(), String> {
        let (path, interface) = (c(path)?, c(interface)?);
        // SAFETY: an open bus; a floating slot as in `call_async`.
        let r = unsafe {
            sd_bus_add_object(
                self.bus,
                ptr::null_mut(),
                path.as_ptr(),
                on_call,
                self.inbox.cast(),
            )
        };
        if r < 0 {
            return Err(errno(r));
        }
        // SAFETY: no callback runs outside `process`.
        unsafe { &mut *self.inbox }.exports.push((path, interface));
        Ok(())
    }

    /// Sends a signal from the object at `path`.
    pub fn emit(
        &mut self,
        path: &str,
        interface: &str,
        member: &str,
        args: &[Value],
    ) -> Result<(), String> {
        self.send_signal(None, (path, interface, member), args)
    }

    /// As `emit`, to the connection `destination` alone.
    pub fn emit_to(
        &mut self,
        destination: &str,
        signal: (&str, &str, &str),
        args: &[Value],
    ) -> Result<(), String> {
        self.send_signal(Some(destination), signal, args)
    }

    fn send_signal(
        &mut self,
        destination: Option<&str>,
        (path, interface, member): (&str, &str, &str),
        args: &[Value],
    ) -> Result<(), String> {
        let (path, interface, member) = (c(path)?, c(interface)?, c(member)?);
        let mut m = ptr::null_mut();
        // SAFETY: an open bus, NUL-terminated names, valid out pointer; the
        // message is ours (`Message`).
        let r = unsafe {
            sd_bus_message_new_signal(
                self.bus,
                &mut m,
                path.as_ptr(),
                interface.as_ptr(),
                member.as_ptr(),
            )
        };
        if r < 0 {
            return Err(errno(r));
        }
        let message = Message(m);
        if let Some(destination) = destination {
            let destination = c(destination)?;
            // SAFETY: a new message; a NUL-terminated name it copies.
            let r = unsafe { sd_bus_message_set_destination(m, destination.as_ptr()) };
            if r < 0 {
                return Err(errno(r));
            }
        }
        // SAFETY: a new message.
        unsafe { append(m, args) }?;
        // SAFETY: a complete message.
        let r = unsafe { sd_bus_send(self.bus, message.0, ptr::null_mut()) };
        if r < 0 { Err(errno(r)) } else { Ok(()) }
    }

    /// Writes what waits now, for a service that waits for an answer: the
    /// socket to the broker is local, it takes it at once. Not on a frame
    /// loop: sd-bus writes a message at once when nothing waits before it,
    /// and what a full socket holds back goes when the loop waits on
    /// `wants_write`.
    pub fn flush(&mut self) {
        // SAFETY: an open bus.
        let r = unsafe { sd_bus_flush(self.bus) };
        if r < 0 {
            tracing::warn!("writing to the bus: {}", errno(r));
        }
    }

    /// Waits until something arrives or a call times out, for a program
    /// with nothing else to wait on (a test's).
    pub fn wait(&mut self) -> Result<(), String> {
        self.wait_at_most(None)
    }

    /// As `wait`, but no longer than `most`.
    pub fn wait_at_most(&mut self, most: Option<Duration>) -> Result<(), String> {
        let usec = most.map_or(NO_TIMEOUT, |t| t.as_micros() as u64);
        // SAFETY: an open bus.
        let r = unsafe { sd_bus_wait(self.bus, usec) };
        if r < 0 { Err(errno(r)) } else { Ok(()) }
    }

    /// Handles what arrived and writes what waits; what came, in order.
    /// An error: the connection is gone.
    pub fn process(&mut self) -> Result<Vec<Event>, String> {
        loop {
            // SAFETY: an open bus; callbacks run in here, on this thread.
            let r = unsafe { sd_bus_process(self.bus, ptr::null_mut()) };
            if r < 0 {
                return Err(errno(r));
            }
            if r == 0 {
                break;
            }
        }
        // SAFETY: no callback runs outside sd_bus_process.
        Ok(unsafe { &mut *self.inbox }.events.drain(..).collect())
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        // SAFETY: opened in `open` (or null, which it accepts); the
        // floating slots go with the bus, before the inbox their callbacks
        // reach. Calls not answered yet hold the bus' memory, not the inbox.
        unsafe {
            sd_bus_flush_close_unref(self.bus);
            drop(Box::from_raw(self.inbox));
        }
    }
}

/// A signal match a caller owns ([`Bus::follow_signal`]): dropped, it ends.
/// It holds a reference to its bus (sd-bus), so it may outlive the `Bus`;
/// its callback then never runs again, as nothing processes the bus.
pub struct Match(*mut c_void);

impl Drop for Match {
    fn drop(&mut self) {
        // SAFETY: the slot sd_bus_match_signal gave, ours alone.
        unsafe { sd_bus_slot_unref(self.0) };
    }
}

/// The reply to a `call_async`, or the error sd-bus made when it timed out
/// or the connection went.
unsafe extern "C" fn on_reply(m: *mut c_void, data: *mut c_void, _: *mut BusError) -> c_int {
    // SAFETY: `data` is the bus' inbox, alive while the bus is; sd-bus
    // calls back on this thread only, from within `Bus::process`.
    let inbox = unsafe { &mut *data.cast::<Inbox>() };
    let mut cookie = 0;
    // SAFETY: the reply this callback was given.
    if unsafe { sd_bus_message_get_reply_cookie(m, &mut cookie) } < 0 {
        return 0;
    }
    // SAFETY: as above.
    let error = unsafe { sd_bus_message_get_error(m) };
    let result = if error.is_null() {
        // SAFETY: a sealed reply, read from its start.
        unsafe { read_all(m) }.map_err(Error::local)
    } else {
        // SAFETY: the reply's error, alive with it.
        let error = unsafe { &*error };
        Err(Error {
            name: header(error.name),
            message: header(error.message),
        })
    };
    inbox.events.push_back(Event::Reply { cookie, result });
    0
}

unsafe extern "C" fn on_signal(m: *mut c_void, data: *mut c_void, _: *mut BusError) -> c_int {
    // SAFETY: as in `on_reply`.
    let inbox = unsafe { &mut *data.cast::<Inbox>() };
    // SAFETY: the signal this callback was given, read from its start.
    let args = match unsafe { read_all(m) } {
        Ok(args) => args,
        Err(e) => {
            tracing::warn!("a signal not read: {e}");
            return 0;
        }
    };
    // SAFETY: header strings of the message, copied.
    let signal = unsafe {
        Signal {
            sender: header(sd_bus_message_get_sender(m)),
            path: header(sd_bus_message_get_path(m)),
            interface: header(sd_bus_message_get_interface(m)),
            member: header(sd_bus_message_get_member(m)),
            args,
        }
    };
    inbox.events.push_back(Event::Signal(signal));
    // Other matches may want it too.
    0
}

unsafe extern "C" fn on_call(m: *mut c_void, data: *mut c_void, _: *mut BusError) -> c_int {
    // SAFETY: as in `on_reply`.
    let inbox = unsafe { &mut *data.cast::<Inbox>() };
    // SAFETY: header strings of the call, alive with it.
    let (path, interface) =
        unsafe { (sd_bus_message_get_path(m), sd_bus_message_get_interface(m)) };
    if path.is_null() || interface.is_null() {
        return 0;
    }
    // SAFETY: as above.
    let (path, interface) = unsafe { (CStr::from_ptr(path), CStr::from_ptr(interface)) };
    if !inbox
        .exports
        .iter()
        .any(|(p, i)| p.as_c_str() == path && i.as_c_str() == interface)
    {
        // Not ours: sd-bus says it is unknown (or answers Peer itself).
        return 0;
    }
    // SAFETY: the call, read from its start.
    let args = match unsafe { read_all(m) } {
        Ok(args) => args,
        // sd-bus answers with EBADMSG's error.
        Err(_) => return -74,
    };
    // SAFETY: kept until answered or dropped (`Incoming`).
    let call = unsafe { sd_bus_message_ref(m) };
    // SAFETY: header strings, copied.
    let (sender, member) = unsafe {
        (
            header(sd_bus_message_get_sender(m)),
            header(sd_bus_message_get_member(m)),
        )
    };
    inbox.events.push_back(Event::Call(Incoming {
        call,
        sender,
        path: path.to_string_lossy().into_owned(),
        interface: interface.to_string_lossy().into_owned(),
        member,
        args,
    }));
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::IntoRawFd;
    use std::os::unix::net::UnixStream;

    #[link(name = "systemd")]
    unsafe extern "C" {
        fn sd_bus_new(ret: *mut *mut c_void) -> c_int;
        fn sd_bus_set_fd(bus: *mut c_void, input: c_int, output: c_int) -> c_int;
        fn sd_bus_start(bus: *mut c_void) -> c_int;
        fn sd_bus_message_seal(m: *mut c_void, cookie: u64, timeout: u64) -> c_int;
        fn sd_bus_close_unref(bus: *mut c_void) -> *mut c_void;
    }

    #[test]
    fn a_message_takes_no_more_room_than_it_may() {
        let bytes = |n: usize| Value::Array("y".into(), vec![Value::Byte(7); n]);
        assert_eq!(round_trip(&[bytes(BYTES)]), Ok(vec![bytes(BYTES)]));
        let after = Value::U32(3);
        assert_eq!(
            round_trip(&[bytes(BYTES + 1), after.clone()]),
            Ok(vec![bytes(0), after])
        );
        let many = Value::Array("u".into(), vec![Value::U32(1); VALUES]);
        assert_eq!(round_trip(&[many]), Err("too many values".into()));
    }

    /// Writes `values` into a message and reads them back – through sd-bus'
    /// own marshalling, on a bus that is started but never talks (sd-bus
    /// makes messages only on a started bus).
    fn round_trip(values: &[Value]) -> Result<Vec<Value>, String> {
        let (ours, _theirs) = UnixStream::pair().map_err(|e| e.to_string())?;
        let fd = ours.into_raw_fd();
        let mut bus = ptr::null_mut();
        // SAFETY: test plumbing; everything is released below.
        unsafe {
            assert!(sd_bus_new(&mut bus) >= 0);
            assert!(sd_bus_set_fd(bus, fd, fd) >= 0);
            assert!(sd_bus_start(bus) >= 0);
            let mut m = ptr::null_mut();
            assert!(
                sd_bus_message_new_signal(
                    bus,
                    &mut m,
                    c"/t".as_ptr(),
                    c"t.T".as_ptr(),
                    c"S".as_ptr()
                ) >= 0
            );
            let message = Message(m);
            let result = append(m, values).and_then(|()| {
                assert!(sd_bus_message_seal(m, 1, 0) >= 0);
                read_all(m)
            });
            drop(message);
            // Without flushing: the bus never authenticated, and flushing
            // would wait for sd-bus' authentication timeout (90 s).
            sd_bus_close_unref(bus);
            result
        }
    }

    #[test]
    fn a_path_comes_with_a_nul() {
        let bytes =
            |b: &[u8]| Value::Array("y".into(), b.iter().map(|b| Value::Byte(*b)).collect());
        let path = |b| bytes(b).as_bytestring();
        assert_eq!(path(b"/home/a/x y\0").as_deref(), Some(&b"/home/a/x y"[..]));
        assert_eq!(path(b"/home/\xff").as_deref(), Some(&b"/home/\xff"[..]));
        assert_eq!(path(b"/a\0/b\0"), None);
        assert_eq!(path(b"\0"), None);
        assert_eq!(Value::str("/home").as_bytestring(), None);
    }

    #[test]
    fn values_come_back_as_written() {
        let values = vec![
            Value::Bool(true),
            Value::Byte(7),
            Value::I16(-3),
            Value::U16(65535),
            Value::I32(-70000),
            Value::U32(4_000_000_000),
            Value::I64(i64::MIN),
            Value::U64(u64::MAX),
            Value::Double(0.25),
            Value::str("Ünïcode"),
            Value::path("/org/bluez/hci0/dev_AA_BB"),
            Value::Signature("a{sv}".into()),
            Value::dict(vec![
                ("Name", Value::str("AirPods")),
                ("Paired", Value::Bool(false)),
                ("UUIDs", Value::strs(&["a".into(), "b".into()])),
            ]),
            // Empty containers keep their type.
            Value::Array("{oa{sa{sv}}}".into(), vec![]),
            Value::Struct(vec![Value::str("unix-session"), Value::dict(vec![])]),
            Value::variant(Value::variant(Value::U32(5))),
        ];
        assert_eq!(round_trip(&values), Ok(values));
    }

    #[test]
    fn an_element_of_the_wrong_type_is_refused() {
        let wrong = Value::Array("s".into(), vec![Value::U32(1)]);
        assert!(round_trip(&[wrong]).is_err());
    }

    #[test]
    fn dictionaries_are_read_by_name_through_variants() {
        let dict = Value::dict(vec![
            ("Powered", Value::Bool(true)),
            ("Alias", Value::str("Desk")),
            ("RSSI", Value::I16(-60)),
        ]);
        assert_eq!(dict.get("Powered").and_then(Value::as_bool), Some(true));
        assert_eq!(dict.get("Alias").and_then(Value::as_str), Some("Desk"));
        assert_eq!(dict.get("RSSI").and_then(Value::as_i64), Some(-60));
        assert_eq!(dict.get("RSSI").and_then(Value::as_u64), None);
        assert_eq!(dict.get("Missing"), None);
        assert_eq!(dict.signature(), "a{sv}");
    }
}

//! JSON: read through libsystemd's sd-json (in the image anyway, and what
//! systemd itself parses user records with); written by hand – a handful of
//! strings, numbers and flags.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::marker::PhantomData;
use std::ptr;

use crate::Secret;

const SD_JSON_PARSE_SENSITIVE: c_int = 1 << 0;

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_json_parse(
        string: *const c_char,
        flags: c_int,
        ret: *mut *mut c_void,
        line: *mut c_uint,
        column: *mut c_uint,
    ) -> c_int;
    fn sd_json_variant_unref(v: *mut c_void) -> *mut c_void;
    fn sd_json_variant_by_key(v: *mut c_void, key: *const c_char) -> *mut c_void;
    fn sd_json_variant_is_object(v: *mut c_void) -> c_int;
    fn sd_json_variant_is_string(v: *mut c_void) -> c_int;
    fn sd_json_variant_string(v: *mut c_void) -> *const c_char;
    fn sd_json_variant_is_boolean(v: *mut c_void) -> c_int;
    fn sd_json_variant_boolean(v: *mut c_void) -> c_int;
    fn sd_json_variant_is_unsigned(v: *mut c_void) -> c_int;
    fn sd_json_variant_unsigned(v: *mut c_void) -> u64;
    fn sd_json_variant_is_array(v: *mut c_void) -> c_int;
    fn sd_json_variant_elements(v: *mut c_void) -> usize;
    fn sd_json_variant_by_index(v: *mut c_void, index: usize) -> *mut c_void;
}

/// A parsed JSON object, owned.
pub struct Json(*mut c_void);

/// A JSON object inside a [`Json`], borrowed from it.
#[derive(Clone, Copy)]
pub struct Object<'a>(*mut c_void, PhantomData<&'a Json>);

impl Json {
    /// Parses an object. `sensitive`: it carries secrets, which sd-json then
    /// erases from memory when it frees them.
    pub fn parse(text: &str, sensitive: bool) -> Result<Self, String> {
        // The copy may carry secrets: erased on every path.
        let text = CString::new(text).map_err(|e| {
            crate::wipe(&mut e.into_vec());
            "a NUL byte in JSON"
        })?;
        let mut v = ptr::null_mut();
        let flags = if sensitive {
            SD_JSON_PARSE_SENSITIVE
        } else {
            0
        };
        // SAFETY: NUL-terminated input, valid out pointer; on success the
        // variant is ours until sd_json_variant_unref.
        let r = unsafe {
            sd_json_parse(
                text.as_ptr(),
                flags,
                &mut v,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        crate::wipe(&mut text.into_bytes());
        if r < 0 {
            return Err("not valid JSON".into());
        }
        let json = Self(v);
        // SAFETY: a valid variant.
        if unsafe { sd_json_variant_is_object(v) } == 0 {
            return Err("not a JSON object".into());
        }
        Ok(json)
    }

    pub fn object(&self) -> Object<'_> {
        Object(self.0, PhantomData)
    }
}

impl Drop for Json {
    fn drop(&mut self) {
        // SAFETY: the variant parsed in `parse`, not used afterwards.
        unsafe { sd_json_variant_unref(self.0) };
    }
}

impl<'a> Object<'a> {
    fn field(&self, key: &str) -> Option<*mut c_void> {
        let key = CString::new(key).ok()?;
        // SAFETY: a valid object and a NUL-terminated key; the result is
        // borrowed from the object (or null).
        let v = unsafe { sd_json_variant_by_key(self.0, key.as_ptr()) };
        (!v.is_null()).then_some(v)
    }

    /// The string `key`, if it is one.
    pub fn str(&self, key: &str) -> Option<&'a str> {
        let v = self.field(key)?;
        // SAFETY: a valid variant; its string lives as long as the object.
        unsafe {
            if sd_json_variant_is_string(v) == 0 {
                return None;
            }
            CStr::from_ptr(sd_json_variant_string(v)).to_str().ok()
        }
    }

    /// The flag `key`, if it is one.
    pub fn bool(&self, key: &str) -> Option<bool> {
        let v = self.field(key)?;
        // SAFETY: a valid variant.
        unsafe { (sd_json_variant_is_boolean(v) != 0).then(|| sd_json_variant_boolean(v) != 0) }
    }

    /// The unsigned number `key`, if it is one.
    pub fn unsigned(&self, key: &str) -> Option<u64> {
        let v = self.field(key)?;
        // SAFETY: a valid variant.
        unsafe { (sd_json_variant_is_unsigned(v) != 0).then(|| sd_json_variant_unsigned(v)) }
    }

    /// The first element of the array `key`, if it is a string.
    pub fn first_str(&self, key: &str) -> Option<&'a str> {
        let v = self.field(key)?;
        // SAFETY: a valid variant; elements are borrowed from it, their
        // strings live as long as the object.
        unsafe {
            if sd_json_variant_is_array(v) == 0 || sd_json_variant_elements(v) == 0 {
                return None;
            }
            let first = sd_json_variant_by_index(v, 0);
            if first.is_null() || sd_json_variant_is_string(first) == 0 {
                return None;
            }
            CStr::from_ptr(sd_json_variant_string(first)).to_str().ok()
        }
    }

    /// The object `key`, if it is one.
    pub fn object(&self, key: &str) -> Option<Object<'a>> {
        let v = self.field(key)?;
        // SAFETY: a valid variant.
        (unsafe { sd_json_variant_is_object(v) } != 0).then_some(Object(v, PhantomData))
    }

    /// The strings in the array `key`, copied; none if it is no array.
    pub fn strs(&self, key: &str) -> Vec<String> {
        let Some(v) = self.field(key) else {
            return Vec::new();
        };
        // SAFETY: a valid variant; its elements are borrowed from it, their
        // strings copied before it goes.
        unsafe {
            if sd_json_variant_is_array(v) == 0 {
                return Vec::new();
            }
            (0..sd_json_variant_elements(v))
                .map(|i| sd_json_variant_by_index(v, i))
                .filter(|e| !e.is_null() && sd_json_variant_is_string(*e) != 0)
                .map(|e| {
                    CStr::from_ptr(sd_json_variant_string(e))
                        .to_string_lossy()
                        .into_owned()
                })
                .collect()
        }
    }

    /// The objects in the array `key`; none if it is no array.
    pub fn objects(&self, key: &str) -> Vec<Object<'a>> {
        let Some(v) = self.field(key) else {
            return Vec::new();
        };
        // SAFETY: a valid variant; its elements are borrowed from it and
        // live as long as the object.
        unsafe {
            if sd_json_variant_is_array(v) == 0 {
                return Vec::new();
            }
            (0..sd_json_variant_elements(v))
                .map(|i| sd_json_variant_by_index(v, i))
                .filter(|e| !e.is_null() && sd_json_variant_is_object(*e) != 0)
                .map(|e| Object(e, PhantomData))
                .collect()
        }
    }
}

/// `text` as a JSON string, quotes included.
pub fn string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    escape(text, |part| out.push_str(part));
    out
}

/// A secret as a JSON string, quotes included: written into room for the
/// longest escaping (six bytes for each byte, `\u001f`), so it never grows
/// and leaves no copy behind.
pub fn secret_string(text: &str) -> Secret {
    let mut out = Secret::with_capacity(6 * text.len() + 2);
    escape(text, |part| {
        // The room holds every escaping: a part that does not fit is a bug.
        let fits = out.push(part);
        debug_assert!(fits);
    });
    out
}

/// `text` escaped as JSON with its quotes, part by part into `out`.
fn escape(text: &str, mut out: impl FnMut(&str)) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out("\"");
    let mut buf = [0u8; 4];
    for c in text.chars() {
        match c {
            '"' => out("\\\""),
            '\\' => out("\\\\"),
            c if c < ' ' => {
                let b = c as u8;
                let code = [
                    b'\\',
                    b'u',
                    b'0',
                    b'0',
                    HEX[usize::from(b >> 4)],
                    HEX[usize::from(b & 15)],
                ];
                // ASCII only: always UTF-8.
                out(std::str::from_utf8(&code).unwrap_or_default());
            }
            c => out(c.encode_utf8(&mut buf)),
        }
    }
    out("\"");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_strings() {
        assert_eq!(string("joe"), "\"joe\"");
        assert_eq!(string("a\"b\\c\nd"), "\"a\\\"b\\\\c\\u000ad\"");
        assert_eq!(string("Jörg"), "\"Jörg\"");
        for text in ["a\"b\\c\nd\u{1f}", "Jörg", ""] {
            let secret = secret_string(text);
            assert_eq!(secret.expose(), string(text));
        }
    }

    #[test]
    fn reads_what_it_writes() {
        let text = format!(
            "{{\"name\":{},\"admin\":true,\"inner\":{{\"x\":\"y\"}},\"uid\":1000,\
             \"list\":[\"a\",\"b\"]}}",
            string("Jörg \"J\"")
        );
        let json = Json::parse(&text, true).unwrap();
        let object = json.object();
        assert_eq!(object.unsigned("uid"), Some(1000));
        assert_eq!(object.first_str("list"), Some("a"));
        assert_eq!(object.first_str("name"), None, "not an array");
        assert_eq!(object.str("name"), Some("Jörg \"J\""));
        assert_eq!(object.bool("admin"), Some(true));
        assert_eq!(object.object("inner").and_then(|o| o.str("x")), Some("y"));
        assert_eq!(object.str("admin"), None, "not a string");
        assert_eq!(object.str("missing"), None);
        assert!(Json::parse("[1]", false).is_err(), "not an object");
        assert!(Json::parse("{", false).is_err());
    }
}

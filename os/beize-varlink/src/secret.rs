//! Text that must not outlive its use: passwords, the recovery key and the
//! JSON that carries them. Overwritten with zeros when dropped.

use std::fmt;
use std::sync::atomic::{Ordering, compiler_fence};

pub struct Secret(String);

impl Secret {
    pub fn new(text: String) -> Self {
        Self(text)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    /// `parts` one after another, in one allocation of exactly their
    /// length: no copy is left in freed memory, as one would be by
    /// `format!` growing its buffer while it writes.
    pub fn concat(parts: &[&str]) -> Self {
        let mut text = String::with_capacity(parts.iter().map(|p| p.len()).sum());
        for part in parts {
            text.push_str(part);
        }
        Self(text)
    }

    /// Room for `bytes`, filled with [`push`](Secret::push).
    pub fn with_capacity(bytes: usize) -> Self {
        Self(String::with_capacity(bytes))
    }

    /// Appends `text` within the room made: never grows, so never leaves a
    /// copy behind; false, and nothing appended, if it does not fit.
    pub fn push(&mut self, text: &str) -> bool {
        if self.0.len() + text.len() > self.0.capacity() {
            return false;
        }
        self.0.push_str(text);
        true
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        // SAFETY: zeros are valid UTF-8; the string is dropped right after.
        wipe(unsafe { self.0.as_bytes_mut() });
    }
}

/// Overwrites `bytes` with zeros in a way the compiler keeps, although the
/// memory is usually freed right after (a plain `fill(0)` may be dropped).
pub fn wipe(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: a valid, exclusively borrowed byte.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

/// Never printed, not even by accident in an error message.
impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(…)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_not_printed() {
        let secret = Secret::new("hunter22".into());
        assert_eq!(secret.expose(), "hunter22");
        assert_eq!(format!("{secret:?}"), "Secret(…)");
    }

    #[test]
    fn is_built_without_growing() {
        let joined = Secret::concat(&["a", "bc", "ü"]);
        assert_eq!(joined.expose(), "abcü");
        assert_eq!(joined.0.capacity(), joined.0.len());
        let mut pushed = Secret::with_capacity(3);
        assert!(pushed.push("a") && pushed.push("ü"));
        assert!(!pushed.push("b"));
        assert_eq!(pushed.expose(), "aü");
    }
}

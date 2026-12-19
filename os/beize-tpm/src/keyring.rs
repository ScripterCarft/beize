//! The passphrase cache of systemd-cryptsetup in the kernel keyring.
//!
//! systemd-cryptsetup stores a typed passphrase (here: the recovery key) as
//! a "user" key named "cryptsetup" in root's user keyring for 2.5 minutes,
//! NUL-separated if there are several. Reading it needs a service with
//! `KeyringMode=shared`, like systemd-cryptsetup@.service itself.

use std::ffi::{CString, c_char, c_long};
use std::io;

// x86_64 system call numbers; glibc has no wrappers for these.
const SYS_REQUEST_KEY: c_long = 249;
const SYS_KEYCTL: c_long = 250;
const KEYCTL_READ: c_long = 11;
/// No key of that name: nothing was typed in this boot.
const ENOKEY: i32 = 126;

unsafe extern "C" {
    fn syscall(number: c_long, ...) -> c_long;
}

/// The passphrases cached under `name`: every one typed, a mistyped one too.
/// None if there is no such key; a keyring that cannot be read is an error,
/// for "nothing was typed" means that the TPM unlocked.
pub fn cached_passphrases(name: &str) -> Result<Vec<String>, String> {
    read_key(name).or_else(|error| none_or_error(name, &error))
}

fn none_or_error(name: &str, error: &io::Error) -> Result<Vec<String>, String> {
    if error.raw_os_error() == Some(ENOKEY) {
        return Ok(Vec::new());
    }
    Err(format!(
        "reading the key \"{name}\" in the keyring: {error}"
    ))
}

fn read_key(name: &str) -> io::Result<Vec<String>> {
    let kind = CString::new("user")?;
    let description = CString::new(name)?;
    // SAFETY: both strings are NUL-terminated and outlive the call; no
    // callout and no destination keyring are passed.
    let serial = unsafe {
        syscall(
            SYS_REQUEST_KEY,
            kind.as_ptr(),
            description.as_ptr(),
            std::ptr::null::<c_char>(),
            0 as c_long,
        )
    };
    if serial < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buffer = vec![0u8; 4096];
    // SAFETY: the buffer is valid for writes of its length; the kernel writes
    // at most that many bytes and returns the full payload length.
    let length = unsafe {
        syscall(
            SYS_KEYCTL,
            KEYCTL_READ,
            serial,
            buffer.as_mut_ptr(),
            buffer.len(),
        )
    };
    let length = usize::try_from(length)
        .map_err(|_| io::Error::last_os_error())?
        .min(buffer.len());
    buffer.truncate(length);
    let passphrases = buffer
        .split(|&b| b == 0)
        .filter(|passphrase| !passphrase.is_empty())
        .filter_map(|passphrase| String::from_utf8(passphrase.to_vec()).ok())
        .collect();
    buffer.fill(0);
    Ok(passphrases)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_missing_key_means_nothing_was_typed() {
        const EACCES: i32 = 13;
        const EKEYEXPIRED: i32 = 127;
        let said = |code| none_or_error("cryptsetup", &io::Error::from_raw_os_error(code));
        assert_eq!(said(ENOKEY), Ok(Vec::new()));
        assert!(said(EACCES).is_err());
        assert!(said(EKEYEXPIRED).is_err());
    }
}

//! `beize-apps`: apps straight from their vendors (ADR 0039). What an app is
//! stands in its recipe (`recipe`), in the signed `/usr`; the app itself is
//! fetched from the vendor, checked against the vendor's key and unpacked
//! beside the version before it, and never runs a script of its package.
//!
//! - `beize-appsd` decides: installs, updates, goes back, removes, and starts
//!   an app in its sandbox (`io.beize.Apps`). It reads nothing of a vendor's.
//! - `beize-app-fetch` has the network and no rights.
//! - `beize-app-unpack` checks signatures and reads archives, with neither.
//! - `beize-app-names` answers apps what is on the internet, and nothing else.
//! - `beize-app-init` is the first process of an app's sandbox.
//! - `beize-app` is the command, and how the dock starts an app.

pub mod apt;
pub mod asked;
pub mod documents;
pub mod names;
pub mod pair;
pub mod place;
pub mod recipe;
pub mod version;

pub use beize_varlink::client::{Refused, error};

pub const SOCKET: &str = "/run/beize-apps/io.beize.Apps";
pub const INTERFACE: &str = "io.beize.Apps";

/// The two workers, only for `beize-appsd`.
pub const FETCH_SOCKET: &str = "/run/beize-app-fetch/io.beize.AppFetch";
pub const FETCH_INTERFACE: &str = "io.beize.AppFetch";
pub const UNPACK_SOCKET: &str = "/run/beize-app-unpack/io.beize.AppUnpack";
pub const UNPACK_INTERFACE: &str = "io.beize.AppUnpack";
/// Where each puts what it brought (their `CacheDirectory=`): both are
/// `DynamicUser=`, so systemd keeps the directories themselves in
/// `/var/cache/private`.
pub const FETCHED: &str = "/var/cache/beize-app-fetch";
pub const UNPACKED: &str = "/var/cache/beize-app-unpack";
/// The fetcher's, as the unpacker sees it (beize-app-unpack@.service).
pub const FETCHED_SEEN: &str = "/run/fetched";

/// The most a vendor's list of packages may be, and an app's package.
pub const MAX_LIST: u64 = 64 * 1024 * 1024;
pub const MAX_PACKAGE: u64 = 4 * 1024 * 1024 * 1024;

/// An app's id: its recipe's name, the name of its files, and what its
/// windows are called by – no path, no option, nothing a unit's name or a
/// desktop file would have to quote.
pub fn valid_id(id: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    (1..=64).contains(&id.len())
        && id.bytes().all(|b| plain(b) || b == b'-')
        && id.bytes().next().is_some_and(plain)
}

/// A SHA-256, in small hex digits.
pub fn valid_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A path below a server's or a package's root: relative, and never up.
pub fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1024
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
        && path
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'?' | b'#' | b'\\' | b'"' | b'\''))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_a_plain_name() {
        for good in ["brave-origin", "1password", "x"] {
            assert!(valid_id(good), "{good}");
        }
        for bad in ["", "-x", "Brave", "a/b", "..", "a.b", "a b", "a\n", "é"] {
            assert!(!valid_id(bad), "{bad:?}");
        }
        assert!(!valid_id(&"a".repeat(65)));
    }

    #[test]
    fn a_path_stays_below_its_root() {
        assert!(valid_path("pool/main/b/brave_1.0~rc1+2_amd64.deb"));
        for bad in [
            "",
            "/etc/passwd",
            "a/../b",
            "..",
            "a//b",
            "a/",
            "./a",
            "a?b",
            "a#b",
            "a b",
            "a\nb",
        ] {
            assert!(!valid_path(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_checksum_is_64_small_hex_digits() {
        assert!(valid_sha256(&"0af9".repeat(16)));
        assert!(!valid_sha256(&"0AF9".repeat(16)));
        assert!(!valid_sha256("0af9"));
    }
}

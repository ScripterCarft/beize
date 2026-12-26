//! `beize-update`: how Beize updates itself (ADR 0020). Like
//! softwareupdated on the Mac, one service decides: `beize-updated` installs
//! a release only if the update key signed its list, it is newer than the
//! running version and every file matches the list; systemd-sysupdate then
//! writes it into the free `/usr` slot and puts its UKI on the ESP.
//!
//! Fetching is a service of its own, `beize-update-fetch`: without
//! privileges, with only the network and a cache. It checks the list too, so
//! a wrong source cannot make it download gigabytes; `beize-updated` checks
//! its own copy again before anything is written.

pub mod blocks;
pub mod crypto;
pub mod list;

use std::fs;

pub use beize_service::{Caller, read_limited, serve};
pub use beize_update_client::{INTERFACE, Refused, SOCKET, call, error};
use beize_varlink::json;

/// The public update key; the image of each key set carries its own.
pub const KEY: &str = "/usr/lib/beize/update.pub.pem";
pub const OS_RELEASE: &str = "/usr/lib/os-release";
/// A release's list and the update key's signature of it.
pub const LIST: &str = "SHA256SUMS";
pub const SIGNATURE: &str = "SHA256SUMS.sig";
/// Where the fetcher puts a release (its CacheDirectory).
pub const CACHE: &str = "/var/cache/beize-update";
/// Where `beize-updated` puts a release together: the only source
/// systemd-sysupdate installs from (bz's `layout::UPDATE_SOURCE_DIR`).
pub const VERIFIED: &str = "/var/lib/beize-update/verified";

/// The fetcher, only for the updater: `List`, `Get`, `Clear`.
pub const FETCH_SOCKET: &str = "/run/beize-update-fetch/io.beize.UpdateFetch";
pub const FETCH_INTERFACE: &str = "io.beize.UpdateFetch";

/// The running version, from `/usr/lib/os-release`.
pub fn running_version() -> Result<String, String> {
    let text = fs::read_to_string(OS_RELEASE).map_err(|e| format!("{OS_RELEASE}: {e}"))?;
    list::image_version(&text)
        .filter(|v| list::valid_version(v))
        .map(str::to_owned)
        .ok_or_else(|| format!("{OS_RELEASE} has no valid IMAGE_VERSION"))
}

/// The running variant (ADR 0025), from `/usr/lib/os-release`.
pub fn running_variant() -> Result<String, String> {
    let text = fs::read_to_string(OS_RELEASE).map_err(|e| format!("{OS_RELEASE}: {e}"))?;
    list::variant_id(&text)
        .filter(|v| list::valid_variant(v))
        .map(str::to_owned)
        .ok_or_else(|| format!("{OS_RELEASE} has no valid VARIANT_ID"))
}

/// Checks `list` against `signature` with the update key in `/usr` and
/// against the running variant, and that it is newer than `than`; the
/// release it describes.
pub fn check_list(list: &[u8], signature: &[u8], than: &str) -> Result<list::List, Refused> {
    let key = fs::read(KEY).map_err(|e| Refused::failed(format!("{KEY}: {e}")))?;
    match crypto::verify(&key, list, signature) {
        Ok(true) => {}
        Ok(false) => {
            return Err(Refused(
                error::UNTRUSTED,
                "the list is not signed with the update key".into(),
            ));
        }
        Err(e) => return Err(Refused::failed(e)),
    }
    let text = std::str::from_utf8(list)
        .map_err(|_| Refused(error::UNTRUSTED, "the list is not text".into()))?;
    let variant = running_variant().map_err(Refused::failed)?;
    let release = list::List::parse(text, &variant).map_err(|e| Refused(error::UNTRUSTED, e))?;
    if !list::newer(&release.version, than) {
        return Err(Refused(
            error::NO_UPDATE,
            format!("the source offers {}, here is {than}", release.version),
        ));
    }
    Ok(release)
}

/// `version` as reply parameters.
pub fn version_reply(version: &str) -> String {
    format!("\"version\":{}", json::string(version))
}

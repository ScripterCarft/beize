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
use std::io::Read;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

pub use beize_update_client::{INTERFACE, MAX_MESSAGE, Refused, SOCKET, call, error};
use beize_varlink::json::{self, Json};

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

/// Reads at most `max` bytes of `reader`; more is an error.
pub fn read_limited(reader: impl Read, max: u64, what: &str) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    reader
        .take(max + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("reading {what}: {e}"))?;
    if data.len() as u64 > max {
        return Err(format!("{what} is larger than {max} bytes"));
    }
    Ok(data)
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

/// Who asks a service, and the way back.
pub struct Caller {
    pub uid: u32,
    /// The process, for polkit.
    pub pidfd: OwnedFd,
    stream: UnixStream,
}

impl Caller {
    /// Tells how far it is, in bytes, before the reply (`continues`); whether
    /// the caller is still there.
    pub fn progress(&self, bytes: u64) -> bool {
        let text = format!("{{\"parameters\":{{\"bytes\":{bytes}}},\"continues\":true}}");
        beize_varlink::write_message(&mut &self.stream, &text).is_ok()
    }
}

/// Serves one connection on stdin (socket activation, Accept=yes): reads
/// one request, answers it with `handle` (method, parameters, caller), and
/// ends.
pub fn serve(
    interface: &str,
    handle: impl FnOnce(&str, json::Object, &Caller) -> Result<String, Refused>,
) -> std::process::ExitCode {
    let mut stream = beize_varlink::follow::accepted();
    let reply = match request(&mut stream, interface) {
        Ok((request, caller)) => {
            let object = request.object();
            let method = beize_varlink::method(object, interface).unwrap_or("");
            // Varlink lets a call without parameters leave them out, as
            // varlinkctl does: then the request has none of their names.
            let params = object.object("parameters").unwrap_or(object);
            match handle(method, params, &caller) {
                Ok(params) => format!("{{\"parameters\":{{{params}}}}}"),
                Err(Refused(name, reason)) => {
                    eprintln!("{method}: {reason}");
                    beize_varlink::error_message(interface, name, &reason)
                }
            }
        }
        Err(reason) => {
            eprintln!("{reason}");
            beize_varlink::error_message(interface, error::FAILED, &reason)
        }
    };
    // Whoever does not wait for the answer misses it; what was asked is done.
    if let Err(e) = beize_varlink::write_message(&mut stream, &reply) {
        eprintln!("the caller did not wait for the answer: {e}");
    }
    std::process::ExitCode::SUCCESS
}

fn request(stream: &mut UnixStream, interface: &str) -> Result<(Json, Caller), String> {
    let who = |e: std::io::Error| format!("who called: {e}");
    let caller = Caller {
        uid: beize_varlink::peer_uid(stream).map_err(who)?,
        pidfd: beize_varlink::peer_pidfd(stream).map_err(who)?,
        stream: stream.try_clone().map_err(who)?,
    };
    let text = beize_varlink::read_message(stream, MAX_MESSAGE)
        .map_err(|e| format!("{interface}: {e}"))?
        .ok_or("the connection ended without a request")?;
    Ok((Json::parse(text.expose(), false)?, caller))
}

/// `version` as reply parameters.
pub fn version_reply(version: &str) -> String {
    format!("\"version\":{}", json::string(version))
}

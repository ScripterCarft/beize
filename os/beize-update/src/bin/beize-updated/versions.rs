//! Which versions are here, by their UKIs on the ESP, and what the firmware
//! and systemd-boot start next.

use std::fs;

use beize_efivars as efivars;
use beize_update::Refused;
use beize_update::list::{newer, valid_version};

/// Where the UKIs lie.
pub const UKI_DIR: &str = "/boot/EFI/Linux";

/// The firmware's variables of what it starts (UEFI 2.11, 3.3).
const CURRENT: &str = "/sys/firmware/efi/efivars/BootCurrent-8be4df61-93ca-11d2-aa0d-00e098032b8c";
const NEXT: &str = "/sys/firmware/efi/efivars/BootNext-8be4df61-93ca-11d2-aa0d-00e098032b8c";
/// systemd-boot's, set for a start that counts its tries.
const COUNT_PATH: &str =
    "/sys/firmware/efi/efivars/LoaderBootCountPath-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f";

/// Whether this start counts as one of its version's tries.
pub fn counted() -> bool {
    fs::read(COUNT_PATH).is_ok_and(|value| value.len() > 4)
}

/// The firmware starts next what it started now, once: Beize, not whichever
/// system is first in its order.
pub fn beize_starts_next() -> Result<(), String> {
    let value = fs::read(CURRENT).map_err(|e| format!("{CURRENT}: {e}"))?;
    // Four bytes of attributes, then the entry's number.
    match value.get(4..) {
        Some(entry) if entry.len() == 2 => efivars::write(NEXT, entry),
        _ => Err(format!("{CURRENT}: {} bytes", value.len())),
    }
}

/// The UKI of a version that has started (ADR 0007).
pub fn uki_name(version: &str) -> String {
    format!("beize_{version}.efi")
}

/// The versions here, each with the tries it has left; None once it started.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Versions(Vec<(String, Option<u32>)>);

impl Versions {
    pub fn read() -> Result<Versions, Refused> {
        let failed = |e| Refused::failed(format!("{UKI_DIR}: {e}"));
        let mut names = Vec::new();
        for entry in fs::read_dir(UKI_DIR).map_err(failed)? {
            names.push(entry.map_err(failed)?.file_name());
        }
        Ok(Self::of(names.iter().filter_map(|name| name.to_str())))
    }

    /// `beize_<v>.efi`, `beize_<v>+<left>[-<done>].efi`.
    fn of<'a>(names: impl Iterator<Item = &'a str>) -> Versions {
        let parse = |name: &str| {
            let rest = name.strip_prefix("beize_")?.strip_suffix(".efi")?;
            let (version, left) = match rest.split_once('+') {
                Some((version, tries)) => (version, Some(tries.split('-').next()?.parse().ok()?)),
                None => (rest, None),
            };
            valid_version(version).then(|| (version.to_owned(), left))
        };
        Versions(names.filter_map(parse).collect())
    }

    /// Whether systemd-boot would start `version`.
    pub fn starts(&self, version: &str) -> bool {
        self.0
            .iter()
            .any(|(v, left)| v == version && *left != Some(0))
    }

    fn newest_of(&self, keep: impl Fn(&str, Option<u32>) -> bool) -> Option<String> {
        let mut newest: Option<&String> = None;
        for (version, left) in &self.0 {
            if keep(version, *left) && newest.is_none_or(|n| newer(version, n)) {
                newest = Some(version);
            }
        }
        newest.cloned()
    }

    /// The version that starts next, if it is not the one that runs: newer,
    /// and not the one the owner `left`.
    pub fn ready(&self, running: &str, left: Option<&str>) -> Option<String> {
        self.newest_of(|v, tries| newer(v, running) && left != Some(v) && tries != Some(0))
    }

    /// A newer version that used up its tries.
    pub fn worn_out(&self, running: &str) -> Option<String> {
        self.newest_of(|v, tries| newer(v, running) && tries == Some(0))
    }

    /// The version the owner can go back to: older, and it has started.
    pub fn previous(&self, running: &str) -> Option<String> {
        self.newest_of(|v, tries| newer(running, v) && tries.is_none())
    }

    /// The newest of all here, started or not, and of what the owner `left`:
    /// only something newer is worth fetching.
    pub fn newest(&self, running: &str, left: Option<&str>) -> String {
        let mut newest = self.newest_of(|_, _| true).unwrap_or_default();
        for other in [Some(running), left].into_iter().flatten() {
            if newest.is_empty() || newer(other, &newest) {
                newest = other.to_owned();
            }
        }
        newest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn versions(names: &[&str]) -> Versions {
        Versions::of(names.iter().copied())
    }

    #[test]
    fn a_version_without_tries_does_not_start() {
        for (name, version, starts) in [
            ("beize_0.7.efi", "0.7", true),
            ("beize_0.7+3-0.efi", "0.7", true),
            ("beize_0.7+1.efi", "0.7", true),
            ("beize_0.7+0-3.efi", "0.7", false),
            ("beize_0.7.1+3-0.efi", "0.7", false),
            ("beize_0.7+x.efi", "0.7", false),
            ("beize_0.7.efi.new", "0.7", false),
        ] {
            assert_eq!(versions(&[name]).starts(version), starts, "{name}");
        }
    }

    #[test]
    fn says_what_waits_and_what_did_not_start() {
        let some = |v: &str| Some(v.to_owned());
        // An update waits.
        let v = versions(&["beize_0.6.efi", "beize_0.7+3-0.efi"]);
        assert_eq!(v.ready("0.6", None), some("0.7"));
        assert_eq!(v.worn_out("0.6"), None);
        assert_eq!(v.newest("0.6", None), "0.7");
        // It did not start: neither waiting nor fetched again.
        let v = versions(&["beize_0.6.efi", "beize_0.7+0-3.efi"]);
        assert_eq!(v.ready("0.6", None), None);
        assert_eq!(v.worn_out("0.6"), some("0.7"));
        assert_eq!(v.newest("0.6", None), "0.7");
        // It runs, and the owner can go back.
        let v = versions(&["beize_0.6.efi", "beize_0.10.efi"]);
        assert_eq!(v.previous("0.10"), some("0.6"));
        assert_eq!(v.previous("0.6"), None);
        assert_eq!((v.ready("0.10", None), v.worn_out("0.10")), (None, None));
        // They did: what they left is there and does not wait.
        assert_eq!(v.ready("0.6", Some("0.10")), None);
        assert_eq!(v.newest("0.6", Some("0.10")), "0.10");
        // From a stick they then chose one between the two: it waits.
        let v = versions(&["beize_0.6.efi", "beize_0.8+3-0.efi"]);
        assert_eq!(v.ready("0.6", Some("0.10")), some("0.8"));
        assert_eq!(v.newest("0.6", Some("0.10")), "0.10");
        // Alone here, as after an installation.
        let v = versions(&["beize_0.6.efi"]);
        assert_eq!(v.newest("0.6", None), "0.6");
        assert_eq!(versions(&[]).newest("0.6", None), "0.6");
        assert_eq!(v.previous("0.6"), None);
    }
}

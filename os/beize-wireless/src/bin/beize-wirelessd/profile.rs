//! A saved network's passphrase, read from its iwd profile
//! (`iwd.network(5)`, `[Security] Passphrase=`): iwd never gives
//! passphrases over D-Bus, its profiles are the administrator's to read.
//! Only for `ShowPassword`, after polkit asked for an administrator: the
//! service sees nothing of the file system but `/var/lib/iwd`, read-only,
//! and reads it with `CAP_DAC_READ_SEARCH` (its unit).

use std::fs;
use std::path::PathBuf;

use beize_varlink::Secret;
use beize_wireless::Security;

/// Where iwd keeps its profiles (`--localstatedir=/var`).
const STORAGE: &str = "/var/lib/iwd";

/// The profile's file for the network `ssid`, as iwd names it
/// (`storage.c`, `storage_get_network_file_path`): the name itself if it is
/// only letters, digits, `-`, `_` and spaces, else `=` and its bytes in hex.
fn path(ssid: &str, security: Security) -> PathBuf {
    let plain = ssid
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-_ ".contains(&b));
    let name = if plain {
        ssid.to_owned()
    } else {
        let hex: String = ssid.bytes().map(|b| format!("{b:02x}")).collect();
        format!("={hex}")
    };
    PathBuf::from(STORAGE).join(format!("{name}.{}", security.name()))
}

/// The passphrase saved for `ssid`; None if its profile holds only the key
/// derived from it (`PreSharedKey=`) or none.
pub fn passphrase(ssid: &str, security: Security) -> Result<Option<Secret>, String> {
    let file = path(ssid, security);
    let text =
        Secret::new(fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?);
    Ok(read(text.expose()))
}

/// `Passphrase=` of the `[Security]` group.
fn read(profile: &str) -> Option<Secret> {
    let mut security = false;
    for line in profile.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            security = line == "[Security]";
        } else if security && let Some(value) = line.strip_prefix("Passphrase=") {
            return Some(Secret::new(value.to_owned()));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_profiles_as_iwd() {
        assert_eq!(
            path("Home Net_5-G", Security::Psk),
            PathBuf::from("/var/lib/iwd/Home Net_5-G.psk")
        );
        assert_eq!(
            path("Café", Security::Psk),
            PathBuf::from("/var/lib/iwd/=436166c3a9.psk")
        );
        assert_eq!(
            path("a.b", Security::Open),
            PathBuf::from("/var/lib/iwd/=612e62.open")
        );
    }

    #[test]
    fn reads_the_passphrase_of_its_group() {
        let profile = "[Settings]\nAutoConnect=true\n\n[Security]\nPreSharedKey=ab12\n\
                       Passphrase=pass word=1\n";
        assert_eq!(
            read(profile).as_ref().map(Secret::expose),
            Some("pass word=1")
        );
        assert!(read("[Security]\nPreSharedKey=ab12\n").is_none());
        assert!(read("[Settings]\nPassphrase=elsewhere\n").is_none());
    }
}

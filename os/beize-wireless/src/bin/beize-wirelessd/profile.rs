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

/// `Passphrase=` of the `[Security]` group, read as iwd reads it – ell's
/// `l_settings` (`settings.c`): blanks at a line's start, before the `=`
/// and after it fall away, the rest of the line is the value as written,
/// and that is unescaped (`unescape_value`). iwd wrote it escaped
/// (`escape_value`): so a passphrase with a backslash or blanks at its
/// start or end shows as it is.
fn read(profile: &str) -> Option<Secret> {
    let blank = [' ', '\t'];
    let mut security = false;
    for line in profile.split('\n') {
        let line = line.trim_start_matches(blank);
        if line.starts_with('[') {
            security = line.trim_end_matches(blank) == "[Security]";
        } else if security
            && !line.starts_with('#')
            && let Some((key, value)) = line.split_once('=')
            && key.trim_end_matches(blank) == "Passphrase"
        {
            return unescape(value.trim_start_matches(blank));
        }
    }
    None
}

/// ell's `unescape_value`: `\s`, `\t`, `\n`, `\r` and `\\`; any other
/// escape makes the value unreadable, as it does for iwd. Never longer than
/// what it reads: written into room of that size, without a copy.
fn unescape(value: &str) -> Option<Secret> {
    let mut out = Secret::with_capacity(value.len());
    let mut chars = value.chars();
    let mut buf = [0u8; 4];
    while let Some(c) = chars.next() {
        let c = match c {
            '\\' => match chars.next()? {
                's' => ' ',
                't' => '\t',
                'n' => '\n',
                'r' => '\r',
                '\\' => '\\',
                _ => return None,
            },
            c => c,
        };
        if !out.push(c.encode_utf8(&mut buf)) {
            return None;
        }
    }
    Some(out)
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

    /// What ell's `escape_value` writes, read back as iwd does: a backslash,
    /// blanks at the start, a blank at the end, a tab inside.
    #[test]
    fn reads_the_passphrase_as_ell_wrote_it() {
        let cases = [
            ("Passphrase=a\\\\b", "a\\b"),
            ("Passphrase=\\s\\slead", "  lead"),
            ("Passphrase=trail ", "trail "),
            ("  Passphrase =  in\tside", "in\tside"),
        ];
        for (line, passphrase) in cases {
            let profile = format!("[Security]\n{line}\n");
            assert_eq!(
                read(&profile).as_ref().map(Secret::expose),
                Some(passphrase),
                "{line}"
            );
        }
        assert!(read("[Security]\nPassphrase=bad\\q\n").is_none());
        assert!(read("[Security]\n#Passphrase=commented\n").is_none());
    }
}

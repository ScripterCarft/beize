//! The network of an app (ADR 0039 §3): one of its own, whose only card is a
//! cable to this computer. What it sends goes out from there with the
//! computer's address; the firewall lets it into the internet, not to what is
//! at home nor to this computer (`firewall.nft`). In it the app sees its
//! cable and its own ports: no other's, no neighbour, no address of a card,
//! none of the system's sockets.
//!
//! The network is a unit, `beize-app-net@<number>.service`, as long as the
//! app runs. The number stays the app's until the computer restarts.

use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::Path;

/// `<number>` → the app's unit: made at once or not at all, so two apps that
/// start together never get the same.
const NUMBERS: &str = "/run/beize-apps/networks";
/// The third number of an address, 198.18.<number>.2; 0 is what is the same
/// for all apps.
const LAST: u8 = 250;
/// Whom an app asks for names (`beize-app-net@.service`), as resolv.conf.
pub const NAMES: &str = "/usr/lib/beize/app-resolv.conf";

pub struct Network {
    pub unit: String,
    pub namespace: String,
}

/// The network of the app that runs as `unit`.
pub fn network(unit: &str) -> io::Result<Network> {
    let number = number(Path::new(NUMBERS), unit)?;
    Ok(Network {
        unit: format!("beize-app-net@{number}.service"),
        namespace: format!("/run/netns/beize-app-{number}"),
    })
}

fn number(numbers: &Path, unit: &str) -> io::Result<u8> {
    fs::create_dir_all(numbers)?;
    for number in 1..=LAST {
        let place = numbers.join(number.to_string());
        match symlink(unit, &place) {
            Ok(()) => return Ok(number),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if fs::read_link(&place)?.as_os_str() == unit {
                    return Ok(number);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other(format!(
        "{LAST} apps have a network already"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_keeps_its_number_and_nobody_else_has_it() {
        let place = std::env::temp_dir().join(format!("beize-net-{}", std::process::id()));
        let _ = fs::remove_dir_all(&place);
        let of = |unit: &str| number(&place, unit).unwrap();
        assert_eq!((of("app-a@1000.service"), of("app-b@1000.service")), (1, 2));
        assert_eq!((of("app-a@1000.service"), of("app-a@1001.service")), (1, 3));
        fs::remove_dir_all(&place).unwrap();
    }
}

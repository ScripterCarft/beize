//! The screens there are and the I²C bus of each, as the kernel's DRM lists
//! them in `/sys/class/drm`: a connector's own adapter lies in its directory
//! (DisplayPort's AUX channel) or is its `ddc` link (HDMI, DVI). Never by
//! trying buses: on others – the mainboard's SMBus – lie memory modules and
//! voltage regulators.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

/// A connected screen: its connector's name and its bus' device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub device: PathBuf,
}

/// The screens now.
pub fn now() -> Vec<Found> {
    scan(Path::new("/sys/class/drm"))
}

/// The connected screens with a bus, by name. Of several connected ones
/// those that show a picture: Beize shows one so far (ADR 0029).
fn scan(drm: &Path) -> Vec<Found> {
    let says = |dir: &Path, file: &str, what: &str| {
        fs::read_to_string(dir.join(file)).is_ok_and(|s| s.trim() == what)
    };
    let mut connected: Vec<(PathBuf, String)> = fs::read_dir(drm)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            // `card1-DP-1`.
            let name = entry.file_name().into_string().ok()?;
            let (card, connector) = name.split_once('-')?;
            card.strip_prefix("card")?.parse::<u32>().ok()?;
            Some((entry.path(), connector.to_owned()))
        })
        .filter(|(dir, _)| says(dir, "status", "connected"))
        .collect();
    if connected.len() > 1 {
        connected.retain(|(dir, _)| says(dir, "enabled", "enabled"));
    }
    let mut found: Vec<Found> = connected
        .into_iter()
        .filter_map(|(dir, name)| {
            Some(Found {
                name,
                device: Path::new("/dev").join(bus(&dir)?),
            })
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// The name of a connector's I²C adapter (`i2c-5`).
fn bus(connector: &Path) -> Option<String> {
    let own = fs::read_dir(connector)
        .ok()?
        .flatten()
        .find_map(|entry| adapter(&entry.file_name()));
    own.or_else(|| {
        let ddc = fs::canonicalize(connector.join("ddc")).ok()?;
        adapter(ddc.file_name()?)
    })
}

fn adapter(name: &OsStr) -> Option<String> {
    let name = name.to_str()?;
    name.strip_prefix("i2c-")?.parse::<u32>().ok()?;
    Some(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sys(PathBuf);

    impl Sys {
        fn new(test: &str) -> Sys {
            let dir =
                std::env::temp_dir().join(format!("beize-screens-{test}-{}", std::process::id()));
            fs::create_dir_all(dir.join("drm/card1")).unwrap();
            Sys(dir)
        }

        fn connector(&self, name: &str, status: &str, enabled: &str) -> PathBuf {
            let dir = self.0.join("drm").join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("status"), format!("{status}\n")).unwrap();
            fs::write(dir.join("enabled"), format!("{enabled}\n")).unwrap();
            dir
        }

        fn scan(&self) -> Vec<(String, String)> {
            scan(&self.0.join("drm"))
                .into_iter()
                .map(|f| (f.name, f.device.display().to_string()))
                .collect()
        }
    }

    impl Drop for Sys {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn found(name: &str, device: &str) -> (String, String) {
        (name.into(), device.into())
    }

    #[test]
    fn displayport_has_its_own_bus_and_hdmi_a_link() {
        let sys = Sys::new("buses");
        // Connected, its picture not set up yet: the only one counts.
        let dp = sys.connector("card1-DP-1", "connected", "disabled");
        fs::create_dir(dp.join("i2c-7")).unwrap();
        fs::create_dir(dp.join("drm_dp_aux0")).unwrap();
        let off = sys.connector("card1-DP-2", "disconnected", "disabled");
        fs::create_dir(off.join("i2c-8")).unwrap();
        assert_eq!(sys.scan(), [found("DP-1", "/dev/i2c-7")]);

        fs::write(dp.join("status"), "disconnected\n").unwrap();
        let hdmi = sys.connector("card1-HDMI-A-1", "connected", "enabled");
        fs::create_dir_all(sys.0.join("pci/i2c-3")).unwrap();
        std::os::unix::fs::symlink(sys.0.join("pci/i2c-3"), hdmi.join("ddc")).unwrap();
        assert_eq!(sys.scan(), [found("HDMI-A-1", "/dev/i2c-3")]);
    }

    #[test]
    fn a_screen_without_a_bus_is_not_found() {
        let sys = Sys::new("none");
        let dir = sys.connector("card0-Virtual-1", "connected", "enabled");
        fs::create_dir(dir.join("i2c-odd")).unwrap();
        assert!(sys.scan().is_empty());
        assert!(scan(Path::new("/nonexistent")).is_empty());
    }

    #[test]
    fn of_several_the_one_with_a_picture() {
        let sys = Sys::new("several");
        for (name, enabled, i2c) in [
            ("card1-DP-1", "disabled", "i2c-4"),
            ("card1-DP-2", "enabled", "i2c-5"),
        ] {
            let dir = sys.connector(name, "connected", enabled);
            fs::create_dir(dir.join(i2c)).unwrap();
        }
        assert_eq!(sys.scan(), [found("DP-2", "/dev/i2c-5")]);
    }
}

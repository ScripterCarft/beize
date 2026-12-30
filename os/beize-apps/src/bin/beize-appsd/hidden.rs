//! What the kernel says of the computer, and what of it an app sees (ADR 0039
//! §3): the graphics card it draws with and how many processors there are.
//! The rest names the computer – serial numbers, network addresses, what is
//! plugged in – and no app needs it.
//!
//! `/sys` is that of [`HIDDEN`] (`beize-sandbox.conf`), and the card is put
//! in here. Of `/proc` all but [`SEEN`] is covered, so what a new kernel adds is
//! hidden until somebody names it. What programs that look around ask for
//! first is not covered but replaced by something empty of [`HIDDEN`]:
//! `beize-app-watch` notes who opens it.

use std::fs;
use std::io;
use std::os::unix::fs::{FileTypeExt, MetadataExt, symlink};
use std::path::{Path, PathBuf};

use beize_apps::place::HIDDEN;

/// Of `/proc`, beside an app's own processes: what programs reckon with.
/// `net` and `mounts` lead to the process's own.
const SEEN: [&str; 13] = [
    "cpuinfo",
    "filesystems",
    "loadavg",
    "meminfo",
    "mounts",
    "net",
    "self",
    "stat",
    "sys",
    "sysvipc",
    "thread-self",
    "uptime",
    "version",
];
/// Links as `/sys/dev/char` has them, of the graphics cards alone.
const CARDS: &str = "/run/beize-apps/cards";

#[derive(Default)]
pub struct Hidden {
    /// What is put into the sandbox, only to read, and where.
    pub shown: Vec<(PathBuf, PathBuf)>,
    /// What nobody in there may enter.
    pub closed: Vec<PathBuf>,
}

/// For the sandbox of an app that draws with `cards` (`/dev/dri/renderD*`).
pub fn hidden(cards: &[PathBuf]) -> io::Result<Hidden> {
    let mut hidden = Hidden::default();
    for entry in fs::read_dir("/proc")? {
        let name = entry?.file_name();
        let known = name.to_str().is_some_and(|name| {
            SEEN.contains(&name) || name.starts_with(|c: char| c.is_ascii_digit())
        });
        if known {
            continue;
        }
        let place = Path::new("/proc").join(&name);
        let empty = Path::new(HIDDEN).join("proc").join(&name);
        if empty.exists() {
            hidden.shown.push((empty, place));
        } else {
            hidden.closed.push(place);
        }
    }
    // New at each start of the computer, the same for all apps: two could
    // tell by it that they run on the same one.
    let boot = "sys/kernel/random/boot_id";
    hidden.shown.push((
        Path::new(HIDDEN).join("proc").join(boot),
        Path::new("/proc").join(boot),
    ));
    hidden.closed.push("/proc/sys/dev".into());
    for card in cards {
        // One that is odd, or just being unplugged, keeps no app from its start.
        if let Err(e) = graphics(card, &mut hidden) {
            eprintln!("{}: {e}", card.display());
        }
    }
    if !cards.is_empty() {
        hidden.shown.push((CARDS.into(), "/sys/dev/char".into()));
    }
    Ok(hidden)
}

/// The card's own directory, which Mesa finds through its device's number,
/// without the screens at it: their EDID has a serial number.
fn graphics(card: &Path, hidden: &mut Hidden) -> io::Result<()> {
    let found = fs::metadata(card)?;
    if !found.file_type().is_char_device() {
        return Ok(());
    }
    let number = format!(
        "{}:{}",
        libc::major(found.rdev()),
        libc::minor(found.rdev())
    );
    let link = Path::new("/sys/dev/char").join(&number);
    let device = fs::canonicalize(link.join("device"))?;
    let to = fs::read_link(&link)?;
    fs::create_dir_all(CARDS)?;
    link_as(&number, &to)?;
    for entry in fs::read_dir(device.join("drm"))? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with("card") {
            // The compositor names the card by this number, too, and it leads
            // to the same one.
            link_as(fs::read_to_string(entry.path().join("dev"))?.trim(), &to)?;
            hidden.closed.push(entry.path());
        }
    }
    // AMD's serial numbers.
    let serials = ["unique_id", "serial_number"].map(|name| device.join(name));
    hidden
        .closed
        .extend(serials.into_iter().filter(|s| s.exists()));
    hidden.shown.push((device.clone(), device));
    Ok(())
}

fn link_as(number: &str, to: &Path) -> io::Result<()> {
    let own = Path::new(CARDS).join(number);
    if fs::read_link(&own).is_ok_and(|now| now == to) {
        return Ok(());
    }
    let _ = fs::remove_file(&own);
    match symlink(to, &own) {
        // Another app starts at the same time.
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        made => made,
    }
}

//! What the shell knows of an app: its name and icon, from its desktop
//! file (`beize_systemd::desktop`, which starts it by it too). Without a
//! desktop file the id stands in for the name.
//!
//! The icon (`Icon=`) is a file, or a name looked up in the hicolor theme as
//! the Icon Theme Specification does – Beize has no other theme – and then
//! in `/usr/share/pixmaps`. Beize's own apps draw their symbols themselves
//! (`AppIcon`, ADR 0028 §8).

use std::path::{Path, PathBuf};

use beize_systemd::desktop;
use beize_ui::IconFiles;

/// What the shell knows of an app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct App {
    pub name: String,
    /// Its icon's files, PNG or SVG, each size the theme has: which is
    /// drawn depends on the pixels (`IconFiles::file`), so on the screen.
    pub icon: Option<IconFiles>,
}

/// The app `app_id`, as its desktop file has it.
pub fn app(app_id: &str) -> App {
    let dirs = desktop::data_dirs();
    let entry = desktop::find(app_id)
        .map(|(_, entry)| entry)
        .unwrap_or_default();
    App {
        name: entry.name.unwrap_or_else(|| app_id.to_owned()),
        icon: entry.icon.and_then(|icon| find_icon(&icon, &dirs)),
    }
}

/// An icon by its desktop file's `Icon=`: a file as it is; a name in the
/// hicolor theme of each data directory – every size there, the earlier
/// data directory first, so it wins a tie (`IconFiles::file`) –, else in
/// `/usr/share/pixmaps`.
fn find_icon(icon: &str, dirs: &[PathBuf]) -> Option<IconFiles> {
    let path = Path::new(icon);
    if path.is_absolute() {
        return path.is_file().then(|| IconFiles::one(path.to_owned()));
    }
    if icon.is_empty() || icon.contains('/') {
        return None;
    }
    let mut files = Vec::new();
    for dir in dirs {
        let theme = dir.join("icons/hicolor");
        let Ok(sizes) = std::fs::read_dir(&theme) else {
            continue;
        };
        for sized in sizes.flatten() {
            let Some(pixels) = sized.file_name().to_str().and_then(pixels) else {
                continue;
            };
            for extension in ["png", "svg"] {
                let file = sized
                    .path()
                    .join("apps")
                    .join(format!("{icon}.{extension}"));
                if file.is_file() {
                    files.push((pixels, file));
                }
            }
        }
    }
    IconFiles::new(files).or_else(|| {
        ["png", "svg"]
            .iter()
            .map(|extension| Path::new("/usr/share/pixmaps").join(format!("{icon}.{extension}")))
            .find(|file| file.is_file())
            .map(IconFiles::one)
    })
}

/// The pixels of a hicolor directory: `48x48` 48, `24x24@2` 48,
/// `scalable` any (None); others are not sizes.
fn pixels(name: &str) -> Option<Option<u32>> {
    if name == "scalable" {
        return Some(None);
    }
    let (square, scale) = match name.split_once('@') {
        Some((square, scale)) => (square, scale.parse::<u32>().ok()?),
        None => (name, 1),
    };
    let (w, h) = square.split_once('x')?;
    let (w, h): (u32, u32) = (w.parse().ok()?, h.parse().ok()?);
    if w != h {
        return None;
    }
    Some(Some(w.checked_mul(scale)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_desktop_file_the_id_is_the_name() {
        assert_eq!(app("beize-no-such-app").name, "beize-no-such-app");
        assert_eq!(app("../etc/passwd").name, "../etc/passwd");
    }

    #[test]
    fn hicolor_directories_name_their_pixels() {
        assert_eq!(pixels("48x48"), Some(Some(48)));
        assert_eq!(pixels("24x24@2"), Some(Some(48)));
        assert_eq!(pixels("scalable"), Some(None));
        assert_eq!(pixels("48x32"), None);
        assert_eq!(pixels("symbolic"), None);
        assert_eq!(pixels("4294967295x4294967295@2"), None);
    }

    #[test]
    fn the_icon_of_the_size_wins_then_svg_then_larger_then_smaller() {
        let root = std::env::temp_dir().join(format!("beize-shell-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (user, system) = (root.join("user"), root.join("system"));
        let put = |dir: &Path, sized: &str, file: &str| {
            let apps = dir.join("icons/hicolor").join(sized).join("apps");
            std::fs::create_dir_all(&apps).unwrap();
            std::fs::write(apps.join(file), b"").unwrap();
            apps.join(file)
        };
        let dirs = [user.clone(), system.clone()];
        let found = |name: &str, pixels: u32| {
            find_icon(name, &dirs).and_then(|icon| icon.file(pixels).map(Path::to_owned))
        };
        let small = put(&system, "32x32", "app.png");
        assert_eq!(found("app", 48), Some(small));
        let large = put(&system, "64x64", "app.png");
        assert_eq!(found("app", 48), Some(large.clone()));
        let svg = put(&system, "scalable", "app.svg");
        assert_eq!(found("app", 48), Some(svg));
        // A tie: the user's.
        let exact = put(&system, "48x48", "app.png");
        assert_eq!(found("app", 48), Some(exact.clone()));
        let users = put(&user, "24x24@2", "app.png");
        assert_eq!(found("app", 48), Some(users));
        // One icon, every size: the dock's 56 points at scale 1.5 are 84
        // pixels, drawn from the scalable file, not the 48 scaled up.
        let svg = put(&system, "scalable", "app.svg");
        assert_eq!(found("app", 84), Some(svg));
        // A file as it is; nothing outside the theme by a name.
        assert_eq!(found(exact.to_str().unwrap(), 48), Some(exact));
        assert_eq!(found("../app", 48), None);
        assert_eq!(found("none", 48), None);
        std::fs::remove_dir_all(&root).unwrap();
    }
}

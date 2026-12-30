//! What of an app is on the disk (ADR 0039 §1): `/var/lib/beize/apps/<id>/`
//! with a directory per version, `current` – a link to the one that starts –
//! and `left`, the version the person went back from. The version before
//! stays. A change is one rename: with the power gone at any moment, either
//! the old version starts or the new one.
//!
//! For the dock and links, the app's desktop file and icons lie in
//! `/var/lib/beize/app-share`, a place of `$XDG_DATA_DIRS`.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use beize_apps::recipe::Recipe;
use beize_apps::{Refused, UNPACKED, error, version};

use crate::take;

const APPS: &str = "/var/lib/beize/apps";
const SHARE: &str = "/var/lib/beize/app-share";
const CURRENT: &str = "current";
const LEFT: &str = "left";
/// A version on its way in.
const NEW: &str = "new";
/// The sizes an icon is looked for in.
const ICONS: [u32; 8] = [16, 24, 32, 48, 64, 128, 256, 512];

pub struct Store {
    id: String,
    name: String,
    dir: PathBuf,
}

pub fn failed(path: &Path, e: &io::Error) -> Refused {
    Refused::failed(format!("{}: {e}", path.display()))
}

/// Gone, also if it was not there.
pub fn gone(path: &Path) -> Result<(), Refused> {
    let result = if path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match result {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(failed(path, &e)),
        _ => Ok(()),
    }
}

/// `make` fills a new file or link beside `path`, which then takes its place.
pub fn replace(path: &Path, make: impl FnOnce(&Path) -> io::Result<()>) -> Result<(), Refused> {
    let new = path.with_extension("new");
    gone(&new)?;
    make(&new)
        .and_then(|()| fs::rename(&new, path))
        .map_err(|e| failed(path, &e))
}

impl Store {
    pub fn of(app: &Recipe) -> Store {
        Store {
            id: app.id.clone(),
            name: app.name.clone(),
            dir: Path::new(APPS).join(&app.id),
        }
    }

    /// The version that starts.
    pub fn current(&self) -> Option<String> {
        let version = fs::read_link(self.dir.join(CURRENT)).ok()?;
        let version = version.to_str()?.to_owned();
        (version::valid(&version) && self.dir.join(&version).is_dir()).then_some(version)
    }

    /// Its files.
    pub fn files(&self) -> Option<PathBuf> {
        Some(self.dir.join(self.current()?))
    }

    /// The newest version older than the one that starts.
    pub fn previous(&self) -> Option<String> {
        let current = self.current()?;
        self.versions()
            .into_iter()
            .rfind(|v| version::newer(&current, v))
    }

    /// The version the person went back from.
    pub fn left(&self) -> Option<String> {
        let left = fs::read_to_string(self.dir.join(LEFT)).ok()?;
        version::valid(&left).then_some(left)
    }

    /// The versions here, the oldest first.
    fn versions(&self) -> Vec<String> {
        let mut versions: Vec<String> = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|v| version::valid(v))
            .collect();
        versions.sort_by(|a, b| version::compare(a, b));
        versions
    }

    /// Whether `version` is here: whole, as it came by one rename.
    pub fn has(&self, version: &str) -> bool {
        self.versions().iter().any(|v| v == version)
    }

    /// Takes over what was unpacked, as `version`, which starts from now on.
    pub fn take(&self, app: &Recipe, version: &str) -> Result<(), Refused> {
        fs::create_dir_all(&self.dir).map_err(|e| failed(&self.dir, &e))?;
        let new = self.dir.join(NEW);
        gone(&new)?;
        take::tree(&Path::new(UNPACKED).join("tree"), &app.files, &new)
            .map_err(|e| failed(&new, &e))?;
        for (place, file) in &app.add {
            let place = new.join(place);
            // Not through a link of the vendor's.
            let inside = place
                .parent()
                .and_then(|dir| dir.canonicalize().ok())
                .is_some_and(|dir| dir.starts_with(&new));
            if !inside {
                return Err(Refused::failed(format!(
                    "{}: no such directory in the package",
                    place.display()
                )));
            }
            gone(&place)?;
            fs::copy(Recipe::beside(file), &place).map_err(|e| failed(&place, &e))?;
        }
        // On the disk before anything starts from it.
        File::open(&new)
            .and_then(|dir| Ok(rustix::fs::syncfs(&dir)?))
            .map_err(|e| failed(&new, &e))?;
        let target = self.dir.join(version);
        fs::rename(&new, &target).map_err(|e| failed(&target, &e))?;
        self.switch(app, version)
    }

    /// `version`, which is here, starts from now on.
    pub fn switch(&self, app: &Recipe, version: &str) -> Result<(), Refused> {
        self.start_with(version)?;
        gone(&self.dir.join(LEFT))?;
        self.show(app)
    }

    /// The version that starts is in the dock, and none is here of no use.
    /// Again each time it is looked for: a change cut short is mended so, and
    /// a new recipe shows.
    pub fn show(&self, app: &Recipe) -> Result<(), Refused> {
        if let Some(files) = self.files() {
            self.share(app, &files)?;
        }
        self.tidy();
        Ok(())
    }

    fn start_with(&self, version: &str) -> Result<(), Refused> {
        replace(&self.dir.join(CURRENT), |new| symlink(version, new))?;
        File::open(&self.dir)
            .and_then(|dir| dir.sync_all())
            .map_err(|e| failed(&self.dir, &e))
    }

    pub fn go_back(&self) -> Result<String, Refused> {
        let current = self
            .current()
            .ok_or_else(|| Refused(error::NO_APP, format!("{} is not installed", self.name)))?;
        let previous = self
            .previous()
            .ok_or_else(|| Refused::failed(format!("no older {} is here", self.name)))?;
        // First what it is left for: otherwise the next update brings it back.
        replace(&self.dir.join(LEFT), |new| fs::write(new, &current))?;
        self.start_with(&previous)?;
        Ok(previous)
    }

    pub fn remove(&self) -> Result<(), Refused> {
        if self.current().is_none() {
            return Err(Refused(
                error::NO_APP,
                format!("{} is not installed", self.name),
            ));
        }
        self.unshare()?;
        gone(&self.dir)
    }

    /// Versions neither started nor kept as the one before go, but those an
    /// app that was open during an update still runs from: its sandbox holds
    /// a lock on them (`beize-app-init`). They go with a later one.
    fn tidy(&self) {
        let keep = [self.current(), self.previous(), self.left()];
        for old in self.versions() {
            if keep.iter().flatten().any(|k| *k == old) {
                continue;
            }
            let dir = self.dir.join(&old);
            let free = File::open(&dir).is_ok_and(|d| d.try_lock().is_ok());
            if free && let Err(Refused(_, e)) = gone(&dir) {
                eprintln!("{e}");
            }
        }
    }

    fn desktop_file(&self) -> PathBuf {
        Path::new(SHARE)
            .join("applications")
            .join(format!("{}.desktop", self.id))
    }

    fn icon(&self, size: u32) -> PathBuf {
        Path::new(SHARE)
            .join(format!("icons/hicolor/{size}x{size}/apps"))
            .join(format!("{}.png", self.id))
    }

    fn share(&self, app: &Recipe, files: &Path) -> Result<(), Refused> {
        let mut found = false;
        for size in ICONS {
            let from = files.join(app.icon.replace("{}", &size.to_string()));
            let to = self.icon(size);
            // The vendor's file, not what a link of the vendor's leads to.
            if !from.canonicalize().is_ok_and(|p| p == from) {
                gone(&to)?;
                continue;
            }
            let dir = to.parent().unwrap_or(Path::new(SHARE));
            fs::create_dir_all(dir).map_err(|e| failed(dir, &e))?;
            replace(&to, |new| fs::copy(&from, new).map(drop))?;
            found = true;
        }
        if !found {
            eprintln!("{}: no icon at {}", self.id, app.icon);
        }
        // Last: with it the app shows.
        let desktop = self.desktop_file();
        let dir = desktop.parent().unwrap_or(Path::new(SHARE));
        fs::create_dir_all(dir).map_err(|e| failed(dir, &e))?;
        replace(&desktop, |new| fs::write(new, app.desktop_file()))
    }

    fn unshare(&self) -> Result<(), Refused> {
        gone(&self.desktop_file())?;
        ICONS.iter().try_for_each(|&size| gone(&self.icon(size)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str, versions: &[&str]) -> Store {
        let dir = std::env::temp_dir().join(format!("beize-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for version in versions {
            fs::create_dir_all(dir.join(version)).unwrap();
        }
        Store {
            id: "app".into(),
            name: "App".into(),
            dir,
        }
    }

    #[test]
    fn going_back_starts_the_version_before_and_remembers_the_one_left() {
        let store = store("back", &["1.9", "1.10", "1.2"]);
        assert_eq!(store.current(), None);
        assert!(store.go_back().is_err());
        store.start_with("1.10").unwrap();
        assert_eq!(store.previous().as_deref(), Some("1.9"));
        assert_eq!(store.go_back().unwrap(), "1.9");
        assert_eq!(store.current().as_deref(), Some("1.9"));
        assert_eq!(store.left().as_deref(), Some("1.10"));
        fs::remove_dir_all(&store.dir).unwrap();
    }

    #[test]
    fn old_versions_go_but_the_one_before_and_one_in_use() {
        let store = store("tidy", &["1", "2", "3", "4"]);
        store.start_with("4").unwrap();
        let used = File::open(store.dir.join("1")).unwrap();
        used.lock_shared().unwrap();
        store.tidy();
        assert_eq!(store.versions(), ["1", "3", "4"]);
        drop(used);
        store.tidy();
        assert_eq!(store.versions(), ["3", "4"]);
        fs::remove_dir_all(&store.dir).unwrap();
    }

    #[test]
    fn a_current_that_leads_elsewhere_is_none() {
        let store = store("odd", &["1"]);
        for odd in ["../1", "/etc", "2"] {
            store.start_with(odd).unwrap();
            assert_eq!(store.current(), None, "{odd}");
        }
        fs::remove_dir_all(&store.dir).unwrap();
    }
}

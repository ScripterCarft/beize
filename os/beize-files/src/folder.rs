//! What lies in the person's folders, as the dialog shows it: nothing hidden,
//! and nothing that only seems to lie there. An app that was given a folder
//! can put a link into it, to `~/.ssh` or `~/Documents`; what such a link
//! leads to is not to be chosen by its innocent name ([`Home::is_itself`]).

use std::cmp::Ordering;
use std::fs;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use beize_ui::text::title_line;

/// Recents: how many, how deep below each place, how many files looked at in
/// each.
const RECENT: usize = 60;
const RECENT_DEPTH: usize = 4;
const RECENT_LOOKED: usize = 20_000;
/// A search: as much as anyone reads, and an end where a home is enormous.
const FOUND: usize = 300;
const SEARCH_DEPTH: usize = 24;
const SEARCH_LOOKED: usize = 500_000;

/// The places of a home, by their names on disk: Beize speaks English for
/// now. Each with its symbol.
pub const PLACES: [(&str, &str); 6] = [
    ("Desktop", "desktop"),
    ("Documents", "file-text"),
    ("Downloads", "download-simple"),
    ("Pictures", "image"),
    ("Music", "music-notes"),
    ("Videos", "film-strip"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// As it shows: on one line, nothing in it that turns the text around.
    pub name: String,
    pub path: PathBuf,
    pub folder: bool,
    pub modified: SystemTime,
    pub size: u64,
    /// It may be chosen.
    pub allowed: bool,
}

/// The person's home, links in its path resolved.
#[derive(Clone, Debug)]
pub struct Home(PathBuf);

impl Home {
    pub fn new(home: &Path) -> Option<Home> {
        fs::canonicalize(home).ok().map(Home)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The place `name` of [`PLACES`], if it is there: where it really lies,
    /// for a person who has it elsewhere in their home.
    pub fn place(&self, name: &str) -> Option<PathBuf> {
        self.begins(&self.0.join(name))
    }

    /// Whether `path` lies in the home, wherever its links lead, with nothing
    /// hidden on the way: neither apps' data nor keys.
    pub fn holds(&self, path: &Path) -> bool {
        let Ok(real) = fs::canonicalize(path) else {
            return false;
        };
        real.strip_prefix(&self.0)
            .is_ok_and(|inside| !inside.iter().any(|part| part.as_bytes().starts_with(b".")))
    }

    /// Whether `path` is what it says: a file or folder, or a new one's
    /// place, in the home and with no link on the way. An app that may write
    /// to a folder can lay a link there, to any other file of the person's,
    /// and swap it while they still answer: what shows by its name is what is
    /// given, or nothing.
    pub fn is_itself(&self, path: &Path) -> bool {
        let there = match path.symlink_metadata() {
            Ok(_) => path,
            Err(_) => match path.parent() {
                Some(folder) => folder,
                None => return false,
            },
        };
        fs::canonicalize(there).is_ok_and(|real| real == there) && self.holds(there)
    }

    /// Whether an app may have the whole folder: not the home itself.
    pub fn may_give(&self, folder: &Path) -> bool {
        self.is_itself(folder) && folder != self.0
    }

    /// Whether there is more in it than the places.
    pub fn has_more(&self) -> bool {
        self.read(&self.0, || false)
            .iter()
            .any(|e| !e.folder || !PLACES.iter().any(|(name, _)| *name == e.name))
    }

    /// Where `folder`, which an app proposes, really lies, if the dialog can
    /// begin there: not in a home with only its places, which Brave proposes
    /// for want of a better one.
    pub fn begins(&self, folder: &Path) -> Option<PathBuf> {
        let real = fs::canonicalize(folder).ok()?;
        (real.is_dir() && self.holds(&real) && (real != self.0 || self.has_more())).then_some(real)
    }

    /// What `folder` holds, folders first, by name.
    pub fn read(&self, folder: &Path, stop: impl Fn() -> bool) -> Vec<Entry> {
        let mut entries: Vec<Entry> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .take_while(|_| !stop())
            .filter_map(|entry| self.entry(&entry))
            .collect();
        entries.sort_by(|a, b| {
            b.folder
                .cmp(&a.folder)
                .then_with(|| by_name(&a.name, &b.name))
        });
        entries
    }

    /// The folder or file at `path`, as its own folder has it.
    pub fn entry_at(&self, path: &Path) -> Option<Entry> {
        let data = fs::metadata(path).ok()?;
        Some(Entry {
            name: title_line(&path.file_name()?.to_string_lossy()),
            folder: data.is_dir(),
            modified: data.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            size: data.len(),
            allowed: self.is_itself(path),
            path: path.to_owned(),
        })
    }

    fn entry(&self, entry: &fs::DirEntry) -> Option<Entry> {
        let name = entry.file_name();
        if name.as_bytes().starts_with(b".") {
            return None;
        }
        let path = entry.path();
        let link = entry.file_type().ok()?.is_symlink();
        // Follows a link; one that leads nowhere is not shown.
        let data = fs::metadata(&path).ok()?;
        if !data.is_dir() && !data.is_file() {
            return None;
        }
        Some(Entry {
            name: title_line(&name.to_string_lossy()),
            folder: data.is_dir(),
            modified: data.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            size: data.len(),
            allowed: !link,
            path,
        })
    }

    /// The files that came or changed last, in the places.
    pub fn recent(&self, wanted: impl Fn(&Entry) -> bool, stop: impl Fn() -> bool) -> Vec<Entry> {
        let mut found = Vec::new();
        for (place, _) in PLACES {
            let Some(place) = self.place(place) else {
                continue;
            };
            self.walk(
                &place,
                RECENT_DEPTH,
                &mut { RECENT_LOOKED },
                &stop,
                &mut |entry| {
                    if !entry.folder && wanted(&entry) {
                        // One that was downloaded keeps its maker's date.
                        let came = fs::metadata(&entry.path).and_then(|data| data.created());
                        let last = came.map_or(entry.modified, |came| came.max(entry.modified));
                        found.push((last, entry));
                    }
                },
            );
        }
        found.sort_by_key(|(last, _)| std::cmp::Reverse(*last));
        found.truncate(RECENT);
        found.into_iter().map(|(_, entry)| entry).collect()
    }

    /// What has all words of `text` in its name, anywhere in the home: those
    /// whose name begins with it first, then the newest.
    pub fn search(
        &self,
        text: &str,
        wanted: impl Fn(&Entry) -> bool,
        stop: impl Fn() -> bool,
    ) -> Vec<Entry> {
        let text = text.to_lowercase();
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut found = Vec::new();
        self.walk(
            &self.0,
            SEARCH_DEPTH,
            &mut { SEARCH_LOOKED },
            &stop,
            &mut |entry| {
                let name = entry.name.to_lowercase();
                if words.iter().all(|word| name.contains(word)) && wanted(&entry) {
                    found.push((!name.starts_with(text.trim()), entry));
                }
            },
        );
        found.sort_by(|(a, x), (b, y)| a.cmp(b).then_with(|| y.modified.cmp(&x.modified)));
        found.truncate(FOUND);
        found.into_iter().map(|(_, entry)| entry).collect()
    }

    /// Everything below `folder`, `depth` folders down, those near first,
    /// until there is no more to look at, `left`. Links to folders are not
    /// followed: they could go in circles.
    fn walk(
        &self,
        folder: &Path,
        depth: usize,
        left: &mut usize,
        stop: &impl Fn() -> bool,
        each: &mut impl FnMut(Entry),
    ) {
        let mut level = vec![folder.to_owned()];
        for _ in 0..depth {
            let mut next = Vec::new();
            for folder in &level {
                if stop() {
                    return;
                }
                for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                    let Some(less) = left.checked_sub(1) else {
                        return;
                    };
                    *left = less;
                    let Some(shown) = self.entry(&entry) else {
                        continue;
                    };
                    if shown.folder && entry.file_type().is_ok_and(|t| t.is_dir()) {
                        next.push(shown.path.clone());
                    }
                    each(shown);
                }
            }
            level = next;
        }
    }
}

/// By name as people order it: letters of any case alike, numbers by their
/// value (`Scan 2` before `Scan 10`).
pub fn by_name(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let (m, n) = (number(&mut x), number(&mut y));
                // Without leading zeros the longer one is the larger.
                let order = m.len().cmp(&n.len()).then_with(|| m.cmp(&n));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(c), Some(d)) => {
                let order = c.to_lowercase().cmp(d.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// The digits next, without leading zeros.
fn number(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut digits = String::new();
    while let Some(c) = chars.next_if(char::is_ascii_digit) {
        if c != '0' || !digits.is_empty() {
            digits.push(c);
        }
    }
    digits
}

/// What a file is, by its ending: its type for an app's filter, the symbol it
/// has. No look into the file: that would read what nobody chose.
const KINDS: [(&[&str], &str, &str); 34] = [
    (&["jpg", "jpeg", "jpe", "jfif"], "image/jpeg", "image"),
    (&["png"], "image/png", "image"),
    (&["webp"], "image/webp", "image"),
    (&["gif"], "image/gif", "image"),
    (&["svg"], "image/svg+xml", "image"),
    (&["avif"], "image/avif", "image"),
    (&["heic", "heif"], "image/heic", "image"),
    (&["bmp"], "image/bmp", "image"),
    (&["tif", "tiff"], "image/tiff", "image"),
    (&["ico"], "image/vnd.microsoft.icon", "image"),
    (&["mp4", "m4v"], "video/mp4", "film-strip"),
    (&["webm"], "video/webm", "film-strip"),
    (&["mkv"], "video/x-matroska", "film-strip"),
    (&["mov"], "video/quicktime", "film-strip"),
    (&["avi"], "video/x-msvideo", "film-strip"),
    (&["mp3"], "audio/mpeg", "music-notes"),
    (&["m4a", "aac"], "audio/mp4", "music-notes"),
    (&["flac"], "audio/flac", "music-notes"),
    (&["ogg", "oga", "opus"], "audio/ogg", "music-notes"),
    (&["wav"], "audio/x-wav", "music-notes"),
    (&["pdf"], "application/pdf", "file-pdf"),
    (&["txt", "log"], "text/plain", "file-text"),
    (&["md", "markdown"], "text/markdown", "file-text"),
    (&["html", "htm"], "text/html", "file-text"),
    (&["csv"], "text/csv", "file-xls"),
    (&["json"], "application/json", "file-text"),
    (
        &["odt"],
        "application/vnd.oasis.opendocument.text",
        "file-text",
    ),
    (
        &["ods"],
        "application/vnd.oasis.opendocument.spreadsheet",
        "file-xls",
    ),
    (
        &["docx"],
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "file-text",
    ),
    (
        &["xlsx"],
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "file-xls",
    ),
    (&["doc", "rtf"], "application/msword", "file-text"),
    (&["xls"], "application/vnd.ms-excel", "file-xls"),
    (&["zip"], "application/zip", "file-zip"),
    (
        &["gz", "xz", "zst", "bz2", "7z", "tar", "tgz", "rar"],
        "application/x-compressed",
        "file-zip",
    ),
];

/// The type and the symbol of the file `name`.
pub fn kind(name: &str) -> (Option<&'static str>, &'static str) {
    let ending = Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    KINDS
        .iter()
        .find(|(endings, ..)| endings.contains(&ending.as_str()))
        .map_or((None, "file"), |(_, mime, symbol)| (Some(mime), symbol))
}

/// A size as the list shows it, in the thousands macOS counts in.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if bytes == 0 {
        return "0 KB".to_owned();
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    // A megabyte and more with one digit, as long as it says something.
    if unit > 0 && value < 99.95 && (value * 10.0).round() % 10.0 != 0.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{} {}", value.round().max(1.0), UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A home of its own for the test `name`.
    fn home(name: &str) -> (PathBuf, Home) {
        let root = std::env::temp_dir().join(format!("beize-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("home/Documents")).unwrap();
        let home = Home::new(&root.join("home")).unwrap();
        (root, home)
    }

    #[test]
    fn hidden_and_outside_is_not_to_be_had() {
        let (root, home) = home("hidden");
        let at = home.path().to_owned();
        fs::create_dir_all(at.join(".ssh")).unwrap();
        fs::write(at.join(".ssh/key"), "k").unwrap();
        fs::write(root.join("outside"), "o").unwrap();
        fs::write(at.join("Documents/mine"), "m").unwrap();
        // What an app with a folder could lay there.
        let link = |to: &Path, at: &Path| std::os::unix::fs::symlink(to, at);
        let documents = at.join("Documents");
        link(&at.join(".ssh/key"), &documents.join("photo.png")).unwrap();
        link(&at.join(".ssh"), &documents.join("Holiday")).unwrap();
        link(&root.join("outside"), &documents.join("out")).unwrap();
        link(&at, &documents.join("Everything")).unwrap();
        link(&documents.join("mine"), &documents.join("same")).unwrap();
        link(Path::new("/nowhere"), &documents.join("broken")).unwrap();
        let read = home.read(&documents, || false);
        let allowed = |name: &str| read.iter().find(|e| e.name == name).map(|e| e.allowed);
        assert_eq!(allowed("mine"), Some(true));
        assert_eq!(allowed("same"), Some(false));
        assert_eq!(allowed("photo.png"), Some(false));
        assert_eq!(allowed("Holiday"), Some(false));
        assert_eq!(allowed("out"), Some(false));
        assert_eq!(allowed("broken"), None);
        assert!(!home.holds(&at.join(".ssh/key")));
        assert!(!home.holds(&at.join("Documents/../.ssh")));
        assert!(!home.holds(Path::new("/etc")));
        // The home itself can be looked into, not given away.
        assert!(home.holds(&at) && !home.may_give(&at));
        assert!(!home.may_give(&documents.join("Everything")));
        assert!(home.may_give(&documents));
        assert!(!home.read(&at, || false).iter().any(|e| e.name == ".ssh"));
        let begins = |path: &Path| home.begins(path);
        assert_eq!(begins(&documents), Some(documents.clone()));
        assert_eq!(begins(&at), None);
        assert_eq!(begins(&documents.join("Holiday")), None);
        // Swapped by an app meanwhile.
        fs::remove_dir(at.join("Music")).ok();
        link(&documents, &at.join("Music")).unwrap();
        assert_eq!(home.place("Music"), Some(documents.clone()));
        fs::remove_file(at.join("Music")).unwrap();
        // What is answered is what showed, not what a link makes of it.
        for (name, itself) in [
            ("mine", true),
            ("new.txt", true),
            ("same", false),
            ("photo.png", false),
            ("Holiday", false),
            ("Holiday/new", false),
            ("Everything/new.txt", false),
            ("out", false),
            ("broken", false),
        ] {
            assert_eq!(home.is_itself(&documents.join(name)), itself, "{name}");
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn folders_first_then_names_as_people_order_them() {
        let (root, home) = home("order");
        let at = home.path().join("Documents");
        for name in ["scan 10.pdf", "Scan 2.pdf", "apple", "Ärger"] {
            fs::write(at.join(name), "").unwrap();
        }
        fs::create_dir(at.join("Zoo")).unwrap();
        let names: Vec<String> = home
            .read(&at, || false)
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(
            names,
            ["Zoo", "apple", "Scan 2.pdf", "scan 10.pdf", "Ärger"]
        );
        assert_eq!(by_name("a", "A"), Ordering::Greater);
        assert_eq!(by_name("x 007", "x 7"), "x 007".cmp("x 7"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_search_finds_words_anywhere_and_ends_when_told() {
        let (root, home) = home("search");
        let deep = home.path().join("Projects/house");
        fs::create_dir_all(&deep).unwrap();
        fs::create_dir_all(home.path().join(".cache")).unwrap();
        fs::write(deep.join("Invoice roof 2026.pdf"), "").unwrap();
        fs::write(deep.join("Roof invoice.pdf"), "").unwrap();
        fs::write(home.path().join(".cache/invoice roof"), "").unwrap();
        let names = |text: &str| -> Vec<String> {
            let found = home.search(text, |_| true, || false);
            found.into_iter().map(|e| e.name).collect()
        };
        assert_eq!(
            names("ROOF inv"),
            ["Roof invoice.pdf", "Invoice roof 2026.pdf"]
        );
        assert_eq!(names("attic"), [""; 0]);
        assert!(home.begins(&deep).is_some() && home.begins(home.path()).is_some());
        assert!(home.begins(&home.path().join(".cache")).is_none());
        assert!(home.search("roof", |_| true, || true).is_empty());
        assert!(home.has_more());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn recents_are_the_files_that_came_last() {
        let (root, home) = home("recent");
        fs::create_dir_all(home.path().join("Downloads/x")).unwrap();
        fs::write(home.path().join("elsewhere"), "").unwrap();
        let put = |name: &str, days: u64| {
            let path = home.path().join(name);
            fs::write(&path, "").unwrap();
            let time = SystemTime::now() + std::time::Duration::from_secs(days * 86400);
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(time)
                .unwrap();
        };
        put("Documents/a.txt", 1);
        put("Downloads/x/b.txt", 3);
        put("Downloads/c.png", 2);
        let names = |wanted: fn(&Entry) -> bool| -> Vec<String> {
            let found = home.recent(wanted, || false);
            found.into_iter().map(|e| e.name).collect()
        };
        assert_eq!(names(|_| true), ["b.txt", "c.png", "a.txt"]);
        assert_eq!(names(|e| e.name.ends_with("png")), ["c.png"]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn sizes_and_kinds() {
        for (bytes, shown) in [
            (0, "0 KB"),
            (12, "1 KB"),
            (248_300, "248 KB"),
            (999_600, "1 MB"),
            (18_200_000, "18.2 MB"),
            (4_000_000, "4 MB"),
            (250_400_000, "250 MB"),
            (3_260_000_000, "3.3 GB"),
        ] {
            assert_eq!(size(bytes), shown, "{bytes}");
        }
        assert_eq!(kind("A.JPG"), (Some("image/jpeg"), "image"));
        assert_eq!(kind("a.tar.gz").1, "file-zip");
        assert_eq!(kind("Makefile"), (None, "file"));
    }
}

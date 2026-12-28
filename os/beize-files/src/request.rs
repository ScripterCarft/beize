//! What an app asks for (`org.freedesktop.impl.portal.FileChooser`), and the
//! answer. Its words are not taken over: neither its title nor its button's
//! label is shown, so that an app cannot make the dialog say something else
//! than it does. Its filters' names are, cut to one line.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};

use beize_systemd::bus::Value;
use beize_systemd::portal;
use beize_ui::text::title_line;

use crate::folder::kind;

/// The longest name Linux' file systems take, in bytes.
pub const LONGEST_NAME: usize = 255;
/// More files than that nobody saves with one question.
const MOST: usize = 1000;
/// Filters in the menu: as many as show on a small screen.
const MOST_FILTERS: usize = 20;
/// What a filter has, and the letters of its name. Photo editors name some
/// hundred endings in one.
const MOST_PATTERNS: usize = 500;
const FILTER_NAME: usize = 60;

#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Open {
        several: bool,
    },
    Folder,
    /// One file, with the name it proposes.
    Save {
        name: String,
    },
    /// Several, into one folder.
    SaveAll {
        names: Vec<String>,
    },
}

/// What lets files through, as the app names it.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    pub name: String,
    patterns: Vec<Pattern>,
    /// As it came, for the answer.
    given: Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Pattern {
    Glob(String),
    Mime(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub asked: Asked,
    /// The app, by its desktop file's name; empty for one without.
    pub app: String,
    /// Its name for the portals, which its kept folders stand by.
    pub portal_app: String,
    /// The window it asks from, by xdg-foreign's handle.
    pub over: Option<String>,
    pub filters: Vec<Filter>,
    pub filter: usize,
    pub folder: Option<PathBuf>,
}

impl Request {
    /// From the call `member` with `args`; none for one that is not as the
    /// interface has it.
    pub fn read(member: &str, args: &[Value]) -> Option<Request> {
        let [_, app, parent, _, options] = args else {
            return None;
        };
        let options = options.plain();
        let path = |key: &str| {
            let bytes = options.get(key)?.as_bytestring()?;
            Some(PathBuf::from(OsString::from_vec(bytes)))
        };
        let on = |key: &str| options.get(key).and_then(Value::as_bool) == Some(true);
        let mut folder = path("current_folder");
        let asked = match member {
            "OpenFile" if on("directory") => Asked::Folder,
            "OpenFile" => Asked::Open {
                several: on("multiple"),
            },
            "SaveFile" => {
                let file = path("current_file");
                let mut name = options.get("current_name").and_then(Value::as_str);
                let file_name = file.as_deref().and_then(Path::file_name);
                let file_name = file_name.map(|n| n.to_string_lossy());
                if name.is_none() {
                    name = file_name.as_deref();
                }
                folder = folder.or_else(|| Some(file.as_deref()?.parent()?.to_owned()));
                Asked::Save {
                    name: proposed(name.unwrap_or("")),
                }
            }
            "SaveFiles" => Asked::SaveAll {
                names: options
                    .get("files")?
                    .items()
                    .iter()
                    .take(MOST)
                    .map(|name| {
                        let name = name.as_bytestring().unwrap_or_default();
                        proposed(&String::from_utf8_lossy(&name))
                    })
                    .collect(),
            },
            _ => return None,
        };
        let given = options.get("filters").map(Value::items).unwrap_or(&[]);
        let mut filters: Vec<Filter> = given
            .iter()
            .take(MOST_FILTERS - 1)
            .filter_map(Filter::read)
            .collect();
        // Of too many the one for all files stays; it is mostly the last.
        let rest = given.iter().skip(MOST_FILTERS - 1).take(MOST);
        if !filters.iter().any(Filter::all) {
            filters.extend(rest.filter_map(Filter::read).find(Filter::all));
        }
        let mut filter = 0;
        if let Some(current) = options.get("current_filter").and_then(Filter::read) {
            filter = filters
                .iter()
                .position(|f| f.given == current.given)
                .unwrap_or_else(|| {
                    filters.insert(0, current);
                    0
                });
        }
        let portal_app = app.as_str()?.to_owned();
        Some(Request {
            asked,
            app: portal::app(&portal_app).to_owned(),
            portal_app,
            over: parent
                .as_str()
                .and_then(|p| p.strip_prefix("wayland:"))
                .map(str::to_owned),
            filters,
            filter,
            folder,
        })
    }

    /// Whether the app runs in Beize's sandbox: it has what is chosen for it,
    /// no more.
    pub fn closed_in(&self) -> bool {
        self.app != self.portal_app
    }

    /// Whether it asks for pictures only: they show as such.
    pub fn pictures(&self) -> bool {
        self.filters
            .get(self.filter)
            .is_some_and(|f| f.only("image/"))
    }
}

/// A name an app proposes, as a file can have it: in one line, one name, not
/// hidden.
fn proposed(name: &str) -> String {
    let name = title_line(name).replace('/', "-");
    let name = name.trim().trim_start_matches('.').trim_start();
    // Its ending stays when it is too long.
    let ending = match name.rfind('.') {
        Some(at) if name.len() - at <= 16 => &name[at..],
        _ => "",
    };
    let stem = &name[..name.len() - ending.len()];
    let stem = &stem[..stem.floor_char_boundary(LONGEST_NAME - ending.len())];
    if stem.is_empty() {
        return "Untitled".to_owned() + ending;
    }
    format!("{stem}{ending}")
}

/// What is wrong with the name a person typed; none if nothing.
pub fn wrong(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("")
    } else if name.contains('/') {
        Some("A name can't contain “/”.")
    } else if name.starts_with('.') {
        // So that no app proposes ".bashrc" and has it by a click (macOS
        // refuses them too).
        Some("A name can't begin with a dot.")
    } else if name.len() > LONGEST_NAME {
        Some("This name is too long.")
    } else {
        None
    }
}

/// Where the ending of `name` begins.
pub fn ending(name: &str) -> usize {
    match name.rfind('.') {
        Some(at) if at > 0 => match name[..at].strip_suffix(".tar") {
            Some(stem) if !stem.is_empty() => stem.len(),
            _ => at,
        },
        _ => name.len(),
    }
}

/// `names` in `folder`, one with a number if there is one already or two are
/// alike.
pub fn free(folder: &Path, names: &[String]) -> Vec<PathBuf> {
    let mut taken = HashSet::new();
    let mut next: HashMap<&str, usize> = HashMap::new();
    names
        .iter()
        .map(|name| {
            let (stem, end) = name.split_at(ending(name));
            let number = next.entry(name).or_insert(1);
            loop {
                let path = folder.join(match *number {
                    1 => name.clone(),
                    n => {
                        let end = format!(" {n}{end}");
                        let room = LONGEST_NAME.saturating_sub(end.len());
                        stem[..stem.floor_char_boundary(room)].to_owned() + &end
                    }
                });
                *number += 1;
                // Whatever else is wrong with it: the app hears it as it saves.
                if path.symlink_metadata().is_err() && taken.insert(path.clone()) {
                    return path;
                }
            }
        })
        .collect()
}

/// A filter's name as the menu has room for.
fn short(name: &str) -> String {
    match name.char_indices().nth(FILTER_NAME) {
        Some((at, _)) => name[..at].trim_end().to_owned() + "…",
        None => name.to_owned(),
    }
}

impl Filter {
    /// `(sa(us))`: its name, and globs (0) or types (1).
    fn read(value: &Value) -> Option<Filter> {
        let [name, patterns] = value.items() else {
            return None;
        };
        let patterns: Vec<Pattern> = patterns
            .items()
            .iter()
            .take(MOST_PATTERNS)
            .filter_map(|p| match p.items() {
                [kind, text] => {
                    let text = text.as_str().filter(|t| t.len() <= LONGEST_NAME)?;
                    match kind.as_u64()? {
                        0 => Some(Pattern::Glob(text.to_lowercase())),
                        1 => Some(Pattern::Mime(text.to_lowercase())),
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect();
        let mut filter = Filter {
            name: short(&title_line(name.as_str()?)),
            patterns,
            given: value.plain().clone(),
        };
        // The common ones by one name, whatever language and words the app
        // has for them.
        let common = [
            ("image/", "Pictures"),
            ("video/", "Videos"),
            ("audio/", "Music"),
        ];
        if filter.all() {
            filter.name = "All files".to_owned();
        } else if let Some((_, name)) = common.iter().find(|(kind, _)| filter.only(kind)) {
            filter.name = (*name).to_owned();
        }
        Some(filter)
    }

    fn all(&self) -> bool {
        self.patterns.iter().any(|p| match p {
            Pattern::Glob(glob) => glob == "*" || glob == "*.*",
            Pattern::Mime(mime) => mime == "*/*" || mime == "application/octet-stream",
        })
    }

    /// Whether it lets through nothing but `types` ("image/"), of those
    /// known here.
    fn only(&self, types: &str) -> bool {
        !self.patterns.is_empty()
            && self.patterns.iter().all(|p| match p {
                Pattern::Mime(mime) => mime.starts_with(types),
                Pattern::Glob(glob) => glob.strip_prefix("*.").is_some_and(|ending| {
                    kind(&format!("a.{}", plain(ending)))
                        .0
                        .is_some_and(|mime| mime.starts_with(types))
                }),
            })
    }

    /// Whether it lets the file `name` through.
    pub fn takes(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.all()
            || self.patterns.iter().any(|p| match p {
                Pattern::Glob(glob) => glob_matches(glob, &name),
                Pattern::Mime(wanted) => {
                    kind(&name)
                        .0
                        .is_some_and(|mime| match wanted.strip_suffix("/*") {
                            Some(group) => mime.split('/').next() == Some(group),
                            None => mime == wanted,
                        })
                }
            })
    }
}

/// An ending as Chromium and GTK write one for any case, `[pP][nN][gG]`,
/// lowercased `[pp][nn][gg]`, without the brackets.
fn plain(ending: &str) -> String {
    let mut out = String::new();
    let mut chars = ending.chars();
    while let Some(c) = chars.next() {
        if c != '[' {
            out.push(c);
            continue;
        }
        out.extend(chars.next());
        for c in chars.by_ref() {
            if c == ']' {
                break;
            }
        }
    }
    out
}

/// Whether `name` is as `glob` has it: `*`, `?`, and `[abc]`, `[a-c]`,
/// `[!abc]`. Both lowercase.
fn glob_matches(glob: &str, name: &str) -> bool {
    let glob: Vec<char> = glob.chars().take(LONGEST_NAME).collect();
    let name: Vec<char> = name.chars().collect();
    let (mut g, mut n) = (0, 0);
    // Where to go on from if it does not fit: the last `*`, and one more
    // character for it.
    let mut again: Option<(usize, usize)> = None;
    while n < name.len() {
        let step = match glob.get(g) {
            Some('*') => {
                again = Some((g, n));
                g += 1;
                continue;
            }
            Some('?') => Some(g + 1),
            Some('[') => one_of(&glob, g, name[n]),
            Some(c) => (*c == name[n]).then_some(g + 1),
            None => None,
        };
        match (step, again) {
            (Some(next), _) => {
                g = next;
                n += 1;
            }
            (None, Some((star, from))) => {
                again = Some((star, from + 1));
                g = star + 1;
                n = from + 1;
            }
            (None, None) => return false,
        }
    }
    glob[g..].iter().all(|c| *c == '*')
}

/// Whether the set that begins at `from` has `c`: where the glob goes on
/// after it. One without an end is a plain bracket.
fn one_of(glob: &[char], from: usize, c: char) -> Option<usize> {
    let mut at = from + 1;
    let not = matches!(glob.get(at), Some('!' | '^'));
    at += usize::from(not);
    let start = at;
    let mut found = false;
    loop {
        match glob.get(at) {
            Some(']') if at > start => break,
            Some(&low) => {
                let range = glob.get(at + 1) == Some(&'-');
                match glob.get(at + 2) {
                    Some(&high) if range && high != ']' => {
                        found |= (low..=high).contains(&c);
                        at += 3;
                    }
                    _ => {
                        found |= low == c;
                        at += 1;
                    }
                }
            }
            None => return (c == '[').then_some(from + 1),
        }
    }
    (found != not).then_some(at + 1)
}

/// The answer to the portal: the files as addresses, and which filter was
/// chosen.
pub fn answer(paths: &[PathBuf], filter: Option<&Filter>) -> [Value; 2] {
    let uris: Vec<String> = paths.iter().map(|path| uri(path)).collect();
    let mut results = vec![
        ("uris", Value::strs(&uris)),
        ("writable", Value::Bool(true)),
    ];
    if let Some(filter) = filter {
        results.push(("current_filter", filter.given.clone()));
    }
    [Value::U32(0), Value::dict(results)]
}

/// The person did not choose (1), or it ended another way (2).
pub fn nothing(why: u32) -> [Value; 2] {
    [Value::U32(why), Value::dict(Vec::new())]
}

/// `file://` and the path, all but plain characters as `%XX` (RFC 3986).
fn uri(path: &Path) -> String {
    let mut uri = "file://".to_owned();
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(name: &str, patterns: &[(u32, &str)]) -> Value {
        let patterns = patterns
            .iter()
            .map(|(kind, text)| Value::Struct(vec![Value::U32(*kind), Value::str(text)]));
        Value::Struct(vec![
            Value::str(name),
            Value::Array("(us)".into(), patterns.collect()),
        ])
    }

    fn bytes(text: &str) -> Value {
        let bytes = text.bytes().chain([0]).map(Value::Byte).collect();
        Value::Array("y".into(), bytes)
    }

    fn asked(member: &str, options: Vec<(&str, Value)>) -> Request {
        let args = [
            Value::path("/org/freedesktop/portal/desktop/request/1_2/a"),
            Value::str("io.beize.app.brave-origin"),
            Value::str("wayland:abc"),
            Value::str("Enter your password"),
            Value::dict(options),
        ];
        Request::read(member, &args).expect("a request")
    }

    #[test]
    fn reads_what_chromium_asks() {
        let pictures = filter(
            "Image Files",
            &[(0, "*.[pP][nN][gG]"), (0, "*.[jJ][pP][gG]")],
        );
        let all = filter("Alle Dateien", &[(0, "*.*")]);
        let request = asked(
            "OpenFile",
            vec![
                ("multiple", Value::Bool(true)),
                ("current_folder", bytes("/home/a/Pictures")),
                (
                    "filters",
                    Value::Array("(sa(us))".into(), vec![all.clone(), pictures.clone()]),
                ),
                ("current_filter", pictures.clone()),
            ],
        );
        assert_eq!(request.asked, Asked::Open { several: true });
        assert_eq!(request.app, "brave-origin");
        assert_eq!(request.over.as_deref(), Some("abc"));
        assert_eq!(
            request.folder.as_deref(),
            Some(Path::new("/home/a/Pictures"))
        );
        let names: Vec<&str> = request.filters.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["All files", "Pictures"]);
        assert!(request.filter == 1 && request.pictures());
        assert!(request.filters[1].takes("Night.PNG") && !request.filters[1].takes("a.pdf"));
        assert!(request.filters[0].takes("Makefile"));
        let [code, results] = answer(
            &[PathBuf::from("/home/a/ä b.png")],
            Some(&request.filters[1]),
        );
        assert_eq!(code, Value::U32(0));
        assert_eq!(
            results.get("uris").map(Value::str_list),
            Some(vec!["file:///home/a/%C3%A4%20b.png".to_owned()])
        );
        assert_eq!(results.get("current_filter"), Some(&pictures));
    }

    #[test]
    fn a_name_is_one_visible_name() {
        let name = |name: &str| match asked("SaveFile", vec![("current_name", Value::str(name))]) {
            Request {
                asked: Asked::Save { name },
                ..
            } => name,
            other => panic!("{other:?}"),
        };
        assert_eq!(name("Boarding pass.pdf"), "Boarding pass.pdf");
        assert_eq!(name("../../.bashrc"), "-..-.bashrc");
        assert_eq!(name(".bashrc"), "bashrc");
        assert_eq!(name(""), "Untitled");
        let long = name(&("ä".repeat(300) + ".pdf"));
        assert!(long.len() <= LONGEST_NAME && long.ends_with("ä.pdf"));
        assert!(wrong(".profile").is_some() && wrong("a/b").is_some() && wrong(" ").is_some());
        assert_eq!(wrong("a.b"), None);
        assert_eq!(ending("a.tar.gz"), 1);
        assert_eq!(ending("Boarding pass.pdf"), 13);
        assert_eq!(ending("README"), 6);
        assert_eq!(ending(".tar.gz"), 4);
    }

    #[test]
    fn a_file_being_saved_again_keeps_its_place() {
        let request = asked("SaveFile", vec![("current_file", bytes("/home/a/x/b.txt"))]);
        assert_eq!(request.folder.as_deref(), Some(Path::new("/home/a/x")));
        assert_eq!(
            request.asked,
            Asked::Save {
                name: "b.txt".into()
            }
        );
    }

    #[test]
    fn several_get_names_that_are_free() {
        let dir = std::env::temp_dir().join(format!("beize-files-free-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let free = |names: &[&str]| -> Vec<String> {
            let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
            let paths = free(&dir, &names);
            let name = |p: &PathBuf| p.file_name().unwrap().to_string_lossy().into_owned();
            paths.iter().map(name).collect()
        };
        assert_eq!(
            free(&["a.png", "a.png", "b", "a 2.png"]),
            ["a.png", "a 2.png", "b", "a 2 2.png"]
        );
        std::fs::write(dir.join("a.png"), "").unwrap();
        std::fs::write(dir.join("a 2.png"), "").unwrap();
        assert_eq!(free(&["a.png"]), ["a 3.png"]);
        // The number has room in the longest name.
        let long = "ä".repeat(125) + ".png";
        std::fs::write(dir.join(&long), "").unwrap();
        assert_eq!(free(&[&long]), ["ä".repeat(124) + " 2.png"]);
        // As many as one question may have, all alike.
        let all = free(&vec!["x.txt"; MOST]);
        assert_eq!(all[MOST - 1], format!("x {MOST}.txt"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn globs() {
        for (glob, name, fits) in [
            ("*.png", "a.png", true),
            ("*.png", "a.png.exe", false),
            ("a?c", "abc", true),
            ("[a-c]x", "bx", true),
            ("[!a-c]x", "bx", false),
            ("[]]", "]", true),
            ("[x", "[x", true),
            ("*a*b*", "xxaxxbxx", true),
            ("*a*b", "ab ba", false),
            ("", "a", false),
            ("**", "", true),
        ] {
            assert_eq!(glob_matches(glob, name), fits, "{glob} {name}");
        }
        // No name takes it long.
        assert!(!glob_matches(&"*a".repeat(120), &"a".repeat(119)));
    }

    #[test]
    fn types_as_filters() {
        let read = |patterns: &[(u32, &str)]| Filter::read(&filter("X", patterns)).unwrap();
        let any = read(&[(1, "image/*")]);
        assert!(any.name == "Pictures" && any.takes("a.webp") && !any.takes("a.mp4"));
        let pdf = read(&[(1, "application/pdf")]);
        assert!(pdf.name == "X" && pdf.takes("A.PDF") && !pdf.takes("a.txt"));
    }
}

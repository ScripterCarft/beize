//! An app's recipe (`/usr/share/beize/apps/<id>.toml`, ADR 0039 §1): where
//! its vendor has it and with which key, what of its package is kept, how
//! it starts, what it may – each right with its reason – and what Beize sets
//! so that it fits in. It lies in the signed `/usr`: who reads it, as root
//! too, may trust it. A new recipe comes with an update of Beize, a new
//! version of an app does not.

use std::path::{Path, PathBuf};

use toml::de::{DeTable, DeValue};

use crate::{Refused, error, valid_id, valid_path};

/// Where the catalog lies, and what names another (the smoke test's, by a
/// drop-in of the services': root's to set).
pub const CATALOG: &str = "/usr/share/beize/apps";
const CATALOG_VARIABLE: &str = "BEIZE_APPS_CATALOG";

/// A vendor's APT repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Apt {
    pub url: String,
    pub suite: String,
    pub component: String,
    pub package: String,
    /// The vendor's keys, a file beside the recipe.
    pub key: String,
}

/// What an app may beyond its own files, the network, the graphics card and
/// its windows: each with the reason a person reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rights {
    /// Playing sound; until the microphone is a right of its own (ADR 0039,
    /// stage 4) recording too.
    pub sound: Option<String>,
    /// The person's Downloads folder.
    pub downloads: Option<String>,
    /// It builds sandboxes of its own inside Beize's (user, PID and network
    /// namespaces): a browser for its pages.
    pub own_sandbox: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub summary: String,
    pub apt: Apt,
    /// The directory of the package that is kept; the app sees it at the
    /// same place, below `/opt`. Nothing else of the package is unpacked.
    pub files: String,
    /// What starts it, below `files`, and what it is always started with.
    pub run: String,
    pub args: Vec<String>,
    /// Its icon's files below `files`, `{}` the pixels.
    pub icon: String,
    pub categories: Vec<String>,
    pub mime: Vec<String>,
    pub rights: Rights,
    /// Files Beize adds: the place below `files`, and the file beside the
    /// recipe.
    pub add: Vec<(String, String)>,
}

pub fn catalog() -> PathBuf {
    std::env::var_os(CATALOG_VARIABLE).map_or_else(|| CATALOG.into(), PathBuf::from)
}

/// The recipe of `id`, from the catalog.
pub fn read(id: &str) -> Result<Recipe, Refused> {
    let unknown = || Refused(error::NO_APP, format!("Beize knows no app {id:?}"));
    if !valid_id(id) {
        return Err(unknown());
    }
    let path = catalog().join(format!("{id}.toml"));
    let text = std::fs::read_to_string(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            unknown()
        } else {
            Refused::failed(format!("{}: {e}", path.display()))
        }
    })?;
    parse(id, &text).map_err(|e| Refused::failed(format!("{}: {e}", path.display())))
}

/// Every app of the catalog, by its id.
pub fn all() -> Result<Vec<Recipe>, Refused> {
    let dir = catalog();
    let entries =
        std::fs::read_dir(&dir).map_err(|e| Refused::failed(format!("{}: {e}", dir.display())))?;
    let mut ids: Vec<String> = entries
        .flatten()
        .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".toml")?.to_owned()))
        .collect();
    ids.sort();
    ids.iter().map(|id| read(id)).collect()
}

impl Recipe {
    /// A file beside the recipe.
    pub fn beside(name: &str) -> PathBuf {
        catalog().join(name)
    }

    /// The program in the sandbox.
    pub fn program(&self) -> String {
        format!("/{}/{}", self.files, self.run)
    }

    /// Its desktop file (freedesktop's Desktop Entry Specification): started
    /// by `beize-app`, never by the vendor's own `Exec`.
    pub fn desktop_file(&self) -> String {
        let list = |items: &[String]| items.iter().map(|i| format!("{i};")).collect::<String>();
        format!(
            "[Desktop Entry]\nType=Application\nName={}\nComment={}\nIcon={}\n\
             Exec=/usr/bin/beize-app run {} %U\nCategories={}\nMimeType={}\n\
             StartupNotify=true\n",
            self.name,
            self.summary,
            self.id,
            self.id,
            list(&self.categories),
            list(&self.mime),
        )
    }
}

pub fn parse(id: &str, text: &str) -> Result<Recipe, String> {
    let table = DeTable::parse(text).map_err(|e| e.to_string())?;
    let mut top = Table::new("", table.get_ref());
    let mut apt = top.table("apt")?;
    let mut rights = top.table("rights")?;
    let mut add = top.table("add")?;
    let recipe = Recipe {
        id: id.to_owned(),
        name: top.line("name")?,
        vendor: top.line("vendor")?,
        summary: top.line("summary")?,
        files: top.path("files")?,
        run: top.path("run")?,
        args: top.lines("args")?,
        icon: top.line("icon")?,
        categories: top.lines("categories")?,
        mime: top.lines("mime")?,
        apt: Apt {
            url: apt.line("url")?,
            suite: apt.path("suite")?,
            component: apt.path("component")?,
            package: apt.path("package")?,
            key: apt.path("key")?,
        },
        rights: Rights {
            sound: rights.maybe("sound")?,
            downloads: rights.maybe("downloads")?,
            own_sandbox: rights.maybe("own-sandbox")?,
        },
        add: add
            .keys()
            .into_iter()
            .map(|place| Ok((place.clone(), add.path(&place)?)))
            .collect::<Result<_, String>>()?,
    };
    for table in [top, apt, rights, add] {
        table.done()?;
    }
    if !recipe.apt.url.starts_with("https://") && !is_test() {
        return Err("a vendor's place must be https://".into());
    }
    if !recipe.files.starts_with("opt/") {
        return Err("files: only a directory below opt".into());
    }
    if !recipe.icon.contains("{}") || !valid_path(&recipe.icon.replace("{}", "0")) {
        return Err("icon: a path with {} for the pixels".into());
    }
    if let Some((place, _)) = recipe.add.iter().find(|(place, _)| !valid_path(place)) {
        return Err(format!("add: {place:?} is no path"));
    }
    Ok(recipe)
}

/// The smoke test's vendor is the machine around the VM, without a
/// certificate: its catalog is not `/usr`'s.
fn is_test() -> bool {
    catalog() != Path::new(CATALOG)
}

/// A table whose every key must be known.
struct Table<'a> {
    name: String,
    entries: Vec<(&'a str, &'a DeValue<'a>)>,
}

impl<'a> Table<'a> {
    fn new(name: &str, table: &'a DeTable<'a>) -> Table<'a> {
        Table {
            name: name.to_owned(),
            entries: table
                .iter()
                .map(|(k, v)| (k.get_ref().as_ref(), v.get_ref()))
                .collect(),
        }
    }

    fn keys(&self) -> Vec<String> {
        self.entries.iter().map(|(k, _)| (*k).to_owned()).collect()
    }

    fn take(&mut self, key: &str) -> Option<&'a DeValue<'a>> {
        let i = self.entries.iter().position(|(k, _)| *k == key)?;
        Some(self.entries.swap_remove(i).1)
    }

    /// A table in it; without one an empty one.
    fn table(&mut self, key: &str) -> Result<Table<'a>, String> {
        match self.take(key) {
            None => Ok(Table {
                name: key.to_owned(),
                entries: Vec::new(),
            }),
            Some(DeValue::Table(table)) => Ok(Table::new(key, table)),
            Some(_) => Err(format!("{key} is no table")),
        }
    }

    fn maybe(&mut self, key: &str) -> Result<Option<String>, String> {
        match self.take(key) {
            None => Ok(None),
            Some(value) => line(value)
                .map(Some)
                .ok_or_else(|| format!("{} {key}: one line of text", self.name)),
        }
    }

    fn line(&mut self, key: &str) -> Result<String, String> {
        self.maybe(key)?
            .ok_or_else(|| format!("{} {key} is missing", self.name))
    }

    fn path(&mut self, key: &str) -> Result<String, String> {
        let path = self.line(key)?;
        if valid_path(&path) {
            Ok(path)
        } else {
            Err(format!("{} {key}: {path:?} is no relative path", self.name))
        }
    }

    /// A list; without one an empty one.
    fn lines(&mut self, key: &str) -> Result<Vec<String>, String> {
        let odd = || format!("{} {key}: a list of lines", self.name);
        match self.entries.iter().find(|(k, _)| *k == key) {
            None => Ok(Vec::new()),
            Some((_, DeValue::Array(items))) => {
                let lines = items
                    .iter()
                    .map(|item| line(item.get_ref()).ok_or_else(odd))
                    .collect();
                self.take(key);
                lines
            }
            Some(_) => Err(odd()),
        }
    }

    fn done(self) -> Result<(), String> {
        match self.entries.first() {
            None => Ok(()),
            Some((key, _)) => Err(format!("{} {key} is unknown", self.name)),
        }
    }
}

/// Text that is one line and not empty.
fn line(value: &DeValue) -> Option<String> {
    match value {
        DeValue::String(text) if !text.is_empty() && !text.contains(char::is_control) => {
            Some(text.to_string())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
name = "App"
vendor = "Vendor"
summary = "Does things"
files = "opt/app"
run = "bin/app"
icon = "icon_{}.png"
mime = ["text/html"]
[apt]
url = "https://example.org"
suite = "stable"
component = "main"
package = "app"
key = "app.gpg"
[rights]
sound = "It plays"
[add]
"share/first" = "app.first"
"#;

    #[test]
    fn a_recipe_is_read_whole() {
        let recipe = parse("app", GOOD).unwrap();
        assert_eq!(recipe.program(), "/opt/app/bin/app");
        assert_eq!(recipe.rights.sound.as_deref(), Some("It plays"));
        assert_eq!(recipe.rights.downloads, None);
        assert_eq!(recipe.add, [("share/first".into(), "app.first".into())]);
        let desktop = recipe.desktop_file();
        assert!(desktop.contains("\nExec=/usr/bin/beize-app run app %U\n"));
        assert!(desktop.contains("\nMimeType=text/html;\n"));
    }

    #[test]
    fn what_a_recipe_does_not_say_right_is_an_error() {
        for (from, to) in [
            ("name = \"App\"\n", ""),
            ("name = \"App\"", "name = \"A\\nExec=evil\""),
            ("files = \"opt/app\"", "files = \"../app\""),
            ("files = \"opt/app\"", "files = \"usr/bin\""),
            ("https://", "http://"),
            ("run = \"bin/app\"", "run = \"/usr/bin/run0\""),
            ("sound", "sounds"),
            ("[rights]", "[right]"),
            ("icon_{}.png", "icon.png"),
            ("share/first", "../../etc/x"),
            ("mime = [\"text/html\"]", "mime = \"text/html\""),
        ] {
            assert!(GOOD.contains(from), "{from}");
            assert!(parse("app", &GOOD.replace(from, to)).is_err(), "{to}");
        }
    }

    /// The catalog of the image, as it is in the repository.
    #[test]
    fn every_recipe_of_the_catalog_reads_and_has_its_files() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("catalog");
        let mut found = 0;
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let name = entry.file_name().into_string().unwrap();
            let Some(id) = name.strip_suffix(".toml") else {
                continue;
            };
            assert!(valid_id(id), "{id}");
            let recipe = parse(id, &std::fs::read_to_string(entry.path()).unwrap()).unwrap();
            assert!(recipe.apt.url.starts_with("https://"), "{id}");
            for file in recipe.add.iter().map(|(_, f)| f).chain([&recipe.apt.key]) {
                assert!(dir.join(file).is_file(), "{id}: {file}");
            }
            found += 1;
        }
        assert!(found > 0);
    }
}

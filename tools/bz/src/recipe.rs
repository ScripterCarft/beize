use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use crate::paths::Paths;
#[cfg(test)]
use crate::source::Trust;
use crate::source::{Extra, Latest, RawSource, Source};
use crate::tree;
use crate::util;

/// Where a recipe installs its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// Runs on the build machine; installs straight into `build/tools`.
    Toolchain,
    /// Runs on Beize; installs into a staging directory that is merged into
    /// the sysroot and recorded in a manifest.
    Target,
}

/// A package description, read from `recipes/<name>.toml`.
#[derive(Debug)]
pub struct Recipe {
    pub name: String,
    pub version: String,
    pub stage: Option<Stage>,
    pub deps: Vec<String>,
    pub source: Option<Source>,
    /// Reuse the version and sources of another recipe (e.g. kernel headers).
    pub source_from: Option<String>,
    /// Additional archives unpacked into the main source tree.
    pub extra: Vec<Extra>,
    /// Paths in this repository the recipe builds from (Beize's own code);
    /// their content is part of the build fingerprint.
    pub repo: Vec<String>,
    pub build: Option<Build>,
    /// Crates moved on from the source's Cargo.lock (`crate::cargo`).
    pub cargo: Cargo,
    /// What of the package goes into the image (`crate::files`).
    pub files: Files,
    /// License, product names and assessed vulnerabilities (ADR 0022).
    pub sbom: Sbom,
    /// The recipe text, part of the build fingerprint – without the `latest`
    /// lines and the metadata tables: where releases are announced, what the
    /// image takes and what the package is called elsewhere do not change
    /// the build.
    pub text: String,
    /// The metadata tables as written, an input of the trees built from it.
    pub metadata_text: String,
}

/// The recipe's `[sbom]` table (ADR 0022).
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sbom {
    /// SPDX license expression of the package.
    pub license: Option<String>,
    /// CPE 2.3 prefixes (`cpe:2.3:<part>:<vendor>:<product>`) the NVD knows
    /// the package by; empty for what has none (data, firmware).
    pub cpe: Option<Vec<String>>,
    /// Vulnerabilities assessed as not affecting Beize, with the reason:
    /// CVE IDs from the NVD, RUSTSEC IDs from RustSec.
    #[serde(default, rename = "cve-ignore")]
    pub cve_ignore: std::collections::BTreeMap<String, String>,
    /// For a Rust project's source: its Cargo.lock, whose crates `bz cve`
    /// checks against RustSec (the workspace's own: cargo-deny).
    #[serde(rename = "cargo-lock")]
    pub cargo_lock: Option<String>,
}

/// The recipe's `[files]` table (`crate::files`).
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Files {
    /// Patterns of the files that go into the image.
    #[serde(default)]
    pub image: Vec<String>,
    /// Files only for building other packages, each with its reason.
    #[serde(default)]
    pub build: Vec<BuildOnly>,
    /// linux-firmware only (`crate::firmware`), each with its reason:
    /// firmware the kernel's modules request that the image leaves out,
    #[serde(default)]
    pub omit: Vec<FirmwareRule>,
    /// requested names whose driver steps down from the version it names
    /// to the newest one there is,
    #[serde(default)]
    pub descend: Vec<FirmwareRule>,
    /// and names a driver composes at run time, which `modinfo` lacks.
    #[serde(default)]
    pub runtime: Vec<FirmwareRule>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildOnly {
    pub path: String,
    pub why: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FirmwareRule {
    /// Pattern below `/usr/lib/firmware`, as the modules name the file.
    pub path: String,
    pub why: String,
}

/// The metadata tables, which end a recipe: nothing in them changes how the
/// package builds. The first one starts the metadata.
const METADATA_TABLES: [&str; 3] = ["[sbom]", "[sbom.cve-ignore]", "[files]"];

/// The recipe's `[cargo]` table, for a Rust project's source.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cargo {
    /// Crate name → the release to build with instead of the one in the
    /// source's Cargo.lock.
    #[serde(default)]
    pub update: std::collections::BTreeMap<String, CargoUpdate>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CargoUpdate {
    pub version: String,
    /// Why: the advisories it fixes.
    pub why: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    /// Shell script run with `bash -euo pipefail` inside a fresh build directory.
    pub script: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRecipe {
    name: String,
    #[serde(default)]
    version: String,
    stage: Option<Stage>,
    #[serde(default)]
    deps: Vec<String>,
    source: Option<RawSource>,
    source_from: Option<String>,
    #[serde(default)]
    extra: Vec<RawSource>,
    #[serde(default)]
    repo: Vec<String>,
    build: Option<Build>,
    #[serde(default)]
    cargo: Cargo,
    #[serde(default)]
    files: Files,
    #[serde(default)]
    sbom: Sbom,
}

impl Recipe {
    pub fn load(paths: &Paths, name: &str) -> Result<Self> {
        let path = paths.recipe_file(name);
        let text =
            fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
        let mut recipe =
            Self::parse(&text).with_context(|| format!("parsing {}", path.display()))?;
        if recipe.name != name {
            bail!("{} declares name {:?}", path.display(), recipe.name);
        }
        if let Some(other) = recipe.source_from.clone() {
            let base = Self::load(paths, &other)?;
            recipe.version = base.version;
            recipe.source = base.source;
            recipe.extra = base.extra;
        }
        Ok(recipe)
    }

    pub(crate) fn parse(text: &str) -> Result<Self> {
        let raw: RawRecipe = toml::from_str(text)?;
        if raw.source.is_some() && raw.source_from.is_some() {
            bail!("source and source_from are mutually exclusive");
        }
        let source = raw
            .source
            .map(|s| s.into_source(&raw.version))
            .transpose()
            .context("in [source]")?;
        let extra = raw
            .extra
            .into_iter()
            .map(|s| s.into_extra(&raw.version))
            .collect::<Result<_>>()
            .context("in [[extra]]")?;
        // What builds the package ends with one newline, however many blank
        // lines come before the metadata: adding it changes no fingerprint.
        let start = METADATA_TABLES
            .iter()
            .filter_map(|table| text.find(&format!("\n{table}\n")))
            .min();
        let (build_text, metadata_text) = match start {
            Some(at) => (
                format!("{}\n", text[..at].trim_end_matches('\n')),
                &text[at + 1..],
            ),
            None => (text.to_owned(), ""),
        };
        if let Some(table) = metadata_text
            .lines()
            .map(str::trim)
            .find(|line| line.starts_with('[') && !METADATA_TABLES.contains(line))
        {
            bail!("{table} comes after the metadata tables, which end a recipe");
        }
        Ok(Self {
            name: raw.name,
            version: raw.version,
            stage: raw.stage,
            deps: raw.deps,
            source,
            source_from: raw.source_from,
            extra,
            repo: raw.repo,
            build: raw.build,
            cargo: raw.cargo,
            files: raw.files,
            sbom: raw.sbom,
            text: build_text
                .split_inclusive('\n')
                .filter(|line| !line.trim_start().starts_with("latest = "))
                .collect(),
            metadata_text: metadata_text.to_owned(),
        })
    }

    /// All sources of this recipe: the main one and its extras.
    pub fn sources(&self) -> impl Iterator<Item = &Source> {
        self.source
            .iter()
            .chain(self.extra.iter().map(|e| &e.source))
    }

    /// Unpacks the sources into `work/src/<stem>` and returns that directory.
    /// Recipes sharing a source share the tree; builds always happen out of tree.
    pub fn unpack(&self, paths: &Paths) -> Result<PathBuf> {
        // One at a time: recipes that share a source (linux-headers and the
        // kernel) may unpack it side by side.
        static UNPACKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _unpacking = UNPACKING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let source = self
            .source
            .as_ref()
            .with_context(|| format!("{} has no source", self.name))?;
        let dir = paths.work.join("src").join(source.stem()?);
        let stamp = dir.join(".beize-unpacked");
        let fingerprint = self
            .sources()
            .map(Source::pin)
            .collect::<Vec<_>>()
            .join("\n");
        if fs::read_to_string(&stamp).is_ok_and(|s| s == fingerprint) {
            return Ok(dir);
        }

        util::step(&format!("Unpacking {} {}", self.name, self.version));
        tree::remove(&dir)?;
        source.extract_into(paths, &dir)?;
        for extra in &self.extra {
            extra.source.extract_into(paths, &dir.join(&extra.dest))?;
        }
        for extra in &self.extra {
            if let Some(Latest::PinnedBy(file)) = &extra.source.latest {
                check_pinned_by(&dir.join(file), extra.source.pin())
                    .with_context(|| format!("{}: [[extra]] {}", self.name, extra.dest))?;
            }
        }
        fs::write(&stamp, fingerprint)?;
        Ok(dir)
    }
}

/// An extra pinned by the main source must carry the checksum the source's
/// `file` names (a Meson wrap's `source_hash`): updating the main source
/// without its extras fails here instead of building with stale ones.
fn check_pinned_by(file: &Path, sha256: &str) -> Result<()> {
    let text = fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let named = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .find(|(key, _)| key.trim() == "source_hash")
        .map(|(_, value)| value.trim())
        .with_context(|| format!("{} names no source_hash", file.display()))?;
    ensure!(
        named == sha256,
        "{} pins {named}, the recipe {sha256}: update the recipe with the source",
        file.display()
    );
    Ok(())
}

/// Recipes in `recipes/`, sorted by name.
pub fn all_names(paths: &Paths) -> Result<Vec<String>> {
    names_in(&paths.root.join("recipes"))
}

fn names_in(dir: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "toml")
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            names.push(stem.to_owned());
        }
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "b4c5dfbe51a364a6c7f03869200f88c8e1f77403539005f14b7fc6bc91b8d8ba";

    fn signed(url: &str, keyring: &str) -> String {
        format!(
            "url = \"{url}\"\nsha256 = \"{DIGEST}\"\nsignature = \"{url}.sig\"\nkeyring = \"{keyring}\"\n"
        )
    }

    /// A Meson wrap pins its archive: the recipe's pin must be the same.
    #[test]
    fn pinned_by_compares_the_wrap_checksum() {
        let dir = std::env::temp_dir().join(format!("bz-pinned-by-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let wrap = dir.join("syn-2-rs.wrap");
        fs::write(
            &wrap,
            format!("[wrap-file]\nsource_filename = syn-2.0.87.tar.gz\nsource_hash = {DIGEST}\n"),
        )
        .unwrap();
        assert!(check_pinned_by(&wrap, DIGEST).is_ok());
        assert!(check_pinned_by(&wrap, &"0".repeat(64)).is_err());
        fs::write(&wrap, "[wrap-file]\n").unwrap();
        assert!(check_pinned_by(&wrap, DIGEST).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Adding or changing the metadata ([sbom], [files]) must not change
    /// what builds the package: anything else rebuilds the whole system (and
    /// every CI cache).
    #[test]
    fn metadata_is_not_part_of_the_build_text() {
        let recipe = "name = \"p\"\nversion = \"1\"\n\n[build]\nscript = '''\nmake\n'''\n";
        let plain = Recipe::parse(recipe).unwrap();
        for metadata in [
            "\n[files]\nimage = [\"usr/bin/p\"]\n",
            "[files]\n",
            "\n\n[files]\nbuild = [{ path = \"usr/bin/q\", why = \"x\" }]\n",
            "\n[sbom]\nlicense = \"MIT\"\ncpe = [\n  \"cpe:2.3:a:p:p\",\n]\n\n\
             [sbom.cve-ignore]\n\"CVE-1-1\" = \"x\"\n\n[files]\nimage = []\n",
        ] {
            let with = Recipe::parse(&format!("{recipe}{metadata}")).unwrap();
            assert_eq!(with.text, plain.text, "{metadata:?}");
            assert!(with.metadata_text.starts_with('['));
        }
        let after = format!("{recipe}\n[files]\nimage = []\n\n[source]\nurl = \"x\"\n");
        assert!(Recipe::parse(&after).is_err());
    }

    /// Every source names its license and its products in the NVD (ADR 0022).
    #[test]
    fn every_source_has_license_and_cpe() {
        let paths = Paths::new(crate::variant::DEFAULT).unwrap();
        for name in all_names(&paths).unwrap() {
            let recipe = Recipe::load(&paths, &name).unwrap();
            if recipe.source.is_none() && recipe.repo.is_empty() {
                continue;
            }
            let license = recipe.sbom.license.as_deref().unwrap_or("");
            assert!(!license.is_empty(), "{name}: [sbom] license is missing");
            if recipe.repo.is_empty() {
                let cpe = recipe.sbom.cpe.as_ref();
                assert!(cpe.is_some(), "{name}: [sbom] cpe is missing");
                for entry in cpe.into_iter().flatten() {
                    assert!(
                        entry.starts_with("cpe:2.3:") && entry.split(':').count() == 5,
                        "{name}: {entry} is no cpe:2.3:<part>:<vendor>:<product>"
                    );
                }
            }
            for (cve, why) in &recipe.sbom.cve_ignore {
                assert!(
                    (cve.starts_with("CVE-") || cve.starts_with("RUSTSEC-"))
                        && !why.trim().is_empty(),
                    "{name}: {cve}"
                );
            }
        }
    }

    #[test]
    fn parses_extras_and_deps() {
        let recipe = Recipe::parse(&format!(
            "name = \"gcc\"\nversion = \"16\"\nstage = \"toolchain\"\ndeps = [\"glibc\"]\n\
             [source]\n{}\n[[extra]]\n{}dest = \"gmp\"\n",
            signed("https://x/gcc-{version}.tar.xz", "gcc"),
            signed("https://x/gmp.tar.xz", "gmp"),
        ))
        .unwrap();
        assert_eq!(recipe.stage, Some(Stage::Toolchain));
        assert_eq!(recipe.deps, ["glibc"]);
        assert_eq!(recipe.extra[0].dest, "gmp");
        assert_eq!(recipe.sources().count(), 2);
        assert_eq!(recipe.source.unwrap().stem().unwrap(), "gcc-16");
    }

    #[test]
    fn where_releases_are_announced_is_not_part_of_the_build() {
        let plain = format!(
            "name = \"a\"\n[source]\n{}",
            signed("https://x/a.tar.xz", "a")
        );
        let monitored = plain.replace(
            "[source]\n",
            "[source]\nlatest = { release-monitoring = 1 }\n",
        );
        let recipe = Recipe::parse(&monitored).unwrap();
        assert_eq!(recipe.text, plain);
        assert_eq!(
            recipe.source.unwrap().latest,
            Some(crate::source::Latest::ReleaseMonitoring(1))
        );
    }

    #[test]
    fn rejects_unknown_fields() {
        assert!(Recipe::parse("name = \"a\"\npatches = []\n").is_err());
    }

    /// A recipe of Beize's own code names every crate it builds (`repo`),
    /// the crates they depend on by path too: `repo` is part of its
    /// fingerprint, and a change to a crate left out would not build it
    /// again (beize-ui lacked beize-varlink, 30.11.).
    #[test]
    fn repository_recipes_name_the_crates_they_depend_on() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for name in names_in(&root.join("recipes")).unwrap() {
            let path = root.join("recipes").join(format!("{name}.toml"));
            let recipe = Recipe::parse(&fs::read_to_string(&path).unwrap()).unwrap();
            for entry in recipe.repo.iter().filter(|e| e.starts_with("os/")) {
                let dir = root.join(entry);
                assert!(dir.is_dir(), "{name}: {entry} is not there");
                // Files of a crate's a recipe installs (GTK's theme).
                let Ok(manifest) = fs::read_to_string(dir.join("Cargo.toml")) else {
                    continue;
                };
                let manifest: toml::Table = toml::from_str(&manifest).unwrap();
                let Some(deps) = manifest.get("dependencies").and_then(|d| d.as_table()) else {
                    continue;
                };
                for dep in deps.values() {
                    let Some(dep_path) = dep.get("path").and_then(|p| p.as_str()) else {
                        continue;
                    };
                    let crate_dir = Path::new(dep_path).file_name().unwrap().to_str().unwrap();
                    let wanted = format!("os/{crate_dir}");
                    assert!(
                        recipe.repo.contains(&wanted),
                        "{name}: {entry} depends on {wanted}, which `repo` does not name"
                    );
                }
            }
        }
    }

    #[test]
    fn all_repository_recipes_parse_and_have_keyrings() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = names_in(&root.join("recipes")).unwrap();
        assert!(!names.is_empty());
        for name in names {
            let path = root.join("recipes").join(format!("{name}.toml"));
            let recipe = Recipe::parse(&fs::read_to_string(&path).unwrap())
                .unwrap_or_else(|e| panic!("{}: {e:#}", path.display()));
            assert_eq!(recipe.name, name, "{}", path.display());
            for source in recipe.sources() {
                if let Trust::Signed { keyring } = &source.trust
                    && let Err(e) = crate::source::Keyring::find(&root, keyring)
                {
                    panic!("{name}: {e}");
                }
            }
            // `bz outdated` must be able to check every source: the main one
            // names where releases are announced, an extra too unless it is
            // part of the same release (its file carries the version).
            if let Some(source) = &recipe.source {
                assert!(source.latest.is_some(), "{name}: [source] needs `latest`");
            }
            for extra in &recipe.extra {
                assert!(
                    extra.source.latest.is_some()
                        || extra.source.stem().unwrap().contains(&recipe.version),
                    "{name}: [[extra]] {} needs `latest`",
                    extra.dest
                );
            }
        }
    }
}

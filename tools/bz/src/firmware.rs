//! Firmware for the kernel's modules (ADR 0015): exactly the files the
//! modules request (`modinfo --field firmware`), from linux-firmware, laid
//! out as its `WHENCE` describes – a name upstream lists as a `Link:` becomes
//! a relative symlink to the one copy, as `copy-firmware.sh` installs it.
//! Uncompressed: `/usr`'s EROFS compresses them already (zstd), and the
//! kernel need not unpack them before handing them to the device.
//!
//! `modinfo` is not the whole truth for every driver (ADR 0035 §4), so the
//! recipe adds two rules, each with its reason and each needing a match:
//! `descend` for drivers that name their newest version and step down to
//! what is there (iwlwifi), `runtime` for names a driver composes while it
//! runs (btintel). A name a package already ships (wireless-regdb's
//! `regulatory.db`) is that package's.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::files;
use crate::kernel::{self, Kernel};
use crate::paths::Paths;
use crate::recipe::{Files, FirmwareRule, Recipe};
use crate::say;
use crate::stamp::{Fingerprint, Stamp};
use crate::tree;
use crate::usr::sysroot_command;
use crate::util;

/// Where the kernel looks for firmware, in the `/usr` tree.
const FIRMWARE_DIR: &str = "usr/lib/firmware";

/// Installs the firmware `kernel`'s modules request into `root`.
pub fn install(paths: &Paths, kernel: &Kernel, root: &Path) -> Result<()> {
    let dest = root.join(FIRMWARE_DIR);
    let requested: BTreeSet<String> = requested(paths, kernel)?
        .into_iter()
        .filter(|name| !dest.join(name).exists())
        .collect();
    if requested.is_empty() {
        return Ok(());
    }
    let tree = build(paths, &requested)?;
    fs::create_dir_all(&dest)?;
    util::run(
        Command::new("cp")
            .arg("--recursive")
            .arg("--no-dereference")
            .arg(format!("{}/.", tree.display()))
            .arg(&dest),
    )
}

/// The firmware names all modules request, sorted, each once.
fn requested(paths: &Paths, kernel: &Kernel) -> Result<BTreeSet<String>> {
    let modules = kernel::module_files(&kernel.modules)?;
    let output = util::output(
        sysroot_command(paths, "usr/bin/modinfo")
            .args(["--field", "firmware"])
            .args(&modules),
    )?;
    Ok(output.split_whitespace().map(str::to_owned).collect())
}

/// The firmware tree for `requested`, made once per request list and
/// linux-firmware release: unpacking linux-firmware (632 MB) takes a minute.
fn build(paths: &Paths, requested: &BTreeSet<String>) -> Result<PathBuf> {
    let recipe = Recipe::load(paths, "linux-firmware")?;
    let source = recipe
        .source
        .as_ref()
        .context("linux-firmware has no source")?;
    let requested = &kept(&recipe.files.omit, requested)?;
    let out = paths.work.join("firmware");
    let list = requested.iter().cloned().collect::<Vec<_>>().join("\n");
    let stamp = Stamp::new(
        paths,
        "firmware",
        Fingerprint::new()?.text(&recipe.text).text(&list),
        &[&out],
    );
    if stamp.is_current() {
        say!("  firmware is up to date");
        return Ok(out);
    }
    stamp.clear()?;

    util::step("Collecting firmware");
    let archive = source.fetch(paths, false)?;
    let top = source.stem()?;
    let work = tree::recreate(&paths.work.join("firmware-src"))?;
    extract(&archive, &work, &[format!("{top}/WHENCE")])?;
    let whence = Whence::parse(&fs::read_to_string(work.join(&top).join("WHENCE"))?);
    let chosen = choose(&recipe.files, requested, &whence)?;
    if !chosen.unreleased.is_empty() {
        say!(
            "  firmware: {} names of chips linux-firmware has no file for (unreleased steps), left out",
            chosen.unreleased.len()
        );
    }

    let resolved = chosen
        .names
        .iter()
        .map(|name| Ok((name.clone(), resolve(&whence.links, name)?)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    let files: BTreeSet<&String> = resolved.values().collect();
    extract(
        &archive,
        &work,
        &files
            .iter()
            .map(|file| format!("{top}/{file}"))
            .collect::<Vec<_>>(),
    )?;

    tree::recreate(&out)?;
    for file in &files {
        let target = out.join(file);
        fs::create_dir_all(target.parent().context("firmware without a directory")?)?;
        fs::copy(work.join(&top).join(file), &target)?;
    }
    for (name, file) in &resolved {
        if name != file {
            let link = out.join(name);
            fs::create_dir_all(link.parent().context("firmware without a directory")?)?;
            symlink(relative(name, file), &link)
                .with_context(|| format!("linking {name} to {file}"))?;
        }
    }
    tree::normalize_mtimes(&out)?;
    fs::remove_dir_all(&work)?;
    say!(
        "  firmware: {} files requested, {} of them links -> {}",
        resolved.len(),
        resolved.len() - files.len(),
        out.display()
    );
    stamp.write()?;
    Ok(out)
}

/// `requested` without what linux-firmware's `[files] omit` leaves out. Each
/// entry needs a reason and must match a request, so none outlives its cause.
fn kept(omit: &[FirmwareRule], requested: &BTreeSet<String>) -> Result<BTreeSet<String>> {
    for entry in omit {
        reasoned("omit", entry)?;
        if !requested
            .iter()
            .any(|name| files::matches(&entry.path, name))
        {
            bail!(
                "linux-firmware: omit {} matches no firmware a module requests",
                entry.path
            );
        }
    }
    Ok(requested
        .iter()
        .filter(|name| !omit.iter().any(|entry| files::matches(&entry.path, name)))
        .cloned()
        .collect())
}

fn reasoned(table: &str, rule: &FirmwareRule) -> Result<()> {
    if rule.why.trim().is_empty() {
        bail!("linux-firmware: {table} {} needs a reason (why)", rule.path);
    }
    Ok(())
}

/// What linux-firmware's `WHENCE` says is in the archive: every file and
/// every link, by its name from the top.
struct Whence {
    files: BTreeSet<String>,
    links: BTreeMap<String, String>,
}

impl Whence {
    fn parse(text: &str) -> Self {
        let files = text
            .lines()
            .filter_map(|line| {
                line.strip_prefix("File:")
                    .or_else(|| line.strip_prefix("RawFile:"))
            })
            .map(|name| name.trim().trim_matches('"').to_owned())
            .collect();
        Self {
            files,
            links: parse_links(text),
        }
    }

    /// `name` reaches a file in the archive, through links or not.
    fn has(&self, name: &str) -> Result<bool> {
        Ok(self.files.contains(&resolve(&self.links, name)?))
    }

    /// Every name in the archive, files and links.
    fn names(&self) -> impl Iterator<Item = &String> {
        self.files.iter().chain(self.links.keys())
    }
}

/// The firmware the image gets for the modules' requests.
#[derive(Debug, Default, PartialEq)]
struct Chosen {
    names: BTreeSet<String>,
    /// Requested names whose whole family linux-firmware lacks: chips that
    /// were never sold in that step (iwlwifi names A0 silicon too).
    unreleased: Vec<String>,
}

/// `requested` as the drivers will find it in linux-firmware: a name that
/// is there as it is; one a `descend` rule covers as the newest version at
/// or below it; and everything a `runtime` rule names. A request that is
/// not there and no rule covers stops the build, as does a rule without a
/// match.
fn choose(rules: &Files, requested: &BTreeSet<String>, whence: &Whence) -> Result<Chosen> {
    let mut chosen = Chosen::default();
    let mut used = BTreeSet::new();
    for name in requested {
        if whence.has(name)? {
            chosen.names.insert(name.clone());
            continue;
        }
        let Some(rule) = rules
            .descend
            .iter()
            .find(|rule| files::matches(&rule.path, name))
        else {
            bail!("{name}: a module requests it, but linux-firmware does not have it");
        };
        used.insert(&rule.path);
        match descend(name, whence)? {
            Step::Found(file) => {
                chosen.names.insert(file);
            }
            Step::Unreleased => chosen.unreleased.push(name.clone()),
        }
    }
    for rule in &rules.descend {
        reasoned("descend", rule)?;
        if !used.contains(&rule.path) {
            bail!(
                "linux-firmware: descend {} covers no missing firmware a module requests",
                rule.path
            );
        }
    }
    for rule in &rules.runtime {
        reasoned("runtime", rule)?;
        let matching: Vec<String> = whence
            .names()
            .filter(|name| files::matches(&rule.path, name))
            .cloned()
            .collect();
        if matching.is_empty() {
            bail!(
                "linux-firmware: runtime {} matches nothing in linux-firmware",
                rule.path
            );
        }
        chosen.names.extend(matching);
    }
    Ok(chosen)
}

/// Where stepping down from a missing name ends.
#[derive(Debug, PartialEq)]
enum Step {
    /// The newest file of the family at or below the name's version.
    Found(String),
    /// linux-firmware has no file of the family at all.
    Unreleased,
}

/// The version of `<family>-<version>.ucode` as iwlwifi orders it
/// (`iwl-drv.c`): API numbers up to 102, then core releases `c<N>` above all
/// of them (`ENCODE_CORE_AS_API`). A family's `.pnvm` goes with its ucode.
fn version(name: &str) -> Option<(&str, u32)> {
    let stem = name.strip_suffix(".ucode")?;
    let (family, version) = stem.rsplit_once('-')?;
    let key = match version.strip_prefix('c') {
        Some(core) => 1000 + core.parse::<u32>().ok()?,
        None => version.parse().ok()?,
    };
    Some((family, key))
}

/// Steps down from `name`, which linux-firmware lacks, as the driver does
/// when it loads: the newest file of its family at or below its version.
/// A family the archive has but nothing at or below stops the build, and so
/// does a missing `.pnvm` of a family that is there.
fn descend(name: &str, whence: &Whence) -> Result<Step> {
    let in_family = |family: &str| {
        whence
            .names()
            .filter_map(|other| version(other).filter(|(f, _)| *f == family))
            .map(|(_, key)| key)
            .collect::<Vec<_>>()
    };
    if let Some(family) = name.strip_suffix(".pnvm") {
        if in_family(family).is_empty() {
            return Ok(Step::Unreleased);
        }
        bail!("{name}: linux-firmware has the family's firmware, but not this file");
    }
    let Some((family, wanted)) = version(name) else {
        bail!("{name}: a descend rule covers it, but it has no version to step down from");
    };
    let versions = in_family(family);
    if versions.is_empty() {
        return Ok(Step::Unreleased);
    }
    let Some(best) = versions.into_iter().filter(|key| *key <= wanted).max() else {
        bail!("{name}: linux-firmware has only newer firmware of this family");
    };
    let found = whence
        .names()
        .find(|other| version(other) == Some((family, best)))
        .context("the version found has a name")?;
    Ok(Step::Found(found.clone()))
}

/// Extracts exactly `members` from `archive` into `dir`; tar fails when one
/// is missing, so a module requesting firmware linux-firmware lacks stops
/// the build.
fn extract(archive: &Path, dir: &Path, members: &[String]) -> Result<()> {
    util::run(
        Command::new("tar")
            .arg("--extract")
            .arg("--file")
            .arg(archive)
            .arg("--directory")
            .arg(dir)
            .args(members),
    )
}

/// The `Link: <name> -> <target>` lines of `WHENCE`, the target relative to
/// the name's directory as a symlink's, resolved to a path from the top.
fn parse_links(whence: &str) -> BTreeMap<String, String> {
    whence
        .lines()
        .filter_map(|line| line.strip_prefix("Link:"))
        .filter_map(|rest| rest.split_once("->"))
        .map(|(name, target)| {
            let name = name.trim();
            let dir = Path::new(name).parent().unwrap_or(Path::new(""));
            let target = tree::lexical(&dir.join(target.trim()));
            (name.to_owned(), target.to_string_lossy().into_owned())
        })
        .collect()
}

/// The file `name` is in the archive: following links, which may name a
/// directory (`nvidia/ga104/gsp -> ../ga102/gsp`) or another link.
fn resolve(links: &BTreeMap<String, String>, name: &str) -> Result<String> {
    let mut path = name.to_owned();
    'follow: for _ in 0..16 {
        let mut prefix = PathBuf::new();
        let parts: Vec<_> = Path::new(&path).components().collect();
        for (at, part) in parts.iter().enumerate() {
            prefix.push(part);
            if let Some(target) = links.get(&*prefix.to_string_lossy()) {
                let mut followed = PathBuf::from(target);
                followed.extend(&parts[at + 1..]);
                path = followed.to_string_lossy().into_owned();
                continue 'follow;
            }
        }
        return Ok(path);
    }
    bail!("{name}: more than 16 links in linux-firmware's WHENCE")
}

/// The symlink at `name` that points to `file`, both from the top.
fn relative(name: &str, file: &str) -> PathBuf {
    let up = Path::new(name)
        .parent()
        .map_or(0, |dir| dir.components().count());
    let mut link: PathBuf = (0..up).map(|_| Component::ParentDir).collect();
    link.push(file);
    link
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHENCE: &str = "Driver: nouveau\n\
                          File: nvidia/ga102/gsp/gsp-570.144.bin\n\
                          Link: nvidia/ga104/gsp -> ../ga102/gsp\n\
                          Link: nvidia/ga104/gr/fecs_bl.bin -> ../../ga102/gr/fecs_bl.bin\n\
                          Link: nvidia/ga107/gsp -> ../ga104/gsp\n";

    #[test]
    fn links_resolve_to_the_one_file() {
        let links = parse_links(WHENCE);
        assert_eq!(links["nvidia/ga104/gsp"], "nvidia/ga102/gsp");
        for (name, file) in [
            (
                "nvidia/ga102/gsp/gsp-570.144.bin",
                "nvidia/ga102/gsp/gsp-570.144.bin",
            ),
            (
                "nvidia/ga104/gsp/gsp-570.144.bin",
                "nvidia/ga102/gsp/gsp-570.144.bin",
            ),
            ("nvidia/ga104/gr/fecs_bl.bin", "nvidia/ga102/gr/fecs_bl.bin"),
            // A link to a link.
            (
                "nvidia/ga107/gsp/gsp-570.144.bin",
                "nvidia/ga102/gsp/gsp-570.144.bin",
            ),
        ] {
            assert_eq!(resolve(&links, name).unwrap(), file, "{name}");
        }
    }

    #[test]
    fn omit_takes_out_what_it_names_and_must_match() {
        let requested: BTreeSet<String> = [
            "nvidia/ga102/gsp/gsp-535.113.01.bin",
            "nvidia/ga102/gsp/gsp-570.144.bin",
            "nvidia/tu102/gsp/booter_load-535.113.01.bin",
        ]
        .map(str::to_owned)
        .into();
        let omit = |path: &str, why: &str| FirmwareRule {
            path: path.to_owned(),
            why: why.to_owned(),
        };
        let kept = kept(
            &[omit("nvidia/*/gsp/*-535.113.01.bin", "older GSP")],
            &requested,
        )
        .unwrap();
        assert_eq!(kept, ["nvidia/ga102/gsp/gsp-570.144.bin".to_owned()].into());
        assert!(super::kept(&[omit("nvidia/*/gsp/*-999.bin", "x")], &requested).is_err());
        assert!(super::kept(&[omit("nvidia/*/gsp/*-535.113.01.bin", " ")], &requested).is_err());
    }

    /// linux-firmware's layout for iwlwifi and btintel, shortened.
    const WIRELESS: &str = "Driver: iwlwifi\n\
                            File: intel/iwlwifi/iwlwifi-so-a0-gf-a0-86.ucode\n\
                            Link: iwlwifi-so-a0-gf-a0-86.ucode -> intel/iwlwifi/iwlwifi-so-a0-gf-a0-86.ucode\n\
                            File: intel/iwlwifi/iwlwifi-so-a0-gf-a0-89.ucode\n\
                            Link: iwlwifi-so-a0-gf-a0-89.ucode -> intel/iwlwifi/iwlwifi-so-a0-gf-a0-89.ucode\n\
                            File: intel/iwlwifi/iwlwifi-so-a0-gf-a0.pnvm\n\
                            Link: iwlwifi-so-a0-gf-a0.pnvm -> intel/iwlwifi/iwlwifi-so-a0-gf-a0.pnvm\n\
                            File: intel/iwlwifi/iwlwifi-gl-c0-fm-c0-101.ucode\n\
                            Link: iwlwifi-gl-c0-fm-c0-101.ucode -> intel/iwlwifi/iwlwifi-gl-c0-fm-c0-101.ucode\n\
                            File: intel/iwlwifi/iwlwifi-gl-c0-fm-c0-c103.ucode\n\
                            Link: iwlwifi-gl-c0-fm-c0-c103.ucode -> intel/iwlwifi/iwlwifi-gl-c0-fm-c0-c103.ucode\n\
                            File: intel/iwlwifi/iwlwifi-gl-c0-fm-c0-c109.ucode\n\
                            Link: iwlwifi-gl-c0-fm-c0-c109.ucode -> intel/iwlwifi/iwlwifi-gl-c0-fm-c0-c109.ucode\n\
                            Driver: btusb\n\
                            File: intel/ibt-0040-0041.sfi\n\
                            File: intel/ibt-0040-0041.ddc\n\
                            Link: intel/ibt-0040-4150.sfi -> ibt-0040-0041.sfi\n";

    fn rule(path: &str) -> FirmwareRule {
        FirmwareRule {
            path: path.to_owned(),
            why: "because".to_owned(),
        }
    }

    fn rules(descend: &[&str], runtime: &[&str]) -> Files {
        Files {
            descend: descend.iter().map(|path| rule(path)).collect(),
            runtime: runtime.iter().map(|path| rule(path)).collect(),
            ..Files::default()
        }
    }

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn iwlwifi_versions_order_as_the_driver_steps_down() {
        assert_eq!(version("iwlwifi-x-89.ucode"), Some(("iwlwifi-x", 89)));
        assert_eq!(version("iwlwifi-x-c107.ucode"), Some(("iwlwifi-x", 1107)));
        assert!(version("iwlwifi-x-102.ucode") < version("iwlwifi-x-c100.ucode"));
        assert_eq!(version("iwlwifi-x.pnvm"), None);
        assert_eq!(version("regulatory.db"), None);
    }

    #[test]
    fn a_missing_version_steps_down_to_the_newest_below() {
        let whence = Whence::parse(WIRELESS);
        let requested = set(&[
            // There as it is.
            "iwlwifi-so-a0-gf-a0-89.ucode",
            "iwlwifi-so-a0-gf-a0.pnvm",
            // c107 is missing; c109 is newer than the driver knows, so c103.
            "iwlwifi-gl-c0-fm-c0-c107.ucode",
            // A step linux-firmware never had.
            "iwlwifi-ma-a0-gf-a0-89.ucode",
            "iwlwifi-ma-a0-gf-a0.pnvm",
        ]);
        let chosen = choose(&rules(&["iwlwifi-*"], &[]), &requested, &whence).unwrap();
        assert_eq!(
            chosen,
            Chosen {
                names: set(&[
                    "iwlwifi-gl-c0-fm-c0-c103.ucode",
                    "iwlwifi-so-a0-gf-a0-89.ucode",
                    "iwlwifi-so-a0-gf-a0.pnvm",
                ]),
                unreleased: vec![
                    "iwlwifi-ma-a0-gf-a0-89.ucode".to_owned(),
                    "iwlwifi-ma-a0-gf-a0.pnvm".to_owned(),
                ],
            }
        );
    }

    #[test]
    fn what_no_rule_explains_stops_the_build() {
        let whence = Whence::parse(WIRELESS);
        // Missing, and no descend rule covers it.
        let missing = set(&["iwlwifi-ma-a0-gf-a0-89.ucode"]);
        assert!(choose(&rules(&[], &[]), &missing, &whence).is_err());
        // Only newer versions of the family than the driver asks for.
        let older = set(&["iwlwifi-gl-c0-fm-c0-90.ucode"]);
        assert!(choose(&rules(&["iwlwifi-*"], &[]), &older, &whence).is_err());
        // The family is there, its .pnvm is not.
        let pnvm = set(&["iwlwifi-gl-c0-fm-c0.pnvm"]);
        assert!(choose(&rules(&["iwlwifi-*"], &[]), &pnvm, &whence).is_err());
        // A descend rule nothing needed.
        let present = set(&["iwlwifi-so-a0-gf-a0-89.ucode"]);
        assert!(choose(&rules(&["iwlwifi-*"], &[]), &present, &whence).is_err());
        // A runtime pattern without a match, and a rule without a reason.
        assert!(choose(&rules(&[], &["intel/ibt-9999-*"]), &present, &whence).is_err());
        let mut unreasoned = rules(&[], &["intel/ibt-*"]);
        unreasoned.runtime[0].why = " ".to_owned();
        assert!(choose(&unreasoned, &present, &whence).is_err());
    }

    #[test]
    fn runtime_names_come_with_their_links() {
        let whence = Whence::parse(WIRELESS);
        let chosen = choose(&rules(&[], &["intel/ibt-*"]), &BTreeSet::new(), &whence).unwrap();
        assert_eq!(
            chosen.names,
            set(&[
                "intel/ibt-0040-0041.ddc",
                "intel/ibt-0040-0041.sfi",
                "intel/ibt-0040-4150.sfi",
            ])
        );
        assert_eq!(
            resolve(&whence.links, "intel/ibt-0040-4150.sfi").unwrap(),
            "intel/ibt-0040-0041.sfi"
        );
    }

    #[test]
    fn link_loops_end() {
        let links = parse_links("Link: a -> b\nLink: b -> a\n");
        assert!(resolve(&links, "a").is_err());
    }

    #[test]
    fn links_are_relative_to_their_directory() {
        assert_eq!(
            relative("nvidia/ga104/gsp/gsp.bin", "nvidia/ga102/gsp/gsp.bin"),
            Path::new("../../../nvidia/ga102/gsp/gsp.bin")
        );
        assert_eq!(relative("a.bin", "b.bin"), Path::new("b.bin"));
    }
}

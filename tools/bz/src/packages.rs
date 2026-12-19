//! Builds recipes in dependency order, skipping those whose inputs are
//! unchanged; independent ones side by side.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use sha2::{Digest, Sha256};

use crate::jobserver::{self, Jobserver};
use crate::paths::Paths;
use crate::recipe::{Recipe, Stage};
use crate::say;
use crate::schedule::{self, Measured, Memory};
use crate::{buildroot, cargo, cgroup, debuginfo, install, stamp, tree, util};

/// Target triplet of the cross toolchain.
pub const TARGET: &str = "x86_64-beize-linux-gnu";
/// Compiler flags for everything built for Beize (ADR 0014): Fedora's
/// hardening and frame pointers. x86-64-v3 is the compiler's default
/// (`--with-arch`), so it also holds where a package overrides CFLAGS.
const TARGET_CFLAGS: &str = "-O2 -pipe -Wall -Werror=format-security \
     -Wp,-U_FORTIFY_SOURCE,-D_FORTIFY_SOURCE=3 -Wp,-D_GLIBCXX_ASSERTIONS \
     -fexceptions -fasynchronous-unwind-tables -fstack-protector-strong \
     -fstack-clash-protection -fcf-protection \
     -fno-omit-frame-pointer -mno-omit-leaf-frame-pointer";
/// Linker flags for everything built for Beize (ADR 0014).
const TARGET_LDFLAGS: &str = "-Wl,-z,relro -Wl,-z,now -Wl,--as-needed -Wl,-z,pack-relative-relocs";
/// rustc flags for Beize's own Rust code and Rust packages (ADR 0014); PIE,
/// RELRO and BIND_NOW are rustc's defaults.
const TARGET_RUSTFLAGS: &str = "-C target-cpu=x86-64-v3 -C force-frame-pointers=yes";
/// Rust's name for Beize's machine: glibc on x86-64, as `TARGET` for gcc.
const RUST_TARGET: &str = "x86_64-unknown-linux-gnu";
/// Fixed timestamp handed to builds via SOURCE_DATE_EPOCH (2026-10-06 00:00 UTC).
pub const BUILD_EPOCH: u64 = 1_791_244_800;
/// Bump to force a full rebuild after changing the build environment below.
/// 2: each package sees only its dependencies in the sysroot.
/// 3: not its own earlier build either.
/// 4: each package builds against a sysroot of its own (--sysroot).
/// 5: pkg-config variables without the sysroot.
/// 6: pkg-config for the target as pkgconf with a personality; the build
///    host's for tools that run while building.
/// 7: the repository's path mapped to /beize in what the compilers write
///    ([`prefix_map`]).
/// 8: what a package installs is stripped, with MiniDebugInfo (ADR 0023).
/// 9: no package sees Beize's git repository (GIT_CEILING_DIRECTORIES).
/// 10: umask 0022 whoever builds (`./bz`).
const ENV_REVISION: u32 = 10;
/// pkg-config for the target, as autoconf looks for it when cross-compiling.
const TARGET_PKG_CONFIG: &str = "x86_64-beize-linux-gnu-pkg-config";
const HOST_PATH: &str = "/usr/local/bin:/usr/bin:/bin";

/// Builds the given recipes and everything they depend on.
pub fn build(paths: &Paths, names: &[String]) -> Result<Vec<Recipe>> {
    let order = resolve(paths, names)?;
    install::prepare_layout(&paths.sysroot)?;

    let stamps = paths.work.join("stamps");
    fs::create_dir_all(&stamps)?;
    let environment = environment(buildroot::tools()?);
    let mut fingerprints = BTreeMap::new();
    let mut closures: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut planned = Vec::new();
    for recipe in &order {
        // Everything the package depends on, directly or not: all its build
        // sees. Not its own earlier build either: a rebuild sees what a build
        // from scratch sees (glibc's configure once passed only because its
        // old libc was there).
        let mut visible = BTreeSet::new();
        for dep in &recipe.deps {
            visible.extend(closures[dep].iter().cloned());
        }

        let repo = repo_digest(paths, recipe)?;
        let fingerprint = fingerprint(&environment, recipe, &repo, &fingerprints);
        if fs::read_to_string(stamps.join(&recipe.name)).is_ok_and(|s| s == fingerprint) {
            if util::verbose() {
                say!("  {} {} is up to date", recipe.name, recipe.version);
            }
        } else {
            planned.push(Planned {
                recipe,
                target_key: self::fingerprint(&environment, recipe, "", &fingerprints),
                fingerprint: fingerprint.clone(),
                repo,
                visible: visible.clone(),
            });
        }
        fingerprints.insert(recipe.name.clone(), fingerprint);
        visible.insert(recipe.name.clone());
        closures.insert(recipe.name.clone(), visible);
    }
    let up_to_date = order.len() - planned.len();
    if up_to_date > 0 {
        say!("  {up_to_date} of {} packages up to date", order.len());
    }
    if !planned.is_empty() {
        build_planned(paths, &planned)?;
    }
    sweep(paths)?;
    Ok(order)
}

/// A package to build in this run.
struct Planned<'a> {
    recipe: &'a Recipe,
    fingerprint: String,
    /// The repository's content it builds from (`repo_digest`).
    repo: String,
    /// The fingerprint without the repository's content: what Cargo cannot
    /// see of a build (`cargo_target`).
    target_key: String,
    /// Everything it depends on, directly or not.
    visible: BTreeSet<String>,
}

/// A build running beside others.
struct Running<'a> {
    recipe: &'a Recipe,
    /// What it needed last time, MiB.
    need_mib: u64,
    /// The anonymous memory it holds now, bytes (0 without a cgroup).
    holds: Arc<AtomicU64>,
}

/// Builds `planned` (in dependency order), as many side by side as CPUs and
/// memory allow ([`schedule`]). After a build fails no new one starts; its
/// error comes once the running ones are done.
fn build_planned(paths: &Paths, planned: &[Planned]) -> Result<()> {
    let jobs = jobserver::shared(paths)?;
    let names: BTreeSet<&str> = planned.iter().map(|p| p.recipe.name.as_str()).collect();
    let deps: BTreeMap<String, Vec<String>> = planned
        .iter()
        .map(|p| {
            let within = p
                .recipe
                .deps
                .iter()
                .filter(|dep| names.contains(dep.as_str()));
            (p.recipe.name.clone(), within.cloned().collect())
        })
        .collect();
    let chain = schedule::chain_secs_of(paths, &deps);
    let mut waiting: Vec<&Planned> = planned.iter().collect();
    // Stable: equally long chains keep the dependency order.
    waiting.sort_by_key(|p| std::cmp::Reverse(chain[&p.recipe.name]));
    let limit_mib = schedule::limit_mib();
    say!(
        "  {} packages to build, {} jobs at a time{}",
        planned.len(),
        jobs.size(),
        if cgroup::available() {
            format!(", each in a cgroup of at most {limit_mib} MiB")
        } else {
            String::new()
        }
    );

    let (done, results) = mpsc::channel();
    let mut running: BTreeMap<String, Running> = BTreeMap::new();
    let mut finished: BTreeSet<String> = BTreeSet::new();
    let mut failed = None;
    thread::scope(|scope| -> Result<()> {
        loop {
            while failed.is_none() && running.len() < jobs.size() {
                let Some(index) = waiting
                    .iter()
                    .position(|p| deps[&p.recipe.name].iter().all(|d| finished.contains(d)))
                else {
                    break;
                };
                let next = waiting[index];
                let name = &next.recipe.name;
                let need_mib = schedule::measured(paths, name)
                    .unwrap_or_default()
                    .memory_mib();
                let pending_mib = running
                    .values()
                    .map(|r| {
                        r.need_mib
                            .saturating_sub(r.holds.load(Ordering::Relaxed) >> 20)
                    })
                    .sum();
                // The first build always starts: nothing else can make room.
                if !running.is_empty()
                    && Memory::now().is_some_and(|m| !m.admits(need_mib, pending_mib))
                {
                    break;
                }
                waiting.remove(index);

                let _ = fs::remove_file(paths.work.join("stamps").join(name));
                install::uninstall(paths, name)?;
                let sysroot = tree::recreate(&sysroot_dir(paths, name))?;
                install::link_packages(paths, &next.visible, &sysroot)?;
                let holds = Arc::new(AtomicU64::new(0));
                running.insert(
                    name.clone(),
                    Running {
                        recipe: next.recipe,
                        need_mib,
                        holds: Arc::clone(&holds),
                    },
                );
                let done = done.clone();
                scope.spawn(move || {
                    let result = jobs.acquire().and_then(|token| {
                        let built = build_one(
                            paths,
                            next.recipe,
                            &next.target_key,
                            &sysroot,
                            jobs,
                            limit_mib,
                            &holds,
                        );
                        drop(token);
                        built
                    });
                    let _ = done.send((next, result));
                });
            }
            if running.is_empty() {
                break;
            }
            let (built, result): (&Planned, _) = match results.recv_timeout(Duration::from_secs(1))
            {
                Ok(message) => message,
                // Memory may have become free for the next build.
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => unreachable!("the sender is held here"),
            };
            let name = &built.recipe.name;
            running.remove(name);
            match result {
                Ok(measured) => {
                    // Edited while it built, the program may be of either
                    // content: it gets no stamp and is built again.
                    if repo_digest(paths, built.recipe)? != built.repo {
                        failed.get_or_insert(anyhow!(
                            "{name}: its sources changed while it was built; build again"
                        ));
                        continue;
                    }
                    fs::write(output_file(paths, name), output_digest(paths, name)?)?;
                    if built.recipe.stage == Some(Stage::Target) {
                        install::merge(paths, name, &paths.work.join("pkg").join(name))?;
                    }
                    fs::write(paths.work.join("stamps").join(name), &built.fingerprint)?;
                    schedule::remember(paths, name, measured)?;
                    finished.insert(name.clone());
                    let still_needed = waiting.iter().map(|p| p.recipe);
                    clean_up(
                        paths,
                        built.recipe,
                        still_needed.chain(running.values().map(|r| r.recipe)),
                    )?;
                }
                Err(error) => {
                    failed.get_or_insert(error);
                }
            }
        }
        Ok(())
    })?;
    failed.map_or(Ok(()), Err)
}

/// Removes what a successful build leaves in `work/`, as rpmbuild does: the
/// build and staging trees, its sysroot and home always (the files are in
/// the sysroot now), the unpacked sources unless a package still to be built
/// or the kernel (built incrementally from its tree) still needs them.
/// Otherwise a full build holds every package's trees at once – more than
/// the ~14 GB a CI runner has free. A failed build keeps them for
/// debugging, until [`sweep`].
fn clean_up<'a>(
    paths: &Paths,
    recipe: &Recipe,
    still_needed: impl Iterator<Item = &'a Recipe>,
) -> Result<()> {
    for dir in ["build", "pkg", "home"] {
        tree::remove(&paths.work.join(dir).join(&recipe.name))?;
    }
    tree::remove(&sysroot_dir(paths, &recipe.name))?;
    for machine in ["cross", "native"] {
        tree::remove(&meson_file(paths, &recipe.name, machine))?;
    }
    tree::remove(&pkg_config_dir(paths, &recipe.name))?;
    let Some(source) = &recipe.source else {
        return Ok(());
    };
    let stem = source.stem()?;
    let kernel = Recipe::load(paths, "linux")?;
    let still_needed: Vec<&Recipe> = still_needed.collect();
    for other in still_needed.into_iter().chain([&kernel]) {
        if let Some(other) = &other.source
            && other.stem()? == stem
        {
            return Ok(());
        }
    }
    tree::remove(&paths.work.join("src").join(stem))
}

/// After all packages built: removes the trees of earlier failed builds and
/// the sources of versions no recipe uses any more – only the kernel's
/// sources stay.
fn sweep(paths: &Paths) -> Result<()> {
    let kernel = Recipe::load(paths, "linux")?;
    let keep = kernel
        .source
        .as_ref()
        .context("linux has no source")?
        .stem()?;
    for dir in ["src", "build", "pkg", "home", "sysroot"] {
        let Ok(entries) = fs::read_dir(paths.work.join(dir)) else {
            continue;
        };
        for entry in entries {
            let path = entry?.path();
            if dir != "src" || path.file_name().is_none_or(|name| *name != *keep) {
                tree::remove(&path)?;
            }
        }
    }
    Ok(())
}

/// What a step that uses the package puts into its own fingerprint: the
/// files it installed, not what it was built from. A program that came out
/// otherwise makes the step run whatever the sources say, and one that came
/// out the same (a comment changed) does not. Toolchains and packages built
/// before this was kept: their fingerprint.
pub fn built(paths: &Paths, name: &str) -> Result<String> {
    fs::read_to_string(output_file(paths, name))
        .or_else(|_| fs::read_to_string(paths.work.join("stamps").join(name)))
        .with_context(|| format!("{name} has not been built"))
}

/// Where the digest of what a package installed is kept.
fn output_file(paths: &Paths, name: &str) -> PathBuf {
    paths.work.join("stamps").join(format!("output-{name}"))
}

/// The digest of what a package's build installed into its staging tree.
fn output_digest(paths: &Paths, name: &str) -> Result<String> {
    let pkg = paths.work.join("pkg").join(name);
    let mut hasher = Sha256::new();
    stamp::hash_tree(&mut hasher, &pkg, &pkg)?;
    stamp::hash_modes(&mut hasher, &pkg)?;
    Ok(util::hex(&hasher.finalize()))
}

/// Loads the given recipes and their dependencies, dependencies first.
pub fn resolve(paths: &Paths, names: &[String]) -> Result<Vec<Recipe>> {
    let mut loaded = BTreeMap::new();
    let order = topological_order(names, |name| {
        let recipe = Recipe::load(paths, name)?;
        let deps = recipe.deps.clone();
        loaded.insert(name.to_owned(), recipe);
        Ok(deps)
    })?;
    order
        .iter()
        .map(|name| loaded.remove(name).context("a recipe that was not loaded"))
        .collect()
}

fn topological_order(
    roots: &[String],
    mut deps_of: impl FnMut(&str) -> Result<Vec<String>>,
) -> Result<Vec<String>> {
    fn visit(
        name: &str,
        deps_of: &mut dyn FnMut(&str) -> Result<Vec<String>>,
        done: &mut BTreeMap<String, bool>,
        chain: &mut Vec<String>,
        order: &mut Vec<String>,
    ) -> Result<()> {
        match done.get(name) {
            Some(true) => return Ok(()),
            Some(false) => bail!("dependency cycle: {} -> {name}", chain.join(" -> ")),
            None => {}
        }
        done.insert(name.to_owned(), false);
        chain.push(name.to_owned());
        for dep in deps_of(name)? {
            visit(&dep, deps_of, done, chain, order)?;
        }
        chain.pop();
        done.insert(name.to_owned(), true);
        order.push(name.to_owned());
        Ok(())
    }

    let mut done = BTreeMap::new();
    let mut order = Vec::new();
    for root in roots {
        visit(root, &mut deps_of, &mut done, &mut Vec::new(), &mut order)?;
    }
    Ok(order)
}

/// The build environment every fingerprint starts with: bz's own settings
/// and the buildroot the build runs in.
fn environment(buildroot: &str) -> String {
    format!(
        "env {ENV_REVISION} {TARGET} {TARGET_CFLAGS} {TARGET_LDFLAGS} {TARGET_RUSTFLAGS} \
         {BUILD_EPOCH} buildroot {buildroot}\n"
    )
}

/// Everything that influences a build: the recipe itself, the build
/// environment, the repository content it builds from and the fingerprints
/// of all dependencies.
fn fingerprint(
    environment: &str,
    recipe: &Recipe,
    repo: &str,
    known: &BTreeMap<String, String>,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(environment);
    hasher.update(&recipe.text);
    hasher.update(repo);
    for source in recipe.sources() {
        hasher.update(source.pin());
    }
    for dep in &recipe.deps {
        hasher.update(format!(
            "\ndep {dep} {}",
            known.get(dep).map_or("", String::as_str)
        ));
    }
    util::hex(&hasher.finalize())
}

/// Digest over the paths and contents of the repository files a recipe
/// builds from (`repo = [...]`), and its own patches (`patches`); empty for
/// recipes without either, so their fingerprints stay what they were
/// before `repo` existed.
fn repo_digest(paths: &Paths, recipe: &Recipe) -> Result<String> {
    let patches = crate::patches::digest(&crate::patches::of(paths, recipe)?)?;
    if recipe.repo.is_empty() {
        return Ok(patches);
    }
    let mut hasher = Sha256::new();
    for entry in &recipe.repo {
        stamp::hash_tree(&mut hasher, &paths.root, &paths.root.join(entry))
            .with_context(|| format!("{}: repo path {entry}", recipe.name))?;
    }
    hasher.update(patches);
    Ok(util::hex(&hasher.finalize()))
}

/// The sysroot of one package's build: its dependencies, nothing else.
fn sysroot_dir(paths: &Paths, name: &str) -> PathBuf {
    paths.work.join("sysroot").join(name)
}

/// Where the repository lies on the build machine (/home/joe/beize locally,
/// another path in the CI) must not show in what is built: assert() and
/// panic messages name their source file. The compilers write /beize
/// instead, as reproducible-builds.org recommends and Debian's
/// dpkg-buildflags does (-ffile-prefix-map; rustc's --remap-path-prefix).
/// `$PREFIX_MAP` gives it to recipes that set their own CFLAGS.
fn prefix_map(paths: &Paths) -> String {
    format!("{}=/beize", paths.root.display())
}

/// Where Cargo builds a recipe. Beize's own code keeps its crates between
/// builds: an edit of one file compiles that crate, not the 147 under it.
/// Cargo sees a change to source, toolchain and flags, but not to what lies
/// in the sysroot, so the directory holds only for one `key`: a new
/// dependency, recipe or buildroot starts it over. Foreign code builds from
/// scratch, as its fingerprint never changes by an edit.
fn cargo_target(paths: &Paths, recipe: &Recipe, key: &str, build_dir: &Path) -> Result<PathBuf> {
    if recipe.repo.is_empty() {
        return Ok(build_dir.join("target"));
    }
    let dir = paths.work.join("cargo-target").join(&recipe.name);
    let stored = dir.join("bz-key");
    if !fs::read_to_string(&stored).is_ok_and(|s| s == key) {
        tree::recreate(&dir)?;
        fs::write(&stored, key)?;
    }
    Ok(dir)
}

/// Cargo for building Beize's own Rust code for the target: the toolchain
/// running bz (rust-toolchain.toml), crates cached under build/cache.
fn cargo_env(cmd: &mut Command, paths: &Paths, target: &Path, sysroot: &Path) {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let cargo = Path::new(&cargo);
    cmd.env("CARGO", cargo)
        .env("CARGO_HOME", paths.cache.join("cargo"))
        .env("CARGO_TARGET_DIR", target)
        .env("REPO", &paths.root)
        // Only target artifacts link with the cross compiler against the
        // sysroot; build scripts and proc macros stay with the host's cc.
        .env(
            "RUSTFLAGS",
            format!(
                "-C linker={TARGET}-gcc -C link-arg=--sysroot={} {TARGET_RUSTFLAGS} \
                 --remap-path-prefix={}",
                sysroot.display(),
                prefix_map(paths)
            ),
        );
    if let Some(rustc) = cargo
        .parent()
        .map(|bin| bin.join("rustc"))
        .filter(|rustc| rustc.exists())
    {
        cmd.env("RUSTC", rustc);
    }
}

/// Builds one package against `sysroot` into its staging tree, in a cgroup
/// of at most `limit_mib` where there is one; keeps the anonymous memory it
/// holds in `holds`. The cross compiler has no usable sysroot of its own
/// (recipes/gcc.toml): a build that calls it without `$CC` fails instead of
/// seeing other packages.
fn build_one(
    paths: &Paths,
    recipe: &Recipe,
    target_key: &str,
    sysroot: &Path,
    jobs: &Jobserver,
    limit_mib: u64,
    holds: &AtomicU64,
) -> Result<Measured> {
    let stage = recipe
        .stage
        .with_context(|| format!("{} has no stage", recipe.name))?;
    let script = recipe
        .build
        .as_ref()
        .map(|build| build.script.as_str())
        .with_context(|| format!("{} has no build script", recipe.name))?;

    let src = match recipe.source {
        Some(_) => {
            // With Beize's own fixes sent upstream (`patches`).
            let src = crate::patches::apply_own(paths, recipe, recipe.unpack(paths)?)?;
            Some(cargo::source(paths, recipe, &src)?)
        }
        None => None,
    };
    util::step(&format!("Building {} {}", recipe.name, recipe.version));
    let build_dir = tree::recreate(&paths.work.join("build").join(&recipe.name))?;
    let pkg_dir = tree::recreate(&paths.work.join("pkg").join(&recipe.name))?;
    let home = tree::recreate(&paths.work.join("home").join(&recipe.name))?;
    let log = paths.work.join("logs").join(format!("{}.log", recipe.name));

    let mut cmd = Command::new("bash");
    cmd.args(["-euo", "pipefail", "-c", script])
        .current_dir(&build_dir)
        .env_clear()
        .env(
            "PATH",
            format!("{}:{HOST_PATH}", paths.tools.join("bin").display()),
        )
        .env("HOME", &home)
        .env("LC_ALL", "C.UTF-8")
        .env("TZ", "UTC")
        .env("SOURCE_DATE_EPOCH", BUILD_EPOCH.to_string())
        .env("NAME", &recipe.name)
        .env("VERSION", &recipe.version)
        .env("BUILD", &build_dir)
        .env("PKG", &pkg_dir)
        .env("TOOLS", &paths.tools)
        .env("SYSROOT", sysroot)
        .env("TARGET", TARGET)
        // Sources are unpacked inside Beize's repository: without a ceiling,
        // `git describe` and build scripts (iputils, ntpd-rs) find Beize's
        // commit and write it into what they build. A package sees no
        // repository above its own trees, as in Debian's sbuild or Fedora's
        // mock; it reports what a build from its release tarball reports.
        .env("GIT_CEILING_DIRECTORIES", &paths.work)
        // MAKEFLAGS for the steps that may run jobs in parallel: make,
        // meson compile (ninja), cmake --build and cargo then take their
        // jobs from the shared pool. Everything else runs one job at a time,
        // as before: installing in parallel races in some packages (lvm2
        // linked dmsetup twice at once) – Fedora's %make_install is serial.
        .env("JOBSERVER", jobs.makeflags());
    if let Some(src) = &src {
        cmd.env("SRC", src);
    }
    let file_prefix_map = format!("-ffile-prefix-map={}", prefix_map(paths));
    let target_cflags = format!("{TARGET_CFLAGS} {file_prefix_map}");
    cmd.env("PREFIX_MAP", &file_prefix_map);
    match stage {
        Stage::Toolchain => {
            cmd.env("CFLAGS", "-O2 -pipe").env("CXXFLAGS", "-O2 -pipe");
        }
        Stage::Target => {
            let pkg_config_bin = write_pkg_config(paths, &recipe.name, sysroot)?;
            let meson_cross =
                write_meson_cross_file(paths, &recipe.name, sysroot, &pkg_config_bin)?;
            cmd.env(
                "CC",
                format!("{TARGET}-gcc --sysroot={}", sysroot.display()),
            )
            .env(
                "CXX",
                format!("{TARGET}-g++ --sysroot={}", sysroot.display()),
            )
            .env("AR", format!("{TARGET}-ar"))
            .env("RANLIB", format!("{TARGET}-ranlib"))
            .env("NM", format!("{TARGET}-nm"))
            .env("STRIP", format!("{TARGET}-strip"))
            .env("CFLAGS", &target_cflags)
            .env("CXXFLAGS", &target_cflags)
            .env("LDFLAGS", TARGET_LDFLAGS)
            // pkg-config for the target comes first: a build that calls
            // plain pkg-config gets the target's answer, never the host's.
            .env(
                "PATH",
                format!(
                    "{}:{}:{HOST_PATH}",
                    pkg_config_bin.display(),
                    paths.tools.join("bin").display()
                ),
            )
            .env("PKG_CONFIG", pkg_config_bin.join(TARGET_PKG_CONFIG))
            .env("MESON_CROSS", meson_cross)
            .env(
                "MESON_NATIVE",
                write_meson_native_file(paths, &recipe.name)?,
            );
            let target = cargo_target(paths, recipe, target_key, &build_dir)?;
            cargo_env(&mut cmd, paths, &target, sysroot);
        }
    }

    let in_cgroup = cgroup::available();
    let unit = format!("bz-{}-{}", recipe.name, std::process::id());
    let mut cmd = if in_cgroup {
        cgroup::wrap(&cmd, &unit, limit_mib)
    } else {
        cmd
    };
    cmd.stdin(Stdio::null());
    let mut peak = cgroup::Usage::default();
    let started = Instant::now();
    let ran = util::run_logged_watched(&mut cmd, &recipe.name, &log, |pid| {
        if let Some(now) = cgroup::usage(pid, &unit) {
            holds.store(now.anon, Ordering::Relaxed);
            peak.anon = peak.anon.max(now.anon);
            peak.oom_kills = now.oom_kills;
        }
    });
    if let Err(error) = ran {
        if peak.oom_kills > 0 {
            bail!(
                "{error:#}\n  {} needed more than its limit of {limit_mib} MiB",
                recipe.name
            );
        }
        return Err(error);
    }
    let ignored = ignored_options(&fs::read_to_string(&log)?);
    ensure!(
        ignored.is_empty(),
        "{}: configure ignored options it does not know – the switch does nothing, \
         the feature stays as configure's default (log: {}):\n  {}",
        recipe.name,
        log.display(),
        ignored.join("\n  ")
    );
    // As rpmbuild runs find-debuginfo on what a package installed (ADR 0023).
    if stage == Stage::Target {
        debuginfo::prepare(paths, &pkg_dir)?;
    }
    let secs = started.elapsed().as_secs();
    say!("  {} built in {secs}s", recipe.name);
    Ok(Measured {
        anon_mib: (peak.anon > 0).then(|| peak.anon.div_ceil(1 << 20)),
        secs,
    })
}

/// What an autoconf configure reports as `unrecognized options` in a build's
/// log. It only warns, so a misspelled switch, or one upstream dropped (curl's
/// --disable-smb in 8.23) or never had (util-linux' --enable-findmnt), would
/// pass unseen. meson fails on unknown options by itself.
fn ignored_options(log: &str) -> Vec<String> {
    let mut ignored: Vec<String> = log
        .lines()
        .filter_map(|line| line.split_once("WARNING: unrecognized options: "))
        .flat_map(|(_, options)| options.split(", "))
        .map(|option| option.trim().to_owned())
        .collect();
    ignored.sort();
    ignored.dedup();
    ignored
}

fn meson_file(paths: &Paths, name: &str, machine: &str) -> PathBuf {
    paths
        .work
        .join("sysroot")
        .join(format!("{name}.meson-{machine}.ini"))
}

/// Where a package's pkg-config for the target lives.
fn pkg_config_dir(paths: &Paths, name: &str) -> PathBuf {
    paths.work.join("sysroot").join(format!("{name}.pkgconf"))
}

/// pkg-config for the target, as Debian, Yocto and Buildroot have it: pkgconf
/// with a personality (sysroot and search paths of this package's sysroot),
/// called as `x86_64-beize-linux-gnu-pkg-config` – what autoconf looks for
/// when cross-compiling – and as `pkg-config`. The build host's pkg-config
/// stays as it is, for tools that run while building. Returns the directory
/// of the two commands.
fn write_pkg_config(paths: &Paths, name: &str, sysroot: &Path) -> Result<PathBuf> {
    let dir = tree::recreate(&pkg_config_dir(paths, name))?;
    let personality = dir.join(format!("{TARGET}.personality"));
    fs::write(&personality, personality_text(sysroot))?;
    // The FDO rule puts the sysroot only in front of -I and -L, as
    // freedesktop's pkg-config does; pkgconf would put it in front of
    // variables too, which name places on the target (unit directories,
    // xkeyboard-config's data), and builds wrote it into /usr.
    let script = format!(
        "#!/bin/sh\n\
         PKG_CONFIG_FDO_SYSROOT_RULES=1 exec /usr/bin/pkgconf --personality={} \"$@\"\n",
        personality.display()
    );
    let bin = dir.join("bin");
    fs::create_dir(&bin)?;
    for command in [TARGET_PKG_CONFIG, "pkg-config"] {
        let file = bin.join(command);
        fs::write(&file, &script)?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755))?;
    }
    Ok(bin)
}

fn personality_text(sysroot: &Path) -> String {
    let sysroot = sysroot.display();
    format!(
        "Triplet: {TARGET}\n\
         SysrootDir: {sysroot}\n\
         DefaultSearchPaths: {sysroot}/usr/lib/pkgconfig:{sysroot}/usr/share/pkgconfig\n\
         SystemIncludePaths: /usr/include\n\
         SystemLibraryPaths: /usr/lib\n\
         WantDefaultStatic: false\n\
         WantDefaultPure: true\n"
    )
}

/// Meson's file for the build machine: tools that run while building
/// (`dependency(…, native: true)`, glib-mkenums for polkit) come from the
/// build host, as in Debian's cross builds – with the host's pkg-config,
/// named by its path, since `pkg-config` in PATH is the target's.
fn write_meson_native_file(paths: &Paths, name: &str) -> Result<PathBuf> {
    let file = meson_file(paths, name, "native");
    fs::write(&file, "[binaries]\npkg-config = '/usr/bin/pkg-config'\n")?;
    Ok(file)
}

fn write_meson_cross_file(
    paths: &Paths,
    name: &str,
    sysroot: &Path,
    pkg_config_bin: &Path,
) -> Result<PathBuf> {
    let sysroot = sysroot.display();
    let pkg_config = pkg_config_bin.join(TARGET_PKG_CONFIG);
    let pkg_config = pkg_config.display();
    // Rust in Meson projects (Mesa's NVK compiler): rustc for the target
    // links as cargo_env's target artifacts do; proc macros are built for
    // the build machine by Meson itself. bindgen reads the C headers with
    // libclang, which knows nothing of gcc's --sysroot.
    let rust: Vec<String> = [
        "rustc",
        "--target",
        RUST_TARGET,
        "-C",
        &format!("linker={TARGET}-gcc"),
        "-C",
        &format!("link-arg=--sysroot={sysroot}"),
        &format!("--remap-path-prefix={}", prefix_map(paths)),
    ]
    .into_iter()
    .map(str::to_owned)
    .chain(TARGET_RUSTFLAGS.split_whitespace().map(str::to_owned))
    .map(|arg| format!("'{arg}'"))
    .collect();
    let rust = rust.join(", ");
    let text = format!(
        "[binaries]\n\
         c = ['{TARGET}-gcc', '--sysroot={sysroot}']\n\
         cpp = ['{TARGET}-g++', '--sysroot={sysroot}']\n\
         rust = [{rust}]\n\
         ar = '{TARGET}-ar'\n\
         strip = '{TARGET}-strip'\n\
         pkg-config = '{pkg_config}'\n\
         \n\
         [properties]\n\
         bindgen_clang_arguments = ['--sysroot={sysroot}', '--target={RUST_TARGET}']\n\
         \n\
         [host_machine]\n\
         system = 'linux'\n\
         cpu_family = 'x86_64'\n\
         cpu = 'x86_64'\n\
         endian = 'little'\n"
    );
    let file = meson_file(paths, name, "cross");
    fs::write(&file, text)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// configure's warning, as util-linux 2.42 printed it twice (configure,
    /// then config.status), and lines that merely look alike.
    #[test]
    fn ignored_configure_options_are_found() {
        let log = "checking for gcc... yes\n\
                   configure: WARNING: unrecognized options: --enable-findmnt, --enable-flock\n\
                   config.status: creating Makefile\n\
                   configure: WARNING: unrecognized options: --enable-findmnt, --enable-flock\n\
                   checking whether unrecognized options are bad... yes\n";
        assert_eq!(ignored_options(log), ["--enable-findmnt", "--enable-flock"]);
        assert!(ignored_options("configure: WARNING: cache variable not set\n").is_empty());
    }

    /// Recipes without `repo` must keep their fingerprints: anything else
    /// rebuilds the whole system (and invalidates every CI cache).
    #[test]
    fn recipes_without_repo_sources_keep_their_fingerprint() {
        let paths = Paths::new(crate::variant::DEFAULT).unwrap();
        let recipe = Recipe::parse("name = \"a\"\nversion = \"1\"\n").unwrap();
        let digest = repo_digest(&paths, &recipe).unwrap();
        assert_eq!(digest, "");
        let environment = environment("0123456789abcdef");
        let mut legacy = Sha256::new();
        legacy.update(&environment);
        legacy.update(&recipe.text);
        let legacy = util::hex(&legacy.finalize());
        assert_eq!(
            fingerprint(&environment, &recipe, &digest, &BTreeMap::new()),
            legacy
        );
    }

    /// The target's pkg-config searches only the package's sysroot, and
    /// treats the sysroot's /usr/include and /usr/lib as the system's (no
    /// -I/-L for them).
    #[test]
    fn personality_names_only_the_sysroot() {
        let text = personality_text(Path::new("/b/sysroots/zlib"));
        assert!(text.contains(&format!("Triplet: {TARGET}\n")));
        assert!(text.contains("SysrootDir: /b/sysroots/zlib\n"));
        assert!(text.contains(
            "DefaultSearchPaths: /b/sysroots/zlib/usr/lib/pkgconfig:/b/sysroots/zlib/usr/share/pkgconfig\n"
        ));
        assert!(text.contains("SystemIncludePaths: /usr/include\n"));
        assert!(text.contains("SystemLibraryPaths: /usr/lib\n"));
        assert!(TARGET_PKG_CONFIG.starts_with(TARGET));
    }

    fn order(graph: &[(&str, &[&str])], roots: &[&str]) -> Result<Vec<String>> {
        let graph: BTreeMap<_, _> = graph.iter().copied().collect();
        let roots: Vec<String> = roots.iter().map(|s| s.to_string()).collect();
        topological_order(&roots, |name| {
            Ok(graph[name].iter().map(|s| s.to_string()).collect())
        })
    }

    #[test]
    fn dependencies_come_first() {
        let result = order(
            &[
                ("systemd", &["glibc", "libcap"]),
                ("libcap", &["glibc"]),
                ("glibc", &["gcc-pass1"]),
                ("gcc-pass1", &[]),
            ],
            &["systemd"],
        )
        .unwrap();
        assert_eq!(result, ["gcc-pass1", "glibc", "libcap", "systemd"]);
    }

    #[test]
    fn shared_dependencies_are_built_once() {
        let result = order(&[("a", &["c"]), ("b", &["c"]), ("c", &[])], &["a", "b"]).unwrap();
        assert_eq!(result, ["c", "a", "b"]);
    }

    #[test]
    fn cycles_are_reported() {
        let err = order(&[("a", &["b"]), ("b", &["a"])], &["a"]).unwrap_err();
        assert!(err.to_string().contains("cycle"), "{err}");
    }
}

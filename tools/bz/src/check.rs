//! `bz check` and `bz gate`: one list of what must hold before a commit and
//! before a push, the same here and in the CI's `check` job, so a red only
//! the CI would find (a test, a lint, a banned crate) never reaches it.
//!
//! `bz gate` records the tree it passed on, and `.githooks/pre-push` refuses
//! to push another one to `main`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result, ensure};

use crate::paths::Paths;
use crate::{build_all, endurance, say, util, vm};

/// What the CI's `check` job runs (`.github/workflows/ci.yml`).
const CHECKS: [(&str, &[&str]); 5] = [
    ("Format", &["fmt", "--all", "--check"]),
    (
        "Lints",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    ),
    // The compositor alone, as its recipe builds it: beize-draw without
    // `icons`, which the workspace turns on for Beize UI.
    (
        "Lints of the compositor alone",
        &[
            "clippy",
            "-p",
            "beize-compositor",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    ),
    ("Tests", &["test", "--workspace"]),
    // Licenses, origin, layers (deny.toml). Not RustSec's advisories: they
    // change without a change here, and a tree that passed must pass again,
    // or a new advisory overnight turns every check red and stops the
    // nightly smoke test. `bz cve` checks them (ADR 0022).
    (
        "Dependencies",
        &["deny", "check", "bans", "licenses", "sources"],
    ),
];

/// Formats, lints, tests and checks the dependencies.
pub fn check() -> Result<()> {
    for (title, args) in CHECKS {
        util::step(title);
        util::run(Command::new("cargo").args(args))?;
    }
    // The night puts them in (`ci/self-check.sh`); that code moved away
    // beneath one is known now, not then.
    util::step("Faults of the self-check");
    util::run(Command::new("ci/self-check.sh").arg("--fits"))?;
    Ok(())
}

/// All of it: `check`, the build as the CI runs it, the whole smoke test.
/// On success, remembers the working tree for `.githooks/pre-push`: as it
/// was at the start, for what changed since was not tested.
pub fn gate(paths: &Paths) -> Result<()> {
    let began = Instant::now();
    forget_passed(paths)?;
    let tree = working_tree(paths)?;
    vm::tested();
    check()?;
    let checked = began.elapsed().as_secs();
    util::set_locked(true);
    build_all(paths)?;
    // An edit made while the checks ran is built, but was not checked.
    ensure!(
        working_tree(paths)? == tree,
        "the tree changed while the gate ran: what is built is not what was checked"
    );
    let smoke = Instant::now();
    vm::smoke(paths, false, &[], 1, None)?;
    let took = smoke.elapsed().as_secs();
    fs::write(passed(paths), tree)?;
    let all = began.elapsed().as_secs();
    say!(
        "\n  ok: the gate passed in {all} s: checks {checked}, build {}, smoke test {took}",
        all.saturating_sub(checked + took)
    );
    if slower(took) {
        say!(
            "  SLOWER: the smoke test took {took} s, usually {USUAL} s; the longest scenarios \
             above decide"
        );
    }
    Ok(())
}

/// The gate so many times (`bz gate --times`). With a red one among them the
/// tree may not be pushed, even if the last was green.
pub fn gates(paths: &Paths, times: usize) -> Result<()> {
    let report = paths.work.join("logs/series.txt");
    let ended = endurance::run(
        times,
        vm::tested(),
        &report,
        || working_tree(paths),
        || gate(paths),
    );
    if ended.is_err() {
        forget_passed(paths)?;
    }
    ended
}

/// No tree has passed.
fn forget_passed(paths: &Paths) -> Result<()> {
    let record = passed(paths);
    match fs::remove_file(&record) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("removing {}", record.display()))
        }
        _ => Ok(()),
    }
}

/// Where the tree is written that passed, for `.githooks/pre-push`.
fn passed(paths: &Paths) -> PathBuf {
    paths.work.join("gate-passed")
}

/// How long the smoke test takes here, in seconds (24.12.2026: 239 and 241;
/// 214 to 221 until 20.12., before the lock screen's and the sleep's scenarios). Fixed, as the sizes in `sizes.toml`: measured against
/// the last runs, it grew with every bit that was added and nobody heard of
/// it. Higher only in a commit that says what the time is for.
const USUAL: u64 = 240;

/// Whether the smoke test took over a tenth more than [`USUAL`]: more than
/// it varies. Without the checks and builds, which differ with what changed.
fn slower(took: u64) -> bool {
    took * 10 > USUAL * 11
}

/// The tree a commit of everything here would have, without touching the
/// real index: a commit may come after the gate.
fn working_tree(paths: &Paths) -> Result<String> {
    let index = paths.work.join("gate-index");
    let real = util::output(Command::new("git").args(["rev-parse", "--git-path", "index"]))?;
    fs::copy(paths.root.join(real), &index).context("copying git's index")?;
    let git = |args: &[&str], index: &Path| {
        util::output(Command::new("git").args(args).env("GIT_INDEX_FILE", index))
    };
    git(&["add", "--all"], &index)?;
    let tree = git(&["write-tree"], &index)?;
    fs::remove_file(&index)?;
    Ok(tree)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slower_smoke_test_is_said() {
        assert!(slower(USUAL * 12 / 10));
        assert!(!slower(USUAL * 105 / 100), "as it varies");
    }
}

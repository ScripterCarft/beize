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

use anyhow::{Context, Result, bail, ensure};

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
/// was at the start, for what changed since was not tested. Slower than
/// usual ([`still_slow`]), it holds the push until somebody says why
/// ([`looked_at`]).
pub fn gate(paths: &Paths) -> Result<()> {
    let began = Instant::now();
    forget(&passed(paths))?;
    forget(&slower(paths))?;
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
    let times = vm::smoke(paths, false, &[], 1, None)?;
    let took = smoke.elapsed().as_secs();
    judge(paths, &tree, took, &times, |name| {
        util::step(&format!("Once more, alone: {name} was slower than usual"));
        vm::smoke(paths, false, &[name.to_owned()], 1, None)
    })?;
    let all = began.elapsed().as_secs();
    say!(
        "\n  ok: the gate passed in {all} s: checks {checked}, build {}, smoke test {took}",
        all.saturating_sub(checked + took)
    );
    Ok(())
}

/// The green run of `tree` may be pushed, or was slower than usual and may not
/// until someone looked why.
fn judge(
    paths: &Paths,
    tree: &str,
    took: u64,
    times: &str,
    again: impl FnMut(&str) -> Result<String>,
) -> Result<()> {
    // Whatever stands there is not of this run.
    forget(&passed(paths))?;
    let slow = still_slow(took, times, again)?;
    if slow.is_empty() {
        return Ok(fs::write(passed(paths), tree)?);
    }
    let slow: Vec<String> = slow.iter().map(ToString::to_string).collect();
    let slow = slow.join("; ");
    fs::write(slower(paths), format!("{tree}\n{slow}\n"))?;
    bail!(
        "everything is green, but SLOWER than usual: {slow}. Look why, then \
         `./bz gate --slower \"CAUSE\"`; until then this may not be pushed"
    );
}

/// What holds the push of a green run: of what was `slow` in it, what is so
/// again on its own (`again` runs one, and says what it took). Chance and
/// what ran beside it do not come twice. More than a few at once are no
/// matter of theirs, and the whole slower beyond them is none either.
fn still_slow(
    took: u64,
    times: &str,
    mut again: impl FnMut(&str) -> Result<String>,
) -> Result<Vec<vm::Slow>> {
    const A_FEW: usize = 3;
    let slow = vm::slower(times);
    if slow.is_empty() {
        return Ok(vm::slower_whole(took, times));
    }
    // Once each, also if it took both longer and more CPU time.
    let mut names: Vec<&str> = slow.iter().filter_map(|s| s.scenario.as_deref()).collect();
    names.dedup();
    if names.len() > A_FEW || !slow.iter().all(vm::Slow::runs_alone) {
        return Ok(slow);
    }
    let mut still = Vec::new();
    for name in names {
        let times = again(name)?;
        let same = |s: &vm::Slow| s.scenario.as_deref() == Some(name);
        still.extend(vm::slower(&times).into_iter().filter(same));
    }
    // By chance only, and the whole is slower all the same: not by those.
    if still.is_empty() {
        let theirs: u64 = slow.iter().map(vm::Slow::over).sum();
        still.extend(vm::slower_whole(took.saturating_sub(theirs), times));
    }
    Ok(still)
}

/// Somebody looked why the last gate was slower: its tree may be pushed, and
/// the cause is kept.
pub fn looked_at(paths: &Paths, cause: &str) -> Result<()> {
    let record = fs::read_to_string(slower(paths)).context("no gate was green but slower")?;
    let (tree, slow) = record.split_once('\n').context("half a record")?;
    ensure!(cause.trim().len() > 20, "say the cause in a sentence");
    let causes = paths.work.join("logs/slower.txt");
    let mut kept = fs::read_to_string(&causes).unwrap_or_default();
    kept.push_str(&format!("{tree}: {}: {cause}\n", slow.trim()));
    fs::write(&causes, kept)?;
    fs::write(passed(paths), tree)?;
    forget(&slower(paths))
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
        forget(&passed(paths))?;
        forget(&slower(paths))?;
    }
    ended
}

/// Removes `record`, if it is there.
fn forget(record: &Path) -> Result<()> {
    match fs::remove_file(record) {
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

/// Where a gate that was green but slower keeps its tree and what was slow.
fn slower(paths: &Paths) -> PathBuf {
    paths.work.join("gate-slower")
}

/// The tree a commit of everything here would have, without touching the
/// real index: a commit may come after the gate.
pub fn working_tree(paths: &Paths) -> Result<String> {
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

/// Where the tree is written that `out/` was built from.
fn built(paths: &Paths) -> PathBuf {
    paths.image.join("built-from")
}

/// Runs `build`, the whole of it, and remembers the tree it built. Without
/// git, or with an edit made meanwhile, it is not known and nothing of it can
/// be signed.
pub fn remembered(paths: &Paths, build: impl FnOnce() -> Result<()>) -> Result<()> {
    let record = built(paths);
    if record.exists() {
        fs::remove_file(&record)?;
    }
    let tree = working_tree(paths).ok();
    build()?;
    match tree {
        Some(tree) if working_tree(paths).is_ok_and(|now| now == tree) => {
            Ok(fs::write(record, tree)?)
        }
        _ => Ok(()),
    }
}

/// Before anything is signed with the production keys: everything is
/// committed, and the build is of that commit. Otherwise a computer would get
/// something nobody can look up.
pub fn may_sign(paths: &Paths) -> Result<()> {
    let head = util::output(Command::new("git").args(["rev-parse", "HEAD^{tree}"]))?;
    let built = fs::read_to_string(built(paths)).ok();
    signable(&working_tree(paths)?, &head, built.as_deref())
}

fn signable(tree: &str, committed: &str, built: Option<&str>) -> Result<()> {
    ensure!(
        tree == committed,
        "there are changes that are not committed (`git status`): commit them, build and try again"
    );
    ensure!(
        built == Some(tree),
        "what is built is not this commit: run `./bz build` first"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_build_of_the_commit_is_signed() {
        assert!(signable("a", "a", Some("a")).is_ok());
        assert!(signable("b", "a", Some("b")).is_err(), "not committed");
        assert!(signable("a", "a", Some("b")).is_err(), "built before");
        assert!(signable("a", "a", None).is_err(), "not built");
    }

    #[test]
    fn a_slower_gate_may_not_be_pushed() {
        let work = std::env::temp_dir().join(format!("bz-judge-{}", std::process::id()));
        fs::create_dir_all(&work).unwrap();
        let paths = Paths {
            work: work.clone(),
            ..Paths::new(crate::variant::DEFAULT).unwrap()
        };
        let judged = |alone: Result<String>| {
            let mut alone = Some(alone);
            fs::write(passed(&paths), "an older tree").unwrap();
            let said = judge(&paths, "tree", 300, "wifi 200 20\n", |_| {
                assert!(
                    !passed(&paths).exists(),
                    "may be pushed before it is judged"
                );
                alone.take().unwrap()
            });
            let may = fs::read_to_string(passed(&paths)).ok();
            (said.is_ok(), may, slower(&paths).exists())
        };
        // Red the second time.
        assert_eq!(judged(Err(anyhow::anyhow!("red"))), (false, None, false));
        assert_eq!(judged(Ok("wifi 190 20\n".into())), (false, None, true));
        fs::remove_file(slower(&paths)).unwrap();
        let once = judged(Ok("wifi 60 20\n".into()));
        assert_eq!(once, (true, Some("tree".into()), false));
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn only_what_is_slow_twice_holds_the_push() {
        let run = |took, times: &str, alone: &str| {
            let mut asked = Vec::new();
            let still = still_slow(took, times, |name| {
                asked.push(name.to_owned());
                Ok(alone.to_owned())
            });
            (still.unwrap().len(), asked.join(" "))
        };
        assert_eq!(run(300, "wifi 70 20\n", ""), (0, String::new()));
        assert_eq!(
            run(300, "wifi 200 20\n", "wifi 60 20\n"),
            (0, "wifi".into())
        );
        assert_eq!(
            run(300, "wifi 200 20\n", "wifi 190 20\n"),
            (1, "wifi".into())
        );
        // None on its own, but all of it.
        assert_eq!(run(900, "wifi 70 20\n", ""), (1, String::new()));
        // One by chance hides nothing of the whole.
        assert_eq!(
            run(900, "wifi 200 20\n", "wifi 60 20\n"),
            (1, "wifi".into())
        );
        // No longer, but it computes more; once more, not twice.
        assert_eq!(run(300, "wifi 70 200\n", "wifi 60 20\n").0, 0);
        let both = run(300, "wifi 200 200\n", "wifi 190 190\n");
        assert_eq!(both, (2, "wifi".into()));
        // What every run does is not repeated.
        assert_eq!(run(300, "beside 0 900\n", ""), (1, String::new()));
        assert_eq!(run(300, "install 90 20\n", ""), (1, String::new()));
        // Many at once: not theirs, and not repeated one by one.
        let many = "wifi 200 1\nsound 200 1\nfiles 200 1\nupdate 200 1\n";
        assert_eq!(run(300, many, ""), (4, String::new()));
    }
}

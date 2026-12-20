//! Every pause of a scenario, by its reason. A test waits for what it waits
//! for, never for a time that was enough on the day it was written: a pause
//! that guesses is too short on a busy host and too long on every other. So
//! no scenario calls `thread::sleep` itself (the test below).

use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};

use crate::vm::console::screendump;
use crate::vm::machine::Machine;

/// How long the screen stays the same until it counts as still: longer than
/// a frame takes in a VM beside others.
const STILL: Duration = Duration::from_millis(500);
/// An emergency brake, no measure.
const DEADLINE: Duration = Duration::from_secs(60);

/// Between two looks of a loop that ends by what it sees, and by a deadline
/// only if that never comes.
pub(super) fn look_again(after: Duration) {
    thread::sleep(after);
}

/// Time for something that must not happen. Too short, it lets a fault pass;
/// it never fails a good run.
pub(super) fn nothing_happens(within: Duration) {
    thread::sleep(within);
}

/// A time that is meant: the test is about it, or nothing says when it is
/// over. `why` is for who reads the call.
pub(super) fn on_purpose(time: Duration, _why: &'static str) {
    thread::sleep(time);
}

/// Until the screen shows the same for `STILL`: animations are over, the
/// last frame is there. Not where something draws all the time, and only
/// after what changes the screen was seen to begin: before it, it is still.
pub(super) fn until_still(machine: &Machine) -> Result<()> {
    let file = machine.screens.join("still-screen.ppm");
    let started = Instant::now();
    let mut since = started;
    let mut last = Vec::new();
    loop {
        screendump(&machine.qmp(), &file)?;
        let now = fs::read(&file)?;
        if now != last {
            last = now;
            since = Instant::now();
        } else if since.elapsed() >= STILL {
            return Ok(());
        }
        ensure!(
            started.elapsed() < DEADLINE,
            "the screen never came to rest in {} s; it last looked like {}",
            DEADLINE.as_secs(),
            file.display()
        );
        thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// The places below `dir` whose line is `wrong`, and how many files were
    /// read.
    fn lines_that(dir: &Path, wrong: fn(&str) -> bool) -> (Vec<String>, usize) {
        let (mut found, mut read) = (Vec::new(), 0);
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                let (more, count) = lines_that(&path, wrong);
                found.extend(more);
                read += count;
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("pause.rs") {
                read += 1;
                for (n, line) in fs::read_to_string(&path).unwrap().lines().enumerate() {
                    if wrong(line) {
                        found.push(format!("{}:{}", path.display(), n + 1));
                    }
                }
            }
        }
        (found, read)
    }

    fn smoke_lines_that(wrong: fn(&str) -> bool) -> Vec<String> {
        let smoke = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/vm/smoke");
        let (found, read) = lines_that(&smoke, wrong);
        assert!(read > 10, "only {read} files read in {}", smoke.display());
        found
    }

    /// A test's window stays until the test ends it. One that went by itself
    /// after a minute closed the control center in the middle of a slow run.
    #[test]
    fn no_window_ends_by_a_guessed_time() {
        let found = smoke_lines_that(|line| {
            line.split("--seconds ")
                .skip(1)
                .any(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        });
        assert!(
            found.is_empty(),
            "leave `--seconds` out: the window stays until the test ends it; if the test is \
             about the time, name it in a constant: {found:#?}"
        );
    }

    /// A scenario that knows by heart how often something happened before it
    /// breaks with every step added in front of it.
    #[test]
    fn no_wait_knows_a_number_by_heart() {
        let found = smoke_lines_that(|line| {
            [
                "wait_for_shell_count(",
                "wait_for_compositor_count(",
                "wait_for_said(",
            ]
            .iter()
            .any(|wait| line.contains(wait))
                && line
                    .trim_end()
                    .trim_end_matches([';', '?', ')'])
                    .rsplit(", ")
                    .next()
                    .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        });
        assert!(
            found.is_empty(),
            "`until_shell_says` and its like count by themselves; for a line said at all there \
             is `wait_for_shell_line`: {found:#?}"
        );
    }

    #[test]
    fn every_pause_has_its_reason() {
        let found = smoke_lines_that(|line| {
            line.contains("thread::sleep") || line.contains("thread::park_timeout")
        });
        assert!(
            found.is_empty(),
            "wait for what you wait for, or say why not: `pause.rs` instead of `thread::sleep` \
             in {found:#?}"
        );
    }
}

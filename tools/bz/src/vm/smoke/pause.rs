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
    /// The places whose line is `wrong`.
    fn smoke_lines_that(wrong: fn(&str) -> bool) -> Vec<String> {
        crate::vm::smoke::sources::all()
            .iter()
            .filter(|(path, _)| !path.ends_with("pause.rs"))
            .flat_map(|(path, text)| {
                text.lines()
                    .enumerate()
                    .filter(|(_, line)| wrong(line))
                    .map(move |(n, _)| format!("{path}:{}", n + 1))
            })
            .collect()
    }

    /// How many fixed pauses the scenarios have. Only lower: what Beize does
    /// after a time is tested without a VM, with a set clock (`os/beize-shell`,
    /// `notes.rs`), and a VM waits for a sign. One that no sign can replace
    /// raises the number in a commit that says why.
    const PAUSES: usize = 81;
    /// How many `sleep` of a second or more stand in the commands for a machine,
    /// most of them a program that is meant to be slow; one whose time is put
    /// in (`sleep {}`) counts, however short.
    const SLEEPS: usize = 19;

    #[test]
    fn no_pause_is_added_unseen() {
        let pauses = smoke_lines_that(|line| {
            line.contains("on_purpose(") || line.contains("nothing_happens(")
        });
        let sleeps = smoke_lines_that(|line| {
            line.split("sleep ")
                .skip(1)
                .any(|rest| rest.starts_with(|c: char| matches!(c, '1'..='9' | '{' | '$')))
        });
        for (found, usual, what) in [(pauses, PAUSES, "PAUSES"), (sleeps, SLEEPS, "SLEEPS")] {
            assert!(
                found.len() <= usual,
                "{} fixed pauses, {usual} were there: wait for a sign, or test it without a VM \
                 with a set clock; where neither goes, raise {what} and say why: {found:#?}",
                found.len()
            );
            assert!(
                found.len() == usual,
                "fewer fixed pauses than there were: lower {what} to {}, so that none comes back",
                found.len()
            );
        }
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

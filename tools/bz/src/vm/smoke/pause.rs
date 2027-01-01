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

/// The longest time between two looks.
const LOOKS: Duration = Duration::from_millis(500);

/// Between two looks of a loop that ends by what it sees, and by a deadline
/// only if that never comes. Outside a loop, or longer, it is a fixed pause
/// and has to be called one (the tests below).
pub(super) fn look_again(after: Duration) {
    assert!(after <= LOOKS, "{after:?} between two looks is a pause");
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
    /// raises the number in a commit that says why. It counts them; one that
    /// only grows longer is for who reads the change.
    const PAUSES: usize = 85;
    /// How many `sleep` of 0.3 s or more stand in the commands for a machine
    /// and its scripts, most of them a program that is meant to be slow; one
    /// whose time is put in (`sleep {}`) counts, however short. What is
    /// shorter stands between two looks of a loop.
    const SLEEPS: usize = 29;

    /// Whether the command `line` has a `sleep` that counts.
    fn sleeps(line: &str) -> bool {
        line.split("sleep ").skip(1).any(|rest| {
            let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.');
            let time = &rest[..end.unwrap_or(rest.len())];
            rest.starts_with(['{', '$']) || time.parse().is_ok_and(|time: f64| time >= 0.3)
        })
    }

    /// Whether the line `at` of `lines`, as rustfmt indents them, stands in
    /// a loop of its function.
    fn in_a_loop(lines: &[&str], at: usize) -> bool {
        let indent = |line: &str| line.len() - line.trim_start().len();
        let mut inside = indent(lines[at]);
        for line in lines[..at].iter().rev() {
            if line.trim().is_empty() || indent(line) >= inside {
                continue;
            }
            let text = line.trim_start();
            // The head of a block over several lines begins above its brace.
            inside = indent(line) + usize::from(text == "{");
            let begins = text
                .split_once(": ")
                .filter(|(label, _)| label.starts_with('\''));
            let begins = begins.map_or(text, |(_, rest)| rest);
            let heads = ["while ", "for "].iter().any(|l| begins.starts_with(l));
            if heads || text.ends_with("loop {") {
                return true;
            }
            if text.contains("fn ") {
                return false;
            }
        }
        false
    }

    #[test]
    fn no_pause_is_added_unseen() {
        let pauses = smoke_lines_that(|line| {
            line.contains("on_purpose(") || line.contains("nothing_happens(")
        });
        let mut slept = smoke_lines_that(sleeps);
        for (path, text) in crate::vm::smoke::sources::scripts() {
            let lines = text.lines().enumerate().filter(|(_, line)| sleeps(line));
            slept.extend(lines.map(|(n, _)| format!("{path}:{}", n + 1)));
        }
        for (found, usual, what) in [(pauses, PAUSES, "PAUSES"), (slept, SLEEPS, "SLEEPS")] {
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

    /// `look_again` is not counted: outside a loop it would be a pause unseen.
    #[test]
    fn who_looks_again_has_looked() {
        let mut found = Vec::new();
        for (path, text) in crate::vm::smoke::sources::all() {
            let lines: Vec<&str> = text.lines().collect();
            for (n, line) in lines.iter().enumerate() {
                let looks = line.contains("look_again(") && !path.ends_with("pause.rs");
                if looks && (line.contains("from_secs(") || !in_a_loop(&lines, n)) {
                    found.push(format!("{path}:{}", n + 1));
                }
            }
        }
        assert!(
            found.is_empty(),
            "a pause of a second, or outside a loop, is a fixed one: `on_purpose` or \
             `nothing_happens` instead of `look_again` in {found:#?}"
        );
    }

    #[test]
    fn what_counts_as_a_loop_and_as_a_sleep() {
        let text = "fn a() {\n    while b()\n        .c()\n    {\n        if d {\n            x\n        \
                    }\n    }\n    y\n}\nfn e() {\n    'f: loop {\n        z\n    }\n    let g = loop {\n        h\n    };\n}";
        let lines: Vec<&str> = text.lines().collect();
        let at = |what| lines.iter().position(|l| l.trim() == what).unwrap();
        assert!(in_a_loop(&lines, at("x")));
        assert!(!in_a_loop(&lines, at("y")), "the loop is over");
        assert!(in_a_loop(&lines, at("z")));
        assert!(in_a_loop(&lines, at("h")));
        for line in [
            "sleep 1;",
            "a; sleep 0.5; b",
            "sleep 1.5",
            "sleep {}",
            "sleep $n",
        ] {
            assert!(sleeps(line), "{line}");
        }
        for line in ["do b; sleep 0.2; done", "exec sleep infinity", "asleep"] {
            assert!(!sleeps(line), "{line}");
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

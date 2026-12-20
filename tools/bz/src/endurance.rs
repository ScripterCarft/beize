//! `bz gate --times N`: the whole gate again and again, with nobody watching.
//!
//! What depends on chance shows itself once in many runs, and was only found
//! beside other work before. A red gate does not end it: at the end every
//! cause stands there once, with how often it came and its logs. The report
//! is written anew after each gate, so a run cut short leaves what it found.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, ensure};

use crate::{say, util, vm};

/// Runs `gate` so many times, as long as `tree` says the same: gates of
/// different states are no series. Fails if any was red, or none was asked
/// for. The report goes to `file`.
pub fn run(
    times: usize,
    state: &str,
    file: &Path,
    tree: impl Fn() -> Result<String>,
    mut gate: impl FnMut() -> Result<()>,
) -> Result<()> {
    ensure!(times > 0, "no gate is no proof");
    let began = tree()?;
    let mut series = Series::default();
    for number in 1..=times {
        util::step(&format!("Gate {number} of {times}"));
        let started = Instant::now();
        let result = gate();
        series.add(started.elapsed().as_secs(), result);
        // After it, too: what changed beneath the last gate counts as well.
        let changed = tree()? != began;
        let mut report = series.report(times, state);
        if changed {
            report.push_str("STOPPED: the tree changed beneath the series; it proves nothing\n");
        }
        fs::write(file, &report).with_context(|| format!("writing {}", file.display()))?;
        if changed || number == times {
            util::step("The series");
            say!("{}", report.trim_end());
            say!("  report: {}", file.display());
        }
        ensure!(!changed, "the tree changed during gate {number} of {times}");
    }
    let red = series.gates.iter().filter(|gate| !gate.green).count();
    ensure!(red == 0, "{red} of {times} gates were red");
    Ok(())
}

#[derive(Default)]
struct Series {
    gates: Vec<Gate>,
    causes: Vec<Cause>,
}

struct Gate {
    green: bool,
    took: u64,
}

/// Why gates were red: the same scenario for the same reason is one.
struct Cause {
    scenario: String,
    /// As it was said the first time.
    why: String,
    /// The gates it came in, and the log of each, if there is one.
    came: Vec<(usize, Option<PathBuf>)>,
}

impl Series {
    fn add(&mut self, took: u64, result: Result<()>) {
        self.gates.push(Gate {
            green: result.is_ok(),
            took,
        });
        let Err(error) = result else { return };
        match error.downcast::<vm::RedScenarios>() {
            Ok(red) => {
                for red in red.0 {
                    self.came(red.scenario, &red.why, red.log);
                }
            }
            // Before the smoke test, or the test system itself.
            Err(error) => self.came("the gate".to_owned(), &format!("{error:#}"), None),
        }
    }

    fn came(&mut self, scenario: String, why: &str, log: Option<PathBuf>) {
        let gate = self.gates.len();
        let known = self
            .causes
            .iter_mut()
            .find(|c| c.scenario == scenario && kind(&c.why) == kind(why));
        match known {
            Some(cause) => cause.came.push((gate, log)),
            None => self.causes.push(Cause {
                scenario,
                why: why.to_owned(),
                came: vec![(gate, log)],
            }),
        }
    }

    fn report(&self, times: usize, state: &str) -> String {
        let ran = self.gates.len();
        let green = self.gates.iter().filter(|g| g.green).count();
        let in_a_row = self
            .gates
            .split(|g| !g.green)
            .map(<[Gate]>::len)
            .max()
            .unwrap_or(0);
        let mut text = format!(
            "{green} of {ran} gates green, {in_a_row} in a row ({times} asked for), tested at {state}\n"
        );
        for (i, gate) in self.gates.iter().enumerate() {
            let colour = if gate.green { "green" } else { "RED" };
            let _ = writeln!(text, "  gate {:>2}: {colour:<5} {:>4} s", i + 1, gate.took);
        }
        // The most frequent first; the sort keeps the order of the others.
        let mut causes: Vec<&Cause> = self.causes.iter().collect();
        causes.sort_by_key(|c| std::cmp::Reverse(c.came.len()));
        for cause in causes {
            let _ = writeln!(
                text,
                "\n{} of {ran}: {}: {}",
                cause.came.len(),
                cause.scenario,
                vm::short(&cause.why)
            );
            for (gate, log) in &cause.came {
                let log = log
                    .as_ref()
                    .map_or_else(|| "no log kept".to_owned(), |l| l.display().to_string());
                let _ = writeln!(text, "  gate {gate:>2}: {log}");
            }
        }
        text
    }
}

/// What two reasons have in common if they are the same: the begin of the
/// first line, without what differs from run to run (times, places, process
/// IDs, machine IDs).
fn kind(why: &str) -> String {
    const COMPARED: usize = 160;
    why.lines()
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .map(|word| {
            if word.contains(|c: char| c.is_ascii_digit()) {
                "#"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(COMPARED)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use anyhow::anyhow;

    use super::*;

    fn red(scenario: &str, why: &str, log: &str) -> anyhow::Error {
        vm::RedScenarios(vec![vm::Red {
            scenario: scenario.to_owned(),
            title: "A title",
            why: why.to_owned(),
            log: Some(log.into()),
        }])
        .into()
    }

    fn report_file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("bz-series-{name}-{}", std::process::id()))
    }

    #[test]
    fn a_red_gate_does_not_end_the_series_and_a_cause_stands_there_once() {
        let file = report_file("red");
        let mut results = vec![
            Ok(()),
            Err(red("sound", "no line after 60 s", "/logs/1")),
            Ok(()),
            Ok(()),
            Err(red("sound", "no line after 61 s", "/logs/2")),
            Err(red("sound", "the card is gone", "/logs/3")),
            Err(anyhow!("cargo failed")),
        ]
        .into_iter();
        let ended = run(
            7,
            "abc",
            &file,
            || Ok("tree".into()),
            || results.next().unwrap(),
        );
        assert_eq!(ended.unwrap_err().to_string(), "4 of 7 gates were red");
        assert!(results.next().is_none(), "all of them ran");
        let report = fs::read_to_string(&file).unwrap();
        fs::remove_file(&file).unwrap();
        for wanted in [
            "3 of 7 gates green, 2 in a row (7 asked for), tested at abc\n",
            "\n2 of 7: sound: no line after 60 s\n  gate  2: /logs/1\n  gate  5: /logs/2\n",
            "\n1 of 7: sound: the card is gone\n  gate  6: /logs/3\n",
            "\n1 of 7: the gate: cargo failed\n  gate  7: no log kept\n",
        ] {
            assert!(report.contains(wanted), "{wanted:?} in:\n{report}");
        }
    }

    #[test]
    fn gates_of_two_states_are_no_series() {
        let file = report_file("changed");
        let gates = Cell::new(0);
        let ended = run(
            5,
            "abc",
            &file,
            || Ok(format!("tree {}", gates.get() / 2)),
            || {
                gates.set(gates.get() + 1);
                Ok(())
            },
        );
        assert!(ended.is_err());
        assert_eq!(gates.get(), 2, "nothing runs after the change");
        let report = fs::read_to_string(&file).unwrap();
        fs::remove_file(&file).unwrap();
        assert!(report.contains("STOPPED"), "{report}");
    }

    #[test]
    fn no_gate_is_no_proof() {
        let file = report_file("none");
        assert!(run(0, "abc", &file, || Ok(String::new()), || Ok(())).is_err());
    }
}

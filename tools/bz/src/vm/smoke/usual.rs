//! What the smoke test usually takes, scenario by scenario: time, and CPU
//! time. A gate clearly over it is green and still holds the push until
//! somebody looked why (`check::looked_at`): a word at the end of a green run
//! was read over.

/// Seconds, and seconds of CPU time, of a whole run that was looked at
/// (1.1.2027), by name; `total`, and what `bz` itself keeps the CPUs busy
/// with: [`BESIDE`] and [`RELEASE`]. Fixed, as the sizes in `sizes.toml`:
/// measured against the last runs, it grew with every bit that was added and
/// nobody heard of it. Higher only in a commit that says what it is for. The
/// total was 240 until 27.12.: since then six machines run side by side here,
/// not eleven (`NESTED_MEMORY_MIB`), as all of them stood still at once.
///
/// The CPU time is here because the time hides it. Until 1.1.2027 every run
/// packed /usr three times, 130 s of CPU time each, for a change in a test:
/// the run took no longer, and nobody saw it.
const USUAL: &str = include_str!("usual.txt");

/// What runs beside the machines: building, signing, packing, the TPMs.
pub(super) const BESIDE: &str = "beside";
/// A release for the updates made anew (`updates::test_release`), which is
/// not counted in [`BESIDE`]: it depends on what was changed.
const RELEASE: &str = "release";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Of {
    Time,
    Cpu,
}

/// What took clearly more than usual.
#[derive(Debug, PartialEq)]
pub struct Slow {
    /// Its name for `--only`, or [`BESIDE`]; none is the whole of it.
    pub scenario: Option<String>,
    of: Of,
    took: u64,
    usual: u64,
}

impl Slow {
    /// The seconds beyond the usual that are missing in the whole; of CPU
    /// time none are.
    pub fn over(&self) -> u64 {
        match self.of {
            Of::Time => self.took.saturating_sub(self.usual),
            Of::Cpu => 0,
        }
    }

    /// Whether it can be run alone, to see whether it was chance: what every
    /// run does cannot.
    pub fn runs_alone(&self) -> bool {
        !matches!(self.scenario.as_deref(), Some("install" | BESIDE))
    }
}

impl std::fmt::Display for Slow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.scenario.as_deref().unwrap_or("all of it");
        let of = match self.of {
            Of::Time => "",
            Of::Cpu => " of CPU time",
        };
        write!(
            f,
            "{name} took {} s{of}, usually {} s",
            self.took, self.usual
        )
    }
}

/// The whole, if it took over a tenth longer than usual, or over a fifth
/// more CPU time by `times`: as much differs with how full the host is.
pub fn slower_whole(took: u64, times: &str) -> Vec<Slow> {
    let Some((time, cpu)) = usual("total") else {
        return Vec::new();
    };
    let machines = lines(times).filter(|(name, _)| *name != BESIDE);
    let computed: u64 = machines.map(|(_, (_, cpu))| cpu).sum();
    let whole = |of, took, usual| Slow {
        scenario: None,
        of,
        took,
        usual,
    };
    let mut slow = Vec::new();
    if took * 10 > time * 11 {
        slow.push(whole(Of::Time, took, time));
    }
    if computed * 10 > cpu * 12 {
        slow.push(whole(Of::Cpu, computed, cpu));
    }
    slow
}

/// Those of `times` (a name, its seconds and its seconds of CPU time per
/// line) that took over a third and ten seconds more than usual: as much
/// differs with what runs beside one.
pub fn slower(times: &str) -> Vec<Slow> {
    let mut slow = Vec::new();
    for (name, (took, computed)) in lines(times) {
        // A new one has none yet, and is to get one.
        let (time, cpu) = usual(name).unwrap_or((0, 0));
        let both = [(Of::Time, took, time), (Of::Cpu, computed, cpu)];
        slow.extend(
            both.into_iter()
                .filter(|(_, took, usual)| *took * 3 > usual * 4 + 30)
                .map(|(of, took, usual)| Slow {
                    scenario: Some(name.to_owned()),
                    of,
                    took,
                    usual,
                }),
        );
    }
    slow
}

/// The seconds of CPU time `made` releases made anew take at most: a fifth
/// over the usual, as much as the whole may differ ([`slower_whole`]). Two of
/// them take four times what is left of [`BESIDE`] without them, and nothing
/// runs that alone to see whether it was chance.
pub(super) fn of_releases(made: u64) -> u64 {
    usual(RELEASE).map_or(0, |(_, cpu)| cpu * made * 12 / 10)
}

fn usual(name: &str) -> Option<(u64, u64)> {
    lines(USUAL).find(|(n, _)| *n == name).map(|(_, s)| s)
}

/// A name, its seconds and its seconds of CPU time.
fn lines(text: &str) -> impl Iterator<Item = (&str, (u64, u64))> {
    text.lines().filter_map(|line| {
        let mut words = line.split(' ');
        let name = words.next()?;
        let took = words.next()?.parse().ok()?;
        Some((name, (took, words.next()?.parse().ok()?)))
    })
}

#[cfg(test)]
mod tests {
    use super::super::{AFTER_INSTALL, Scenario::Install, name};
    use super::*;

    #[test]
    fn every_scenario_has_its_usual_time() {
        let scenarios = AFTER_INSTALL.into_iter().chain([Install]).map(name);
        for known in scenarios.chain(["total".to_owned()]) {
            let (time, cpu) = usual(&known).unwrap_or_else(|| panic!("{known}"));
            assert!(time > 0 && cpu > 0, "{known}");
        }
        for known in [BESIDE, RELEASE] {
            assert!(usual(known).is_some_and(|(_, cpu)| cpu > 0), "{known}");
        }
    }

    /// The names of what is slow.
    fn names(slow: &[Slow]) -> Vec<&str> {
        slow.iter().filter_map(|s| s.scenario.as_deref()).collect()
    }

    #[test]
    fn what_takes_longer_is_said() {
        let (total, _) = usual("total").unwrap();
        assert!(
            slower_whole(total * 105 / 100, "").is_empty(),
            "as it varies"
        );
        assert_eq!(slower_whole(total * 12 / 10, "").len(), 1);
        assert!(slower("wifi 70 40\n").is_empty(), "as it varies");
        let slow = slower("wifi 110 40\nemergency-gate 20 6\nnew-one 15 5\n");
        assert_eq!(names(&slow), ["wifi", "new-one"]);
    }

    /// As long as ever, and far more CPU time.
    #[test]
    fn what_computes_more_is_said_too() {
        let slow = slower("wifi 70 90\n");
        assert_eq!(names(&slow), ["wifi"]);
        assert!(
            slow[0].to_string().contains("90 s of CPU time"),
            "{}",
            slow[0]
        );
        assert_eq!(slow[0].over(), 0);
        let (time, cpu) = usual("total").unwrap();
        let all = |cpu| format!("one 1 {cpu}\n{BESIDE} 0 9999\n");
        assert!(slower_whole(time, &all(cpu * 11 / 10)).is_empty());
        assert_eq!(slower_whole(time, &all(cpu * 13 / 10)).len(), 1);
    }

    /// /usr packed once more than it has to be, as it was until 1.1.2027.
    #[test]
    fn a_release_packed_for_nothing_is_said() {
        let (_, beside) = usual(BESIDE).unwrap();
        let (_, release) = usual(RELEASE).unwrap();
        let once_more = beside + release;
        assert!(slower(&format!("{BESIDE} 0 {beside}\n")).is_empty());
        let slow = slower(&format!("{BESIDE} 0 {once_more}\n"));
        assert_eq!(names(&slow), [BESIDE]);
        assert!(!slow[0].runs_alone());
        // Both for a reason, on a full host.
        let left = (beside + 2 * release * 115 / 100).saturating_sub(of_releases(2));
        assert!(slower(&format!("{BESIDE} 0 {left}\n")).is_empty());
    }
}

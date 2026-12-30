//! What the smoke test usually takes, scenario by scenario. A gate clearly
//! over it is green and still holds the push until somebody looked why
//! (`check::looked_at`): a word at the end of a green run was read over.

/// Seconds, of a whole run that was looked at (30.12.2026): `total`, then by
/// name. Fixed, as the sizes in `sizes.toml`: measured against the last runs,
/// it grew with every bit that was added and nobody heard of it. Higher only
/// in a commit that says what the time is for. The total was 240 until
/// 27.12.: since then six machines run side by side here, not eleven
/// (`NESTED_MEMORY_MIB`), as all of them stood still at once.
const USUAL: &str = include_str!("usual.txt");

/// One that took clearly longer than usual.
#[derive(Debug, PartialEq)]
pub struct Slow {
    /// Its name for `--only`; none is the whole of it.
    pub scenario: Option<String>,
    took: u64,
    usual: u64,
}

impl Slow {
    /// The seconds beyond the usual.
    pub fn over(&self) -> u64 {
        self.took.saturating_sub(self.usual)
    }
}

impl std::fmt::Display for Slow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.scenario.as_deref().unwrap_or("all of it");
        write!(f, "{name} took {} s, usually {} s", self.took, self.usual)
    }
}

/// The whole, if it took over a tenth longer than usual.
pub fn slower_whole(took: u64) -> Option<Slow> {
    let usual = usual("total")?;
    (took * 10 > usual * 11).then_some(Slow {
        scenario: None,
        took,
        usual,
    })
}

/// Those of `times` (a name and its seconds per line) that took over a third
/// and ten seconds longer than usual: as much differs with what runs beside
/// one.
pub fn slower(times: &str) -> Vec<Slow> {
    lines(times)
        .filter_map(|(name, took)| {
            // A new one has none yet, and is to get one.
            let usual = usual(name).unwrap_or(0);
            (usual == 0 || took * 3 > usual * 4 + 30).then(|| Slow {
                scenario: Some(name.to_owned()),
                took,
                usual,
            })
        })
        .collect()
}

fn usual(name: &str) -> Option<u64> {
    lines(USUAL).find(|(n, _)| *n == name).map(|(_, s)| s)
}

fn lines(text: &str) -> impl Iterator<Item = (&str, u64)> {
    text.lines()
        .filter_map(|line| line.split_once(' '))
        .filter_map(|(name, seconds)| Some((name, seconds.parse().ok()?)))
}

#[cfg(test)]
mod tests {
    use super::super::{AFTER_INSTALL, Scenario::Install, name};
    use super::*;

    #[test]
    fn every_scenario_has_its_usual_time() {
        for scenario in AFTER_INSTALL.into_iter().chain([Install]) {
            let known = lines(USUAL).any(|(n, _)| n == name(scenario));
            assert!(known, "{scenario:?}");
        }
    }

    #[test]
    fn what_takes_longer_is_said() {
        let total = usual("total").unwrap();
        assert!(slower_whole(total * 105 / 100).is_none(), "as it varies");
        assert!(slower_whole(total * 12 / 10).is_some());
        assert!(slower("wifi 70\n").is_empty(), "as it varies");
        let slow = slower("wifi 110\nemergency-gate 20\nnew-one 5\n");
        let names: Vec<_> = slow.iter().filter_map(|s| s.scenario.as_deref()).collect();
        assert_eq!(names, ["wifi", "new-one"]);
    }
}

//! A unit of the user's service manager, followed by its signals: systemd
//! alone decides whether a start failed (`Type=notify`, `TimeoutStartSec=`),
//! and who depends on it hears of it instead of counting the seconds again.

use super::bus::{Bus, Event, Signal, Value};
use super::{MANAGER_PATH, SYSTEMD};

const UNIT: &str = "org.freedesktop.systemd1.Unit";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";

/// Calls `failed` each time a start of `unit` failed – it ended or was ended
/// before it was ready –, also if it starts again by itself, until `failed`
/// says no more or the manager is gone: for a thread of its own. `on_bus`:
/// over the session's bus, which wakes it only for this unit; else straight
/// from the manager, which tells such a connection of every unit, but which
/// needs no bus to run.
pub fn follow_failed_starts(
    unit: &str,
    on_bus: bool,
    mut failed: impl FnMut() -> bool,
) -> Result<(), String> {
    let mut bus = if on_bus {
        let bus = Bus::session()?;
        // Without a subscriber the manager sends no signals to the bus.
        bus.call(SYSTEMD, MANAGER_PATH, MANAGER, "Subscribe", &[])?;
        bus
    } else {
        Bus::manager()?
    };
    let path = bus.call(
        SYSTEMD,
        MANAGER_PATH,
        MANAGER,
        "LoadUnit",
        &[Value::str(unit)],
    )?;
    let path = path.first().and_then(Value::as_str).ok_or("no path")?;
    bus.match_signal(
        // A direct connection has no names.
        on_bus.then_some(SYSTEMD),
        Some(path),
        Some(PROPERTIES),
        Some("PropertiesChanged"),
    )?;
    let now = bus.call(
        SYSTEMD,
        path,
        PROPERTIES,
        "Get",
        &[Value::str(UNIT), Value::str("SubState")],
    )?;
    let mut start = Start::default();
    if let Some(now) = now.first().and_then(|v| v.plain().as_str()) {
        // One that failed before is no news: it starts again, or was seen.
        start.is(now);
    }
    loop {
        for event in bus.process()? {
            if let Event::Signal(signal) = event
                && let Some(state) = sub_state(&signal)
                && start.is(state)
                && !failed()
            {
                return Ok(());
            }
        }
        bus.wait()?;
    }
}

fn sub_state(signal: &Signal) -> Option<&str> {
    (signal.args.first()?.as_str()? == UNIT)
        .then(|| signal.args.get(1)?.get("SubState")?.plain().as_str())
        .flatten()
}

/// What came of the unit's last start.
#[derive(Default)]
struct Start {
    /// It was ready.
    ready: bool,
    /// It ended, and whether it failed was said.
    ended: bool,
}

impl Start {
    /// Its SubState is `state` now: whether a start failed with it. A unit
    /// that ends passes several states until it starts again
    /// (`failed-before-auto-restart`, `auto-restart`, `auto-restart-queued`),
    /// and systemd may leave out those that last only a moment: the first it
    /// tells of counts, the others not.
    fn is(&mut self, state: &str) -> bool {
        if state == "running" {
            *self = Start {
                ready: true,
                ended: false,
            };
        } else if state == "condition" || state.starts_with("start") {
            *self = Start::default();
        } else if ["dead", "failed", "auto-restart"]
            .iter()
            .any(|end| state.starts_with(end))
        {
            let failed = !self.ready && !self.ended;
            self.ended = true;
            return failed;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failures(states: &[&str]) -> usize {
        let mut start = Start::default();
        states.iter().filter(|state| start.is(state)).count()
    }

    /// A crash after it was ready is none; one before is, however little of
    /// it systemd tells.
    #[test]
    fn only_a_start_that_was_never_ready_failed() {
        let crash = [
            "start",
            "running",
            "failed-before-auto-restart",
            "auto-restart",
            "auto-restart-queued",
            "start",
            "running",
        ];
        assert_eq!(failures(&crash), 0);
        assert_eq!(failures(&["start", "auto-restart", "start", "running"]), 1);
        let twice = [
            "start",
            "failed-before-auto-restart",
            "auto-restart",
            "auto-restart-queued",
        ];
        assert_eq!(failures(&[twice, twice].concat()), 2);
        assert_eq!(failures(&["auto-restart", "start", "auto-restart"]), 2);
        assert_eq!(failures(&["start", "stop-watchdog", "failed"]), 1);
        assert_eq!(
            failures(&["running", "auto-restart", "start", "auto-restart"]),
            1
        );
    }
}

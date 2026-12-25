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
/// says no more or the manager is gone: for a thread of its own.
pub fn follow_failed_starts(unit: &str, mut failed: impl FnMut() -> bool) -> Result<(), String> {
    let mut bus = Bus::manager()?;
    let path = bus.call(
        SYSTEMD,
        MANAGER_PATH,
        MANAGER,
        "LoadUnit",
        &[Value::str(unit)],
    )?;
    let path = path.first().and_then(Value::as_str).ok_or("no path")?;
    // A direct connection has no names, and hears every signal.
    bus.match_signal(
        None,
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

/// Whether the unit was ready since it last started.
#[derive(Default)]
struct Start {
    ready: bool,
}

impl Start {
    /// Its SubState is `state` now: whether a start failed with it.
    /// systemd may leave out states that lasted only a moment, so it counts
    /// what it comes to rest in, not each step.
    fn is(&mut self, state: &str) -> bool {
        match state {
            "running" => {
                self.ready = true;
                false
            }
            "dead" | "failed" => !std::mem::take(&mut self.ready),
            // Started again by itself; then the state before says it.
            _ if state.starts_with("auto-restart") => !std::mem::take(&mut self.ready),
            _ => false,
        }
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
            "stop-sigterm",
            "auto-restart",
            "start",
            "running",
        ];
        assert_eq!(failures(&crash), 0);
        assert_eq!(failures(&["start", "auto-restart", "start", "running"]), 1);
        assert_eq!(failures(&["auto-restart", "start", "auto-restart"]), 2);
        assert_eq!(failures(&["start", "stop-watchdog", "failed"]), 1);
        assert_eq!(
            failures(&["running", "auto-restart", "start", "auto-restart"]),
            1
        );
    }
}

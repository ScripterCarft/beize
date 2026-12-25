//! Tells systemd the loop runs (`WatchdogSec=`), as the compositor does
//! (its `watchdog`): one that hangs once it showed – the greeter, the lock
//! screen, the shell – is ended by systemd and started again; until then a
//! hang left a picture that took no key. A lock screen that keeps hanging
//! counts as one that keeps failing (ADR 0036 §1.5, "Rückweg").

use std::ffi::{c_char, c_int};
use std::time::{Duration, Instant};

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_notify(unset_environment: c_int, state: *const c_char) -> c_int;
    fn sd_watchdog_enabled(unset_environment: c_int, usec: *mut u64) -> c_int;
}

/// Tells systemd the program is ready (`Type=notify`): what it is for shows.
pub fn ready() {
    // SAFETY: a NUL-terminated string sd_notify only reads.
    unsafe { sd_notify(0, c"READY=1".as_ptr()) };
}

pub struct Watchdog {
    /// Half the unit's WatchdogSec=; none without one.
    every: Option<Duration>,
    last: Instant,
}

impl Default for Watchdog {
    fn default() -> Watchdog {
        Watchdog::new()
    }
}

impl Watchdog {
    pub fn new() -> Watchdog {
        let mut usec = 0u64;
        // SAFETY: a valid out pointer.
        let on = unsafe { sd_watchdog_enabled(0, &mut usec) } > 0 && usec > 0;
        Watchdog {
            every: on.then(|| Duration::from_micros(usec / 2)),
            last: Instant::now(),
        }
    }

    /// How long the loop may wait for events, at most `wait`: until the
    /// next beat is due. None: until one comes.
    pub fn wait(&self, wait: Option<Duration>) -> Option<Duration> {
        let beat = self
            .every
            .map(|every| every.saturating_sub(self.last.elapsed()));
        [wait, beat].into_iter().flatten().min()
    }

    /// Beats once it is due. systemd watches only from READY=1 on; a beat
    /// before that it ignores.
    pub fn beat(&mut self) {
        let Some(every) = self.every else {
            return;
        };
        if self.last.elapsed() >= every {
            self.last = Instant::now();
            // SAFETY: a NUL-terminated string sd_notify only reads.
            unsafe { sd_notify(0, c"WATCHDOG=1".as_ptr()) };
        }
    }
}

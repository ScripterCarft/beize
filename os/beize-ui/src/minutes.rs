//! A timer at the start of each minute, for what shows the time: the menu
//! bar, the greeter and the lock screen. Also when the clock is set (NTS, ADR
//! 0012; waking from sleep), so none shows a stale minute.

use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustix::io::Errno;
use rustix::time::{
    Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, timerfd_create,
    timerfd_settime,
};

/// Readable at the start of every minute of the wall clock, and when the
/// clock is set.
pub struct Minutes {
    timer: OwnedFd,
}

impl Minutes {
    pub fn new() -> rustix::io::Result<Minutes> {
        let timer = timerfd_create(
            TimerfdClockId::Realtime,
            TimerfdFlags::CLOEXEC | TimerfdFlags::NONBLOCK,
        )?;
        let minutes = Minutes { timer };
        minutes.arm()?;
        Ok(minutes)
    }

    pub fn fd(&self) -> BorrowedFd<'_> {
        self.timer.as_fd()
    }

    /// After it was readable: takes the expiry and, if the clock was set,
    /// aligns the timer to the new minutes.
    pub fn take(&self) -> rustix::io::Result<()> {
        let mut count = [0u8; 8];
        match rustix::io::read(&self.timer, &mut count) {
            Ok(_) | Err(Errno::AGAIN) => Ok(()),
            Err(Errno::CANCELED) => self.arm(),
            Err(e) => Err(e),
        }
    }

    /// The next full minute, then every minute; cancelled when the clock is
    /// set (`CANCEL_ON_SET`).
    fn arm(&self) -> rustix::io::Result<()> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_secs();
        let next = (now / 60 + 1) * 60;
        let spec = Itimerspec {
            it_interval: Timespec {
                tv_sec: 60,
                tv_nsec: 0,
            },
            it_value: Timespec {
                tv_sec: i64::try_from(next).unwrap_or(i64::MAX),
                tv_nsec: 0,
            },
        };
        timerfd_settime(
            &self.timer,
            TimerfdTimerFlags::ABSTIME | TimerfdTimerFlags::CANCEL_ON_SET,
            &spec,
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arms_the_timer() {
        let minutes = Minutes::new().expect("timer");
        // Not yet due (unless a minute starts right now): nothing to take.
        minutes.take().expect("take");
    }
}

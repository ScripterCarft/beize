//! The date and time the greeter shows, as macOS' login window: "Wed 16
//! Dec" above "09:41" (the owner, 17.12.: days short), 24 hours, in English until Beize has
//! languages (as the shell's clock, ADR 0017).

use std::cell::Cell;
use std::ffi::CStr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DATE: &CStr = c"%a %-d %b";
const TIME: &CStr = c"%H:%M";

unsafe extern "C" {
    /// glibc: reads the zone again if /etc/localtime changed.
    fn tzset();
}

thread_local! {
    /// The minute last asked for: `minute_changed` says when it moved on.
    static SHOWN: Cell<u64> = const { Cell::new(0) };
}

fn seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The date and the time now; None if the C library cannot say.
pub fn now() -> Option<(String, String)> {
    let seconds = seconds();
    SHOWN.set(seconds / 60);
    let t = libc::time_t::try_from(seconds).ok()?;
    // SAFETY: tm is plain data that localtime_r fills; tzset only reads
    // the environment and /etc/localtime.
    let tm = unsafe {
        tzset();
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return None;
        }
        tm
    };
    Some((format(&tm, DATE)?, format(&tm, TIME)?))
}

fn format(tm: &libc::tm, format: &CStr) -> Option<String> {
    let mut text = [0u8; 64];
    // SAFETY: strftime writes at most text's length and reads only tm and
    // the format.
    let n = unsafe { libc::strftime(text.as_mut_ptr().cast(), text.len(), format.as_ptr(), tm) };
    (n > 0).then(|| String::from_utf8_lossy(&text[..n]).into_owned())
}

/// How long until the next minute starts (at most a minute: a clock set
/// meanwhile is caught then).
pub fn until_next_minute() -> Duration {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let into = now.as_millis() % 60_000;
    Duration::from_millis(u64::try_from(60_000 - into).unwrap_or(60_000) + 5)
}

/// Whether the minute moved on since `now` was last asked.
pub fn minute_changed() -> bool {
    SHOWN.get() != seconds() / 60
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_as_the_login_window() {
        // SAFETY: plain data, all zero is valid.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        tm.tm_year = 126;
        tm.tm_mon = 11;
        tm.tm_mday = 16;
        tm.tm_wday = 3;
        tm.tm_hour = 9;
        tm.tm_min = 41;
        assert_eq!(format(&tm, DATE).as_deref(), Some("Wed 16 Dec"));
        assert_eq!(format(&tm, TIME).as_deref(), Some("09:41"));
        assert!(until_next_minute() <= Duration::from_millis(60_005));
    }
}

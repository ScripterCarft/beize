//! The menu bar's clock: the local date and time (its timer:
//! `beize_ui::Minutes`).

use std::ffi::CStr;
use std::time::{SystemTime, UNIX_EPOCH};

/// Weekday, day, month and the time, as macOS' menu bar shows them: "Mon
/// 9 Jun 07:36", 24 hours. The C library names the day and month in the
/// shell's locale, C.UTF-8 – English – until Beize has languages (ADR
/// 0017, the owner: English for now, 25.10.); their order per language
/// (German "Mo. 9. Juni") comes with them.
const FORMAT: &CStr = c"%a %-d %b %H:%M";

unsafe extern "C" {
    /// glibc: reads the zone again if /etc/localtime changed. localtime_r
    /// alone keeps the zone it read first.
    fn tzset();
}

/// Now, in seconds after 1970.
pub fn seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs())
}

/// The local date and time now; None if the C library cannot say.
pub fn now() -> Option<String> {
    at(seconds(), FORMAT)
}

/// The local time `seconds` after 1970, as strftime's `format`.
pub fn at(seconds: u64, format: &CStr) -> Option<String> {
    formatted(&local(seconds)?, format)
}

/// Which local day it is `seconds` after 1970, counted from then.
pub fn day(seconds: u64) -> Option<i64> {
    let ahead = local(seconds)?.tm_gmtoff;
    Some((i64::try_from(seconds).ok()? + ahead).div_euclid(86_400))
}

fn local(seconds: u64) -> Option<libc::tm> {
    let t = libc::time_t::try_from(seconds).ok()?;
    // SAFETY: tm is plain data that localtime_r fills; tzset only reads
    // the environment and /etc/localtime (again, if timedated changed it).
    unsafe {
        tzset();
        let mut tm: libc::tm = std::mem::zeroed();
        (!libc::localtime_r(&t, &mut tm).is_null()).then_some(tm)
    }
}

fn formatted(tm: &libc::tm, format: &CStr) -> Option<String> {
    let mut text = [0u8; 64];
    // SAFETY: strftime writes at most text's length, its end included, and
    // reads only tm and the format.
    let n = unsafe { libc::strftime(text.as_mut_ptr().cast(), text.len(), format.as_ptr(), tm) };
    // 0: it did not fit (no date is that long) or came out empty.
    (n > 0).then(|| String::from_utf8_lossy(&text[..n]).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_day_and_the_time_as_macos() {
        // SAFETY: tm is plain data.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        // Tuesday, 9 June 2026, 07:05.
        (tm.tm_year, tm.tm_mon, tm.tm_mday, tm.tm_wday) = (126, 5, 9, 2);
        (tm.tm_hour, tm.tm_min) = (7, 5);
        assert_eq!(formatted(&tm, FORMAT).as_deref(), Some("Tue 9 Jun 07:05"));
    }

    #[test]
    fn knows_the_time() {
        let t = now().expect("local time");
        assert!(t.ends_with(|c: char| c.is_ascii_digit()), "{t}");
    }
}

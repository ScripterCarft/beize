//! When a file last changed, as the list says it: "Today, 09:12",
//! "Yesterday", "12 Dec 2026" – the shell's clock's order (ADR 0017).

use std::ffi::CStr;
use std::time::{SystemTime, UNIX_EPOCH};

fn local(at: SystemTime) -> Option<libc::tm> {
    let seconds = match at.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).ok()?,
        Err(before) => -i64::try_from(before.duration().as_secs()).ok()?,
    };
    // SAFETY: tm is plain data that localtime_r fills from a valid time.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        (!libc::localtime_r(&seconds, &mut tm).is_null()).then_some(tm)
    }
}

fn format(tm: &libc::tm, format: &CStr) -> String {
    let mut text = [0u8; 64];
    // SAFETY: strftime writes at most text's length and reads only tm and the
    // format.
    let n = unsafe { libc::strftime(text.as_mut_ptr().cast(), text.len(), format.as_ptr(), tm) };
    String::from_utf8_lossy(&text[..n]).into_owned()
}

/// The day of `tm`, counted; a year's last and the next one's first follow
/// each other.
fn day(tm: &libc::tm) -> i64 {
    let year = i64::from(tm.tm_year) + 1899;
    year * 365 + year / 4 - year / 100 + year / 400 + i64::from(tm.tm_yday)
}

pub fn shown(at: SystemTime, now: SystemTime) -> String {
    let (Some(at), Some(now)) = (local(at), local(now)) else {
        return "–".to_owned();
    };
    match day(&now) - day(&at) {
        0 => format!("Today, {}", format(&at, c"%H:%M")),
        1 => "Yesterday".to_owned(),
        _ => format(&at, c"%-d %b %Y"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn today_yesterday_and_the_date() {
        // Noon UTC on 1 January 2027: the same day everywhere but at the
        // date line, where a test does not run.
        let now = UNIX_EPOCH + Duration::from_secs(1_798_804_800);
        let days = |n: u64| now - Duration::from_secs(n * 86400);
        assert!(shown(days(0), now).starts_with("Today, "));
        assert_eq!(shown(days(1), now), "Yesterday");
        assert_eq!(shown(days(2), now), "30 Dec 2026");
        // A clock that was wrong: a file of tomorrow has its date.
        assert_eq!(shown(now + Duration::from_secs(86400), now), "2 Jan 2027");
    }
}

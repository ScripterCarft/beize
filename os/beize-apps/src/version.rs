//! Which of two versions is newer, by the rule of the packages they come
//! from: Debian's (deb-version(7)). Numbers count as numbers, `~` sorts
//! before the end (`1.0~rc1` is before `1.0`), letters before other signs.

use std::cmp::Ordering;

/// What a version may look like: it names a directory too.
pub fn valid(version: &str) -> bool {
    (1..=64).contains(&version.len())
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-' | b'~' | b':'))
        && version.bytes().any(|b| b.is_ascii_digit())
        && !version.starts_with(['.', '-'])
}

pub fn newer(a: &str, than: &str) -> bool {
    compare(a, than) == Ordering::Greater
}

pub fn compare(a: &str, b: &str) -> Ordering {
    let (epoch_a, a) = epoch(a);
    let (epoch_b, b) = epoch(b);
    let (upstream_a, revision_a) = a.rsplit_once('-').unwrap_or((a, ""));
    let (upstream_b, revision_b) = b.rsplit_once('-').unwrap_or((b, ""));
    number(epoch_a, epoch_b)
        .then_with(|| part(upstream_a, upstream_b))
        .then_with(|| part(revision_a, revision_b))
}

fn epoch(version: &str) -> (&str, &str) {
    version.split_once(':').unwrap_or(("0", version))
}

/// Two numbers of any length.
fn number(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// Signs and numbers in turn, as dpkg's `verrevcmp`.
fn part(mut a: &str, mut b: &str) -> Ordering {
    while !a.is_empty() || !b.is_empty() {
        let (sign_a, rest_a) = split(a, |c| !c.is_ascii_digit());
        let (sign_b, rest_b) = split(b, |c| !c.is_ascii_digit());
        for i in 0..sign_a.len().max(sign_b.len()) {
            let weight = |s: &str| s.as_bytes().get(i).map_or(0, |&c| order(c));
            let ordering = weight(sign_a).cmp(&weight(sign_b));
            if ordering != Ordering::Equal {
                return ordering;
            }
        }
        let (number_a, rest_a) = split(rest_a, |c| c.is_ascii_digit());
        let (number_b, rest_b) = split(rest_b, |c| c.is_ascii_digit());
        let ordering = number(number_a, number_b);
        if ordering != Ordering::Equal {
            return ordering;
        }
        (a, b) = (rest_a, rest_b);
    }
    Ordering::Equal
}

fn split(text: &str, belongs: impl Fn(char) -> bool) -> (&str, &str) {
    text.split_at(text.find(|c| !belongs(c)).unwrap_or(text.len()))
}

/// The end (0) lies after `~` and before everything else.
fn order(c: u8) -> i32 {
    match c {
        b'~' => -1,
        c if c.is_ascii_alphabetic() => i32::from(c),
        c => i32::from(c) + 256,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_sort_as_dpkg_sorts_them() {
        // Each older than the next (dpkg --compare-versions).
        let sorted = [
            "0.9",
            "1.0~beta1",
            "1.0~rc1",
            "1.0",
            "1.0-1",
            "1.0-2",
            "1.0a",
            "1.0+1",
            "1.0.1",
            "1.9",
            "1.10",
            "1.101.68",
            "1.102.0",
            "1:0.1",
        ];
        for (i, a) in sorted.iter().enumerate() {
            for (j, b) in sorted.iter().enumerate() {
                assert_eq!(compare(a, b), i.cmp(&j), "{a} and {b}");
            }
        }
        assert_eq!(compare("1.01", "1.1"), Ordering::Equal);
        assert_eq!(compare("0:1.1", "1.1"), Ordering::Equal);
        assert!(!newer("1.1", "1.1"));
    }

    #[test]
    fn a_version_can_name_a_directory() {
        for good in ["1.101.68", "8.12.50-1", "1:2.0~rc1+b2", "2026a"] {
            assert!(valid(good), "{good}");
        }
        for bad in ["", ".", "..", "../1", "a", "1/2", "1 2", "-1", "1\n"] {
            assert!(!valid(bad), "{bad:?}");
        }
    }
}

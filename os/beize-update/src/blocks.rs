//! The block list beside each file of a release (`<name>.blocks`, written by
//! bz's `release.rs`): the file's size and, for every 4 KiB block, the first
//! 8 bytes of its SHA-256. With it the updater takes from the running version
//! what that has already and has only the rest fetched (ADR 0020).
//!
//! It is not signed and nothing trusts it: a wrong one yields a wrong file,
//! which the signed list's sum refuses.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::unix::fs::FileExt;

use sha2::{Digest, Sha256};

pub const SUFFIX: &str = ".blocks";
const MAGIC: &[u8; 8] = b"BZBLOCK1";
const BLOCK: usize = 4096;
/// Gaps up to this between two missing ranges are fetched along: a request
/// costs more than 64 KiB.
const GAP: u64 = 16;
/// As many ranges as one request carries.
pub const MAX_RANGES: usize = 256;

/// The largest list for a file of at most `size` bytes.
pub fn max_size(size: u64) -> u64 {
    16 + size.div_ceil(BLOCK as u64) * 8
}

/// Part of a file: where it starts and how long it is, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: u64,
    pub len: u64,
}

/// A block list.
pub struct Blocks {
    pub size: u64,
    sums: Vec<u64>,
}

fn sum(block: &[u8]) -> u64 {
    let digest = Sha256::digest(block);
    let mut first = [0; 8];
    first.copy_from_slice(&digest[..8]);
    u64::from_le_bytes(first)
}

impl Blocks {
    /// Reads the list of a file of at most `max` bytes.
    pub fn parse(bytes: &[u8], max: u64) -> Result<Blocks, String> {
        let number = |at: usize| -> Option<u64> {
            Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
        };
        if bytes.get(..8) != Some(MAGIC) {
            return Err("not a block list".into());
        }
        let size = number(8).ok_or("a block list without a size")?;
        if size == 0 || size > max {
            return Err(format!("a block list of a file of {size} bytes"));
        }
        if bytes.len() as u64 != max_size(size) {
            return Err(format!(
                "a block list of {} bytes for a file of {size}",
                bytes.len()
            ));
        }
        let sums = (2..bytes.len() / 8).filter_map(|i| number(i * 8)).collect();
        Ok(Blocks { size, sums })
    }
}

/// How a file is put together: from the running version's, and fetched.
pub struct Plan {
    pub size: u64,
    /// Per block, where the old file has it; unused within `ranges`.
    old: Vec<Option<u64>>,
    /// What has to be fetched, in order.
    pub ranges: Vec<Range>,
}

impl Plan {
    /// Looks for the blocks of `new` in `old`, at every multiple of `step`:
    /// 4096 where both are made of blocks (`/usr`), 512 for the sections of
    /// a UKI, which move with what grew before them.
    pub fn new(new: &Blocks, mut old: impl Read, step: usize) -> io::Result<Plan> {
        let mut wanted: HashMap<u64, Option<u64>> =
            new.sums.iter().map(|&sum| (sum, None)).collect();
        // Whole steps of the old file, a block's length kept from one read
        // to the next.
        const READ: usize = 1 << 20;
        let mut window = vec![0; READ + BLOCK];
        let (mut held, mut base) = (0, 0u64);
        loop {
            let read = old.read(&mut window[held..])?;
            if read == 0 {
                break;
            }
            held += read;
            let mut at = 0;
            while at + BLOCK <= held {
                if let Some(place) = wanted.get_mut(&sum(&window[at..at + BLOCK])) {
                    place.get_or_insert(base + at as u64);
                }
                at += step;
            }
            // `at` is the first place not looked at, at most `held`.
            let at = at.min(held);
            window.copy_within(at..held, 0);
            held -= at;
            base += at as u64;
        }
        // The last block may be short: only whole ones were looked for.
        let old: Vec<_> = new
            .sums
            .iter()
            .enumerate()
            .map(|(i, sum)| {
                let whole = (i as u64 + 1) * BLOCK as u64 <= new.size;
                wanted.get(sum).copied().flatten().filter(|_| whole)
            })
            .collect();
        let ranges = missing(&old, new.size);
        Ok(Plan {
            size: new.size,
            old,
            ranges,
        })
    }

    /// All of it fetched.
    pub fn whole(new: &Blocks) -> Plan {
        Plan {
            size: new.size,
            old: vec![None; new.sums.len()],
            ranges: vec![Range {
                start: 0,
                len: new.size,
            }],
        }
    }

    /// Writes the file: the ranges from `fetched`, which holds them one after
    /// the other, the rest from `old`.
    pub fn write(
        &self,
        old: Option<&impl FileExt>,
        mut fetched: impl Read,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let mut buffer = vec![0; 1 << 20];
        let mut at = 0;
        for range in &self.ranges {
            self.copy_old(old, at, range.start, &mut buffer, out)?;
            let mut left = range.len;
            while left > 0 {
                let part = &mut buffer[..left.min(1 << 20) as usize];
                fetched.read_exact(part)?;
                out.write_all(part)?;
                left -= part.len() as u64;
            }
            at = range.start + range.len;
        }
        self.copy_old(old, at, self.size, &mut buffer, out)
    }

    /// The blocks from `from` up to `to`, as many at once as lie together.
    fn copy_old(
        &self,
        old: Option<&impl FileExt>,
        from: u64,
        to: u64,
        buffer: &mut [u8],
        out: &mut impl Write,
    ) -> io::Result<()> {
        let block = BLOCK as u64;
        let place = |at: u64| self.old.get((at / block) as usize).copied().flatten();
        let mut at = from;
        while at < to {
            let missing = || io::Error::other("a block neither here nor fetched");
            let start = place(at).ok_or_else(missing)?;
            let mut len = block;
            while at + len < to && len < buffer.len() as u64 && place(at + len) == Some(start + len)
            {
                len += block;
            }
            let part = &mut buffer[..len as usize];
            old.ok_or_else(missing)?.read_exact_at(part, start)?;
            out.write_all(part)?;
            at += len;
        }
        Ok(())
    }
}

/// The ranges of blocks not in the old file, near ones joined, no more than
/// one request carries.
fn missing(old: &[Option<u64>], size: u64) -> Vec<Range> {
    // First and last block, both included.
    let mut runs: Vec<(u64, u64)> = Vec::new();
    for (i, _) in old.iter().enumerate().filter(|(_, place)| place.is_none()) {
        let i = i as u64;
        match runs.last_mut() {
            Some((_, last)) if i - *last <= GAP + 1 => *last = i,
            _ => runs.push((i, i)),
        }
    }
    let mut gap = GAP;
    while runs.len() > MAX_RANGES {
        gap *= 2;
        let mut joined: Vec<(u64, u64)> = Vec::new();
        for (first, last) in runs {
            match joined.last_mut() {
                Some((_, end)) if first - *end <= gap + 1 => *end = last,
                _ => joined.push((first, last)),
            }
        }
        runs = joined;
    }
    let block = BLOCK as u64;
    runs.into_iter()
        .map(|(first, last)| Range {
            start: first * block,
            len: ((last + 1) * block).min(size) - first * block,
        })
        .collect()
}

/// Ranges as a request carries them: `<start>+<length>`, separated by commas.
pub fn to_text(ranges: &[Range]) -> String {
    let parts: Vec<_> = ranges
        .iter()
        .map(|r| format!("{}+{}", r.start, r.len))
        .collect();
    parts.join(",")
}

/// Reads [`to_text`]'s: in order, none empty, none over another, none beyond
/// `max`.
pub fn from_text(text: &str, max: u64) -> Result<Vec<Range>, String> {
    let odd = || format!("not ranges of a file: {text:.80?}");
    let mut end = 0;
    let mut ranges = Vec::new();
    if text.is_empty() {
        return Ok(ranges);
    }
    for part in text.split(',') {
        let (start, len) = part.split_once('+').ok_or_else(odd)?;
        let number = |s: &str| -> Option<u64> {
            s.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| s.parse().ok())?
        };
        let (start, len) = (number(start).ok_or_else(odd)?, number(len).ok_or_else(odd)?);
        let after = start.checked_add(len).ok_or_else(odd)?;
        if len == 0 || start < end || after > max || ranges.len() == MAX_RANGES {
            return Err(odd());
        }
        end = after;
        ranges.push(Range { start, len });
    }
    Ok(ranges)
}

/// The file in the fetcher's cache that holds `ranges` of `name`. Its name
/// says which ranges, so that one cut short goes on only with the same.
pub fn part_name(name: &str, ranges: &[Range]) -> String {
    format!("{name}.{:016x}.part", sum(to_text(ranges).as_bytes()))
}

/// A block list as fetched, and the ranges of a request. For the fuzzers
/// (fuzz/) and their regression test; panics only on a bug.
#[doc(hidden)]
pub fn fuzz_blocks(bytes: &[u8]) {
    const MAX: u64 = 1 << 20;
    if let Ok(blocks) = Blocks::parse(bytes, MAX) {
        let old = bytes.repeat(2);
        let Ok(plan) = Plan::new(&blocks, &old[..], 512) else {
            return;
        };
        let text = to_text(&plan.ranges);
        assert_eq!(from_text(&text, MAX).as_ref(), Ok(&plan.ranges));
        let mut out = Vec::new();
        let written = plan.write(Some(&Bytes(&old)), io::repeat(0), &mut out);
        assert!(written.is_ok() && out.len() as u64 == blocks.size);
    }
    if let Ok(ranges) = std::str::from_utf8(bytes).map_or(Err(String::new()), |t| from_text(t, MAX))
    {
        assert!(ranges.iter().map(|r| r.len).sum::<u64>() <= MAX);
    }
}

/// Bytes read as a file, for the fuzzers and the tests.
struct Bytes<'a>(&'a [u8]);

impl FileExt for Bytes<'_> {
    fn read_at(&self, buffer: &mut [u8], at: u64) -> io::Result<usize> {
        let from = self.0.get(at as usize..).unwrap_or_default();
        let len = from.len().min(buffer.len());
        buffer[..len].copy_from_slice(&from[..len]);
        Ok(len)
    }

    fn write_at(&self, _: &[u8], _: u64) -> io::Result<usize> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As bz's `release.rs` writes it; its test has the same bytes.
    #[test]
    fn reads_what_a_release_has() {
        let hex: String = list(&[&[0; BLOCK][..], b"x"].concat())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(
            hex,
            "425a424c4f434b310110000000000000ad7facb2586fc6e92d711642b726b044"
        );
    }

    fn list(file: &[u8]) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend((file.len() as u64).to_le_bytes());
        for block in file.chunks(BLOCK) {
            out.extend(&Sha256::digest(block)[..8]);
        }
        out
    }

    /// Bytes that differ from block to block.
    fn noise(len: usize, seed: u64) -> Vec<u8> {
        let mut x = seed;
        std::iter::repeat_with(|| {
            x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (x >> 33) as u8
        })
        .take(len)
        .collect()
    }

    /// Puts `new` together from `old`; how much of it was fetched.
    fn put_together(old: &[u8], new: &[u8], step: usize) -> u64 {
        let blocks = Blocks::parse(&list(new), 1 << 30).expect("a list");
        // Read in odd pieces, as a pipe or a device may.
        struct Slowly<'a>(&'a [u8]);
        impl Read for Slowly<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let len = self.0.len().min(buffer.len()).min(70_001);
                buffer[..len].copy_from_slice(&self.0[..len]);
                self.0 = &self.0[len..];
                Ok(len)
            }
        }
        let plan = Plan::new(&blocks, Slowly(old), step).expect("a plan");
        assert!(plan.ranges.len() <= MAX_RANGES);
        let fetched: Vec<u8> = plan
            .ranges
            .iter()
            .flat_map(|r| &new[r.start as usize..(r.start + r.len) as usize])
            .copied()
            .collect();
        let mut out = Vec::new();
        plan.write(Some(&Bytes(old)), &fetched[..], &mut out)
            .expect("written");
        assert!(out == new, "put together wrongly");
        fetched.len() as u64
    }

    /// The fuzzers' inputs (fuzz/corpus, fuzz/regressions) without a fuzzer.
    #[test]
    fn fuzz_inputs_still_pass() {
        let fuzz = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz");
        let mut inputs = 0;
        for dir in ["corpus/update_blocks", "regressions/update_blocks"] {
            for entry in std::fs::read_dir(fuzz.join(dir)).into_iter().flatten() {
                fuzz_blocks(&std::fs::read(entry.unwrap().path()).unwrap());
                inputs += 1;
            }
        }
        assert!(inputs > 0);
    }

    #[test]
    fn only_what_changed_is_fetched() {
        let old = noise(5_000_000, 1);
        assert_eq!(put_together(&old, &old, BLOCK), 5_000_000 % 4096);
        let mut new = old.clone();
        new[2_000_000] ^= 1;
        assert_eq!(put_together(&old, &new, BLOCK), 4096 + 5_000_000 % 4096);
        // Two near ones are one request.
        new[2_050_000] ^= 1;
        assert_eq!(
            put_together(&old, &new, BLOCK),
            13 * 4096 + 5_000_000 % 4096
        );
        // Nothing the same: all of it.
        assert_eq!(put_together(&noise(9000, 2), &new, BLOCK), 5_000_000);
        assert_eq!(put_together(&[], &new, BLOCK), 5_000_000);
    }

    #[test]
    fn what_moved_by_a_sector_is_found_with_small_steps() {
        let old = noise(3 << 20, 3);
        let new = [noise(1536, 4), old.clone()].concat();
        assert_eq!(put_together(&old, &new, BLOCK), new.len() as u64);
        // The first block, and the short last one.
        assert_eq!(put_together(&old, &new, 512), 4096 + 1536);
    }

    #[test]
    fn many_small_changes_stay_one_request() {
        let old = noise(40 << 20, 5);
        let mut new = old.clone();
        // In the first half more places than a request may name.
        for block in (0..new.len() / BLOCK / 2).step_by(18) {
            new[block * BLOCK] ^= 1;
        }
        let blocks = Blocks::parse(&list(&new), 1 << 30).unwrap();
        let path = std::env::temp_dir().join(format!("beize-many-{}", std::process::id()));
        std::fs::write(&path, &old).unwrap();
        let plan = Plan::new(&blocks, &std::fs::File::open(&path).unwrap(), BLOCK).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(plan.ranges.len() <= MAX_RANGES);
        assert!(put_together(&old, &new, BLOCK) <= new.len() as u64 / 2);
    }

    #[test]
    fn refuses_a_list_that_is_none() {
        let good = list(&noise(10_000, 6));
        assert!(Blocks::parse(&good, 10_000).is_ok());
        assert!(Blocks::parse(&good, 9_999).is_err());
        assert!(Blocks::parse(&good[..good.len() - 1], 10_000).is_err());
        assert!(Blocks::parse(&[&good[..], &[0; 8]].concat(), 10_000).is_err());
        assert!(Blocks::parse(&good[8..], 10_000).is_err());
        assert!(Blocks::parse(&list(&[]), 10_000).is_err());
        assert!(Blocks::parse(b"", 10_000).is_err());
    }

    #[test]
    fn ranges_are_read_strictly() {
        let range = |start, len| Range { start, len };
        assert_eq!(from_text("0+5,7+3", 10), Ok(vec![range(0, 5), range(7, 3)]));
        assert_eq!(from_text("", 10), Ok(vec![]));
        for bad in [
            "0+0",
            "0+11",
            "5+1,4+1",
            "0+5,4+1",
            "0+5,",
            "+5",
            "5",
            "-1+5",
            "0++5",
            "18446744073709551615+1",
            " 0+5",
        ] {
            assert!(from_text(bad, 10).is_err(), "{bad}");
        }
        assert_ne!(
            part_name("a", &[range(0, 5)]),
            part_name("a", &[range(0, 6)])
        );
    }
}

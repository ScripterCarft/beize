//! Brings a release into the updater's own directory: from the running
//! version what that has already, the rest through the fetcher (ADR 0020).

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

use beize_update::blocks::{self, Blocks, Plan};
use beize_update::list::{Entry, Kind, MAX_LIST, MAX_SIGNATURE};
use beize_update::{
    CACHE, FETCH_INTERFACE, FETCH_SOCKET, LIST, Refused, SIGNATURE, VERIFIED, call, check_list,
    crypto, error, read_limited, running_version,
};
use beize_varlink::json;
use sha2::{Digest, Sha256};

use crate::versions::{UKI_DIR, uki_name};

/// The running version's `/usr`, checked by dm-verity.
const USR: &str = "/dev/mapper/usr";

/// How far a release is: its version and the percent of what it fetches.
pub type Tell<'a> = &'a mut dyn FnMut(&str, Option<u8>);

/// Puts the source's release together in [`VERIFIED`] if it is newer than
/// `than`; its version.
pub fn release(source: &str, than: &str, tell: Tell) -> Result<String, Refused> {
    let brought = bring(source, than, tell);
    // What came stays only if the network or the server went away: the next
    // check goes on with it. The cache is the fetcher's, it empties it; if it
    // cannot, that changes nothing for the release.
    if !matches!(
        brought,
        Err(Refused(error::UNREACHABLE | error::SERVER_FAULT, _))
    ) && let Err(Refused(_, e)) = call(FETCH_SOCKET, FETCH_INTERFACE, "Clear", "", |_| ())
    {
        eprintln!("the fetcher's cache: {e}");
    }
    brought
}

fn bring(source: &str, than: &str, tell: Tell) -> Result<String, Refused> {
    let source = json::string(source);
    let params = format!("\"source\":{source},\"than\":{}", json::string(than));
    call(FETCH_SOCKET, FETCH_INTERFACE, "List", &params, |_| ())?;
    let verified = Path::new(VERIFIED);
    if verified.exists() {
        fs::remove_dir_all(verified).map_err(|e| Refused::failed(format!("{VERIFIED}: {e}")))?;
    }
    fs::DirBuilder::new()
        .mode(0o700)
        .create(verified)
        .map_err(|e| Refused::failed(format!("{VERIFIED}: {e}")))?;
    let small = |name: &str, max: u64| -> Result<Vec<u8>, Refused> {
        let data =
            read_limited(cached(name)?, max, name).map_err(|e| Refused(error::UNTRUSTED, e))?;
        fs::write(verified.join(name), &data)
            .map_err(|e| Refused::failed(format!("{name}: {e}")))?;
        Ok(data)
    };
    let list = small(LIST, MAX_LIST)?;
    let signature = small(SIGNATURE, MAX_SIGNATURE)?;
    let release = check_list(&list, &signature, than)?;

    let files: Vec<Part> = release.entries.iter().map(Part::plan).collect();
    let all: u64 = files.iter().map(Part::fetches).sum();
    let mut before = 0;
    for file in &files {
        file.put_together(&source, &mut |bytes| {
            let percent = ((before + bytes) * 100).checked_div(all);
            tell(&release.version, percent.map(|p| p.min(100) as u8));
        })?;
        before += file.fetches();
    }
    eprintln!(
        "{}: fetched {} of {} KiB",
        release.version,
        all / 1024,
        files
            .iter()
            .filter_map(|f| f.plan.as_ref())
            .map(|p| p.size)
            .sum::<u64>()
            / 1024
    );
    Ok(release.version)
}

/// Opens a file of the fetcher's cache: only a file, whatever that service
/// put there.
fn cached(name: &str) -> Result<File, Refused> {
    const O_NOFOLLOW: i32 = 0o400_000;
    const O_NONBLOCK: i32 = 0o4000;
    let failed = |e| Refused::failed(format!("{name}: {e}"));
    let file = File::options()
        .read(true)
        .custom_flags(O_NOFOLLOW | O_NONBLOCK)
        .open(Path::new(CACHE).join(name))
        .map_err(failed)?;
    if !file.metadata().map_err(failed)?.is_file() {
        return Err(Refused::failed(format!("{name} is not a file")));
    }
    Ok(file)
}

/// A file of the release and how it is put together.
struct Part<'a> {
    entry: &'a Entry,
    old: Option<File>,
    /// None without a block list: all of it, of a length not known.
    plan: Option<Plan>,
}

impl Part<'_> {
    fn plan(entry: &Entry) -> Part<'_> {
        let max = entry.kind.max_size();
        let name = format!("{}{}", entry.name, blocks::SUFFIX);
        let blocks = cached(&name)
            .and_then(|file| {
                read_limited(file, blocks::max_size(max), &name).map_err(Refused::failed)
            })
            .and_then(|list| Blocks::parse(&list, max).map_err(Refused::failed));
        let blocks = match blocks {
            Ok(blocks) => blocks,
            Err(Refused(_, reason)) => {
                eprintln!("{}: all of it, {reason}", entry.name);
                return Part {
                    entry,
                    old: None,
                    plan: None,
                };
            }
        };
        let old = old(entry.kind);
        let plan = old.as_ref().and_then(|(file, step)| {
            Plan::new(&blocks, file, *step)
                .inspect_err(|e| eprintln!("reading the running version: {e}"))
                .ok()
        });
        Part {
            entry,
            old: old.map(|(file, _)| file),
            plan: Some(plan.unwrap_or_else(|| Plan::whole(&blocks))),
        }
    }

    /// How many bytes come through the network, as far as that is known.
    fn fetches(&self) -> u64 {
        let ranges = self.plan.as_ref().map_or(&[][..], |plan| &plan.ranges);
        ranges.iter().map(|r| r.len).sum()
    }

    fn put_together(&self, source: &str, tell: &mut dyn FnMut(u64)) -> Result<(), Refused> {
        if let Some(plan) = &self.plan {
            let ranges = &plan.ranges;
            let done = if ranges.is_empty() {
                self.write(|out| plan.write(self.old.as_ref(), io::empty(), out))
            } else {
                self.get(source, blocks::to_text(ranges), false, tell)
                    .and_then(|()| cached(&blocks::part_name(&self.entry.name, ranges)))
                    .and_then(|part| self.write(|out| plan.write(self.old.as_ref(), part, out)))
            };
            match done {
                // The block list was wrong, or what came was, or the server
                // knows no ranges: all of it, once.
                Err(Refused(error::UNTRUSTED | error::NO_RANGES, reason)) => {
                    eprintln!("all of {}: {reason}", self.entry.name);
                }
                done => return done,
            }
        }
        // What came of it before a download was cut short stays, once.
        let part = blocks::part_name(&self.entry.name, &[]);
        let there = cached(&part).is_ok();
        let whole = |fresh: bool, tell: &mut dyn FnMut(u64)| {
            self.get(source, String::new(), fresh, tell)?;
            let mut part = cached(&part)?;
            self.write(|out| io::copy(&mut part, out).map(drop))
        };
        match whole(false, tell) {
            Err(Refused(error::UNTRUSTED, _)) if there => whole(true, tell),
            done => done,
        }
    }

    fn get(
        &self,
        source: &str,
        ranges: String,
        fresh: bool,
        tell: &mut dyn FnMut(u64),
    ) -> Result<(), Refused> {
        let params = format!(
            "\"source\":{source},\"name\":{},\"ranges\":{},\"fresh\":{fresh}",
            json::string(&self.entry.name),
            json::string(&ranges),
        );
        call(FETCH_SOCKET, FETCH_INTERFACE, "Get", &params, |told| {
            tell(told.unsigned("bytes").unwrap_or(0));
        })
        .map(drop)
    }

    /// Writes the file into [`VERIFIED`]; it must have the sum the signed
    /// list says.
    fn write(&self, content: impl FnOnce(&mut Hashed) -> io::Result<()>) -> Result<(), Refused> {
        let name = &self.entry.name;
        let failed = |e: io::Error| Refused::failed(format!("{name}: {e}"));
        let mut out = Hashed {
            file: File::create(Path::new(VERIFIED).join(name)).map_err(failed)?,
            digest: Sha256::new(),
            left: self.entry.kind.max_size(),
        };
        let wrong = |e: io::Error| match e.kind() {
            // Less came than the plan needs, or more than fits.
            io::ErrorKind::UnexpectedEof | io::ErrorKind::FileTooLarge => {
                Refused(error::UNTRUSTED, format!("{name}: {e}"))
            }
            _ => failed(e),
        };
        content(&mut out).map_err(wrong)?;
        if crypto::hex(out.digest) == self.entry.sha256 {
            return Ok(());
        }
        Err(Refused(
            error::UNTRUSTED,
            format!("{name} does not match the list"),
        ))
    }
}

/// The running version's file of this kind, and in which steps its blocks may
/// lie elsewhere: `/usr` is made of blocks, a UKI of sections.
fn old(kind: Kind) -> Option<(File, usize)> {
    let (path, step) = match kind {
        Kind::Usr => (USR.to_owned(), 4096),
        Kind::Uki => {
            let version = running_version().ok()?;
            (format!("{UKI_DIR}/{}", uki_name(&version)), 512)
        }
        // New in every version: a hash of what changed in every block above.
        Kind::UsrVerity => return None,
    };
    let file = File::open(&path).inspect_err(|e| eprintln!("{path}: {e}"));
    Some((file.ok()?, step))
}

/// A file that hashes what is written to it.
struct Hashed {
    file: File,
    digest: Sha256,
    left: u64,
}

impl Write for Hashed {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() as u64 > self.left {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let written = self.file.write(data)?;
        self.left -= written as u64;
        self.digest.update(&data[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

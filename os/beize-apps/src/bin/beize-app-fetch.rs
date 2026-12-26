//! `beize-app-fetch` – fetches from an app's vendor, for beize-appsd (ADR
//! 0039 §1). One process per request (beize-app-fetch.socket, Accept=yes),
//! as a user without rights (DynamicUser): it reaches the network and writes
//! its cache, nothing else. It asks only the places the recipes name, and
//! checks nothing: what it brings nobody trusts before `beize-app-unpack` did.
//!
//! - `List` id: the vendor's signed list, and the list of packages.
//! - `Get` id, path, sha256, bytes: that file, named by its checksum. What is
//!   there of it stays: a download cut short goes on. It tells its progress.
//! - `Clear` id: what is there of the app goes.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use beize_apps::recipe::{self, Recipe};
use beize_apps::{
    FETCH_INTERFACE, FETCHED, MAX_LIST, MAX_PACKAGE, Refused, apt, valid_path, valid_sha256,
};
use beize_service::http::{Client, Miss};
use beize_service::{Caller, serve};
use beize_varlink::json::Object;

/// How much arrives between two tellings of the progress.
const STEP: u64 = 1024 * 1024;

fn main() -> ExitCode {
    serve(FETCH_INTERFACE, |method, params, caller| {
        let app = recipe::read(params.str("id").unwrap_or(""))?;
        let dir = Path::new(FETCHED).join(&app.id);
        match method {
            "List" => list(&app, &dir),
            "Get" => get(&app, &dir, params, caller),
            "Clear" => clear(&dir),
            _ => Err(Refused::failed(format!("no method {method:?}"))),
        }
        .map(|()| String::new())
    })
}

fn failed(path: &Path, e: std::io::Error) -> Refused {
    Refused::failed(format!("{}: {e}", path.display()))
}

fn list(app: &Recipe, dir: &Path) -> Result<(), Refused> {
    fs::create_dir_all(dir).map_err(|e| failed(dir, e))?;
    let mut client = Client::new(c"beize-app")?;
    for (name, path) in [
        ("release", apt::release(&app.apt)),
        ("packages", apt::packages(&app.apt)),
    ] {
        let mut text = Vec::new();
        client
            .get(&at(app, &path), 0, None, MAX_LIST, &mut text)
            .map_err(|miss| refused(&path, miss))?;
        let file = dir.join(name);
        fs::write(&file, text).map_err(|e| failed(&file, e))?;
    }
    Ok(())
}

fn at(app: &Recipe, path: &str) -> String {
    format!("{}/{path}", app.apt.url.trim_end_matches('/'))
}

fn refused(path: &str, miss: Miss) -> Refused {
    match miss {
        Miss::Absent => Refused(
            beize_apps::error::SERVER_FAULT,
            format!("the vendor has no {path}"),
        ),
        Miss::NoRanges => Refused::failed("the server gives whole files only"),
        Miss::Refused(refused) => refused,
    }
}

fn get(app: &Recipe, dir: &Path, params: Object, caller: &Caller) -> Result<(), Refused> {
    let path = params.str("path").filter(|p| valid_path(p));
    let sha256 = params.str("sha256").filter(|s| valid_sha256(s));
    let size = params
        .unsigned("bytes")
        .filter(|b| (1..=MAX_PACKAGE).contains(b));
    let (Some(path), Some(sha256), Some(size)) = (path, sha256, size) else {
        return Err(Refused::failed("no file to fetch"));
    };
    fs::create_dir_all(dir).map_err(|e| failed(dir, e))?;
    let target = dir.join(sha256);
    others_go(dir, &target)?;
    let mut have = fs::metadata(&target).map_or(0, |m| m.len());
    if have > size {
        fs::remove_file(&target).map_err(|e| failed(&target, e))?;
        have = 0;
    }
    if have == size {
        return Ok(());
    }
    let mut client = Client::new(c"beize-app")?;
    let url = at(app, path);
    let mut fetch = |have: u64| -> Result<(), Miss> {
        let mut file = File::options()
            .create(true)
            .append(true)
            .open(&target)
            .map_err(|e| failed(&target, e))?;
        file.set_len(have).map_err(|e| failed(&target, e))?;
        let mut out = Telling {
            file: &mut file,
            have,
            told: have,
            caller,
        };
        client.get(&url, have, None, size - have, &mut out)
    };
    match fetch(have) {
        // From the start, as the server has no other way.
        Err(Miss::NoRanges) if have > 0 => fetch(0),
        done => done,
    }
    .map_err(|miss| refused(path, miss))
}

/// What came of other versions goes, the lists stay.
fn others_go(dir: &Path, target: &Path) -> Result<(), Refused> {
    let entries = fs::read_dir(dir).map_err(|e| failed(dir, e))?;
    let old = entries.flatten().map(|e| e.path()).filter(|path| {
        path != target
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(valid_sha256)
    });
    for path in old.collect::<Vec<PathBuf>>() {
        fs::remove_file(&path).map_err(|e| failed(&path, e))?;
    }
    Ok(())
}

fn clear(dir: &Path) -> Result<(), Refused> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(failed(dir, e)),
        _ => Ok(()),
    }
}

/// The file as it grows, telling how far it is.
struct Telling<'a> {
    file: &'a mut File,
    have: u64,
    told: u64,
    caller: &'a Caller,
}

impl Write for Telling<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let written = self.file.write(data)?;
        self.have += written as u64;
        if self.have - self.told >= STEP {
            self.told = self.have;
            if !self.caller.progress(self.have) {
                return Err(std::io::Error::other("nobody waits for it any more"));
            }
        }
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

//! `beize-app-unpack` – checks what `beize-app-fetch` brought and unpacks it,
//! for beize-appsd (ADR 0039 §2). One process per request
//! (beize-app-unpack.socket, Accept=yes), as a user without rights and
//! without a network: it alone reads OpenPGP, the vendor's lists and
//! archives. Signatures are checked by Sequoia (`sqv`), archives read by
//! libarchive (`bsdtar`).
//!
//! - `Newest` id → version, path, sha256, bytes: the vendor's newest version,
//!   as its signed list says.
//! - `Unpack` id, sha256: that file, once its checksum is right, into
//!   [`UNPACKED`]`/tree`; no script of it runs, only the directory the
//!   recipe names comes out.
//! - `Clear`: what is there goes.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use beize_apps::recipe::{self, Recipe};
use beize_apps::{
    FETCHED_SEEN, MAX_LIST, MAX_PACKAGE, Refused, UNPACK_INTERFACE, UNPACKED, apt, error,
    valid_sha256,
};
use beize_service::{read_limited, serve};
use beize_varlink::json;
use sha2::{Digest, Sha256};

const SQV: &str = "/usr/bin/sqv";
const BSDTAR: &str = "/usr/bin/bsdtar";

fn main() -> ExitCode {
    serve(UNPACK_INTERFACE, |method, params, _| {
        let app = recipe::read(params.str("id").unwrap_or(""))?;
        match method {
            "Newest" => newest(&app),
            "Unpack" => unpack(&app, params.str("sha256").unwrap_or("")).map(|()| String::new()),
            "Clear" => clear().map(|()| String::new()),
            _ => Err(Refused::failed(format!("no method {method:?}"))),
        }
    })
}

fn untrusted(reason: impl Into<String>) -> Refused {
    Refused(error::UNTRUSTED, reason.into())
}

fn fetched(app: &Recipe, name: &str) -> PathBuf {
    Path::new(FETCHED_SEEN).join(&app.id).join(name)
}

fn newest(app: &Recipe) -> Result<String, Refused> {
    let signed = fetched(app, "release");
    let release = Command::new(SQV)
        .arg("--keyring")
        .arg(Recipe::beside(&app.apt.key))
        .args(["--cleartext", "--output", "-", "--verification-output"])
        .arg("/dev/null")
        .arg(&signed)
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| Refused::failed(format!("{SQV}: {e}")))?;
    if !release.status.success() {
        let why = String::from_utf8_lossy(&release.stderr);
        return Err(untrusted(format!(
            "the list is not signed by {}: {}",
            app.vendor,
            why.lines().last().unwrap_or("no reason given").trim()
        )));
    }
    let text = |bytes: Vec<u8>| {
        String::from_utf8(bytes).map_err(|_| untrusted("the vendor's list is not text"))
    };
    let sum = apt::packages_sha256(&text(release.stdout)?, &app.apt).map_err(untrusted)?;
    let packages = fetched(app, "packages");
    let packages = File::open(&packages)
        .map_err(|e| e.to_string())
        .and_then(|file| read_limited(file, MAX_LIST, "the list of packages"))
        .map_err(Refused::failed)?;
    // The one may be newer than the other for as long as the vendor uploads.
    if hex(&Sha256::digest(&packages)) != sum {
        return Err(Refused(
            error::SERVER_FAULT,
            "the vendor's two lists do not belong together; try again later".into(),
        ));
    }
    let newest = apt::newest(&text(packages)?, &app.apt).map_err(untrusted)?;
    Ok(format!(
        "\"version\":{},\"path\":{},\"sha256\":{},\"bytes\":{}",
        json::string(&newest.version),
        json::string(&newest.path),
        json::string(&newest.sha256),
        newest.size
    ))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unpack(app: &Recipe, sha256: &str) -> Result<(), Refused> {
    if !valid_sha256(sha256) {
        return Err(Refused::failed("no file to unpack"));
    }
    clear()?;
    let at = |e: std::io::Error| Refused::failed(format!("unpacking: {e}"));
    // Its own copy: what was checked is what is unpacked, whatever the
    // fetcher's cache does meanwhile.
    let package = Path::new(UNPACKED).join("package");
    let mut from = File::open(fetched(app, sha256)).map_err(at)?;
    let mut to = File::create(&package).map_err(at)?;
    let (mut sum, mut all) = (Sha256::new(), 0u64);
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = from.read(&mut buffer).map_err(at)?;
        if read == 0 {
            break;
        }
        all += read as u64;
        if all > MAX_PACKAGE {
            return Err(untrusted("the package is larger than allowed"));
        }
        sum.update(&buffer[..read]);
        to.write_all(&buffer[..read]).map_err(at)?;
    }
    drop(to);
    if hex(&sum.finalize()) != sha256 {
        return Err(untrusted("the package is not what the vendor's list says"));
    }
    let tree = Path::new(UNPACKED).join("tree");
    fs::create_dir(&tree).map_err(at)?;
    deb(app, &package, &tree)?;
    fs::remove_file(&package).map_err(at)?;
    if !tree.join(&app.files).join(&app.run).is_file() {
        return Err(Refused::failed(format!(
            "the package has no {}",
            app.program()
        )));
    }
    Ok(())
}

/// A Debian package is an `ar` archive with the files as a tar archive in it,
/// however that is compressed; the scripts lie in another (`control.tar`),
/// which is not read.
fn deb(app: &Recipe, package: &Path, tree: &Path) -> Result<(), Refused> {
    let failed = |e: std::io::Error| Refused::failed(format!("{BSDTAR}: {e}"));
    let mut outer = Command::new(BSDTAR)
        .args(["-x", "-O", "-f"])
        .arg(package)
        .arg("data.tar.*")
        .stdout(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let data = outer
        .stdout
        .take()
        .ok_or_else(|| Refused::failed("no pipe"))?;
    let inner = Command::new(BSDTAR)
        .args(["-x", "--no-same-owner", "--no-same-permissions"])
        .args(["--no-acls", "--no-xattrs", "--no-fflags", "-f", "-", "-C"])
        .arg(tree)
        .arg(format!("./{}", app.files))
        .stdin(data)
        .status()
        .map_err(failed)?;
    let outer = outer.wait().map_err(failed)?;
    if inner.success() && outer.success() {
        Ok(())
    } else {
        Err(Refused::failed(format!(
            "the package could not be unpacked ({outer}, {inner})"
        )))
    }
}

fn clear() -> Result<(), Refused> {
    let gone = |result: std::io::Result<()>| match result {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(Refused::failed(format!("{UNPACKED}: {e}")))
        }
        _ => Ok(()),
    };
    gone(fs::remove_file(Path::new(UNPACKED).join("package")))?;
    gone(fs::remove_dir_all(Path::new(UNPACKED).join("tree")))
}

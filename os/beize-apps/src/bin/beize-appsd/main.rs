//! `beize-appsd` – installs apps from their vendors and starts them in their
//! sandbox (ADR 0039). One process per request (beize-apps.socket,
//! Accept=yes); it has no network, and reads nothing that comes from a
//! vendor: `beize-app-fetch` brings it, `beize-app-unpack` checks and unpacks
//! it, both without rights.
//!
//! - `List`: the catalog, and what of it is installed. Anybody.
//! - `Install` id → version: the vendor's newest.
//! - `Update` id → version: the same, if the app is here and there is a newer
//!   one; an app that runs goes on with its version until it is opened again.
//! - `Rollback` id → version: the version before; the one left does not come
//!   back by itself.
//! - `Remove` id: the app goes, a person's data stays.
//! - `Start` id: the app's sandbox for whoever asks, who must be at the
//!   desktop here.
//! - `Answer` id, right, answer, start: what whoever asks lets the app do,
//!   once it asked the person (`beize_app_client`).

mod answers;
mod hidden;
mod net;
mod sound;
mod start;
mod store;
mod take;

use std::fs::File;
use std::process::ExitCode;

use beize_app_client::Answer;
use beize_apps::pair;
use beize_apps::recipe::{self, Recipe, Rights};
use beize_apps::{
    FETCH_INTERFACE, FETCH_SOCKET, INTERFACE, Refused, UNPACK_INTERFACE, UNPACK_SOCKET, error,
    version,
};
use beize_service::{Ask, Caller, allowed, serve};
use beize_varlink::client::call;
use beize_varlink::json::{self, Json, Object};

use store::Store;

/// polkit's action (io.beize.apps.policy, 50-beize-apps.rules).
const MAY_CHANGE: &str = "io.beize.apps.change";
/// One change at a time.
const LOCK: &str = "/run/beize-apps/lock";

fn main() -> ExitCode {
    serve(INTERFACE, |method, params, caller| {
        if method == "List" {
            return list();
        }
        let app = recipe::read(params.str("id").unwrap_or(""))?;
        if method == "Start" {
            start::start(&app, caller.uid)?;
            return Ok(String::new());
        }
        if method == "Answer" {
            let answer = params
                .str("answer")
                .and_then(Answer::named)
                .ok_or_else(|| Refused::failed("no such answer"))?;
            let right = params.str("right").unwrap_or("");
            let start = params.str("start").unwrap_or("");
            answers::keep(&app, caller.uid, right, answer, start)?;
            return Ok(String::new());
        }
        if !matches!(method, "Install" | "Update" | "Rollback" | "Remove") {
            return Err(Refused::failed(format!("no method {method:?}")));
        }
        allowed(caller, MAY_CHANGE, Ask::IfNeeded)?;
        let _lock = lock()?;
        let store = Store::of(&app);
        let version = match method {
            "Install" => bring(&app, &store, caller, Wanted::Install)?,
            "Update" => bring(&app, &store, caller, Wanted::Update)?,
            "Rollback" => store.go_back()?,
            _ => {
                if start::runs(&app)? {
                    return Err(Refused(
                        error::RUNNING,
                        format!("{} is open; quit it first", app.name),
                    ));
                }
                store.remove()?;
                answers::forget(&app)?;
                return Ok(String::new());
            }
        };
        Ok(format!("\"version\":{}", json::string(&version)))
    })
}

fn lock() -> Result<File, Refused> {
    let file = File::create(LOCK).map_err(|e| Refused::failed(format!("{LOCK}: {e}")))?;
    file.try_lock().map_err(|_| {
        Refused(
            error::BUSY,
            "another app is being installed or removed".into(),
        )
    })?;
    Ok(file)
}

fn list() -> Result<String, Refused> {
    let mut apps = Vec::new();
    for app in recipe::all()? {
        let store = Store::of(&app);
        let missing: Vec<String> = app.missing.iter().map(|m| json::string(m)).collect();
        let mut entry = format!(
            "{{\"id\":{},\"name\":{},\"vendor\":{},\"summary\":{},\"rights\":[{}],\"missing\":[{}]",
            json::string(&app.id),
            json::string(&app.name),
            json::string(&app.vendor),
            json::string(&app.summary),
            rights(&app.id, &app.rights).join(","),
            missing.join(","),
        );
        for (name, version) in [("version", store.current()), ("previous", store.previous())] {
            if let Some(version) = version {
                entry += &format!(",\"{name}\":{}", json::string(&version));
            }
        }
        apps.push(entry + "}");
    }
    Ok(format!("\"apps\":[{}]", apps.join(",")))
}

fn rights(id: &str, rights: &Rights) -> Vec<String> {
    let pair = match pair::partners(id) {
        [] => None,
        _ if id == pair::PASSWORDS => {
            Some("It checks that it is Brave that asks, and sees the names of open programs".into())
        }
        _ => Some("It asks 1Password to fill in, if that is installed".into()),
    };
    [
        ("Passwords", &pair),
        ("Sound", &rights.sound),
        ("Microphone", &rights.microphone),
        ("Camera", &rights.camera),
        ("Downloads folder", &rights.downloads),
        ("Sandboxes of its own", &rights.own_sandbox),
        ("Home network and this computer", &rights.computer_network),
        ("Your password and the lock", &rights.system_bus),
        ("Clipboard", &rights.clipboard),
        ("In front of other apps", &rights.comes_forward),
    ]
    .into_iter()
    .filter_map(|(what, why)| Some(json::string(&format!("{what}: {}", why.as_ref()?))))
    .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Install,
    /// Only over a version that is here, and none the person went back from.
    Update,
}

fn bring(app: &Recipe, store: &Store, caller: &Caller, wanted: Wanted) -> Result<String, Refused> {
    let here = store.current();
    if wanted == Wanted::Update && here.is_none() {
        return Err(Refused(
            error::NO_APP,
            format!("{} is not installed", app.name),
        ));
    }
    let id = format!("\"id\":{}", json::string(&app.id));
    fetch("List", &id, |_| ())?;
    let newest = unpack("Newest", &id)?;
    let newest = newest
        .object()
        .object("parameters")
        .and_then(|p| Package::read(&p))
        .ok_or_else(|| Refused::failed("beize-app-unpack gave no version"))?;
    if let Some(here) = &here {
        // Older than what is here: an old list played back, or a vendor's
        // step back – neither replaces a newer version (ADR 0039 §2).
        if !version::newer(&newest.version, here) {
            store.show(app)?;
            return Err(Refused(
                error::NO_UPDATE,
                format!("{} {here} is the newest", app.name),
            ));
        }
    }
    let left = store.left();
    if wanted == Wanted::Update && left.is_some_and(|left| !version::newer(&newest.version, &left))
    {
        return Err(Refused(
            error::NO_UPDATE,
            format!("{} {} was left on purpose", app.name, newest.version),
        ));
    }
    // Gone back from, it is still here, perhaps still running.
    if store.has(&newest.version) {
        store.switch(app, &newest.version)?;
        eprintln!("{} {} starts again", app.id, newest.version);
        return Ok(newest.version);
    }
    let brought = (|| {
        let params = format!(
            "{id},\"path\":{},\"sha256\":{},\"bytes\":{}",
            json::string(&newest.path),
            json::string(&newest.sha256),
            newest.bytes
        );
        let tell = |have: u64| {
            caller.tell(&format!(
                "\"version\":{},\"bytes\":{have},\"size\":{}",
                json::string(&newest.version),
                newest.bytes
            ))
        };
        tell(0);
        fetch("Get", &params, |p| {
            tell(p.unsigned("bytes").unwrap_or(0));
        })?;
        tell(newest.bytes);
        unpack(
            "Unpack",
            &format!("{id},\"sha256\":{}", json::string(&newest.sha256)),
        )?;
        store.take(app, &newest.version)
    })();
    // Whatever happened, the unpacked copy is of no more use; the download
    // only once it is installed – one cut short goes on – or if it is not
    // what the vendor lists: it would be found there again and again.
    unpack("Clear", &id)?;
    if matches!(&brought, Ok(_) | Err(Refused(error::UNTRUSTED, _))) {
        fetch("Clear", &id, |_| ())?;
    }
    brought?;
    eprintln!("installed {} {}", app.id, newest.version);
    Ok(newest.version)
}

fn fetch(method: &str, params: &str, progress: impl FnMut(Object)) -> Result<Json, Refused> {
    call(FETCH_SOCKET, FETCH_INTERFACE, method, params, progress)
}

fn unpack(method: &str, params: &str) -> Result<Json, Refused> {
    call(UNPACK_SOCKET, UNPACK_INTERFACE, method, params, |_| ())
}

/// What the unpacker says is the newest: it checked that, but its words are
/// still those of a process that reads what strangers wrote.
struct Package {
    version: String,
    path: String,
    sha256: String,
    bytes: u64,
}

impl Package {
    fn read(params: &Object) -> Option<Package> {
        Some(Package {
            version: params
                .str("version")
                .filter(|v| version::valid(v))?
                .to_owned(),
            path: params
                .str("path")
                .filter(|p| beize_apps::valid_path(p))?
                .to_owned(),
            sha256: params
                .str("sha256")
                .filter(|s| beize_apps::valid_sha256(s))?
                .to_owned(),
            bytes: params
                .unsigned("bytes")
                .filter(|b| *b <= beize_apps::MAX_PACKAGE)?,
        })
    }
}

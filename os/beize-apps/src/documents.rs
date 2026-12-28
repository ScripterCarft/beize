//! The files a person chose for an app (ADR 0039 §4), as `beize-app` sees to
//! them from outside the sandbox: xdg-document-portal shows each app its own.
//! It lets an app keep them for good; in Beize a choice holds until the app
//! ends, but for the folders the person gave it for longer.

use beize_systemd::bus::{Bus, Value};
use beize_systemd::portal::{KEPT_FOLDERS, PERMISSIONS, portal_id};

const DOCUMENTS: (&str, &str, &str) = (
    "org.freedesktop.portal.Documents",
    "/org/freedesktop/portal/documents",
    "org.freedesktop.portal.Documents",
);
/// All an app can have been given.
const GIVEN: [&str; 4] = ["read", "write", "grant-permissions", "delete"];

fn call(bus: &Bus, to: (&str, &str, &str), member: &str, args: &[Value]) -> Result<Value, String> {
    bus.call(to.0, to.1, to.2, member, args)
        .map(|reply| reply.into_iter().next().unwrap_or(Value::Bool(true)))
        .map_err(|e| format!("{member}: {}", String::from(e)))
}

/// Starts the portal's file system, before a sandbox takes its part of it.
pub fn show(bus: &Bus) -> Result<(), String> {
    call(bus, DOCUMENTS, "GetMountPoint", &[]).map(drop)
}

/// Takes back what the person chose for `id`, but for the folders it keeps.
pub fn take_back(bus: &Bus, id: &str) -> Result<(), String> {
    let app = portal_id(id);
    let documents = call(bus, DOCUMENTS, "List", &[Value::str(&app)])?;
    let mut failed = Ok(());
    for (document, path) in documents.entries() {
        let Some(document) = document.as_str() else {
            continue;
        };
        let path = path.as_bytestring().and_then(|b| String::from_utf8(b).ok());
        if path.is_some_and(|path| kept(bus, &path, &app)) {
            continue;
        }
        let args = [
            Value::str(document),
            Value::str(&app),
            Value::strs(&GIVEN.map(str::to_owned)),
        ];
        if let Err(e) = call(bus, DOCUMENTS, "RevokePermissions", &args) {
            failed = Err(e);
        }
    }
    failed
}

/// Whether the app keeps the folder at `path`. Whatever goes wrong with the
/// question: it does not.
fn kept(bus: &Bus, path: &str, app: &str) -> bool {
    call(
        bus,
        PERMISSIONS,
        "Lookup",
        &[Value::str(KEPT_FOLDERS), Value::str(path)],
    )
    .is_ok_and(|apps| {
        apps.entries()
            .any(|(name, has)| name.as_str() == Some(app) && !has.items().is_empty())
    })
}

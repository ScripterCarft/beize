//! The files a person chose for an app (ADR 0039 §4), as `beize-app` sees to
//! them from outside the sandbox: xdg-document-portal shows each app its own.
//! It lets an app keep them for good; in Beize a choice holds until the app
//! ends, but for the folders the person gave it for longer.

use beize_systemd::bus::{Bus, Value};

use crate::place::portal_id;

const DOCUMENTS: (&str, &str, &str) = (
    "org.freedesktop.portal.Documents",
    "/org/freedesktop/portal/documents",
    "org.freedesktop.portal.Documents",
);
const PERMISSIONS: (&str, &str, &str) = (
    "org.freedesktop.impl.portal.PermissionStore",
    "/org/freedesktop/impl/portal/PermissionStore",
    "org.freedesktop.impl.portal.PermissionStore",
);
/// Where the permission store keeps which folder an app has until the person
/// takes it back: by the folder's path, for the app.
pub const KEPT: &str = "beize-folders";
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
        if text(path).is_some_and(|path| kept(bus, &path, &app)) {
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
        &[Value::str(KEPT), Value::str(path)],
    )
    .is_ok_and(|apps| {
        apps.entries()
            .any(|(name, has)| name.as_str() == Some(app) && !has.items().is_empty())
    })
}

/// A path as the portal sends it: bytes with a NUL at the end.
fn text(path: &Value) -> Option<String> {
    let mut bytes = path
        .items()
        .iter()
        .map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok()))
        .collect::<Option<Vec<u8>>>()?;
    if bytes.last() == Some(&0) {
        bytes.pop();
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_comes_with_a_nul() {
        let bytes =
            |b: &[u8]| Value::Array("y".into(), b.iter().map(|b| Value::Byte(*b)).collect());
        assert_eq!(
            text(&bytes(b"/home/a/x y\0")).as_deref(),
            Some("/home/a/x y")
        );
        assert_eq!(text(&bytes(b"/home/a")).as_deref(), Some("/home/a"));
        assert_eq!(text(&bytes(b"/home/\xff\0")), None);
    }
}

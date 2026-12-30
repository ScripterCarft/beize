//! An app's sound (ADR 0039 §3): a PulseAudio server of its own, PipeWire's,
//! which speaks for this app and no other. So PipeWire knows whose sound it
//! is, though every app is the same user, and an app that takes its server
//! over has one that reaches nothing but what the app may.
//!
//! It starts with the app's first sound, by its socket. What holds for each
//! stands in `beize-app-sound.conf`; what it may, in WirePlumber's
//! `scripts/beize/apps.lua`.

use beize_apps::place;
use beize_apps::recipe::Recipe;
use beize_systemd::apps::escape;
use beize_systemd::bus::Value;

use crate::start::{Unit, app_unit, bind, exec, mount, named, slice};

const SERVER: &str = "/usr/bin/pipewire-pulse";
/// Below /usr/share/pipewire: what an app may do with it.
const CONFIG: &str = "beize-app-sound.conf";
/// Where the server finds PipeWire's socket.
const INSIDE: &str = "/run/pipewire";

/// The sound of one app: its units, and the socket for its sandbox.
pub struct Sound {
    pub socket: String,
    /// The one the sandbox needs, and what it starts.
    pub units: [Unit; 2],
}

/// `None`: the app has no sound.
pub fn sound(app: &Recipe, uid: u32, scope: &str) -> Option<Sound> {
    app.rights.sound.as_ref()?;
    let unit = format!("beize-app-sound-{}@{uid}", escape(&app.id));
    // Not the unit's name: systemd reads the backslashes in it once more.
    let dir = format!("/run/{}/{}@{uid}", place::SOUND, app.id);
    // The name the server gives its socket; by it, it knows the one systemd
    // made for it.
    let socket = format!("{dir}/native");
    let scope = [scope.to_owned()];
    let listener = named([
        (
            "Description",
            Value::str(&format!("The sound of {}, until it plays", app.name)),
        ),
        (
            "Listen",
            Value::Array(
                "(ss)".into(),
                vec![Value::Struct(vec![
                    Value::str("Stream"),
                    Value::str(&socket),
                ])],
            ),
        ),
        ("SocketUser", Value::str(&uid.to_string())),
        ("SocketMode", Value::U32(0o600)),
        ("RemoveOnStop", Value::Bool(true)),
        ("StopWhenUnneeded", Value::Bool(true)),
        ("BindsTo", Value::strs(&scope)),
        ("After", Value::strs(&scope)),
        ("CollectMode", Value::str("inactive-or-failed")),
    ]);
    let pipewire = match app.rights.microphone {
        Some(_) => place::PIPEWIRE_MICROPHONE,
        None => place::PIPEWIRE,
    };
    let needs = [format!("{unit}.socket")];
    // Not only the session: it needs its socket, which would stay with it, and
    // the app could not start again.
    let binds = [app_unit(app, uid), scope[0].clone()];
    let after: Vec<String> = needs.iter().chain(&binds).cloned().collect();
    let server = named([
        (
            "Description",
            Value::str(&format!("The sound of {}", app.name)),
        ),
        ("User", Value::str(&uid.to_string())),
        ("Slice", Value::str(&slice(uid))),
        ("Requires", Value::strs(&needs)),
        ("BindsTo", Value::strs(&binds)),
        ("After", Value::strs(&after)),
        ("CollectMode", Value::str("inactive-or-failed")),
        (
            "ExecStart",
            exec(&[SERVER, "-c", CONFIG].map(str::to_owned)),
        ),
        (
            "Environment",
            Value::strs(&[
                format!("PULSE_RUNTIME_PATH={dir}"),
                format!("PIPEWIRE_RUNTIME_DIR={INSIDE}"),
                // Before anything the app says of where to connect.
                format!("PIPEWIRE_REMOTE={pipewire}"),
            ]),
        ),
        (
            "BindReadOnlyPaths",
            mount(vec![bind(
                &format!("/run/user/{uid}/{pipewire}"),
                &format!("{INSIDE}/{pipewire}"),
            )]),
        ),
        // Of the directory of its socket, which systemd hands to it, only the
        // name; it writes its number there.
        (
            "TemporaryFileSystem",
            Value::Array(
                "(ss)".into(),
                vec![Value::Struct(vec![
                    Value::str(&dir),
                    Value::str(&format!("mode=0700,uid={uid}")),
                ])],
            ),
        ),
    ]);
    Some(Sound {
        socket,
        units: [
            Unit(format!("{unit}.socket"), listener),
            Unit(format!("{unit}.service"), server),
        ],
    })
}

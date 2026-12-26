//! An app's sandbox (ADR 0039 §3): a unit of the system's own service
//! manager, so that it, not a program of the person's, sets the walls up, and
//! the app needs no user namespace for them. What holds for every app stands
//! in a file (`app-.service.d/beize-sandbox.conf`); here is what differs: the
//! person, the app's files, its two directories and its rights.
//!
//! One sandbox per app and person: the unit's name says so, and the manager
//! starts no second one. What else is to be opened goes into the one that
//! runs (`beize-app-init`).

use std::ffi::{CStr, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use beize_apps::place;
use beize_apps::recipe::Recipe;
use beize_apps::{Refused, error};
use beize_systemd::apps::escape;
use beize_systemd::bus::{Bus, Event, Value};
use beize_systemd::login::desktop_session;

use crate::store::Store;

const SYSTEMD: &str = "org.freedesktop.systemd1";
const PATH: &str = "/org/freedesktop/systemd1";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";
const INIT: &str = "/usr/lib/beize/beize-app-init";
/// What a sandbox that ends may take, more than its unit's TimeoutStopSec.
const ENDS_WITHIN: Duration = Duration::from_secs(20);

const USER_NAMESPACE: u64 = 0x1000_0000;
const PID_NAMESPACE: u64 = 0x2000_0000;
const NETWORK_NAMESPACE: u64 = 0x4000_0000;
/// A bind mount with what is mounted below.
const MS_REC: u64 = 16384;

fn unit(app: &Recipe, uid: u32) -> String {
    format!("app-{}@{uid}.service", escape(&app.id))
}

/// Whether anyone's sandbox of the app is there.
pub fn runs(app: &Recipe) -> Result<bool, Refused> {
    // systemd takes a pattern's backslash as itself (FNM_NOESCAPE).
    let pattern = format!("app-{}@*.service", escape(&app.id));
    let reply = Bus::system()
        .and_then(|bus| {
            Ok(bus.call(
                SYSTEMD,
                PATH,
                MANAGER,
                "ListUnitsByPatterns",
                &[Value::strs(&[]), Value::strs(&[pattern])],
            )?)
        })
        .map_err(Refused::failed)?;
    Ok(reply.first().is_some_and(|units| !units.items().is_empty()))
}

/// Starts the app's sandbox for `uid` and waits until its first process
/// listens.
pub fn start(app: &Recipe, uid: u32) -> Result<(), Refused> {
    let files = Store::of(app)
        .files()
        .ok_or_else(|| Refused(error::NO_APP, format!("{} is not installed", app.name)))?;
    let session = desktop_session(uid)
        .ok_or_else(|| Refused(error::NOT_ALLOWED, "apps start only on the desktop".into()))?;
    let home = home(uid).ok_or_else(|| Refused::failed("this user has no home"))?;
    let unit = unit(app, uid);
    let properties = properties(app, uid, &session, &home, &files)?;
    let mut bus = Bus::system().map_err(Refused::failed)?;
    full_memory(&bus, uid)?;
    run(&mut bus, &unit, &properties)
}

fn slice(uid: u32) -> String {
    format!("user-{uid}-apps.slice")
}

/// The memory is full (ADR 0038): what holds for the apps of the person's
/// own service manager (`app.slice.d/beize.conf`) holds for these too. No
/// file could say it: the slice's name ends in what they share.
fn full_memory(bus: &Bus, uid: u32) -> Result<(), Refused> {
    const LIMIT_PERCENT: u64 = 80;
    const LASTING: Duration = Duration::from_secs(20);
    let rules = ["beize-full".to_owned()];
    let limit = u64::from(u32::MAX) * LIMIT_PERCENT / 100;
    let properties = [
        ("ManagedOOMMemoryPressure", Value::str("kill")),
        (
            "ManagedOOMMemoryPressureLimit",
            Value::U32(u32::try_from(limit).unwrap_or(u32::MAX)),
        ),
        (
            "ManagedOOMMemoryPressureDurationUSec",
            Value::U64(LASTING.as_micros() as u64),
        ),
        ("OOMRules", Value::strs(&rules)),
    ];
    bus.call(
        SYSTEMD,
        PATH,
        MANAGER,
        "SetUnitProperties",
        &[
            Value::str(&slice(uid)),
            // Until the computer restarts.
            Value::Bool(true),
            Value::Array("(sv)".into(), named(properties)),
        ],
    )
    .map(drop)
    .map_err(|e| Refused::failed(String::from(e)))
}

fn named(properties: impl IntoIterator<Item = (&'static str, Value)>) -> Vec<Value> {
    properties
        .into_iter()
        .map(|(name, value)| Value::Struct(vec![Value::str(name), Value::variant(value)]))
        .collect()
}

fn run(bus: &mut Bus, unit: &str, properties: &[Value]) -> Result<(), Refused> {
    let manager =
        |bus: &Bus, member: &str, args: &[Value]| bus.call(SYSTEMD, PATH, MANAGER, member, args);
    for signal in ["JobRemoved", "UnitRemoved"] {
        bus.match_signal(Some(SYSTEMD), Some(PATH), Some(MANAGER), Some(signal))
            .map_err(Refused::failed)?;
    }
    // The manager tells nobody anything who did not say so.
    manager(bus, "Subscribe", &[]).map_err(|e| Refused::failed(String::from(e)))?;
    let args = [
        Value::str(unit),
        Value::str("fail"),
        Value::Array("(sv)".into(), properties.to_vec()),
        Value::Array("(sa(sv))".into(), Vec::new()),
    ];
    let until = Instant::now() + ENDS_WITHIN;
    let job = loop {
        match manager(bus, "StartTransientUnit", &args) {
            Ok(reply) => {
                break reply
                    .first()
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| Refused::failed("no job"))?;
            }
            // The one before still ends: this one follows it.
            Err(e) if e.name == "org.freedesktop.systemd1.UnitExists" => {
                let ended = signal(bus, Some(until), |member, args| {
                    let this = args.first().and_then(Value::as_str) == Some(unit);
                    (member == "UnitRemoved" && this).then_some(())
                })?;
                if ended.is_none() {
                    return Err(Refused(error::RUNNING, "it runs already".into()));
                }
            }
            Err(e) => return Err(Refused::failed(String::from(e))),
        }
    };
    let result = signal(bus, None, |member, args| {
        let this = args.get(1).and_then(Value::as_str) == Some(&job);
        (member == "JobRemoved" && this)
            .then(|| args.get(3).and_then(Value::as_str).unwrap_or("").to_owned())
    })?;
    match result.as_deref() {
        Some("done") => Ok(()),
        _ => Err(Refused::failed(format!(
            "{unit} did not start; the journal says why"
        ))),
    }
}

/// Waits for a signal `find` knows, at most `until`.
fn signal<T>(
    bus: &mut Bus,
    until: Option<Instant>,
    find: impl Fn(&str, &[Value]) -> Option<T>,
) -> Result<Option<T>, Refused> {
    loop {
        for event in bus.process().map_err(Refused::failed)? {
            if let Event::Signal(signal) = event
                && let Some(found) = find(&signal.member, &signal.args)
            {
                return Ok(Some(found));
            }
        }
        let left = until.map(|until| until.saturating_duration_since(Instant::now()));
        if left == Some(Duration::ZERO) {
            return Ok(None);
        }
        bus.wait_at_most(left).map_err(Refused::failed)?;
    }
}

fn properties(
    app: &Recipe,
    uid: u32,
    session: &str,
    home: &Path,
    files: &Path,
) -> Result<Vec<Value>, Refused> {
    let odd = |path: &Path| Refused::failed(format!("{} is no text", path.display()));
    let text = |path: &Path| path.to_str().map(str::to_owned).ok_or_else(|| odd(path));
    let host = PathBuf::from(format!("/run/user/{uid}"));
    let runtime = text(&host)?;
    let scope = vec![format!("session-{session}.scope")];

    let mut binds = vec![
        (text(&place::data(home, &app.id))?, text(home)?),
        (text(&place::runtime(&host, &app.id))?, runtime.clone()),
    ];
    if app.rights.sound.is_some() {
        let socket = format!("{runtime}/pulse/native");
        binds.push((socket.clone(), socket));
    }
    if app.rights.downloads.is_some() {
        let downloads = text(&home.join("Downloads"))?;
        binds.push((downloads.clone(), downloads));
    }
    // What is the person's: init looks at each (`beize-app-init`).
    let given = binds.clone();
    // The graphics cards to draw with, not the screens (`card*`).
    for entry in std::fs::read_dir("/dev/dri")
        .into_iter()
        .flatten()
        .flatten()
    {
        let device = text(&entry.path())?;
        if device.starts_with("/dev/dri/renderD") {
            binds.push((device.clone(), device));
        }
    }
    let inside = format!("/{}", app.files);
    let mut command = vec![INIT.to_owned(), inside.clone()];
    command.extend(given.into_iter().map(|(_, to)| to));
    command.extend(["--".to_owned(), app.program()]);
    command.extend(app.args.iter().cloned());
    let environment = [
        format!("HOME={}", text(home)?),
        format!("XDG_RUNTIME_DIR={runtime}"),
        format!("WAYLAND_DISPLAY={}", place::WAYLAND),
        "XDG_SESSION_TYPE=wayland".to_owned(),
        "XDG_CURRENT_DESKTOP=Beize".to_owned(),
        "LANG=C.UTF-8".to_owned(),
    ];
    let namespaces = if app.rights.own_sandbox.is_some() {
        USER_NAMESPACE | PID_NAMESPACE | NETWORK_NAMESPACE
    } else {
        0
    };
    let mount = |list: Vec<Value>| Value::Array("(ssbt)".into(), list);
    Ok(named([
        ("Description", Value::str(&app.name)),
        ("User", Value::str(&uid.to_string())),
        ("Slice", Value::str(&slice(uid))),
        // Hard, whatever the app does: it ends with the session.
        ("BindsTo", Value::strs(&scope)),
        ("After", Value::strs(&scope)),
        ("CollectMode", Value::str("inactive-or-failed")),
        ("Type", Value::str("notify")),
        (
            "ExecStart",
            Value::Array(
                "(sasb)".into(),
                vec![Value::Struct(vec![
                    Value::str(INIT),
                    Value::strs(&command),
                    Value::Bool(false),
                ])],
            ),
        ),
        ("Environment", Value::strs(&environment)),
        (
            "BindPaths",
            mount(binds.iter().map(|(from, to)| bind(from, to)).collect()),
        ),
        (
            "BindReadOnlyPaths",
            mount(vec![bind(&text(files)?, &inside)]),
        ),
        ("RestrictNamespaces", Value::U64(namespaces)),
    ]))
}

fn bind(from: &str, to: &str) -> Value {
    Value::Struct(vec![
        Value::str(from),
        Value::str(to),
        // Not there is an error: `beize-app` makes them.
        Value::Bool(false),
        Value::U64(MS_REC),
    ])
}

fn home(uid: u32) -> Option<PathBuf> {
    // SAFETY: this process has one thread; the record and its strings stay
    // until the next call.
    let home = unsafe {
        let record = libc::getpwuid(uid);
        if record.is_null() {
            return None;
        }
        CStr::from_ptr((*record).pw_dir).to_bytes().to_vec()
    };
    let home = PathBuf::from(OsStr::from_bytes(&home));
    (home.is_absolute() && home != Path::new("/")).then_some(home)
}

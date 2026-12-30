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

use crate::hidden::hidden;
use crate::net::{self, network};
use crate::sound::{Sound, sound};
use beize_app_client::app_unit;
use beize_apps::recipe::{self, Recipe};
use beize_apps::{Refused, error, pair, place};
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

/// A unit's name and properties.
pub struct Unit(pub String, pub Vec<Value>);

const USER_NAMESPACE: u64 = 0x1000_0000;
const PID_NAMESPACE: u64 = 0x2000_0000;
const NETWORK_NAMESPACE: u64 = 0x4000_0000;
/// linux/capability.h
const SETPCAP: u64 = 1 << 8;
const SYS_ADMIN: u64 = 1 << 21;
/// A bind mount with what is mounted below.
const MS_REC: u64 = 16384;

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
    let unit = app_unit(&app.id, uid);
    let sound = sound(app, uid, &format!("session-{session}.scope"));
    let properties = properties(app, uid, &session, &home, &files, sound.as_ref())?;
    let mut needed = vec![filtered_bus(app, uid, &session)];
    needed.extend(sound.into_iter().flat_map(|sound| sound.units));
    let mut bus = Bus::system().map_err(Refused::failed)?;
    full_memory(&bus, uid)?;
    run(&mut bus, &unit, &properties, needed)
}

/// The unit that is the buses for this sandbox, and its directory below
/// `/run`. The portal reads the app from its name
/// (recipes/patches/xdg-desktop-portal/0002).
fn bus_unit(app: &Recipe, uid: u32) -> (String, String) {
    let name = format!("{}@{uid}", escape(&app.id));
    (
        format!("beize-app-bus-{name}.service"),
        format!("{}/{name}", place::BUSES),
    )
}

/// That unit: what holds for each stands in `beize-app-bus.conf`. It runs as
/// the person, for polkit answers them about their own programs only, but
/// none of their programs reaches it or its socket: one in its place could
/// tell 1Password that the password was right.
fn filtered_bus(app: &Recipe, uid: u32, session: &str) -> Unit {
    let (unit, dir) = bus_unit(app, uid);
    let mut command = vec![INIT.to_owned(), place::BE_THE_BUS.to_owned()];
    if app.rights.camera.is_some() {
        command.push(place::CAMERA.to_owned());
    }
    command.extend(app.system_bus.iter().cloned());
    let scope = vec![format!("session-{session}.scope")];
    let properties = named([
        (
            "Description",
            Value::str(&format!("The buses as {} may use them", app.name)),
        ),
        ("User", Value::str(&uid.to_string())),
        ("Slice", Value::str(&format!("user-{uid}.slice"))),
        ("BindsTo", Value::strs(&scope)),
        ("After", Value::strs(&scope)),
        ("CollectMode", Value::str("inactive-or-failed")),
        ("ExecStart", exec(&command)),
        ("RuntimeDirectory", Value::strs(std::slice::from_ref(&dir))),
        (
            "BindPaths",
            mount(vec![bind(&format!("/run/{dir}"), place::BUS_INSIDE)]),
        ),
        // The proxy looks whether it is the person's.
        (
            "BindReadOnlyPaths",
            mount(vec![bind(
                &format!("/run/user/{uid}/{}", place::SESSION_BUS),
                place::SESSION_INSIDE,
            )]),
        ),
    ]);
    Unit(unit, properties)
}

/// The program is the first word of `command`.
pub fn exec(command: &[String]) -> Value {
    Value::Array(
        "(sasb)".into(),
        vec![Value::Struct(vec![
            Value::str(command.first().map_or("", String::as_str)),
            Value::strs(command),
            Value::Bool(false),
        ])],
    )
}

pub fn mount(list: Vec<Value>) -> Value {
    Value::Array("(ssbt)".into(), list)
}

pub fn slice(uid: u32) -> String {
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

pub fn named(properties: impl IntoIterator<Item = (&'static str, Value)>) -> Vec<Value> {
    properties
        .into_iter()
        .map(|(name, value)| Value::Struct(vec![Value::str(name), Value::variant(value)]))
        .collect()
}

/// Starts `unit`, and with it those it needs.
fn run(bus: &mut Bus, unit: &str, properties: &[Value], needed: Vec<Unit>) -> Result<(), Refused> {
    let (needed, needs): (Vec<String>, Vec<Value>) = needed
        .into_iter()
        .map(|Unit(name, properties)| {
            let properties = Value::Array("(sv)".into(), properties);
            let needs = Value::Struct(vec![Value::str(&name), properties]);
            (name, needs)
        })
        .unzip();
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
        // As `systemctl start`: a unit it needs may just be stopping, as the
        // app before let go of it.
        Value::str("replace"),
        Value::Array("(sv)".into(), properties.to_vec()),
        Value::Array("(sa(sv))".into(), needs),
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
            // The one before still ends, or one it needed, which ends after
            // it: this one follows them all.
            Err(e) if e.name == "org.freedesktop.systemd1.UnitExists" => {
                let ended = signal(bus, Some(until), |member, args| {
                    let ended = args.first().and_then(Value::as_str);
                    let this = ended.is_some_and(|e| e == unit || needed.iter().any(|n| n == e));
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
    sound: Option<&Sound>,
) -> Result<Vec<Value>, Refused> {
    let odd = |path: &Path| Refused::failed(format!("{} is no text", path.display()));
    let text = |path: &Path| path.to_str().map(str::to_owned).ok_or_else(|| odd(path));
    let host = PathBuf::from(format!("/run/user/{uid}"));
    let runtime = text(&host)?;
    let scope = vec![format!("session-{session}.scope")];
    let mut after = scope.clone();
    // The other of a pair, if it is installed too (`pair`).
    let mut partners = Vec::new();
    for id in pair::partners(&app.id) {
        let partner = recipe::read(id)?;
        if let Some(files) = Store::of(&partner).files() {
            partners.push((format!("/{}", partner.files), files));
        }
    }
    let fills_in = app.id == pair::PASSWORDS && !partners.is_empty();
    let filled_in = app.id != pair::PASSWORDS && !partners.is_empty();
    // It tells polkit its own number, which has to be the one all others
    // know it by; and no program of the person's looks into it.
    let asks = !app.system_bus.is_empty();
    let shares_users = asks || fills_in || filled_in;

    let mut binds = vec![
        (text(&place::data(home, &app.id))?, text(home)?),
        (text(&place::runtime(&host, &app.id))?, runtime.clone()),
    ];
    if let Some(sound) = sound {
        binds.push((sound.socket.clone(), format!("{runtime}/pulse/native")));
    }
    if app.rights.downloads.is_some() {
        let downloads = text(&home.join("Downloads"))?;
        binds.push((downloads.clone(), downloads));
    }
    let own_open = format!("{runtime}/{}", place::OPEN);
    let open = (
        text(&place::open(&host, pair::PASSWORDS))?,
        own_open.clone(),
    );
    // What is the person's: init looks at each (`beize-app-init`).
    let mut given = binds.clone();
    if fills_in || filled_in {
        given.push(open.clone());
    }
    if fills_in {
        binds.push(open.clone());
    }
    // The graphics cards to draw with, not the screens (`card*`).
    let mut cards = Vec::new();
    for entry in std::fs::read_dir("/dev/dri")
        .into_iter()
        .flatten()
        .flatten()
    {
        let device = text(&entry.path())?;
        if device.starts_with("/dev/dri/renderD") {
            binds.push((device.clone(), device));
            cards.push(entry.path());
        }
    }
    let hidden =
        hidden(&cards).map_err(|e| Refused::failed(format!("what the app is not to see: {e}")))?;
    // The files the person chose for it, as the portal shows them to this app
    // alone. Without the portal it starts all the same.
    let documents = format!("{runtime}/{}", place::DOCUMENTS);
    let own_documents = text(&place::documents(&host, &app.id))?;
    let (bus, bus_dir) = bus_unit(app, uid);
    let session_bus = format!("{runtime}/{}", place::SESSION_BUS);
    let inside = format!("/{}", app.files);
    let mut command = vec![INIT.to_owned(), inside.clone()];
    command.extend(given.into_iter().map(|(_, to)| to));
    command.extend([session_bus.clone(), format!("-{documents}")]);
    command.extend(["--".to_owned(), app.program()]);
    command.extend(app.args.iter().cloned());
    let mut read_only = vec![
        bind(&text(files)?, &inside),
        bind(
            &format!("/run/{bus_dir}/{}", place::BUS_OF_SESSION),
            &session_bus,
        ),
    ];
    for (from, to) in &hidden.shown {
        read_only.push(bind(&text(from)?, &text(to)?));
    }
    let mut closed = Vec::new();
    for path in &hidden.closed {
        // In the sandbox, not out here; gone by now is hidden, too.
        closed.push(format!("-+{}", text(path)?));
    }
    if fills_in {
        // It looks at the browser's program, at the path that one has.
        for (inside, files) in &partners {
            read_only.push(bind(&text(files)?, inside));
        }
    } else if filled_in {
        // It meets the other at the sockets in there and puts none in their
        // place: through one of them 1Password hears that it is to lock.
        read_only.push(bind(&open.0, &open.1));
        after.push(pair::HELPER_UNIT.to_owned());
        let host = text(&Recipe::beside(pair::HOST))?;
        read_only.push(bind(&host, pair::HOST_INSIDE));
        // Without it the browser starts all the same.
        read_only.push(bound(pair::HELPER, pair::HELPER_INSIDE, true));
    }
    let mut environment = vec![
        format!("HOME={}", text(home)?),
        // What 1Password opens for others lies apart from what is its own.
        format!(
            "XDG_RUNTIME_DIR={}",
            if fills_in { &own_open } else { &runtime }
        ),
        format!("WAYLAND_DISPLAY={runtime}/{}", place::WAYLAND),
        format!("DBUS_SESSION_BUS_ADDRESS=unix:path={session_bus}"),
        format!("{}={runtime}/{}", place::START_VARIABLE, place::START),
        format!("{}={runtime}/{}", place::LINKS_VARIABLE, place::LINKS),
        "XDG_SESSION_TYPE=wayland".to_owned(),
        "XDG_CURRENT_DESKTOP=Beize".to_owned(),
        "LANG=C.UTF-8".to_owned(),
    ];
    if app.quiet.is_some() {
        environment.push(format!("{}=1", place::QUIET_VARIABLE));
    }
    after.push(bus.clone());
    let mut needs = vec![bus];
    if let Some(Sound { units, .. }) = sound {
        let [Unit(socket, _), _] = units;
        after.push(socket.clone());
        needs.push(socket.clone());
    }
    if asks {
        let system = place::SYSTEM_BUS;
        environment.push(format!("DBUS_SYSTEM_BUS_ADDRESS=unix:path={system}"));
        let socket = format!("/run/{bus_dir}/{}", place::BUS_OF_SYSTEM);
        read_only.push(bind(&socket, system));
    }
    let network = match app.rights.computer_network {
        Some(_) => None,
        None => Some(
            network(&app_unit(&app.id, uid))
                .map_err(|e| Refused::failed(format!("a network for the app: {e}")))?,
        ),
    };
    let names = if network.is_some() {
        net::NAMES
    } else {
        "/run/systemd/resolve/stub-resolv.conf"
    };
    read_only.push(bind(names, "/etc/resolv.conf"));
    let namespaces = if app.rights.own_sandbox.is_some() {
        USER_NAMESPACE | PID_NAMESPACE | NETWORK_NAMESPACE
    } else {
        0
    };
    let for_the_filter = if filled_in { SETPCAP | SYS_ADMIN } else { 0 };
    let yes_no = |yes: bool| Value::str(if yes { "yes" } else { "no" });
    let mut properties = vec![
        // Its own list of processes: its first is beize-app-init, and with
        // that all end. 1Password has to see the browser's.
        ("PrivatePIDs", yes_no(!(asks || fills_in))),
        // The helper is setgid: the one file in this sandbox that is.
        ("NoNewPrivileges", Value::Bool(!filled_in)),
        // No capability; `beize-app-init` alone needs two of the pair's user
        // namespace for its filter, and gives them up before the app starts.
        ("CapabilityBoundingSet", Value::U64(for_the_filter)),
        ("AmbientCapabilities", Value::U64(for_the_filter)),
    ];
    if let Some(network) = network {
        after.push(network.unit.clone());
        needs.push(network.unit);
        properties.push(("NetworkNamespacePath", Value::str(&network.namespace)));
    }
    if app.closed_memory.is_some() {
        // Besides what `beize-sandbox.conf` refuses; false: these, not all
        // others.
        let calls = ["@debug", "process_vm_readv", "process_vm_writev"];
        let refused = Value::strs(&calls.map(str::to_owned));
        let filter = Value::Struct(vec![Value::Bool(false), refused]);
        properties.push(("SystemCallFilter", filter));
    }
    if shares_users {
        after.push(pair::USERS_UNIT.to_owned());
        needs.push(pair::USERS_UNIT.to_owned());
        properties.push(("UserNamespacePath", Value::str(pair::USERS)));
    }
    properties.push(("Requires", Value::strs(&needs)));
    if filled_in {
        properties.push(("Wants", Value::strs(&[pair::HELPER_UNIT.to_owned()])));
    }
    properties.extend([
        ("Description", Value::str(&app.name)),
        ("User", Value::str(&uid.to_string())),
        // polkit finds the person's session, and with it who shows its
        // question, only from the slice that has their name. Full memory
        // ends no app there: who asks for passwords goes last.
        (
            "Slice",
            Value::str(&if app.system_bus.is_empty() {
                slice(uid)
            } else {
                format!("user-{uid}.slice")
            }),
        ),
        // Hard, whatever the app does: it ends with the session.
        ("BindsTo", Value::strs(&scope)),
        ("After", Value::strs(&after)),
        ("CollectMode", Value::str("inactive-or-failed")),
        // Out of memory the kernel takes one process, a browser's page and
        // not the browser (ADR 0038).
        ("OOMPolicy", Value::str("continue")),
        ("Type", Value::str("notify")),
        ("ExecStart", exec(&command)),
        ("Environment", Value::strs(&environment)),
        (
            "BindPaths",
            mount(
                binds
                    .iter()
                    .map(|(from, to)| bind(from, to))
                    .chain([bound(&own_documents, &documents, true)])
                    .collect(),
            ),
        ),
        ("BindReadOnlyPaths", mount(read_only)),
        ("InaccessiblePaths", Value::strs(&closed)),
        ("RestrictNamespaces", Value::U64(namespaces)),
    ]);
    Ok(named(properties))
}

pub fn bind(from: &str, to: &str) -> Value {
    // Not there is an error: `beize-app` makes them.
    bound(from, to, false)
}

fn bound(from: &str, to: &str, may_miss: bool) -> Value {
    Value::Struct(vec![
        Value::str(from),
        Value::str(to),
        Value::Bool(may_miss),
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

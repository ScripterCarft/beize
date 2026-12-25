//! Whether a change of the volume was the user's (ADR 0035 §5, "Wann die
//! Lautstärke-Anzeige erscheint"): PipeWire marks each route of a device –
//! the speakers, the headphones of a card – with `save` when its volume or
//! mute was asked for by the user, by an app over pipewire-pulse or a
//! Bluetooth device's own buttons over AVRCP; WirePlumber restoring them
//! leaves it unset, and saves only what carries it. The pulse protocol
//! does not show it, so the shell reads the devices' routes directly from
//! PipeWire, only reading – one connection beside libpulse's, for this bit.
//!
//! Its own client of PipeWire's native protocol, no libpipewire: what it
//! takes – a hello, the registry, binding the devices and subscribing to
//! their routes, answering pings – is a few messages of PODs, while
//! libpipewire's calls are mostly macros and inline functions over vtables
//! (pipewire-rs would need bindgen in the build). The protocol is version 3,
//! stable since PipeWire 0.3; its messages are in PipeWire's
//! `module-protocol-native/protocol-native.c`, the PODs in `spa/pod/`.
//!
//! Its connection goes and comes by the one rule for services
//! (`beize_varlink::retry`); without it only the keys show the volume.

use std::collections::{HashMap, HashSet};
use std::env;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use beize_varlink::retry::Retry;
use tracing::{info, warn};

/// Where a route is: the device's global id and the route's device index
/// in it – what a sink's `device.id` and `card.profile.device` say.
pub type Place = (u32, u32);

/// The objects of a connection: the core and the client are there from the
/// start; the ones the shell makes come after.
const CORE: u32 = 0;
const CLIENT: u32 = 1;
const REGISTRY: u32 = 2;

const CORE_HELLO: u8 = 1;
const CORE_PONG: u8 = 3;
const CORE_GET_REGISTRY: u8 = 5;
const CORE_EVENT_PING: u8 = 2;
const CORE_EVENT_ERROR: u8 = 3;
const CLIENT_UPDATE_PROPERTIES: u8 = 2;
const REGISTRY_BIND: u8 = 1;
const REGISTRY_EVENT_GLOBAL: u8 = 0;
const REGISTRY_EVENT_GLOBAL_REMOVE: u8 = 1;
const DEVICE_ENUM_PARAMS: u8 = 2;
const DEVICE_EVENT_INFO: u8 = 0;
const DEVICE_EVENT_PARAM: u8 = 1;

const VERSION_CORE: i32 = 3;
const VERSION_REGISTRY: i32 = 3;
const VERSION_DEVICE: i32 = 3;
const DEVICE: &str = "PipeWire:Interface:Device";

/// spa/param/param.h, route.h, props.h.
const PARAM_ROUTE: u32 = 13;
const ROUTE_INDEX: u32 = 1;
const ROUTE_DIRECTION: u32 = 2;
const ROUTE_DEVICE: u32 = 3;
const ROUTE_PROPS: u32 = 10;
const ROUTE_SAVE: u32 = 13;
const PROP_MUTE: u32 = 0x10004;
const PROP_CHANNEL_VOLUMES: u32 = 0x10008;
/// `spa_direction`: a route that plays.
const OUTPUT: u32 = 1;

/// spa/utils/type.h: the POD types read and written.
const NONE: u32 = 1;
const BOOL: u32 = 2;
const ID: u32 = 3;
const INT: u32 = 4;
const FLOAT: u32 = 6;
const STRING: u32 = 8;
const ARRAY: u32 = 13;
const STRUCT: u32 = 14;
const OBJECT: u32 = 15;

/// A message's header: object id, opcode and size, sequence, descriptors.
const HEADER: usize = 16;

/// A message as read: the object it is for, its opcode, its body, and its
/// size with the header.
type Message<'a> = (u32, u8, &'a [u8], usize);

/// The 32-bit word at `at` in `bytes`, if they reach so far.
fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(*bytes.get(at..)?.first_chunk::<4>()?))
}

/// The level of a route, and which of the device's ports it plays on.
#[derive(Clone, Debug, PartialEq)]
struct Level {
    index: u32,
    volumes: Vec<f32>,
    muted: bool,
}

/// The connection to PipeWire, and what it heard of the devices' routes.
pub struct Routes {
    stream: Option<UnixStream>,
    retry: Retry,
    /// Bytes read that do not make a whole message yet.
    read: Vec<u8>,
    /// The next id for an object the shell makes.
    next: u32,
    /// The devices bound: the shell's id for each, and its global id.
    devices: HashMap<u32, u32>,
    /// Each device's routes' serial, as its info last said it.
    serials: HashMap<u32, u32>,
    /// Each output route's level as last heard.
    levels: HashMap<Place, Level>,
    /// The places whose level the user changed since asked.
    wanted: HashSet<Place>,
    /// PipeWire said something on this connection.
    heard: bool,
}

impl Routes {
    pub fn new() -> Routes {
        let mut routes = Routes {
            stream: None,
            retry: Retry::new(),
            read: Vec::new(),
            next: REGISTRY + 1,
            devices: HashMap::new(),
            serials: HashMap::new(),
            levels: HashMap::new(),
            wanted: HashSet::new(),
            heard: false,
        };
        routes.connect();
        routes
    }

    fn connect(&mut self) {
        match self.hello() {
            Ok(stream) => {
                self.retry.began();
                self.stream = Some(stream);
            }
            Err(e) => warn!("sound routes: connecting: {e}{}", self.retry.failed()),
        }
    }

    /// Connects and says hello: the client, the registry.
    fn hello(&mut self) -> io::Result<UnixStream> {
        let dir = env::var_os("PIPEWIRE_RUNTIME_DIR")
            .or_else(|| env::var_os("XDG_RUNTIME_DIR"))
            .ok_or_else(|| io::Error::other("no XDG_RUNTIME_DIR"))?;
        let mut stream = UnixStream::connect(PathBuf::from(dir).join("pipewire-0"))?;
        self.read.clear();
        self.next = REGISTRY + 1;
        self.devices.clear();
        self.serials.clear();
        self.levels.clear();
        self.heard = false;
        let mut out = Vec::new();
        message(
            &mut out,
            CORE,
            CORE_HELLO,
            &pod_struct(|b| int(b, VERSION_CORE)),
        );
        message(
            &mut out,
            CLIENT,
            CLIENT_UPDATE_PROPERTIES,
            &pod_struct(|b| {
                b.extend(pod_struct(|d| {
                    int(d, 1);
                    string(d, "application.name");
                    string(d, "Beize Shell");
                }))
            }),
        );
        message(
            &mut out,
            CORE,
            CORE_GET_REGISTRY,
            &pod_struct(|b| {
                int(b, VERSION_REGISTRY);
                int(b, REGISTRY as i32);
            }),
        );
        stream.write_all(&out)?;
        Ok(stream)
    }

    /// The descriptor to wait on, while connected.
    pub fn fd(&self) -> Option<RawFd> {
        self.stream.as_ref().map(AsRawFd::as_raw_fd)
    }

    /// How long the turn may wait until connecting again.
    pub fn timeout(&self) -> Option<Duration> {
        self.stream
            .is_none()
            .then(|| self.retry.timeout())
            .flatten()
    }

    /// After the turn's wait: reads what came if `ready`, and connects
    /// again when it is time.
    pub fn dispatch(&mut self, ready: bool) {
        if ready && let Some(stream) = &mut self.stream {
            let mut chunk = [0; 16384];
            let result = match stream.read(&mut chunk) {
                Ok(0) => Err(io::Error::other("PipeWire closed the connection")),
                Ok(n) => {
                    self.read.extend_from_slice(&chunk[..n]);
                    self.handle()
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(()),
                Err(e) => Err(e),
            };
            if let Err(e) = result {
                self.stream = None;
                self.levels.clear();
                self.wanted.clear();
                match self.retry.ended(self.heard) {
                    Ok(()) => warn!("sound routes: {e}; asked again"),
                    Err(pause) => warn!("sound routes: {e}{pause}"),
                }
            }
        }
        if self.stream.is_none() && self.retry.due() {
            self.connect();
        }
    }

    /// The places whose level the user changed since asked.
    pub fn take_wanted(&mut self) -> HashSet<Place> {
        std::mem::take(&mut self.wanted)
    }

    /// Asked too early: what [`take_wanted`](Routes::take_wanted) gave is
    /// given again.
    pub fn keep_wanted(&mut self, wanted: HashSet<Place>) {
        self.wanted.extend(wanted);
    }

    /// The messages read whole.
    fn handle(&mut self) -> io::Result<()> {
        let mut answers = Vec::new();
        let mut at = 0;
        while let Some((id, opcode, body, size)) = next_message(&self.read[at..])? {
            at += size;
            if !self.heard {
                self.heard = true;
                self.retry.answered();
                info!("sound routes: connected");
            }
            let body = body.to_vec();
            self.message(id, opcode, &body, &mut answers);
        }
        self.read.drain(..at);
        if !answers.is_empty()
            && let Some(stream) = &mut self.stream
        {
            stream.write_all(&answers)?;
        }
        Ok(())
    }

    /// One message to the shell's object `id`; what to answer goes to
    /// `out`. What it does not know – the core's and client's info, the
    /// devices' – it leaves.
    fn message(&mut self, id: u32, opcode: u8, body: &[u8], out: &mut Vec<u8>) {
        let mut fields = Fields::of_struct(body);
        match (id, opcode) {
            (CORE, CORE_EVENT_PING) => {
                if let (Some(object), Some(seq)) = (fields.int(), fields.int()) {
                    message(
                        out,
                        CORE,
                        CORE_PONG,
                        &pod_struct(|b| {
                            int(b, object);
                            int(b, seq);
                        }),
                    );
                }
            }
            (CORE, CORE_EVENT_ERROR) => {
                let (object, _, res) = (fields.int(), fields.int(), fields.int());
                let said = fields.string().unwrap_or_default();
                warn!("sound routes: PipeWire said for {object:?}: {said} ({res:?})");
            }
            (REGISTRY, REGISTRY_EVENT_GLOBAL) => {
                let (global, _, kind) = (fields.int(), fields.int(), fields.string());
                if let (Some(global), Some(DEVICE)) = (global, kind.as_deref()) {
                    self.bind(global as u32, out);
                }
            }
            (REGISTRY, REGISTRY_EVENT_GLOBAL_REMOVE) => {
                if let Some(global) = fields.int() {
                    let global = global as u32;
                    self.devices.retain(|_, g| *g != global);
                    let devices = &self.devices;
                    self.serials
                        .retain(|object, _| devices.contains_key(object));
                    self.levels.retain(|(g, _), _| *g != global);
                }
            }
            (object, DEVICE_EVENT_INFO) if self.devices.contains_key(&object) => {
                // Its id, what changed; its properties; then its params'
                // ids and flags: the routes' flag turns when they changed.
                // Then they are asked for, as WirePlumber does: a device
                // WirePlumber exports answers asynchronously, and PipeWire
                // sends such a device's changed params to no subscriber
                // (`impl-device.c` `emit_params`). The first info asks
                // for them the first time.
                let (_, _, _) = (fields.int(), fields.pod(), fields.pod());
                let Some(params) = fields.pod().filter(|p| p.kind == STRUCT) else {
                    return;
                };
                let mut params = Fields { rest: params.body };
                let count = params.int().unwrap_or(0);
                for _ in 0..count {
                    let (Some(param), Some(flags)) = (params.id(), params.int()) else {
                        break;
                    };
                    if param == PARAM_ROUTE
                        && self.serials.insert(object, flags as u32) != Some(flags as u32)
                    {
                        message(
                            out,
                            object,
                            DEVICE_ENUM_PARAMS,
                            &pod_struct(|b| {
                                int(b, 0);
                                pod(b, ID, &PARAM_ROUTE.to_ne_bytes());
                                int(b, 0);
                                int(b, -1);
                                pod(b, NONE, &[]);
                            }),
                        );
                    }
                }
            }
            (object, DEVICE_EVENT_PARAM) => {
                if let Some(&global) = self.devices.get(&object) {
                    let (_, kind, _, _) = (fields.int(), fields.id(), fields.int(), fields.int());
                    if kind == Some(PARAM_ROUTE)
                        && let Some(param) = fields.pod()
                    {
                        self.route(global, param);
                    }
                }
            }
            _ => {}
        }
    }

    /// Binds the device `global`; its info follows (`DEVICE_EVENT_INFO`).
    fn bind(&mut self, global: u32, out: &mut Vec<u8>) {
        let object = self.next;
        self.next += 1;
        self.devices.insert(object, global);
        message(
            out,
            REGISTRY,
            REGISTRY_BIND,
            &pod_struct(|b| {
                int(b, global as i32);
                string(b, DEVICE);
                int(b, VERSION_DEVICE);
                int(b, object as i32);
            }),
        );
    }

    /// A route of the device `global` as it is now: the user's change if
    /// it carries `save` and its level moved on the same port. Its first
    /// level is none: no change.
    fn route(&mut self, global: u32, param: Pod) {
        let Some(route) = Route::of(param) else {
            return;
        };
        if route.direction != OUTPUT {
            return;
        }
        let place = (global, route.device);
        let level = Level {
            index: route.index,
            volumes: route.volumes,
            muted: route.muted,
        };
        // What is not shown says why: a change nobody saw the display for
        // left no trace (20.12.).
        match self.levels.get(&place) {
            None => info!("sound routes: first level of device {global}"),
            Some(was)
                if was.index == level.index
                    && (was.volumes != level.volumes || was.muted != level.muted) =>
            {
                if route.save {
                    self.wanted.insert(place);
                } else {
                    info!("sound routes: a level changed, not by the user");
                }
            }
            Some(_) => {}
        }
        self.levels.insert(place, level);
    }
}

/// A route as its POD says it: what the shell reads of it.
#[derive(Debug, PartialEq)]
struct Route {
    index: u32,
    direction: u32,
    device: u32,
    volumes: Vec<f32>,
    muted: bool,
    save: bool,
}

impl Route {
    fn of(param: Pod) -> Option<Route> {
        let mut route = Route {
            index: 0,
            direction: 0,
            device: 0,
            volumes: Vec::new(),
            muted: false,
            save: false,
        };
        let mut device = None;
        for (key, value) in param.properties()? {
            match key {
                ROUTE_INDEX => route.index = value.int()? as u32,
                ROUTE_DIRECTION => route.direction = value.id()?,
                ROUTE_DEVICE => device = Some(value.int()? as u32),
                ROUTE_SAVE => route.save = value.bool()?,
                ROUTE_PROPS => {
                    for (key, value) in value.properties()? {
                        match key {
                            PROP_MUTE => route.muted = value.bool()?,
                            PROP_CHANNEL_VOLUMES => route.volumes = value.floats()?,
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        route.device = device?;
        Some(route)
    }
}

/// The next whole message in `bytes`: its object, opcode, body and size
/// with its header. None until all of it came.
fn next_message(bytes: &[u8]) -> io::Result<Option<Message<'_>>> {
    let (Some(id), Some(sized), Some(fds)) = (word(bytes, 0), word(bytes, 4), word(bytes, 12))
    else {
        return Ok(None);
    };
    let (opcode, size) = ((sized >> 24) as u8, (sized & 0xff_ffff) as usize);
    if fds != 0 {
        // Descriptors (shared memory) are for clients that play: none
        // asked for here.
        return Err(io::Error::other("PipeWire sent descriptors"));
    }
    if bytes.len() < HEADER + size {
        return Ok(None);
    }
    Ok(Some((
        id,
        opcode,
        &bytes[HEADER..HEADER + size],
        HEADER + size,
    )))
}

/// Appends a message to the object `id`.
fn message(out: &mut Vec<u8>, id: u32, opcode: u8, body: &[u8]) {
    out.extend(id.to_ne_bytes());
    out.extend(((u32::from(opcode) << 24) | body.len() as u32).to_ne_bytes());
    out.extend(0u32.to_ne_bytes());
    out.extend(0u32.to_ne_bytes());
    out.extend(body);
}

/// A POD: its type and body.
#[derive(Clone, Copy, Debug)]
struct Pod<'a> {
    kind: u32,
    body: &'a [u8],
}

impl<'a> Pod<'a> {
    /// The POD at the start of `bytes`, and the bytes after it (padded to 8).
    fn read(bytes: &'a [u8]) -> Option<(Pod<'a>, &'a [u8])> {
        let size = u32::from_ne_bytes(bytes.get(0..4)?.try_into().ok()?) as usize;
        let kind = u32::from_ne_bytes(bytes.get(4..8)?.try_into().ok()?);
        let body = bytes.get(8..8 + size)?;
        let rest = bytes.get((8 + size).next_multiple_of(8)..).unwrap_or(&[]);
        Some((Pod { kind, body }, rest))
    }

    fn word(&self, kind: u32) -> Option<u32> {
        (self.kind == kind)
            .then(|| Some(u32::from_ne_bytes(self.body.get(0..4)?.try_into().ok()?)))
            .flatten()
    }

    fn int(&self) -> Option<i32> {
        self.word(INT).map(|w| w as i32)
    }

    fn id(&self) -> Option<u32> {
        self.word(ID)
    }

    fn bool(&self) -> Option<bool> {
        self.word(BOOL).map(|w| w != 0)
    }

    fn string(&self) -> Option<String> {
        if self.kind != STRING {
            return None;
        }
        let text = self.body.split(|&b| b == 0).next()?;
        Some(String::from_utf8_lossy(text).into_owned())
    }

    /// An array of floats.
    fn floats(&self) -> Option<Vec<f32>> {
        if self.kind != ARRAY {
            return None;
        }
        let size = u32::from_ne_bytes(self.body.get(0..4)?.try_into().ok()?) as usize;
        let kind = u32::from_ne_bytes(self.body.get(4..8)?.try_into().ok()?);
        if kind != FLOAT || size != 4 {
            return None;
        }
        Some(
            self.body[8..]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_ne_bytes(*c))
                .collect(),
        )
    }

    /// An object's properties: key and value.
    fn properties(&self) -> Option<Vec<(u32, Pod<'a>)>> {
        if self.kind != OBJECT {
            return None;
        }
        let mut rest = self.body.get(8..)?;
        let mut properties = Vec::new();
        while rest.len() >= 8 {
            let key = u32::from_ne_bytes(rest[0..4].try_into().ok()?);
            let (value, after) = Pod::read(&rest[8..])?;
            properties.push((key, value));
            rest = after;
        }
        Some(properties)
    }
}

/// The fields of a struct, read in order; none once one does not fit.
struct Fields<'a> {
    rest: &'a [u8],
}

impl<'a> Fields<'a> {
    fn of_struct(bytes: &'a [u8]) -> Fields<'a> {
        let rest = match Pod::read(bytes) {
            Some((pod, _)) if pod.kind == STRUCT => pod.body,
            _ => &[],
        };
        Fields { rest }
    }

    fn pod(&mut self) -> Option<Pod<'a>> {
        let (pod, rest) = Pod::read(self.rest)?;
        self.rest = rest;
        Some(pod)
    }

    fn int(&mut self) -> Option<i32> {
        self.pod()?.int()
    }

    fn id(&mut self) -> Option<u32> {
        self.pod()?.id()
    }

    fn string(&mut self) -> Option<String> {
        self.pod()?.string()
    }
}

/// Writes a POD of `kind` with `body`, padded to 8.
fn pod(out: &mut Vec<u8>, kind: u32, body: &[u8]) {
    out.extend((body.len() as u32).to_ne_bytes());
    out.extend(kind.to_ne_bytes());
    out.extend(body);
    out.resize(out.len().next_multiple_of(8), 0);
}

fn pod_struct(fill: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut body = Vec::new();
    fill(&mut body);
    let mut out = Vec::new();
    pod(&mut out, STRUCT, &body);
    out
}

fn int(out: &mut Vec<u8>, value: i32) {
    pod(out, INT, &value.to_ne_bytes());
}

fn string(out: &mut Vec<u8>, value: &str) {
    let mut body = value.as_bytes().to_vec();
    body.push(0);
    pod(out, STRING, &body);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(kind: u32, id: u32, properties: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend(kind.to_ne_bytes());
        body.extend(id.to_ne_bytes());
        for (key, value) in properties {
            body.extend(key.to_ne_bytes());
            body.extend(0u32.to_ne_bytes());
            body.extend(value);
        }
        let mut out = Vec::new();
        pod(&mut out, OBJECT, &body);
        out
    }

    fn one(write: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut out = Vec::new();
        write(&mut out);
        out
    }

    fn floats(values: &[f32]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend(4u32.to_ne_bytes());
        body.extend(FLOAT.to_ne_bytes());
        for value in values {
            body.extend(value.to_ne_bytes());
        }
        one(|o| pod(o, ARRAY, &body))
    }

    /// A route as pipewire-pulse or WirePlumber sets it: on port `index`
    /// of the card's device 1, playing.
    fn route(index: i32, volume: f32, muted: bool, save: bool) -> Vec<u8> {
        let props = object(
            0x40001,
            2,
            &[
                (
                    PROP_MUTE,
                    one(|o| pod(o, BOOL, &u32::from(muted).to_ne_bytes())),
                ),
                (PROP_CHANNEL_VOLUMES, floats(&[volume, volume])),
            ],
        );
        object(
            0x4000a,
            PARAM_ROUTE,
            &[
                (ROUTE_INDEX, one(|o| int(o, index))),
                (ROUTE_DIRECTION, one(|o| pod(o, ID, &OUTPUT.to_ne_bytes()))),
                (ROUTE_DEVICE, one(|o| int(o, 1))),
                (4, one(|o| string(o, "analog-output-speaker"))),
                (ROUTE_PROPS, props),
                (
                    ROUTE_SAVE,
                    one(|o| pod(o, BOOL, &u32::from(save).to_ne_bytes())),
                ),
            ],
        )
    }

    /// The device's param event as PipeWire sends it.
    fn param(object: u32, route: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        message(
            &mut out,
            object,
            DEVICE_EVENT_PARAM,
            &pod_struct(|b| {
                int(b, 0);
                pod(b, ID, &PARAM_ROUTE.to_ne_bytes());
                int(b, 0);
                int(b, 1);
                b.extend(route);
            }),
        );
        out
    }

    fn routes() -> Routes {
        Routes {
            stream: None,
            retry: Retry::new(),
            read: Vec::new(),
            next: REGISTRY + 1,
            devices: HashMap::new(),
            serials: HashMap::new(),
            levels: HashMap::new(),
            wanted: HashSet::new(),
            heard: false,
        }
    }

    #[test]
    fn reads_a_route() {
        let bytes = route(3, 0.5, true, true);
        let (pod, rest) = Pod::read(&bytes).unwrap();
        assert!(rest.is_empty());
        assert_eq!(
            Route::of(pod),
            Some(Route {
                index: 3,
                direction: OUTPUT,
                device: 1,
                volumes: vec![0.5, 0.5],
                muted: true,
                save: true,
            })
        );
    }

    /// A device that appears is bound; then
    /// only a change carrying `save` is the user's – not the first level,
    /// not one restored, not another port.
    #[test]
    fn only_a_change_the_user_asked_for_is_wanted() {
        let mut routes = routes();
        let mut out = Vec::new();
        let mut global = Vec::new();
        message(
            &mut global,
            REGISTRY,
            REGISTRY_EVENT_GLOBAL,
            &pod_struct(|b| {
                int(b, 42);
                int(b, 0x1ff);
                string(b, DEVICE);
                int(b, 3);
                b.extend(pod_struct(|d| int(d, 0)));
            }),
        );
        let (id, opcode, body, _) = next_message(&global).unwrap().unwrap();
        routes.message(id, opcode, body, &mut out);
        assert_eq!(routes.devices, HashMap::from([(3, 42)]));
        let (_, _, bind, size) = next_message(&out).unwrap().unwrap();
        let mut fields = Fields::of_struct(bind);
        assert_eq!(fields.int(), Some(42));
        assert_eq!(fields.string().as_deref(), Some(DEVICE));
        assert_eq!(size, out.len());

        let hear = |routes: &mut Routes, bytes: Vec<u8>| {
            routes.read.extend(param(3, &bytes));
            routes.handle().unwrap();
            routes.take_wanted()
        };
        let wanted = HashSet::from([(42, 1)]);
        // Restored at the start, with `save` from before: a first level.
        assert!(hear(&mut routes, route(3, 0.5, false, true)).is_empty());
        assert!(hear(&mut routes, route(3, 0.3, false, false)).is_empty());
        assert_eq!(hear(&mut routes, route(3, 0.4, false, true)), wanted);
        assert_eq!(hear(&mut routes, route(3, 0.4, true, true)), wanted);
        // Heard again unchanged; then another port, with its own level.
        assert!(hear(&mut routes, route(3, 0.4, true, true)).is_empty());
        assert!(hear(&mut routes, route(4, 0.8, false, true)).is_empty());
        // A message in two reads is handled once it is whole.
        let bytes = param(3, &route(4, 0.6, false, true));
        routes.read.extend(&bytes[..20]);
        routes.handle().unwrap();
        assert!(routes.take_wanted().is_empty());
        routes.read.extend(&bytes[20..]);
        routes.handle().unwrap();
        assert_eq!(routes.take_wanted(), wanted);
        assert!(routes.read.is_empty());
    }

    /// A device's info whose routes' flag turned: they are asked for, once
    /// each time it turns.
    #[test]
    fn asks_for_the_routes_when_they_changed() {
        let mut routes = routes();
        routes.devices.insert(3, 42);
        let info = |flags: i32| {
            pod_struct(|b| {
                int(b, 42);
                pod(b, 5, &4u64.to_ne_bytes());
                b.extend(pod_struct(|d| int(d, 0)));
                b.extend(pod_struct(|p| {
                    int(p, 2);
                    pod(p, ID, &9u32.to_ne_bytes());
                    int(p, 7);
                    pod(p, ID, &PARAM_ROUTE.to_ne_bytes());
                    int(p, flags);
                }))
            })
        };
        let asked = |routes: &mut Routes, flags: i32| {
            let mut out = Vec::new();
            routes.message(3, DEVICE_EVENT_INFO, &info(flags), &mut out);
            let Some((id, opcode, body, _)) = next_message(&out).unwrap() else {
                return false;
            };
            assert_eq!((id, opcode), (3, DEVICE_ENUM_PARAMS));
            let mut fields = Fields::of_struct(body);
            assert_eq!((fields.int(), fields.id()), (Some(0), Some(PARAM_ROUTE)));
            true
        };
        assert!(asked(&mut routes, 7));
        assert!(!asked(&mut routes, 7));
        assert!(asked(&mut routes, 7 | 0x10));
        // Not a device the shell bound.
        let mut out = Vec::new();
        routes.message(4, DEVICE_EVENT_INFO, &info(0), &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn answers_a_ping() {
        let mut routes = routes();
        let mut out = Vec::new();
        let ping = pod_struct(|b| {
            int(b, 0);
            int(b, 77);
        });
        routes.message(CORE, CORE_EVENT_PING, &ping, &mut out);
        let (id, opcode, body, _) = next_message(&out).unwrap().unwrap();
        assert_eq!((id, opcode), (CORE, CORE_PONG));
        let mut fields = Fields::of_struct(body);
        assert_eq!((fields.int(), fields.int()), (Some(0), Some(77)));
    }
}

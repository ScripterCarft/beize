//! BlueZ for Beize's desktop (ADR 0035 §2, §5): bluetoothd's adapters and
//! devices, kept current by its signals – nothing is ever asked twice –, the
//! calls a user makes (power, the search, pair, connect), and BlueZ' agent
//! (`org.bluez.Agent1`): the questions a pairing asks the user, as
//! gnome-bluetooth's agent and GNOME Shell are. Over `bus` (sd-bus), on the
//! caller's loop. The shell uses it now; the settings app will use the same
//! model and hear the same signals, so both show every change the moment
//! BlueZ says it, as GNOME Shell and GNOME's settings each hold
//! gnome-bluetooth's client. Only the shell is the agent: BlueZ asks the
//! default agent for the pairings any program begins that has none of its
//! own (`org.bluez.AgentManager`), so every question of the system comes to
//! one dialog.
//!
//! **The model** holds only what is shown – per adapter its power, per
//! device its name, kind, pairing, connection, battery – in plain structs,
//! each read once from BlueZ' dictionaries and changed field by field.
//! Everything else BlueZ says is passed over without a copy: while the
//! adapter searches, most of its signals are a device's signal strength or
//! advertising data, and none of them makes the shell draw. Devices keep
//! the order BlueZ made them in, so a list never reorders under the pointer.
//!
//! bluetoothd starts only with an adapter (bluetooth.target), perhaps after
//! the shell. So BlueZ is followed by its name on the bus
//! (`NameOwnerChanged`) and never activated: the shell wakes no service for
//! hardware that is not there. When it comes, the shell subscribes to its
//! objects' changes and then reads them all (`GetManagedObjects`): a
//! service's messages arrive in the order it sent them, so the reply holds
//! every change before it and the signals every one after. When it goes,
//! its objects go with it.
//!
//! The agent registers with KeyboardDisplay – it shows codes and takes them,
//! as gnome-bluetooth's – and becomes the default agent: only while it is
//! there is the computer pairable (BlueZ' `AlwaysPairable=false`). Only
//! bluetoothd may call it: the bus lets only root send on Agent1
//! (bluetooth.conf), and calls from another name are refused. BlueZ asks one
//! thing at a time per agent (`agent.c`, `agent_has_request`). A device that
//! wants a service (`AuthorizeService`) gets it if it is paired, and is
//! trusted from then on: whoever paired it allowed it, as on macOS; an
//! unpaired one is refused.
//!
//! Pairing as gnome-bluetooth's `setup_device`: Pair, then trusted, then
//! connected. Pair and Connect wait as long as BlueZ takes: it ends them by
//! its own deadlines (its agent's 60 s, the radio's page timeout), and if
//! bluetoothd goes, the broker answers for it.
//!
//! While a list of devices is open (`browse`), the adapter searches and
//! others can find the computer, as macOS' and GNOME's Bluetooth settings
//! while they are open; both end when it closes, or with the connection
//! (BlueZ ends a client's search when it goes, its `DiscoverableTimeout`
//! the rest).

use std::os::fd::BorrowedFd;
use std::time::Duration;

use super::bus::{Bus, Error, Event as BusEvent, Value, Wait};

mod agent;
mod model;

use agent::Asked;
pub use agent::{Ask, Question, Reply};
use model::Objects;
pub use model::{Adapter, Device, Doing};

const BLUEZ: &str = "org.bluez";
const BROKER: (&str, &str, &str) = (
    "org.freedesktop.DBus",
    "/org/freedesktop/DBus",
    "org.freedesktop.DBus",
);
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const AGENT_MANAGER: &str = "org.bluez.AgentManager1";
const AGENT: &str = "org.bluez.Agent1";
/// The agent's object.
const AGENT_PATH: &str = "/io/beize/Shell/BluetoothAgent";
const CAPABILITY: &str = "KeyboardDisplay";
const REJECTED: &str = "org.bluez.Error.Rejected";
const CANCELED: &str = "org.bluez.Error.Canceled";

/// The match rules: BlueZ' owner, its objects coming and going, their
/// properties changing.
const RULES: [&str; 3] = [
    "type='signal',sender='org.freedesktop.DBus',path='/org/freedesktop/DBus',\
     interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.bluez'",
    "type='signal',sender='org.bluez',path='/',interface='org.freedesktop.DBus.ObjectManager'",
    "type='signal',sender='org.bluez',interface='org.freedesktop.DBus.Properties',\
     member='PropertiesChanged',path_namespace='/org/bluez'",
];

/// What happened, for the caller.
#[derive(Debug)]
pub enum Event {
    /// Something shown changed: adapters or devices. Once per `process`.
    Changed,
    Ask(Ask),
    /// BlueZ no longer waits for the question with this id.
    Withdrawn(u32),
    /// Pairing, connecting or disconnecting `device` ended: done, or why
    /// not. A pairing that worked goes on connecting.
    Ended {
        device: String,
        doing: Doing,
        result: Result<(), Error>,
    },
}

/// A call on its way, by what it is for.
#[derive(Debug)]
enum Call {
    Owner,
    Objects,
    Register,
    Default,
    /// A property set, or another call whose answer only the journal
    /// needs: what it was.
    Other(&'static str),
    Device(String, Doing),
}

/// BlueZ, as Beize's desktop sees it.
pub struct Bluez {
    bus: Bus,
    /// bluetoothd's unique name while it runs.
    owner: Option<String>,
    /// Each owner's calls by the owner's generation: the replies of one
    /// that went count no more.
    generation: u64,
    objects: Objects,
    calls: Vec<(u64, u64, Call)>,
    asks: Vec<Asked>,
    next_ask: u32,
    /// The adapter searching and visible for an open list.
    browsing: Option<String>,
}

impl Bluez {
    /// On the system bus: the agent's object, the matches, and BlueZ'
    /// owner asked for.
    pub fn new() -> Result<Bluez, String> {
        let mut bus = Bus::system()?;
        bus.export(AGENT_PATH, AGENT)
            .map_err(|e| format!("the agent's object: {e}"))?;
        for rule in RULES {
            bus.add_match(rule)
                .map_err(|e| format!("watching BlueZ: {e}"))?;
        }
        let mut bluez = Bluez {
            bus,
            owner: None,
            generation: 0,
            objects: Objects::default(),
            calls: Vec::new(),
            asks: Vec::new(),
            next_ask: 1,
            browsing: None,
        };
        bluez.call(
            BROKER,
            "GetNameOwner",
            &[Value::str(BLUEZ)],
            Wait::Default,
            Call::Owner,
        );
        Ok(bluez)
    }

    /// The connection, to wait on until it can be read – and written,
    /// while `wants_write`.
    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.bus.fd()
    }

    pub fn wants_write(&self) -> bool {
        self.bus.wants_write()
    }

    /// When `process` must run even if nothing arrives.
    pub fn timeout(&self) -> Option<Duration> {
        self.bus.timeout()
    }

    /// The default adapter: the lowest `hciN` (bluetoothctl's first).
    pub fn adapter(&self) -> Option<&Adapter> {
        self.objects.adapters.iter().min_by_key(|a| a.index)
    }

    /// Every adapter's devices, in the order BlueZ made them.
    pub fn devices(&self) -> &[Device] {
        &self.objects.devices
    }

    pub fn device(&self, path: &str) -> Option<&Device> {
        self.objects.device(path)
    }

    /// Handles what arrived; what happened, in order. An error: the
    /// connection is gone.
    pub fn process(&mut self) -> Result<Vec<Event>, String> {
        let arrived = self
            .bus
            .process()
            .map_err(|e| format!("the system bus: {e}"))?;
        let mut events = Vec::new();
        let mut changed = false;
        for event in arrived {
            match event {
                BusEvent::Reply { cookie, result } => {
                    changed |= self.replied(cookie, result, &mut events);
                }
                BusEvent::Signal(signal) => {
                    if signal.member == "NameOwnerChanged" {
                        let owner = signal.args.get(2).and_then(Value::as_str);
                        changed |= self.owner_is(owner.filter(|o| !o.is_empty()), &mut events);
                    } else if Some(&signal.sender) == self.owner.as_ref() {
                        changed |= self
                            .objects
                            .signal(&signal.member, &signal.path, &signal.args);
                        // The search ends with its adapter.
                        if let Some(old) = &self.browsing
                            && !self.objects.adapters.iter().any(|a| a.path == *old)
                        {
                            self.browsing = None;
                        }
                    }
                }
                BusEvent::Call(call) => self.asked(call, &mut events),
            }
        }
        if changed {
            events.insert(0, Event::Changed);
        }
        self.bus.flush();
        Ok(events)
    }

    /// Switches `adapter` on or off.
    pub fn set_powered(&mut self, adapter: &str, on: bool) {
        self.set(adapter, ADAPTER, "Powered", Value::Bool(on));
    }

    /// While a list is open, on `adapter`: it searches, and others find it.
    /// None ends both. Only for a powered adapter; what an adapter switched
    /// off was doing, BlueZ has ended.
    pub fn browse(&mut self, adapter: Option<&str>) {
        if self.browsing.as_deref() == adapter {
            return;
        }
        if let Some(old) = self.browsing.take()
            && self
                .objects
                .adapters
                .iter()
                .any(|a| a.path == old && a.powered)
        {
            self.call(
                (BLUEZ, &old, ADAPTER),
                "StopDiscovery",
                &[],
                Wait::Default,
                Call::Other("StopDiscovery"),
            );
            self.set(&old, ADAPTER, "Discoverable", Value::Bool(false));
        }
        let Some(adapter) = adapter else {
            return;
        };
        self.call(
            (BLUEZ, adapter, ADAPTER),
            "StartDiscovery",
            &[],
            Wait::Default,
            Call::Other("StartDiscovery"),
        );
        self.set(adapter, ADAPTER, "Discoverable", Value::Bool(true));
        self.browsing = Some(adapter.to_owned());
    }

    /// Pairs `device`, then trusts and connects it.
    pub fn pair(&mut self, device: &str) {
        self.device_call(device, "Pair", Doing::Pairing);
    }

    pub fn connect(&mut self, device: &str) {
        self.device_call(device, "Connect", Doing::Connecting);
    }

    pub fn disconnect(&mut self, device: &str) {
        self.device_call(device, "Disconnect", Doing::Disconnecting);
    }

    /// Answers the question `id`. One that only showed a code is gone; if
    /// dismissed, its pairing ends.
    pub fn answer(&mut self, id: u32, reply: Reply) {
        let Some(i) = self.asks.iter().position(|a| a.id == id) else {
            return;
        };
        let Asked { device, call, .. } = self.asks.remove(i);
        let Some(call) = call else {
            if reply == Reply::Cancel {
                self.call(
                    (BLUEZ, &device, DEVICE),
                    "CancelPairing",
                    &[],
                    Wait::Default,
                    Call::Other("CancelPairing"),
                );
            }
            return;
        };
        match reply {
            Reply::Yes => call.reply(&[]),
            Reply::No => call.fail(REJECTED, "Declined by the user"),
            Reply::Cancel => call.fail(CANCELED, "Dismissed by the user"),
            Reply::PinCode(pin) => call.reply(&[Value::Str(pin)]),
            Reply::Passkey(n) => call.reply(&[Value::U32(n)]),
        }
        self.bus.flush();
    }

    /// Sends Pair, Connect or Disconnect; the device shows what goes on
    /// until BlueZ answers.
    fn device_call(&mut self, path: &str, member: &str, doing: Doing) {
        if self.objects.device(path).is_none_or(|d| d.doing.is_some()) {
            return;
        }
        if self.call(
            (BLUEZ, path, DEVICE),
            member,
            &[],
            Wait::Service,
            Call::Device(path.to_owned(), doing),
        ) && let Some(d) = self.objects.device_mut(path)
        {
            d.doing = Some(doing);
        }
    }

    fn set(&mut self, path: &str, interface: &str, name: &'static str, value: Value) {
        self.call(
            (BLUEZ, path, PROPERTIES),
            "Set",
            &[
                Value::str(interface),
                Value::str(name),
                Value::variant(value),
            ],
            Wait::Default,
            Call::Other(name),
        );
    }

    /// Sends a call; false if it could not be.
    fn call(
        &mut self,
        to: (&str, &str, &str),
        member: &str,
        args: &[Value],
        wait: Wait,
        why: Call,
    ) -> bool {
        match self.bus.call_async(to, member, args, wait) {
            Ok(cookie) => {
                self.calls.push((cookie, self.generation, why));
                true
            }
            Err(e) => {
                tracing::warn!("BlueZ: {member}: {e}");
                false
            }
        }
    }

    /// A call's answer; whether something shown changed.
    fn replied(
        &mut self,
        cookie: u64,
        result: Result<Vec<Value>, Error>,
        events: &mut Vec<Event>,
    ) -> bool {
        let Some(i) = self.calls.iter().position(|(c, ..)| *c == cookie) else {
            return false;
        };
        let (_, generation, why) = self.calls.swap_remove(i);
        if generation != self.generation {
            return false;
        }
        match (why, result) {
            (Call::Owner, Ok(values)) => {
                let owner = values.first().and_then(Value::as_str).map(str::to_owned);
                return self.owner_is(owner.as_deref(), events);
            }
            // Not running: it comes with its name.
            (Call::Owner, Err(_)) => {}
            (Call::Objects, Ok(values)) => {
                self.objects = Objects::default();
                if let Some(objects) = values.first() {
                    for (path, ifaces) in objects.entries() {
                        self.objects.added(path.as_str().unwrap_or(""), ifaces);
                    }
                }
                return true;
            }
            (Call::Register, Ok(_)) => {
                self.call(
                    (BLUEZ, "/org/bluez", AGENT_MANAGER),
                    "RequestDefaultAgent",
                    &[Value::path(AGENT_PATH)],
                    Wait::Default,
                    Call::Default,
                );
            }
            (Call::Default, Ok(_)) => tracing::info!("Bluetooth agent registered"),
            (Call::Device(path, doing), result) => {
                let ok = result.is_ok();
                if let Some(d) = self.objects.device_mut(&path) {
                    d.doing = None;
                }
                if doing == Doing::Pairing && ok {
                    // As gnome-bluetooth: trusted, then connected.
                    self.set(&path, DEVICE, "Trusted", Value::Bool(true));
                    self.connect(&path);
                }
                events.push(Event::Ended {
                    device: path,
                    doing,
                    result: result.map(|_| ()),
                });
                return true;
            }
            (Call::Other(_), Ok(_)) => {}
            (Call::Objects, Err(e)) => tracing::warn!("BlueZ' objects: {e}"),
            (Call::Register | Call::Default, Err(e)) => {
                tracing::warn!("no Bluetooth agent: {e}");
            }
            (Call::Other(what), Err(e)) => tracing::warn!("BlueZ: {what}: {e}"),
        }
        false
    }

    /// bluetoothd's name has `owner` now: what the old one had goes; a new
    /// one is read and gets the agent. Whether something shown changed.
    fn owner_is(&mut self, owner: Option<&str>, events: &mut Vec<Event>) -> bool {
        if self.owner.as_deref() == owner {
            return false;
        }
        self.owner = owner.map(str::to_owned);
        self.generation += 1;
        self.calls.clear();
        self.browsing = None;
        for asked in self.asks.drain(..) {
            events.push(Event::Withdrawn(asked.id));
        }
        let had = !self.objects.adapters.is_empty() || !self.objects.devices.is_empty();
        self.objects = Objects::default();
        if self.owner.is_none() {
            tracing::info!("BlueZ gone");
            return had;
        }
        tracing::info!("BlueZ there");
        self.call(
            (BLUEZ, "/", OBJECT_MANAGER),
            "GetManagedObjects",
            &[],
            Wait::Default,
            Call::Objects,
        );
        self.call(
            (BLUEZ, "/org/bluez", AGENT_MANAGER),
            "RegisterAgent",
            &[Value::path(AGENT_PATH), Value::str(CAPABILITY)],
            Wait::Default,
            Call::Register,
        );
        had
    }
}

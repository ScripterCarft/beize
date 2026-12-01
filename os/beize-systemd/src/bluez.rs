//! BlueZ for the shell (ADR 0035 §2, §5): bluetoothd's adapters and devices
//! as its object manager says them, kept current by its signals – the shell
//! never asks again –, the calls the control center makes (power, the
//! search, pair, connect), and the shell as BlueZ' agent (`org.bluez.Agent1`):
//! the questions a pairing asks the user, as gnome-bluetooth's agent and
//! GNOME Shell's are. Over `bus` (sd-bus), on the shell's loop.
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
//! as gnome-bluetooth's – and becomes the default agent: BlueZ asks it also
//! for pairings a device begins, and only while it is there is the computer
//! pairable (BlueZ' `AlwaysPairable=false`). Only bluetoothd may call it:
//! the bus lets only root send on Agent1 (bluetooth.conf), and calls from
//! another name are refused. BlueZ asks one thing at a time per agent
//! (`agent.c`, `agent_has_request`). A device that wants a service
//! (`AuthorizeService`) gets it if it is paired, and is trusted from then
//! on: whoever paired it allowed it, as on macOS; an unpaired one is
//! refused.
//!
//! Pairing as gnome-bluetooth's `setup_device`: Pair, then trusted, then
//! connected. Pair and Connect wait as long as BlueZ takes: it ends them by
//! its own deadlines (its agent's 60 s, the radio's page timeout), and if
//! bluetoothd goes, the broker answers for it.
//!
//! While the shell's list of devices is open (`browse`), the adapter
//! searches and others can find the computer, as macOS' and GNOME's
//! Bluetooth settings while they are open; both end when it closes, or
//! with the shell's connection (BlueZ ends a client's search when it goes,
//! its `DiscoverableTimeout` the rest).

use std::collections::BTreeMap;
use std::os::fd::BorrowedFd;
use std::time::Duration;

use super::bus::{Bus, Error, Event as BusEvent, Incoming, Value, Wait};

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

/// An object's properties, by interface and name.
type Interfaces = BTreeMap<String, BTreeMap<String, Value>>;

/// An adapter, as BlueZ says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    pub path: String,
    pub address: String,
    pub powered: bool,
    /// rfkill holds it off (`PowerState` "off-blocked").
    pub blocked: bool,
    pub discovering: bool,
    pub discoverable: bool,
}

/// A device an adapter knows: paired, or found by a search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub path: String,
    pub adapter: String,
    pub address: String,
    /// The name to show: the user's, else the device's own, else its
    /// address (BlueZ' `Alias`).
    pub alias: String,
    /// It said its own name: a device that never did is no more than an
    /// address to a person.
    pub named: bool,
    /// What it is, as freedesktop's icon names ("audio-headphones",
    /// "phone"), from its class or appearance.
    pub icon: Option<String>,
    pub paired: bool,
    pub trusted: bool,
    pub connected: bool,
    /// Its signal in the last search, in dBm.
    pub rssi: Option<i16>,
}

/// What the shell asked BlueZ to do with a device, until it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Pairing,
    Connecting,
    Disconnecting,
}

/// What a pairing asks the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// Whether the device shows this code too (numeric comparison).
    Confirm(u32),
    /// Whether the device may pair, without a code ("just works", begun
    /// by the device).
    Authorize,
    /// A legacy device's PIN (before Bluetooth 2.1): up to 16 characters.
    PinCode,
    /// The six digits the device shows.
    Passkey,
    /// To type on the device: a legacy keyboard's PIN.
    ShowPinCode(String),
    /// To type on the device, with how many digits it has had so far.
    ShowPasskey { passkey: u32, entered: u16 },
}

/// A question about a device: answered with `Bluez::answer` and its id,
/// unless BlueZ withdraws it (`Event::Withdrawn`). One that only shows a
/// code is answered at once; it stays until withdrawn or the pairing ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub id: u32,
    pub device: String,
    pub question: Question,
}

/// The user's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Yes,
    /// Declined: the codes differ, or not this device.
    No,
    /// Dismissed.
    Cancel,
    PinCode(String),
    Passkey(u32),
}

/// What happened.
#[derive(Debug)]
pub enum Event {
    /// Adapters or devices changed: read them anew.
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
    Other(String),
    Device(String, Doing),
}

/// BlueZ, as the shell sees it.
pub struct Bluez {
    bus: Bus,
    /// bluetoothd's unique name while it runs.
    owner: Option<String>,
    /// Each owner's calls by the owner's generation: the replies of one
    /// that went count no more.
    generation: u64,
    objects: BTreeMap<String, Interfaces>,
    calls: Vec<(u64, u64, Call)>,
    /// What the shell asked for each device, until it ends.
    doing: BTreeMap<String, Doing>,
    /// The agent's questions not answered yet, and those that only show a
    /// code, answered, still on screen.
    asks: Vec<(u32, String, Option<Incoming>)>,
    next_ask: u32,
    /// The adapter searching and visible for the open list.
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
            objects: BTreeMap::new(),
            calls: Vec::new(),
            doing: BTreeMap::new(),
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

    /// Whether bluetoothd runs.
    pub fn running(&self) -> bool {
        self.owner.is_some()
    }

    /// The adapters, by path.
    pub fn adapters(&self) -> Vec<Adapter> {
        self.objects
            .iter()
            .filter_map(|(path, ifaces)| adapter(path, ifaces.get(ADAPTER)?))
            .collect()
    }

    /// The devices of every adapter, by path.
    pub fn devices(&self) -> Vec<Device> {
        self.objects
            .iter()
            .filter_map(|(path, ifaces)| device(path, ifaces.get(DEVICE)?))
            .collect()
    }

    /// What the shell asked for `device`, while it goes on.
    pub fn doing(&self, device: &str) -> Option<Doing> {
        self.doing.get(device).copied()
    }

    /// Handles what arrived; what changed, in order. An error: the
    /// connection is gone.
    pub fn process(&mut self) -> Result<Vec<Event>, String> {
        let arrived = self
            .bus
            .process()
            .map_err(|e| format!("the system bus: {e}"))?;
        let mut events = Vec::new();
        for event in arrived {
            match event {
                BusEvent::Reply { cookie, result } => self.replied(cookie, result, &mut events),
                BusEvent::Signal(signal) => {
                    if signal.member == "NameOwnerChanged" {
                        let owner = signal.args.get(2).and_then(Value::as_str);
                        self.owner_is(owner.filter(|o| !o.is_empty()), &mut events);
                    } else if Some(&signal.sender) == self.owner.as_ref() {
                        let changed = match signal.member.as_str() {
                            "InterfacesAdded" => added(&mut self.objects, &signal.args),
                            "InterfacesRemoved" => removed(&mut self.objects, &signal.args),
                            "PropertiesChanged" => {
                                changed(&mut self.objects, &signal.path, &signal.args)
                            }
                            _ => false,
                        };
                        if changed {
                            self.forget_gone();
                            events.push(Event::Changed);
                        }
                    }
                }
                BusEvent::Call(call) => self.asked(call, &mut events),
            }
        }
        self.bus.flush();
        Ok(events)
    }

    /// Switches `adapter` on or off.
    pub fn set_powered(&mut self, adapter: &str, on: bool) {
        self.set(adapter, ADAPTER, "Powered", Value::Bool(on));
    }

    /// While the shell's list is open, on `adapter`: it searches, and
    /// others find it. None ends both. Only for a powered adapter; what an
    /// adapter switched off was doing, BlueZ has ended.
    pub fn browse(&mut self, adapter: Option<&str>) {
        if self.browsing.as_deref() == adapter {
            return;
        }
        if let Some(old) = self.browsing.take()
            && self.adapters().iter().any(|a| a.path == old && a.powered)
        {
            self.call(
                (BLUEZ, &old, ADAPTER),
                "StopDiscovery",
                &[],
                Wait::Default,
                Call::Other("StopDiscovery".into()),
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
            Call::Other("StartDiscovery".into()),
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

    /// Ends the pairing of `device` the shell began.
    pub fn cancel_pairing(&mut self, device: &str) {
        self.call(
            (BLUEZ, device, DEVICE),
            "CancelPairing",
            &[],
            Wait::Default,
            Call::Other("CancelPairing".into()),
        );
    }

    /// Answers the question `id`; one that only showed a code is gone.
    pub fn answer(&mut self, id: u32, reply: Reply) {
        let Some(i) = self.asks.iter().position(|(a, ..)| *a == id) else {
            return;
        };
        let (_, device, call) = self.asks.remove(i);
        let Some(call) = call else {
            // It showed a code: dismissed, the pairing ends.
            if reply == Reply::Cancel {
                self.cancel_pairing(&device);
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

    fn device_call(&mut self, device: &str, member: &str, doing: Doing) {
        if self.doing.contains_key(device) {
            return;
        }
        if self.call(
            (BLUEZ, device, DEVICE),
            member,
            &[],
            Wait::Service,
            Call::Device(device.to_owned(), doing),
        ) {
            self.doing.insert(device.to_owned(), doing);
        }
    }

    fn set(&mut self, path: &str, interface: &str, name: &str, value: Value) {
        let what = format!("{name} of {path}");
        self.call(
            (BLUEZ, path, PROPERTIES),
            "Set",
            &[
                Value::str(interface),
                Value::str(name),
                Value::variant(value),
            ],
            Wait::Default,
            Call::Other(what),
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

    fn replied(&mut self, cookie: u64, result: Result<Vec<Value>, Error>, events: &mut Vec<Event>) {
        let Some(i) = self.calls.iter().position(|(c, ..)| *c == cookie) else {
            return;
        };
        let (_, generation, why) = self.calls.swap_remove(i);
        if generation != self.generation {
            return;
        }
        match (why, result) {
            (Call::Owner, Ok(values)) => {
                let owner = values.first().and_then(Value::as_str).map(str::to_owned);
                self.owner_is(owner.as_deref(), events);
            }
            // Not running: it comes with its name.
            (Call::Owner, Err(_)) => {}
            (Call::Objects, Ok(values)) => {
                self.objects = values.first().map(objects).unwrap_or_default();
                self.forget_gone();
                events.push(Event::Changed);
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
            (Call::Device(device, doing), result) => {
                self.doing.remove(&device);
                let ok = result.is_ok();
                if doing == Doing::Pairing && ok {
                    // As gnome-bluetooth: trusted, then connected.
                    self.set(&device, DEVICE, "Trusted", Value::Bool(true));
                    self.connect(&device);
                }
                events.push(Event::Ended {
                    device,
                    doing,
                    result: result.map(|_| ()),
                });
            }
            (Call::Other(_), Ok(_)) => {}
            (Call::Objects, Err(e)) => tracing::warn!("BlueZ' objects: {e}"),
            (Call::Register | Call::Default, Err(e)) => {
                tracing::warn!("no Bluetooth agent: {e}");
            }
            (Call::Other(what), Err(e)) => tracing::warn!("BlueZ: {what}: {e}"),
        }
    }

    /// bluetoothd's name has `owner` now: what the old one had goes; a new
    /// one is read and gets the agent.
    fn owner_is(&mut self, owner: Option<&str>, events: &mut Vec<Event>) {
        if self.owner.as_deref() == owner {
            return;
        }
        self.owner = owner.map(str::to_owned);
        self.generation += 1;
        self.calls.clear();
        self.doing.clear();
        self.browsing = None;
        for (id, _, call) in self.asks.drain(..) {
            drop(call);
            events.push(Event::Withdrawn(id));
        }
        if !self.objects.is_empty() {
            self.objects.clear();
            events.push(Event::Changed);
        }
        if self.owner.is_none() {
            tracing::info!("BlueZ gone");
            return;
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
    }

    /// The search ends with its adapter.
    fn forget_gone(&mut self) {
        if let Some(adapter) = &self.browsing
            && !self
                .objects
                .get(adapter)
                .is_some_and(|i| i.contains_key(ADAPTER))
        {
            self.browsing = None;
        }
    }

    /// A call to the agent.
    fn asked(&mut self, call: Incoming, events: &mut Vec<Event>) {
        if Some(&call.sender) != self.owner.as_ref() {
            call.fail(REJECTED, "Only BlueZ asks the agent");
            return;
        }
        match call.member.as_str() {
            "Release" => {
                tracing::info!("Bluetooth agent released");
                call.reply(&[]);
            }
            "Cancel" => {
                call.reply(&[]);
                for (id, _, call) in self.asks.drain(..) {
                    if let Some(call) = call {
                        call.fail(CANCELED, "Cancelled by BlueZ");
                    }
                    events.push(Event::Withdrawn(id));
                }
            }
            "AuthorizeService" => {
                let device = call.args.first().and_then(Value::as_str).unwrap_or("");
                let paired = self.devices().iter().any(|d| d.path == device && d.paired);
                if paired {
                    let device = device.to_owned();
                    call.reply(&[]);
                    self.set(&device, DEVICE, "Trusted", Value::Bool(true));
                } else {
                    tracing::info!("Bluetooth: a service refused to an unpaired device");
                    call.fail(REJECTED, "Not paired");
                }
            }
            member => {
                let Some((device, question)) = question(member, &call.args) else {
                    call.fail("org.freedesktop.DBus.Error.UnknownMethod", "No such method");
                    return;
                };
                // A code shown again (more digits typed) is the same question.
                let shown = matches!(
                    question,
                    Question::ShowPinCode(_) | Question::ShowPasskey { .. }
                );
                let id = match self
                    .asks
                    .iter()
                    .find(|(_, d, c)| shown && c.is_none() && *d == device)
                {
                    Some((id, ..)) => *id,
                    None => {
                        let id = self.next_ask;
                        self.next_ask = self.next_ask.wrapping_add(1).max(1);
                        self.asks.push((id, device.clone(), None));
                        id
                    }
                };
                if shown {
                    call.reply(&[]);
                } else if let Some(ask) = self.asks.iter_mut().find(|(a, ..)| *a == id) {
                    ask.2 = Some(call);
                }
                events.push(Event::Ask(Ask {
                    id,
                    device,
                    question,
                }));
            }
        }
    }
}

/// A call to Agent1: its device and question.
fn question(member: &str, args: &[Value]) -> Option<(String, Question)> {
    let device = args.first()?.as_str()?.to_owned();
    let number = |i: usize| args.get(i).and_then(Value::as_u64);
    let question = match member {
        "RequestConfirmation" => Question::Confirm(u32::try_from(number(1)?).ok()?),
        "RequestAuthorization" => Question::Authorize,
        "RequestPinCode" => Question::PinCode,
        "RequestPasskey" => Question::Passkey,
        "DisplayPinCode" => Question::ShowPinCode(args.get(1)?.as_str()?.to_owned()),
        "DisplayPasskey" => Question::ShowPasskey {
            passkey: u32::try_from(number(1)?).ok()?,
            entered: u16::try_from(number(2)?).ok()?,
        },
        _ => return None,
    };
    Some((device, question))
}

/// `a{oa{sa{sv}}}`: every object, its interfaces and their properties.
fn objects(value: &Value) -> BTreeMap<String, Interfaces> {
    value
        .entries()
        .filter_map(|(path, ifaces)| Some((path.as_str()?.to_owned(), interfaces(ifaces))))
        .collect()
}

/// `a{sa{sv}}`.
fn interfaces(value: &Value) -> Interfaces {
    value
        .entries()
        .filter_map(|(name, props)| Some((name.as_str()?.to_owned(), properties(props))))
        .collect()
}

/// `a{sv}`, the variants unwrapped.
fn properties(value: &Value) -> BTreeMap<String, Value> {
    value
        .entries()
        .filter_map(|(k, v)| Some((k.as_str()?.to_owned(), v.plain().clone())))
        .collect()
}

/// `InterfacesAdded(o, a{sa{sv}})`; whether anything changed.
fn added(objects: &mut BTreeMap<String, Interfaces>, args: &[Value]) -> bool {
    let [path, ifaces] = args else {
        return false;
    };
    let Some(path) = path.as_str() else {
        return false;
    };
    objects
        .entry(path.to_owned())
        .or_default()
        .extend(interfaces(ifaces));
    true
}

/// `InterfacesRemoved(o, as)`.
fn removed(objects: &mut BTreeMap<String, Interfaces>, args: &[Value]) -> bool {
    let [path, names] = args else {
        return false;
    };
    let Some(path) = path.as_str() else {
        return false;
    };
    let Some(ifaces) = objects.get_mut(path) else {
        return false;
    };
    for name in names.str_list() {
        ifaces.remove(&name);
    }
    if ifaces.is_empty() {
        objects.remove(path);
    }
    true
}

/// `PropertiesChanged(s, a{sv}, as)` of the object at `path`: changed
/// values set, invalidated ones gone (BlueZ sends values, as a rule).
fn changed(objects: &mut BTreeMap<String, Interfaces>, path: &str, args: &[Value]) -> bool {
    let [iface, values, invalidated] = args else {
        return false;
    };
    let Some(props) = iface
        .as_str()
        .and_then(|i| objects.get_mut(path)?.get_mut(i))
    else {
        return false;
    };
    props.extend(properties(values));
    for name in invalidated.str_list() {
        props.remove(&name);
    }
    true
}

fn adapter(path: &str, p: &BTreeMap<String, Value>) -> Option<Adapter> {
    let flag = |name: &str| p.get(name).and_then(Value::as_bool).unwrap_or(false);
    Some(Adapter {
        path: path.to_owned(),
        address: p.get("Address")?.as_str()?.to_owned(),
        powered: flag("Powered"),
        blocked: p.get("PowerState").and_then(Value::as_str) == Some("off-blocked"),
        discovering: flag("Discovering"),
        discoverable: flag("Discoverable"),
    })
}

fn device(path: &str, p: &BTreeMap<String, Value>) -> Option<Device> {
    let flag = |name: &str| p.get(name).and_then(Value::as_bool).unwrap_or(false);
    let address = p.get("Address")?.as_str()?.to_owned();
    Some(Device {
        path: path.to_owned(),
        adapter: p.get("Adapter")?.as_str()?.to_owned(),
        alias: p
            .get("Alias")
            .and_then(Value::as_str)
            .map_or_else(|| address.clone(), str::to_owned),
        address,
        named: p.contains_key("Name"),
        icon: p.get("Icon").and_then(Value::as_str).map(str::to_owned),
        paired: flag("Paired"),
        trusted: flag("Trusted"),
        connected: flag("Connected"),
        rssi: p
            .get("RSSI")
            .and_then(Value::as_i64)
            .and_then(|n| i16::try_from(n).ok()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(entries: Vec<(&str, Value)>) -> Value {
        Value::dict(entries)
    }

    fn ifaces(entries: Vec<(&str, Value)>) -> Value {
        Value::Array(
            "{sa{sv}}".into(),
            entries
                .into_iter()
                .map(|(k, v)| Value::Entry(Box::new(Value::str(k)), Box::new(v)))
                .collect(),
        )
    }

    const HCI0: &str = "/org/bluez/hci0";
    const PODS: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF";

    fn managed() -> BTreeMap<String, Interfaces> {
        let reply = Value::Array(
            "{oa{sa{sv}}}".into(),
            vec![
                Value::Entry(
                    Box::new(Value::path(HCI0)),
                    Box::new(ifaces(vec![(
                        ADAPTER,
                        props(vec![
                            ("Address", Value::str("00:AA:01:00:00:23")),
                            ("Powered", Value::Bool(true)),
                            ("PowerState", Value::str("on")),
                        ]),
                    )])),
                ),
                Value::Entry(
                    Box::new(Value::path(PODS)),
                    Box::new(ifaces(vec![(
                        DEVICE,
                        props(vec![
                            ("Address", Value::str("AA:BB:CC:DD:EE:FF")),
                            ("Adapter", Value::path(HCI0)),
                            ("Alias", Value::str("AirPods")),
                            ("Name", Value::str("AirPods")),
                            ("Icon", Value::str("audio-headphones")),
                            ("Paired", Value::Bool(true)),
                            ("RSSI", Value::I16(-52)),
                        ]),
                    )])),
                ),
            ],
        );
        objects(&reply)
    }

    #[test]
    fn reads_adapters_and_devices() {
        let objects = managed();
        let bluez = |o: &BTreeMap<String, Interfaces>| {
            let a: Vec<_> = o
                .iter()
                .filter_map(|(p, i)| adapter(p, i.get(ADAPTER)?))
                .collect();
            let d: Vec<_> = o
                .iter()
                .filter_map(|(p, i)| device(p, i.get(DEVICE)?))
                .collect();
            (a, d)
        };
        let (adapters, devices) = bluez(&objects);
        assert_eq!(
            adapters,
            [Adapter {
                path: HCI0.into(),
                address: "00:AA:01:00:00:23".into(),
                powered: true,
                blocked: false,
                discovering: false,
                discoverable: false,
            }]
        );
        assert_eq!(
            devices,
            [Device {
                path: PODS.into(),
                adapter: HCI0.into(),
                address: "AA:BB:CC:DD:EE:FF".into(),
                alias: "AirPods".into(),
                named: true,
                icon: Some("audio-headphones".into()),
                paired: true,
                trusted: false,
                connected: false,
                rssi: Some(-52),
            }]
        );
    }

    #[test]
    fn follows_changes_additions_and_removals() {
        let mut objects = managed();
        // Connected, the signal gone from the last search.
        assert!(changed(
            &mut objects,
            PODS,
            &[
                Value::str(DEVICE),
                props(vec![("Connected", Value::Bool(true))]),
                Value::strs(&["RSSI".into()]),
            ]
        ));
        let d = device(PODS, &objects[PODS][DEVICE]);
        assert_eq!(
            d.as_ref().map(|d| (d.connected, d.rssi)),
            Some((true, None))
        );
        // Another object's or interface's change is not ours.
        assert!(!changed(
            &mut objects,
            "/org/bluez/hci9",
            &[Value::str(ADAPTER), props(vec![]), Value::strs(&[])]
        ));
        // A device without a name: its alias is its address, as BlueZ says.
        let new = "/org/bluez/hci0/dev_11_22_33_44_55_66";
        assert!(added(
            &mut objects,
            &[
                Value::path(new),
                ifaces(vec![(
                    DEVICE,
                    props(vec![
                        ("Address", Value::str("11:22:33:44:55:66")),
                        ("Adapter", Value::path(HCI0)),
                        ("Alias", Value::str("11-22-33-44-55-66")),
                    ]),
                )]),
            ]
        ));
        let d = device(new, &objects[new][DEVICE]);
        assert_eq!(d.map(|d| d.named), Some(false));
        assert!(removed(
            &mut objects,
            &[Value::path(new), Value::strs(&[DEVICE.into()])]
        ));
        assert!(!objects.contains_key(new));
        // Switched off by rfkill.
        assert!(changed(
            &mut objects,
            HCI0,
            &[
                Value::str(ADAPTER),
                props(vec![
                    ("Powered", Value::Bool(false)),
                    ("PowerState", Value::str("off-blocked")),
                ]),
                Value::strs(&[]),
            ]
        ));
        let a = adapter(HCI0, &objects[HCI0][ADAPTER]);
        assert_eq!(a.map(|a| (a.powered, a.blocked)), Some((false, true)));
    }

    #[test]
    fn reads_the_agents_questions() {
        let dev = Value::path(PODS);
        assert_eq!(
            question("RequestConfirmation", &[dev.clone(), Value::U32(42)]),
            Some((PODS.into(), Question::Confirm(42)))
        );
        assert_eq!(
            question(
                "DisplayPasskey",
                &[dev.clone(), Value::U32(123_456), Value::U16(2)]
            ),
            Some((
                PODS.into(),
                Question::ShowPasskey {
                    passkey: 123_456,
                    entered: 2
                }
            ))
        );
        assert_eq!(
            question("DisplayPinCode", &[dev.clone(), Value::str("0000")]),
            Some((PODS.into(), Question::ShowPinCode("0000".into())))
        );
        assert_eq!(
            question("RequestPinCode", std::slice::from_ref(&dev)),
            Some((PODS.into(), Question::PinCode))
        );
        // Wrong types or another method: not a question.
        assert_eq!(
            question("RequestConfirmation", &[dev.clone(), Value::str("42")]),
            None
        );
        assert_eq!(question("Unknown", &[dev]), None);
        assert_eq!(question("RequestAuthorization", &[]), None);
    }
}

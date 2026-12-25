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
//! the shell. So BlueZ is followed by its name, never activated, its
//! objects read once and then kept by its signals (`follow`, as every
//! service Beize follows); when it goes, its objects go with it.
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
use std::time::{Duration, Instant};

use super::bus::{Bus, Error, Event as BusEvent, Value, Wait};
use super::follow::{Followed, Follower, Handled};

mod agent;
mod anew;
mod model;

use agent::Asked;
pub use agent::{Ask, Question, Reply};
use anew::{Anew, Fresh, Next};
use model::Objects;
pub use model::{Adapter, Device, Doing};

const BLUEZ: &str = "org.bluez";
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
const ALREADY_EXISTS: &str = "org.bluez.Error.AlreadyExists";
/// `Device1.Disconnected`: this computer ended the link.
const ENDED_HERE: &str = "org.bluez.Reason.Local";
const IN_PROGRESS: &str = "org.bluez.Error.InProgress";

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
    Register,
    Default,
    /// A property set, or another call whose answer only the journal
    /// needs: what it was.
    Other(&'static str),
    /// The old pairing of the device to pair anew, forgotten.
    Forget,
    Device(String, Doing),
    /// Whether the device of this Pair (its cookie) is paired though its
    /// link went (`link_gone`).
    Paired(u64),
}

/// BlueZ, as Beize's desktop sees it.
pub struct Bluez {
    bus: Bus,
    /// bluetoothd's name, its objects; each owner's calls by the
    /// follower's generation: the replies of one that went count no more.
    followed: Follower<Objects>,
    calls: Vec<(u64, u64, Call)>,
    asks: Vec<Asked>,
    next_ask: u32,
    /// The adapter searching and visible for an open list.
    browsing: Option<String>,
    /// A device forgotten to be paired anew (`pair_anew`): paired as soon
    /// as a search finds it – not only the one that was on when it was
    /// forgotten (0.5.139: the owner went back from the list and opened it
    /// again; the AirPods came as a stranger).
    anew: Option<Anew>,
    /// The Pair calls (cookies) whose device is connected.
    linked: Vec<u64>,
    /// The device just paired, connected once more if its link goes.
    fresh: Option<Fresh>,
}

impl Bluez {
    /// On the system bus: the agent's object, and BlueZ followed.
    pub fn new() -> Result<Bluez, String> {
        let mut bus = Bus::system()?;
        bus.export(AGENT_PATH, AGENT)
            .map_err(|e| format!("the agent's object: {e}"))?;
        let followed = Follower::new(&mut bus, BLUEZ, "/", "/org/bluez")?;
        // Why a link ended, which BlueZ says before "Connected" goes.
        bus.add_match(&format!(
            "type='signal',sender='{BLUEZ}',interface='{DEVICE}',member='Disconnected'"
        ))?;
        Ok(Bluez {
            bus,
            followed,
            calls: Vec::new(),
            asks: Vec::new(),
            next_ask: 1,
            browsing: None,
            anew: None,
            linked: Vec::new(),
            fresh: None,
        })
    }

    fn objects(&self) -> &Objects {
        self.followed.model()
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
        let anew = self.anew.as_ref().and_then(|a| a.timeout(Instant::now()));
        [self.bus.timeout(), self.followed.timeout(), anew]
            .into_iter()
            .flatten()
            .min()
    }

    /// The default adapter: the lowest `hciN` (bluetoothctl's first).
    pub fn adapter(&self) -> Option<&Adapter> {
        self.objects().adapters.iter().min_by_key(|a| a.index)
    }

    /// Every adapter's devices, in the order BlueZ made them.
    pub fn devices(&self) -> &[Device] {
        &self.objects().devices
    }

    pub fn device(&self, path: &str) -> Option<&Device> {
        self.objects().device(path)
    }

    /// Handles what arrived; what happened, in order. An error: the
    /// connection is gone.
    pub fn process(&mut self) -> Result<Vec<Event>, String> {
        self.followed.tick(&mut self.bus);
        let arrived = self
            .bus
            .process()
            .map_err(|e| format!("the system bus: {e}"))?;
        let mut events = Vec::new();
        let mut changed = false;
        for event in arrived {
            if let BusEvent::Signal(signal) = &event
                && signal.member == "Disconnected"
                && signal.args.first().and_then(Value::as_str) == Some(ENDED_HERE)
            {
                // Someone here disconnected it, perhaps another program.
                self.fresh.take_if(|f| f.path == signal.path);
            }
            let event = match self.followed.handle(&mut self.bus, event) {
                Handled::Took(Followed::Owner(owner)) => {
                    changed |= self.owner_is(owner.is_some(), &mut events);
                    continue;
                }
                Handled::Took(Followed::Loaded) => {
                    changed = true;
                    continue;
                }
                Handled::Took(Followed::Changed) => {
                    changed = true;
                    // The search ends with its adapter.
                    if let Some(old) = &self.browsing
                        && !self.objects().adapters.iter().any(|a| a.path == *old)
                    {
                        self.browsing = None;
                    }
                    self.paired(&mut events);
                    self.link_gone();
                    // At each signal: its object may go and come at once.
                    self.pair_found(&mut events);
                    continue;
                }
                Handled::Took(Followed::Nothing) => continue,
                Handled::Other(event) => event,
            };
            match event {
                BusEvent::Reply { cookie, result } => {
                    changed |= self.replied(cookie, result, &mut events);
                }
                BusEvent::Signal(_) => {}
                BusEvent::Call(call) => self.asked(call, &mut events),
            }
        }
        self.pair_found(&mut events);
        self.stay_connected();
        if changed {
            events.insert(0, Event::Changed);
        }
        Ok(events)
    }

    /// Ends the pairings whose device is paired now. BlueZ says so before it
    /// answers Pair, and it does not always answer: paired by the device in
    /// the same moment, it forgets the call (`device_bonding_complete`).
    fn paired(&mut self, events: &mut Vec<Event>) {
        let paired: Vec<u64> = self
            .calls
            .iter()
            .filter(|(.., call)| {
                matches!(call, Call::Device(path, Doing::Pairing)
                    if self.objects().device(path).is_some_and(|d| d.paired))
            })
            .map(|(cookie, ..)| *cookie)
            .collect();
        for cookie in paired {
            self.replied(cookie, Ok(Vec::new()), events);
        }
    }

    /// Connects the device just paired once more if its link went (`Fresh`).
    fn stay_connected(&mut self) {
        let Some(fresh) = &self.fresh else {
            return;
        };
        if fresh.lost(self.objects().device(&fresh.path), Instant::now()) {
            let path = fresh.path.clone();
            self.fresh = None;
            tracing::info!("Bluetooth: its link went after the pairing, connecting again");
            self.connect(&path);
        }
    }

    /// Asks whether a device is paired whose link went while it was paired.
    /// BlueZ stores the key, then reads the device's services, and says
    /// "Paired" and answers Pair only after that; if the link goes in
    /// between, it does neither (19.12.: "Pairing…" without an end).
    fn link_gone(&mut self) {
        let mut gone = Vec::new();
        for (cookie, _, call) in &self.calls {
            let Call::Device(path, Doing::Pairing) = call else {
                continue;
            };
            let Some(device) = self.followed.model().device(path) else {
                continue;
            };
            let linked = self.linked.iter().position(|c| c == cookie);
            match (device.connected, linked) {
                (true, None) => self.linked.push(*cookie),
                (false, Some(i)) => {
                    self.linked.swap_remove(i);
                    gone.push((*cookie, path.clone()));
                }
                _ => {}
            }
        }
        for (cookie, path) in gone {
            self.call(
                (BLUEZ, &path, PROPERTIES),
                "Get",
                &[Value::str(DEVICE), Value::str("Paired")],
                Wait::Default,
                Call::Paired(cookie),
            );
        }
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
                .objects()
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

    /// Pairs `device` anew: its old pairing – a link key the device no
    /// longer has – is forgotten (`Adapter1.RemoveDevice`), and the device
    /// is paired once a search finds it again (`browse`), which needs it to
    /// be pairable (AirPods: the case open, its button held). Until
    /// it is paired, `pairing_anew` names it; another `pair_anew` ends that.
    pub fn pair_anew(&mut self, device: &str) {
        let Some(adapter) = self.objects().device(device).map(|d| d.adapter.clone()) else {
            return;
        };
        if self.call(
            (BLUEZ, &adapter, ADAPTER),
            "RemoveDevice",
            &[Value::path(device)],
            Wait::Default,
            Call::Forget,
        ) {
            self.anew = Some(Anew::new(device));
        }
    }

    /// The device forgotten to be paired anew, until that ends.
    pub fn pairing_anew(&self) -> Option<&str> {
        self.anew.as_ref().map(|a| a.path.as_str())
    }

    /// The device to pair anew, as BlueZ has it now (`Anew::look`).
    fn pair_found(&mut self, events: &mut Vec<Event>) {
        let browsing = self.browsing.is_some();
        let Some(anew) = &mut self.anew else {
            return;
        };
        let device = self.followed.model().device(&anew.path);
        let connected = device.is_some_and(|d| d.connected);
        let Some(next) = anew.look(device, browsing, Instant::now()) else {
            return;
        };
        let path = anew.path.clone();
        match next {
            Next::Pair => {
                tracing::info!("Bluetooth: found again, pairing");
                if !self.device_call(&path, "Pair", Doing::Pairing) {
                    self.anew = None;
                }
            }
            Next::GiveUp => {
                self.anew = None;
                events.push(Event::Ended {
                    device: path,
                    doing: Doing::Pairing,
                    result: Err(Error {
                        name: String::new(),
                        message: "not found again".to_owned(),
                    }),
                });
            }
            Next::Done => {
                // The device's own pairing was the faster one, and it connects
                // by itself: a second connection beside its own ends both.
                self.anew = None;
                self.fresh = Some(Fresh::new(&path, Instant::now()));
                tracing::info!("Bluetooth: the device paired by itself");
                self.set(&path, DEVICE, "Trusted", Value::Bool(true));
                if !connected {
                    self.connect(&path);
                }
                events.push(Event::Ended {
                    device: path,
                    doing: Doing::Pairing,
                    result: Ok(()),
                });
            }
        }
    }

    /// Pairs `device`, then trusts and connects it.
    pub fn pair(&mut self, device: &str) {
        self.device_call(device, "Pair", Doing::Pairing);
    }

    pub fn connect(&mut self, device: &str) {
        self.device_call(device, "Connect", Doing::Connecting);
    }

    pub fn disconnect(&mut self, device: &str) {
        self.fresh = None;
        // A Connect still waiting ends with it (BlueZ: "canceled"): what the
        // user asked for, not a failure.
        self.calls.retain(
            |(.., call)| !matches!(call, Call::Device(p, Doing::Connecting) if p == device),
        );
        self.device_call(device, "Disconnect", Doing::Disconnecting);
    }

    /// Answers the question `id`. One that only showed a code is gone; if
    /// dismissed, its pairing ends.
    pub fn answer(&mut self, id: u32, reply: Reply) {
        let Some(i) = self.asks.iter().position(|a| a.id == id) else {
            return;
        };
        let Asked { device, call, .. } = self.asks.remove(i);
        if matches!(reply, Reply::No | Reply::Cancel)
            && let Some(anew) = &mut self.anew
        {
            anew.declined(&device);
        }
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
    }

    /// Sends Pair, Connect or Disconnect; the device shows what goes on
    /// until BlueZ answers. False if it could not be sent.
    fn device_call(&mut self, path: &str, member: &str, doing: Doing) -> bool {
        if self
            .objects()
            .device(path)
            .is_none_or(|d| d.doing.is_some())
        {
            return false;
        }
        let sent = self.call(
            (BLUEZ, path, DEVICE),
            member,
            &[],
            Wait::Service,
            Call::Device(path.to_owned(), doing),
        );
        if sent && let Some(d) = self.followed.model_mut().device_mut(path) {
            d.doing = Some(doing);
        }
        // Already connected, its link may go with the next signal.
        self.link_gone();
        sent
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
                self.calls.push((cookie, self.followed.generation(), why));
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
        self.linked.retain(|c| *c != cookie);
        if generation != self.followed.generation() {
            return false;
        }
        match (why, result) {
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
                // The device's own pairing or connection was the faster one.
                let result = match result {
                    Err(e)
                        if (doing, e.name.as_str()) == (Doing::Pairing, ALREADY_EXISTS)
                            || (doing, e.name.as_str()) == (Doing::Connecting, IN_PROGRESS) =>
                    {
                        Ok(Vec::new())
                    }
                    result => result,
                };
                let ok = result.is_ok();
                if let Some(d) = self.followed.model_mut().device_mut(&path) {
                    d.doing = None;
                    // BlueZ may say so only once it has read the services:
                    // until then it would show as a stranger nearby.
                    d.paired |= ok && doing == Doing::Pairing;
                }
                // Its link went right after the pairing: connected again
                // (`stay_connected`), or it is connected all the same.
                if doing == Doing::Connecting
                    && let Err(e) = &result
                    && let Some(fresh) = &self.fresh
                    && fresh.is(&path, Instant::now())
                {
                    tracing::info!("Bluetooth: connecting after the pairing: {e}");
                    return true;
                }
                // Its pairing anew met the device's own: not its refusal.
                if doing == Doing::Pairing
                    && let Some(anew) = self.anew.as_mut().filter(|a| a.path == path)
                {
                    if let Err(e) = &result
                        && anew.failed(&e.name, Instant::now())
                    {
                        tracing::info!("Bluetooth: pairing anew: {e}; once more");
                        return true;
                    }
                    self.anew = None;
                }
                if doing == Doing::Pairing && ok {
                    // As gnome-bluetooth: trusted, then connected.
                    self.fresh = Some(Fresh::new(&path, Instant::now()));
                    self.set(&path, DEVICE, "Trusted", Value::Bool(true));
                    self.connect(&path);
                    // The pairing made its link, which has the new key: it is
                    // connected. BlueZ answers Connect only once it has read
                    // the device's services and reached one, which took it
                    // over a minute when the device asked the same (19.12.).
                    if let Some(d) = self.followed.model_mut().device_mut(&path)
                        && d.connected
                    {
                        d.doing = None;
                    }
                }
                events.push(Event::Ended {
                    device: path,
                    doing,
                    result: result.map(|_| ()),
                });
                return true;
            }
            // Not paired: BlueZ still answers Pair itself.
            (Call::Paired(pair), Ok(values)) => {
                if values.first().and_then(|v| v.plain().as_bool()) == Some(true) {
                    return self.replied(pair, Ok(Vec::new()), events);
                }
            }
            // The device is gone, and Pair was answered before.
            (Call::Paired(_), Err(_)) => {}
            (Call::Other(_) | Call::Forget, Ok(_)) => {}
            (Call::Forget, Err(e)) => {
                tracing::warn!("BlueZ: RemoveDevice: {e}");
                self.anew = None;
                return true;
            }
            (Call::Register | Call::Default, Err(e)) => {
                tracing::warn!("no Bluetooth agent: {e}");
            }
            (Call::Other(what), Err(e)) => tracing::warn!("BlueZ: {what}: {e}"),
        }
        false
    }

    /// bluetoothd's name has a new owner, or none (`follow` emptied the
    /// model): what was asked of the old one goes; a new one gets the agent.
    /// Whether something shown changed: the model is empty now.
    fn owner_is(&mut self, there: bool, events: &mut Vec<Event>) -> bool {
        self.calls.clear();
        self.linked.clear();
        self.fresh = None;
        self.browsing = None;
        self.anew = None;
        for asked in self.asks.drain(..) {
            events.push(Event::Withdrawn(asked.id));
        }
        if !there {
            tracing::info!("BlueZ gone");
            return true;
        }
        tracing::info!("BlueZ there");
        self.call(
            (BLUEZ, "/org/bluez", AGENT_MANAGER),
            "RegisterAgent",
            &[Value::path(AGENT_PATH), Value::str(CAPABILITY)],
            Wait::Default,
            Call::Register,
        );
        true
    }
}

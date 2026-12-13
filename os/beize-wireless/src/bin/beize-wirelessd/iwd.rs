//! iwd as the service sees it: its objects, kept current by its signals –
//! each read once and then changed field by field, never read whole again
//! (ADR 0035 §5) –, and the calls the owner's table allows. iwd is followed
//! by its name on the bus and never activated (`follow`): it starts with
//! the first Wi-Fi radio (`80-beize-iwd.rules`).

use std::os::fd::BorrowedFd;
use std::time::Duration;

use beize_systemd::bus::{Bus, Error, Event, Value, Wait};
use beize_systemd::follow::{Followed, Follower, Handled, Model};
use beize_varlink::Secret;
use beize_wireless::{Connection, Known, Network, Security, Wifi};

const IWD: &str = "net.connman.iwd";
const DEVICE: &str = "net.connman.iwd.Device";
const STATION: &str = "net.connman.iwd.Station";
const NETWORK: &str = "net.connman.iwd.Network";
const KNOWN: &str = "net.connman.iwd.KnownNetwork";
const AGENT_MANAGER: &str = "net.connman.iwd.AgentManager";
const AGENT: &str = "net.connman.iwd.Agent";
/// This process' agent, for the passphrase of its own `Connect`. iwd asks
/// the agent of the call's sender – or, if the sender has none, the first
/// agent registered (`agent.c`, `get_agent`): so the agent answers only for
/// the network it was given, and cancels any other question.
const AGENT_PATH: &str = "/io/beize/wireless/agent";
/// What the agent answers when it has no passphrase (iwd's agent API).
const CANCELED: &str = "net.connman.iwd.Agent.Error.Canceled";

/// A reply to a call: its cookie, and what came.
pub type Reply = (u64, Result<Vec<Value>, Error>);

/// Why a call did not act.
pub enum Refused {
    /// No such network or saved network (any more).
    NoSuch(&'static str),
    /// iwd said no: its error.
    Iwd(Error),
    /// The bus failed.
    Bus(String),
}

struct Device {
    path: String,
    powered: bool,
    station: bool,
}

/// On the device's own object.
struct Station {
    path: String,
    state: Connection,
    scanning: bool,
}

struct Net {
    path: String,
    name: String,
    security: Option<Security>,
    connected: bool,
    known: bool,
}

struct Saved {
    path: String,
    name: String,
    security: Option<Security>,
}

#[derive(Default)]
struct Objects {
    devices: Vec<Device>,
    stations: Vec<Station>,
    networks: Vec<Net>,
    known: Vec<Saved>,
    /// The networks of the last scan in iwd's order, with their signal in
    /// 100 × dBm (`Station.GetOrderedNetworks`).
    ranked: Vec<(String, i16)>,
}

/// Followed as `follow` follows a service: a signal says whether the
/// networks' ranking is due again.
impl Model for Objects {
    fn added(&mut self, path: &str, interfaces: &Value) -> bool {
        Objects::added(self, path, interfaces);
        false
    }

    fn signal(&mut self, member: &str, path: &str, args: &[Value]) -> bool {
        Objects::signal(self, member, path, args)
    }
}

/// iwd on the system bus, on the service's loop (`main`): nothing here
/// waits. A call that acts goes out and gives its cookie; its reply comes
/// back from `process` among the replies that are not iwd's own.
pub struct Iwd {
    bus: Bus,
    followed: Follower<Objects>,
    /// `GetOrderedNetworks` under way (cookie, iwd's generation), and
    /// whether to ask again when it answers: something changed meanwhile.
    ranking: Option<(u64, u64)>,
    rank_again: bool,
    /// The network this process joins, with the passphrase it was given,
    /// while iwd may ask its agent (`connect` until `connected`).
    given: Option<(String, Secret)>,
    /// Calls only the journal needs the answer of: what they were.
    quiet: Vec<(u64, &'static str)>,
}

impl Iwd {
    /// On the system bus: the agent's object, and iwd followed.
    pub fn new() -> Result<Iwd, String> {
        let mut bus = Bus::system()?;
        bus.export(AGENT_PATH, AGENT)
            .map_err(|e| format!("the agent's object: {e}"))?;
        let followed = Follower::new(&mut bus, IWD, "/", "/net/connman/iwd")?;
        Ok(Iwd {
            bus,
            followed,
            ranking: None,
            rank_again: false,
            given: None,
            quiet: Vec::new(),
        })
    }

    /// The bus, for polkit.
    pub fn bus_mut(&mut self) -> &mut Bus {
        &mut self.bus
    }

    /// Readable when something arrived – writable, while `wants_write`.
    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.bus.fd()
    }

    pub fn wants_write(&self) -> bool {
        self.bus.wants_write()
    }

    /// When `process` must run even if the socket shows nothing: zero while
    /// sd-bus holds messages it read already, or a call's timeout.
    pub fn timeout(&self) -> Option<Duration> {
        [self.bus.timeout(), self.followed.timeout()]
            .into_iter()
            .flatten()
            .min()
    }

    /// Whether iwd's owner is known and its objects read and ranked: what
    /// a caller is shown is iwd's.
    pub fn ready(&self) -> bool {
        self.followed.ready() && self.ranking.is_none()
    }

    /// Handles what arrived; the replies that are not iwd's own, for the
    /// caller's calls. An error: the connection is gone.
    pub fn process(&mut self) -> Result<Vec<Reply>, String> {
        let mut theirs = Vec::new();
        self.followed.tick(&mut self.bus);
        for event in self.bus.process()? {
            let event = match self.followed.handle(&mut self.bus, event) {
                Handled::Took(Followed::Owner(_)) => {
                    // The old owner's ranking counts no more; the new one's
                    // objects come, then their ranking.
                    self.ranking = None;
                    self.rank_again = false;
                    continue;
                }
                Handled::Took(Followed::Loaded | Followed::Changed) => {
                    self.rank();
                    continue;
                }
                Handled::Took(Followed::Nothing) => continue,
                Handled::Other(event) => event,
            };
            match event {
                Event::Reply { cookie, result } => {
                    if self.ranking.is_some_and(|(c, _)| c == cookie) {
                        self.ranked(result);
                    } else if let Some(i) = self.quiet.iter().position(|(c, _)| *c == cookie) {
                        let (_, what) = self.quiet.swap_remove(i);
                        if let Err(e) = result {
                            eprintln!("beize-wirelessd: {what}: {e}");
                        }
                    } else {
                        theirs.push((cookie, result));
                    }
                }
                Event::Call(call) if call.interface == AGENT => {
                    let given = self.given.as_ref().map(|(n, p)| (n.as_str(), p));
                    agent_answer(call, self.followed.owner(), given);
                }
                Event::Call(call) => call.fail("org.freedesktop.DBus.Error.UnknownMethod", ""),
                Event::Signal(_) => {}
            }
        }
        Ok(theirs)
    }

    /// The Wi-Fi as shown (`Objects::wifi`).
    pub fn wifi(&self) -> Wifi {
        self.followed.model().wifi()
    }

    /// The saved network `known`: its name and security.
    pub fn saved(&self, known: &str) -> Option<(String, Security)> {
        let k = self
            .followed
            .model()
            .known
            .iter()
            .find(|k| k.path == known)?;
        Some((k.name.clone(), k.security?))
    }

    /// Look for networks; the reply's cookie.
    pub fn scan(&mut self) -> Result<u64, Refused> {
        let station = self.station()?;
        self.send((&station, STATION), "Scan", &[], Wait::Default)
    }

    /// Leave the network: as long as iwd takes.
    pub fn disconnect(&mut self) -> Result<u64, Refused> {
        let station = self.station()?;
        self.send((&station, STATION), "Disconnect", &[], Wait::Service)
    }

    pub fn forget(&mut self, known: &str) -> Result<u64, Refused> {
        if !self.followed.model().known.iter().any(|k| k.path == known) {
            return Err(Refused::NoSuch("no such saved network"));
        }
        self.send((known, KNOWN), "Forget", &[], Wait::Default)
    }

    /// Joins `network`: with a passphrase, this process' agent is
    /// registered first – iwd takes the calls of one connection in order –
    /// and answers iwd's question for this network with it, which iwd then
    /// saves. As long as iwd takes: it ends a connection by its own
    /// deadlines. `connected` follows the reply.
    pub fn connect(&mut self, network: &str, passphrase: Option<Secret>) -> Result<u64, Refused> {
        if !self
            .followed
            .model()
            .networks
            .iter()
            .any(|n| n.path == network)
        {
            return Err(Refused::NoSuch("no such network in range"));
        }
        if let Some(passphrase) = passphrase {
            self.quiet_call("RegisterAgent")?;
            self.given = Some((network.to_owned(), passphrase));
        }
        self.send((network, NETWORK), "Connect", &[], Wait::Service)
    }

    /// The join `connect` began is over: the passphrase is dropped (and
    /// erased), and iwd forgets the agent now, not only with the process.
    pub fn connected(&mut self) {
        if self.given.take().is_some() {
            let _ = self.quiet_call("UnregisterAgent");
        }
    }

    fn quiet_call(&mut self, member: &'static str) -> Result<(), Refused> {
        let cookie = self.send(
            ("/net/connman/iwd", AGENT_MANAGER),
            member,
            &[Value::path(AGENT_PATH)],
            Wait::Default,
        )?;
        self.quiet.push((cookie, member));
        Ok(())
    }

    fn station(&self) -> Result<String, Refused> {
        self.followed
            .model()
            .stations
            .first()
            .map(|s| s.path.clone())
            .ok_or(Refused::NoSuch("no Wi-Fi device"))
    }

    fn send(
        &mut self,
        (path, interface): (&str, &str),
        member: &str,
        args: &[Value],
        wait: Wait,
    ) -> Result<u64, Refused> {
        self.bus
            .call_async((IWD, path, interface), member, args, wait)
            .map_err(Refused::Bus)
    }

    /// The networks in iwd's order, asked again after a scan or a change
    /// of them; one ask at a time.
    fn rank(&mut self) {
        if self.ranking.is_some() {
            self.rank_again = true;
            return;
        }
        let Some(station) = self
            .followed
            .model()
            .stations
            .first()
            .map(|s| s.path.clone())
        else {
            self.followed.model_mut().ranked.clear();
            return;
        };
        match self.bus.call_async(
            (IWD, &station, STATION),
            "GetOrderedNetworks",
            &[],
            Wait::Default,
        ) {
            Ok(cookie) => self.ranking = Some((cookie, self.followed.generation())),
            Err(e) => eprintln!("beize-wirelessd: ranking the networks: {e}"),
        }
    }

    /// iwd's order came.
    fn ranked(&mut self, result: Result<Vec<Value>, Error>) {
        let Some((_, generation)) = self.ranking.take() else {
            return;
        };
        if generation == self.followed.generation() {
            self.followed.model_mut().ranked = match result {
                Ok(reply) => reply
                    .first()
                    .map(Value::items)
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(|pair| {
                        let fields = pair.items();
                        let path = fields.first()?.as_str()?.to_owned();
                        let signal = fields.get(1)?.as_i64()?;
                        Some((path, i16::try_from(signal).unwrap_or(i16::MIN)))
                    })
                    .collect(),
                // A station gone meanwhile: nothing to rank.
                Err(_) => Vec::new(),
            };
        }
        if std::mem::take(&mut self.rank_again) {
            self.rank();
        }
    }
}

impl Objects {
    /// The Wi-Fi as shown: the first device in station mode – switched off
    /// (rfkill) it is down and has no station (`station.c`, its netdev
    /// watch), but it is there –, its networks in iwd's order, the saved
    /// ones by name.
    pub fn wifi(&self) -> Wifi {
        let o = self;
        let Some(device) = o.devices.iter().find(|d| d.station) else {
            return Wifi::default();
        };
        let known = o
            .known
            .iter()
            .filter_map(|k| {
                Some(Known {
                    id: k.path.clone(),
                    name: k.name.clone(),
                    security: k.security?,
                })
            })
            .collect::<Vec<_>>();
        let mut wifi = Wifi {
            present: true,
            powered: device.powered,
            known,
            ..Wifi::default()
        };
        wifi.known.sort_by_key(|k| k.name.to_lowercase());
        let Some(station) = o.stations.iter().find(|s| s.path == device.path) else {
            return wifi;
        };
        let network = |n: &Net, signal: i16| {
            Some(Network {
                id: n.path.clone(),
                name: n.name.clone(),
                security: n.security?,
                signal: bars(signal),
                known: n.known,
                connected: n.connected,
            })
        };
        // The ranked ones, then any the last scan did not rank yet.
        let mut networks: Vec<Network> = o
            .ranked
            .iter()
            .filter_map(|(path, signal)| {
                let n = o.networks.iter().find(|n| n.path == *path)?;
                network(n, *signal)
            })
            .collect();
        for n in &o.networks {
            if n.path.starts_with(&station.path) && !networks.iter().any(|m| m.id == n.path) {
                networks.extend(network(n, i16::MIN));
            }
        }
        Wifi {
            connection: station.state,
            scanning: station.scanning,
            networks,
            ..wifi
        }
    }

    /// A signal of iwd's at `path`. Whether the networks' ranking is due
    /// again: one came or went, or a scan ended.
    fn signal(&mut self, member: &str, path: &str, args: &[Value]) -> bool {
        match member {
            "InterfacesAdded" => {
                let (Some(path), Some(interfaces)) =
                    (args.first().and_then(Value::as_str), args.get(1))
                else {
                    return false;
                };
                self.added(path, interfaces);
                interfaces.get(NETWORK).is_some() || interfaces.get(STATION).is_some()
            }
            "InterfacesRemoved" => {
                let (Some(path), Some(gone)) = (args.first().and_then(Value::as_str), args.get(1))
                else {
                    return false;
                };
                let gone = gone.str_list();
                let has = |name: &str| gone.iter().any(|g| g == name);
                if has(DEVICE) {
                    self.devices.retain(|d| d.path != path);
                }
                if has(STATION) {
                    self.stations.retain(|s| s.path != path);
                }
                if has(NETWORK) {
                    self.networks.retain(|n| n.path != path);
                }
                if has(KNOWN) {
                    self.known.retain(|k| k.path != path);
                }
                has(NETWORK) || has(STATION)
            }
            "PropertiesChanged" => {
                let (Some(interface), Some(changed)) =
                    (args.first().and_then(Value::as_str), args.get(1))
                else {
                    return false;
                };
                // A property whose value is gone is named here, not given
                // in `changed` (ell, as GDBus).
                let invalidated = args.get(2).map(Value::str_list).unwrap_or_default();
                self.changed(interface, path, changed, &invalidated)
            }
            _ => false,
        }
    }

    /// The object at `path` with `interfaces` (`a{sa{sv}}`) came.
    fn added(&mut self, path: &str, interfaces: &Value) {
        for (interface, properties) in interfaces.entries() {
            let Some(interface) = interface.as_str() else {
                continue;
            };
            let text = |key: &str| {
                properties
                    .get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            let flag = |key: &str| properties.get(key).and_then(Value::as_bool) == Some(true);
            match interface {
                DEVICE => self.devices.push(Device {
                    path: path.to_owned(),
                    powered: flag("Powered"),
                    station: text("Mode") == "station",
                }),
                STATION => self.stations.push(Station {
                    path: path.to_owned(),
                    state: Connection::of(&text("State")),
                    scanning: flag("Scanning"),
                }),
                NETWORK => self.networks.push(Net {
                    path: path.to_owned(),
                    name: text("Name"),
                    security: Security::of(&text("Type")),
                    connected: flag("Connected"),
                    known: properties.get("KnownNetwork").is_some(),
                }),
                KNOWN => self.known.push(Saved {
                    path: path.to_owned(),
                    name: text("Name"),
                    security: Security::of(&text("Type")),
                }),
                _ => {}
            }
        }
    }

    /// `interface` of `path` changed its properties – `changed` with their
    /// values, `invalidated` without: the fields shown. Whether the
    /// networks' ranking is due again (a scan ended).
    fn changed(
        &mut self,
        interface: &str,
        path: &str,
        changed: &Value,
        invalidated: &[String],
    ) -> bool {
        let flag = |key: &str| changed.get(key).and_then(Value::as_bool);
        match interface {
            DEVICE => {
                if let Some(d) = self.devices.iter_mut().find(|d| d.path == path) {
                    if let Some(on) = flag("Powered") {
                        d.powered = on;
                    }
                    if let Some(mode) = changed.get("Mode").and_then(Value::as_str) {
                        d.station = mode == "station";
                    }
                }
                false
            }
            STATION => {
                let Some(s) = self.stations.iter_mut().find(|s| s.path == path) else {
                    return false;
                };
                if let Some(state) = changed.get("State").and_then(Value::as_str) {
                    s.state = Connection::of(state);
                }
                flag("Scanning").is_some_and(|scanning| {
                    let ended = s.scanning && !scanning;
                    s.scanning = scanning;
                    ended
                })
            }
            NETWORK => {
                if let Some(n) = self.networks.iter_mut().find(|n| n.path == path) {
                    if let Some(connected) = flag("Connected") {
                        n.connected = connected;
                    }
                    // Saved, or forgotten: iwd then has no value for it
                    // (`network_property_get_known_network`) and names it
                    // invalidated.
                    if changed.get("KnownNetwork").is_some() {
                        n.known = true;
                    }
                    if invalidated.iter().any(|p| p == "KnownNetwork") {
                        n.known = false;
                    }
                }
                false
            }
            _ => false,
        }
    }
}

/// Answers a call to the agent: only iwd may ask, and only for the network
/// this process joins, with the passphrase it was given (`given`: that
/// network's path and passphrase); anything else is cancelled.
fn agent_answer(
    call: beize_systemd::bus::Incoming,
    owner: Option<&str>,
    given: Option<(&str, &Secret)>,
) {
    if owner != Some(call.sender.as_str()) {
        call.fail("org.freedesktop.DBus.Error.AccessDenied", "not iwd");
        return;
    }
    match agent_reply(&call.member, &call.args, given) {
        AgentReply::Passphrase(passphrase) => call.reply_secret(passphrase.expose()),
        AgentReply::Done => call.reply(&[]),
        AgentReply::Cancel => call.fail(CANCELED, "no passphrase here"),
    }
}

/// What the agent says to iwd's `member` with `args`.
enum AgentReply<'a> {
    Passphrase(&'a Secret),
    Done,
    Cancel,
}

/// `RequestPassphrase(network)` gets the passphrase only for the network
/// it was given for: iwd may ask this agent for another caller's network
/// (`get_agent`'s fallback), which must not get it.
fn agent_reply<'a>(
    member: &str,
    args: &[Value],
    given: Option<(&str, &'a Secret)>,
) -> AgentReply<'a> {
    match (member, given) {
        ("RequestPassphrase", Some((network, passphrase)))
            if args.first().and_then(Value::as_str) == Some(network) =>
        {
            AgentReply::Passphrase(passphrase)
        }
        ("Release" | "Cancel", _) => AgentReply::Done,
        _ => AgentReply::Cancel,
    }
}

/// Signal bars from 100 × dBm, by iwd's own client's steps (iwctl
/// `station.c`, `-6000`, `-6700`, `-7500`); none for a network not yet
/// ranked.
fn bars(signal: i16) -> u8 {
    match signal {
        s if s >= -6000 => 4,
        s if s >= -6700 => 3,
        s if s >= -7500 => 2,
        i16::MIN => 0,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_bars_follow_iwds_client() {
        assert_eq!(bars(-5000), 4);
        assert_eq!(bars(-6500), 3);
        assert_eq!(bars(-7000), 2);
        assert_eq!(bars(-9000), 1);
        assert_eq!(bars(i16::MIN), 0);
    }

    fn props(entries: Vec<(&str, Value)>) -> Value {
        Value::dict(entries)
    }

    #[test]
    fn objects_follow_iwds_signals() {
        let mut o = Objects::default();
        let device = "/net/connman/iwd/0/3";
        let network = "/net/connman/iwd/0/3/486f6d65_psk";
        let interfaces = Value::Array(
            "{sa{sv}}".into(),
            vec![
                Value::Entry(
                    Box::new(Value::str(DEVICE)),
                    Box::new(props(vec![
                        ("Powered", Value::Bool(true)),
                        ("Mode", Value::str("station")),
                    ])),
                ),
                Value::Entry(
                    Box::new(Value::str(STATION)),
                    Box::new(props(vec![("State", Value::str("disconnected"))])),
                ),
            ],
        );
        assert!(o.signal("InterfacesAdded", "/", &[Value::path(device), interfaces]));
        let net = Value::Array(
            "{sa{sv}}".into(),
            vec![Value::Entry(
                Box::new(Value::str(NETWORK)),
                Box::new(props(vec![
                    ("Name", Value::str("Home")),
                    ("Type", Value::str("psk")),
                    ("Connected", Value::Bool(false)),
                ])),
            )],
        );
        assert!(o.signal("InterfacesAdded", "/", &[Value::path(network), net]));
        assert_eq!(o.networks[0].name, "Home");
        assert!(!o.networks[0].known);
        // A scan's end asks for the ranking again; a state change does not.
        let scanning = |on: bool| {
            vec![
                Value::str(STATION),
                props(vec![("Scanning", Value::Bool(on))]),
                Value::Array("s".into(), vec![]),
            ]
        };
        assert!(!o.signal("PropertiesChanged", device, &scanning(true)));
        assert!(o.signal("PropertiesChanged", device, &scanning(false)));
        let connected = vec![
            Value::str(NETWORK),
            props(vec![
                ("Connected", Value::Bool(true)),
                ("KnownNetwork", Value::path("/net/connman/iwd/486f6d65_psk")),
            ]),
            Value::Array("s".into(), vec![]),
        ];
        assert!(!o.signal("PropertiesChanged", network, &connected));
        assert!(o.networks[0].connected && o.networks[0].known);
        let gone = vec![
            Value::path(network),
            Value::Array("s".into(), vec![Value::str(NETWORK)]),
        ];
        // Forgotten: iwd names the property invalidated.
        let forgotten = vec![
            Value::str(NETWORK),
            props(vec![]),
            Value::Array("s".into(), vec![Value::str("KnownNetwork")]),
        ];
        assert!(!o.signal("PropertiesChanged", network, &forgotten));
        assert!(!o.networks[0].known);
        assert!(o.signal("InterfacesRemoved", "/", &gone));
        assert!(o.networks.is_empty());
    }

    /// iwd asks this agent for another caller's network when that caller has
    /// no agent (`get_agent`): it gets no passphrase.
    #[test]
    fn the_agent_answers_only_for_its_network() {
        let secret = Secret::new("for X only".into());
        let mine = "/net/connman/iwd/0/3/58_psk";
        let other = "/net/connman/iwd/0/3/59_psk";
        let given = Some((mine, &secret));
        let ask = |network: &str| vec![Value::path(network)];
        assert!(matches!(
            agent_reply("RequestPassphrase", &ask(mine), given),
            AgentReply::Passphrase(p) if p.expose() == "for X only"
        ));
        assert!(matches!(
            agent_reply("RequestPassphrase", &ask(other), given),
            AgentReply::Cancel
        ));
        assert!(matches!(
            agent_reply("RequestPassphrase", &ask(mine), None),
            AgentReply::Cancel
        ));
        assert!(matches!(
            agent_reply("RequestPrivateKeyPassphrase", &ask(mine), given),
            AgentReply::Cancel
        ));
        assert!(matches!(
            agent_reply("Release", &[], None),
            AgentReply::Done
        ));
    }

    /// Switched off (rfkill), iwd takes the device down: its station goes,
    /// the device stays – Wi-Fi is there, and off.
    #[test]
    fn a_device_switched_off_is_there_and_off() {
        let mut o = Objects::default();
        let device = "/net/connman/iwd/0/3";
        let interfaces = Value::Array(
            "{sa{sv}}".into(),
            vec![
                Value::Entry(
                    Box::new(Value::str(DEVICE)),
                    Box::new(props(vec![
                        ("Powered", Value::Bool(true)),
                        ("Mode", Value::str("station")),
                    ])),
                ),
                Value::Entry(
                    Box::new(Value::str(STATION)),
                    Box::new(props(vec![("State", Value::str("disconnected"))])),
                ),
            ],
        );
        o.signal("InterfacesAdded", "/", &[Value::path(device), interfaces]);
        assert!(o.wifi().present && o.wifi().powered);
        let down = vec![
            Value::str(DEVICE),
            props(vec![("Powered", Value::Bool(false))]),
            Value::Array("s".into(), vec![]),
        ];
        o.signal("PropertiesChanged", device, &down);
        let gone = vec![
            Value::path(device),
            Value::Array("s".into(), vec![Value::str(STATION)]),
        ];
        o.signal("InterfacesRemoved", "/", &gone);
        let wifi = o.wifi();
        assert!(
            wifi.present && !wifi.powered && wifi.networks.is_empty(),
            "{wifi}"
        );
        assert_eq!(wifi.to_string(), "off, disconnected; 0 networks, 0 known");
    }
}

//! `beize-wireless`: Wi-Fi for Beize behind rights per action (ADR 0035 §7).
//!
//! iwd grants whoever may talk to it every method (`iwd-dbus.conf`: groups
//! `netdev` and `wheel`, no polkit), DPP among them, which hands the
//! connected network's passphrase to a device one brings along. So only
//! this service talks to iwd – Beize's bus policy for iwd lets no one else
//! – and it offers exactly what the owner's table allows, each action
//! checked with polkit for the calling process: as NetworkManager has a
//! polkit action per operation, and as macOS' control center asks
//! `airportd` over XPC. The shell is only the surface (ADR 0035 §6.3).
//!
//! `beize-wirelessd` (`src/bin`) answers at [`SOCKET`], one process per
//! connection (`beize-wireless.socket`, `Accept=yes`) like the device
//! service: `Watch` with `more` gives the Wi-Fi as it is and again whenever
//! something shown changed; `Scan`, `Connect`, `Disconnect`, `Forget` and
//! `ShowPassword` act, and `SetRadio` switches Wi-Fi or Bluetooth off and on
//! (rfkill, which systemd-rfkill keeps across restarts). By hand:
//!
//! ```sh
//! varlinkctl call --more /run/beize-wireless/io.beize.Wireless io.beize.Wireless.Watch '{}'
//! ```
//!
//! This library is what both sides share: the model and the protocol.

use std::fmt;
use std::io;
use std::os::fd::BorrowedFd;
use std::path::Path;

use beize_varlink::json::{self, Json, Object};
use beize_varlink::{Replies, Secret};

/// The service's interface.
pub const INTERFACE: &str = "io.beize.Wireless";
/// Where it listens: its own directory, as the device service's.
pub const SOCKET: &str = "/run/beize-wireless/io.beize.Wireless";
/// The longest call read: `Connect` with an object path and a passphrase
/// of at most 63 characters (WPA), each escaped up to six times as long.
pub const MAX_CALL: usize = 4096;
/// The longest reply the client takes: a crowded place's networks.
const MAX_REPLY: usize = 256 * 1024;

/// How a network is secured, as iwd names it (`Network.Type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    Open,
    /// WPA2/WPA3 Personal: a passphrase.
    Psk,
    /// WPA-Enterprise (eduroam), and Hotspot 2.0.
    Enterprise,
    Wep,
}

impl Security {
    /// From iwd's name; one it does not know yet is none of them.
    pub fn of(iwd: &str) -> Option<Security> {
        match iwd {
            "open" => Some(Security::Open),
            "psk" => Some(Security::Psk),
            "8021x" | "hotspot" => Some(Security::Enterprise),
            "wep" => Some(Security::Wep),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Security::Open => "open",
            Security::Psk => "psk",
            Security::Enterprise => "8021x",
            Security::Wep => "wep",
        }
    }
}

/// A kind of radio `SetRadio` switches: every radio of it, as GNOME's
/// airplane and Bluetooth switches (gsd-rfkill, `RFKILL_OP_CHANGE_ALL`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Radio {
    Wifi,
    Bluetooth,
}

impl Radio {
    pub fn of(name: &str) -> Option<Radio> {
        match name {
            "wifi" => Some(Radio::Wifi),
            "bluetooth" => Some(Radio::Bluetooth),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Radio::Wifi => "wifi",
            Radio::Bluetooth => "bluetooth",
        }
    }
}

/// Where the station is, as iwd says it (`Station.State`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connection {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    Roaming,
    Disconnecting,
}

impl Connection {
    pub fn of(iwd: &str) -> Connection {
        match iwd {
            "connecting" => Connection::Connecting,
            "connected" => Connection::Connected,
            "roaming" => Connection::Roaming,
            "disconnecting" => Connection::Disconnecting,
            _ => Connection::Disconnected,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Connection::Disconnected => "disconnected",
            Connection::Connecting => "connecting",
            Connection::Connected => "connected",
            Connection::Roaming => "roaming",
            Connection::Disconnecting => "disconnecting",
        }
    }
}

/// A network in range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    /// What the service knows it by (iwd's object path).
    pub id: String,
    pub name: String,
    pub security: Security,
    /// 0 to 4 bars, by iwd's own client's steps (iwctl `station.c`).
    pub signal: u8,
    /// Saved: it connects without a passphrase.
    pub known: bool,
    pub connected: bool,
}

/// A saved network, in range or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub id: String,
    pub name: String,
    pub security: Security,
}

/// The Wi-Fi as shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wifi {
    /// iwd runs and has a device in station mode.
    pub present: bool,
    pub powered: bool,
    pub connection: Connection,
    pub scanning: bool,
    /// In iwd's order (its rank: known first, then by signal); a list that
    /// is open reorders only when it opens again (ADR 0035 §7).
    pub networks: Vec<Network>,
    /// By name.
    pub known: Vec<Known>,
}

impl Wifi {
    /// The network connected to, if any.
    pub fn connected(&self) -> Option<&Network> {
        self.networks.iter().find(|n| n.connected)
    }
}

/// For the journal and the tests: `none`, or `on, connected to Home; 3
/// networks, 1 known`.
impl fmt::Display for Wifi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.present {
            return f.write_str("none");
        }
        f.write_str(if self.powered { "on" } else { "off" })?;
        match self.connected() {
            Some(n) => write!(f, ", {} to {}", self.connection.name(), n.name)?,
            None => write!(f, ", {}", self.connection.name())?,
        }
        if self.scanning {
            f.write_str(", scanning")?;
        }
        write!(
            f,
            "; {} networks, {} known",
            self.networks.len(),
            self.known.len()
        )
    }
}

/// A call to the service.
#[derive(Debug)]
pub enum Call {
    /// The Wi-Fi; with `more` again whenever something shown changed. A
    /// `oneway` call wants no reply.
    Watch {
        more: bool,
        oneway: bool,
    },
    /// Look for networks now.
    Scan,
    /// Connect to the network `network`; a new protected one with the
    /// passphrase, which iwd then saves for everyone.
    Connect {
        network: String,
        passphrase: Option<Secret>,
    },
    Disconnect,
    /// Forget the saved network `known`.
    Forget {
        known: String,
    },
    /// The saved network `known`'s passphrase.
    ShowPassword {
        known: String,
    },
    /// Every radio of `radio` on or off, until switched again – across
    /// restarts too.
    SetRadio {
        radio: Radio,
        on: bool,
    },
}

impl Call {
    /// Its polkit action (`io.beize.wireless.policy`), and whether polkit
    /// may ask the person first.
    pub fn action(&self) -> Option<(&'static str, bool)> {
        match self {
            // Seeing networks is the table's first row, with joining and
            // leaving: the person at the computer, nobody over SSH.
            Call::Watch { .. } | Call::Scan | Call::Connect { .. } | Call::Disconnect => {
                Some(("io.beize.wireless.connect", false))
            }
            Call::Forget { .. } => Some(("io.beize.wireless.forget", true)),
            Call::ShowPassword { .. } => Some(("io.beize.wireless.show-password", true)),
            Call::SetRadio { .. } => Some(("io.beize.wireless.radio", false)),
        }
    }
}

/// The call in `request`, or the Varlink error to answer with.
pub fn call(request: &str) -> Result<Call, &'static str> {
    const INVALID: &str = "org.varlink.service.InvalidParameter";
    // It may carry a passphrase: sd-json erases its copies.
    let Ok(json) = Json::parse(request, true) else {
        return Err(INVALID);
    };
    let request = json.object();
    let parameters = request.object("parameters");
    let text = |key: &str| {
        parameters
            .as_ref()
            .and_then(|p| p.str(key))
            .filter(|s| !s.is_empty())
    };
    let id = |key: &str| text(key).map(str::to_owned).ok_or(INVALID);
    match beize_varlink::method(request, INTERFACE) {
        Some("Watch") => Ok(Call::Watch {
            more: request.bool("more").unwrap_or(false),
            oneway: request.bool("oneway").unwrap_or(false),
        }),
        Some("Scan") => Ok(Call::Scan),
        Some("Connect") => Ok(Call::Connect {
            network: id("network")?,
            passphrase: text("passphrase").map(|p| Secret::new(p.to_owned())),
        }),
        Some("Disconnect") => Ok(Call::Disconnect),
        Some("Forget") => Ok(Call::Forget {
            known: id("known")?,
        }),
        Some("ShowPassword") => Ok(Call::ShowPassword {
            known: id("known")?,
        }),
        Some("SetRadio") => Ok(Call::SetRadio {
            radio: text("radio").and_then(Radio::of).ok_or(INVALID)?,
            on: parameters
                .as_ref()
                .and_then(|p| p.bool("on"))
                .ok_or(INVALID)?,
        }),
        _ => Err("org.varlink.service.MethodNotFound"),
    }
}

/// The reply to `Watch`: the Wi-Fi; `continues` while more follow.
pub fn reply(wifi: &Wifi, continues: bool) -> String {
    let networks: Vec<String> = wifi
        .networks
        .iter()
        .map(|n| {
            format!(
                "{{\"id\":{},\"name\":{},\"security\":\"{}\",\"signal\":{},\"known\":{},\
                 \"connected\":{}}}",
                json::string(&n.id),
                json::string(&n.name),
                n.security.name(),
                n.signal,
                n.known,
                n.connected
            )
        })
        .collect();
    let known: Vec<String> = wifi
        .known
        .iter()
        .map(|k| {
            format!(
                "{{\"id\":{},\"name\":{},\"security\":\"{}\"}}",
                json::string(&k.id),
                json::string(&k.name),
                k.security.name()
            )
        })
        .collect();
    format!(
        "{{\"parameters\":{{\"present\":{},\"powered\":{},\"connection\":\"{}\",\
         \"scanning\":{},\"networks\":[{}],\"known\":[{}]}}{}}}",
        wifi.present,
        wifi.powered,
        wifi.connection.name(),
        wifi.scanning,
        networks.join(","),
        known.join(","),
        if continues { ",\"continues\":true" } else { "" }
    )
}

/// The reply to a call that acted.
pub fn done_reply() -> String {
    "{\"parameters\":{}}".into()
}

/// The reply to `ShowPassword`; it carries the secret.
pub fn password_reply(passphrase: &str) -> Secret {
    let quoted = json::secret_string(passphrase);
    Secret::concat(&["{\"parameters\":{\"passphrase\":", quoted.expose(), "}}"])
}

/// An error of the interface (`NotAuthorized`, `NoSuchNetwork`, `Failed`),
/// or a Varlink one by its full name; `reason` for the journal and the
/// person.
pub fn error_reply(error: &str, reason: &str) -> String {
    if error.contains('.') {
        format!(
            "{{\"error\":{},\"parameters\":{{\"reason\":{}}}}}",
            json::string(error),
            json::string(reason)
        )
    } else {
        beize_varlink::error_message(INTERFACE, error, reason)
    }
}

/// The call's message, as the client sends it; with a passphrase, a
/// secret.
pub fn message(call: &Call) -> Secret {
    let id = |key: &str, id: &str| format!("\"{key}\":{}", json::string(id));
    let parameters = match call {
        Call::Watch { .. } => {
            let more = matches!(call, Call::Watch { more: true, .. });
            return Secret::new(format!(
                "{{\"method\":\"{INTERFACE}.Watch\",\"parameters\":{{}}{}}}",
                if more { ",\"more\":true" } else { "" }
            ));
        }
        Call::Scan | Call::Disconnect => Secret::new(String::new()),
        Call::Connect {
            network,
            passphrase,
        } => {
            let network = id("network", network);
            match passphrase {
                Some(p) => {
                    let quoted = json::secret_string(p.expose());
                    Secret::concat(&[&network, ",\"passphrase\":", quoted.expose()])
                }
                None => Secret::new(network),
            }
        }
        Call::Forget { known } | Call::ShowPassword { known } => Secret::new(id("known", known)),
        Call::SetRadio { radio, on } => {
            Secret::new(format!("\"radio\":\"{}\",\"on\":{on}", radio.name()))
        }
    };
    let method = match call {
        Call::Watch { .. } => "Watch",
        Call::Scan => "Scan",
        Call::Connect { .. } => "Connect",
        Call::Disconnect => "Disconnect",
        Call::Forget { .. } => "Forget",
        Call::ShowPassword { .. } => "ShowPassword",
        Call::SetRadio { .. } => "SetRadio",
    };
    beize_varlink::call_message(INTERFACE, method, parameters.expose())
}

/// A call refused or failed: the error's name in the interface
/// (`NotAuthorized`, `NoSuchNetwork`, `Failed`; a Varlink one by its full
/// name) and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub error: String,
    pub reason: String,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.reason.is_empty() {
            f.write_str(&self.error)
        } else {
            write!(f, "{}: {}", self.error, self.reason)
        }
    }
}

/// A reply's parameters, whether more follow – or how it was refused.
fn parsed<T>(
    text: &str,
    read: impl FnOnce(Object) -> Option<T>,
) -> Result<Result<(T, bool), Refused>, String> {
    let json = Json::parse(text, true)?;
    let reply = json.object();
    if let Some(error) = reply.str("error") {
        let error = error
            .strip_prefix(INTERFACE)
            .and_then(|e| e.strip_prefix('.'))
            .unwrap_or(error);
        let reason = reply
            .object("parameters")
            .and_then(|p| p.str("reason"))
            .unwrap_or_default();
        return Ok(Err(Refused {
            error: error.to_owned(),
            reason: reason.to_owned(),
        }));
    }
    let parameters = reply
        .object("parameters")
        .ok_or("a reply without parameters")?;
    // Service and shell are built together: what they do not both know is
    // a bug.
    let value = read(parameters).ok_or("a reply the client does not know")?;
    Ok(Ok((value, reply.bool("continues").unwrap_or(false))))
}

/// The Wi-Fi of a `Watch` reply.
fn wifi(p: Object) -> Option<Wifi> {
    let networks = p
        .objects("networks")
        .into_iter()
        .map(|n| {
            Some(Network {
                id: n.str("id")?.to_owned(),
                name: n.str("name")?.to_owned(),
                security: Security::of(n.str("security")?)?,
                signal: u8::try_from(n.unsigned("signal")?).ok()?,
                known: n.bool("known")?,
                connected: n.bool("connected")?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let known = p
        .objects("known")
        .into_iter()
        .map(|k| {
            Some(Known {
                id: k.str("id")?.to_owned(),
                name: k.str("name")?.to_owned(),
                security: Security::of(k.str("security")?)?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Wifi {
        present: p.bool("present")?,
        powered: p.bool("powered")?,
        connection: Connection::of(p.str("connection")?),
        scanning: p.bool("scanning")?,
        networks,
        known,
    })
}

/// The shell's subscription: `fd` becomes readable when the Wi-Fi changed
/// (the first time with the Wi-Fi now), then [`take`](Watch::take) it.
pub struct Watch {
    replies: Replies,
    delivered: bool,
}

impl Watch {
    /// Subscribes at the service's socket.
    pub fn new() -> io::Result<Watch> {
        Watch::at(Path::new(SOCKET))
    }

    fn at(socket: &Path) -> io::Result<Watch> {
        let call = message(&Call::Watch {
            more: true,
            oneway: false,
        });
        Ok(Watch {
            replies: Replies::send(socket, call.expose(), MAX_REPLY)?,
            delivered: false,
        })
    }

    /// Readable when something came.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.replies.fd()
    }

    /// Whether it ever gave the Wi-Fi: a service that ends before its
    /// first is broken, one that ends later was stopped and may be asked
    /// again.
    pub fn delivered(&self) -> bool {
        self.delivered
    }

    /// The newest Wi-Fi of what came, if a reply ended; an error once the
    /// service ended the subscription or refused it.
    pub fn take(&mut self) -> Result<Option<Wifi>, String> {
        let (replies, mut ended) = self.replies.take().map_err(|e| e.to_string())?;
        let mut newest = None;
        for reply in replies {
            let (now, continues) = parsed(reply.expose(), wifi)?.map_err(|r| r.to_string())?;
            newest = Some(now);
            ended |= !continues;
        }
        if newest.is_some() {
            self.delivered = true;
            // An end that came with it shows on the next turn.
            return Ok(newest);
        }
        if ended {
            return Err("the Wi-Fi service ended the subscription".into());
        }
        Ok(None)
    }
}

/// A call that acts (`Scan`, `Connect`, …), on its own connection: the
/// service answers once iwd is done, which for `Connect` may take seconds,
/// so a client with a loop waits on `fd`, then [`take`](Request::take)s
/// the outcome.
pub struct Request {
    replies: Replies,
}

impl Request {
    pub fn send(call: &Call) -> io::Result<Request> {
        Request::at(Path::new(SOCKET), call)
    }

    fn at(socket: &Path, call: &Call) -> io::Result<Request> {
        let message = message(call);
        Ok(Request {
            replies: Replies::send(socket, message.expose(), MAX_REPLY)?,
        })
    }

    /// Readable when the outcome came.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.replies.fd()
    }

    /// The outcome, once it came: done, or refused.
    pub fn take(&mut self) -> Option<Result<(), Refused>> {
        let failed = |reason: String| {
            Some(Err(Refused {
                error: "Failed".into(),
                reason,
            }))
        };
        let (replies, closed) = match self.replies.take() {
            Ok(taken) => taken,
            Err(e) => return failed(e.to_string()),
        };
        match replies.first() {
            Some(reply) => match parsed(reply.expose(), |_| Some(())) {
                Ok(outcome) => Some(outcome.map(drop)),
                Err(e) => failed(e),
            },
            None if closed => failed("the Wi-Fi service closed the connection".into()),
            None => None,
        }
    }
}

/// What an unprivileged caller sends the service before polkit is asked:
/// Varlink messages and the calls in them, read as `beize-wirelessd` reads
/// them. For the fuzzer (fuzz/) and its regression test; panics only on a
/// bug.
#[doc(hidden)]
pub fn fuzz_request(bytes: &[u8]) {
    let mut stream = bytes;
    while let Ok(Some(message)) = beize_varlink::read_message(&mut stream, MAX_CALL) {
        if let Ok(call) = call(message.expose()) {
            let _ = call.action();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Call, &'static str> {
        call(text)
    }

    #[test]
    fn reads_each_call_and_its_action() {
        let watch =
            parse("{\"method\":\"io.beize.Wireless.Watch\",\"parameters\":{},\"more\":true}")
                .unwrap();
        assert!(matches!(
            watch,
            Call::Watch {
                more: true,
                oneway: false
            }
        ));
        assert_eq!(watch.action(), Some(("io.beize.wireless.connect", false)));

        let connect = parse(
            "{\"method\":\"io.beize.Wireless.Connect\",\"parameters\":\
             {\"network\":\"/net/connman/iwd/0/3/486f6d65_psk\",\"passphrase\":\"se\\\"cret\"}}",
        )
        .unwrap();
        let Call::Connect {
            network,
            passphrase,
        } = &connect
        else {
            panic!("{connect:?}");
        };
        assert_eq!(network, "/net/connman/iwd/0/3/486f6d65_psk");
        assert_eq!(passphrase.as_ref().map(Secret::expose), Some("se\"cret"));
        assert_eq!(connect.action(), Some(("io.beize.wireless.connect", false)));

        let forget =
            parse("{\"method\":\"io.beize.Wireless.Forget\",\"parameters\":{\"known\":\"/k\"}}")
                .unwrap();
        assert_eq!(forget.action(), Some(("io.beize.wireless.forget", true)));
        let show = parse(
            "{\"method\":\"io.beize.Wireless.ShowPassword\",\"parameters\":{\"known\":\"/k\"}}",
        )
        .unwrap();
        assert_eq!(
            show.action(),
            Some(("io.beize.wireless.show-password", true))
        );
        let radio = parse(
            "{\"method\":\"io.beize.Wireless.SetRadio\",\"parameters\":\
             {\"radio\":\"bluetooth\",\"on\":false}}",
        )
        .unwrap();
        assert!(matches!(
            radio,
            Call::SetRadio {
                radio: Radio::Bluetooth,
                on: false
            }
        ));
        assert_eq!(radio.action(), Some(("io.beize.wireless.radio", false)));
    }

    /// Every input the fuzzer keeps (fuzz/corpus, and what once crashed in
    /// fuzz/regressions) runs on every test, without a fuzzer.
    #[test]
    fn fuzz_inputs_still_pass() {
        let fuzz = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz");
        let mut inputs = 0;
        for dir in ["corpus/wireless_request", "regressions/wireless_request"] {
            for entry in std::fs::read_dir(fuzz.join(dir)).into_iter().flatten() {
                fuzz_request(&std::fs::read(entry.unwrap().path()).unwrap());
                inputs += 1;
            }
        }
        assert!(inputs > 0);
    }

    #[test]
    fn refuses_what_is_not_a_call_of_it() {
        assert_eq!(
            parse("{\"method\":\"io.beize.Wireless.StartConfigurator\"}").unwrap_err(),
            "org.varlink.service.MethodNotFound"
        );
        assert_eq!(
            parse("{\"method\":\"io.beize.Devices.Watch\"}").unwrap_err(),
            "org.varlink.service.MethodNotFound"
        );
        // A radio is one the service knows, and on or off is said.
        for parameters in [
            "{\"radio\":\"wwan\",\"on\":true}",
            "{\"radio\":\"wifi\"}",
            "{\"radio\":\"wifi\",\"on\":\"yes\"}",
        ] {
            assert_eq!(
                parse(&format!(
                    "{{\"method\":\"io.beize.Wireless.SetRadio\",\"parameters\":{parameters}}}"
                ))
                .unwrap_err(),
                "org.varlink.service.InvalidParameter",
                "{parameters}"
            );
        }
        // A network to connect to is named, never empty.
        assert_eq!(
            parse("{\"method\":\"io.beize.Wireless.Connect\",\"parameters\":{\"network\":\"\"}}")
                .unwrap_err(),
            "org.varlink.service.InvalidParameter"
        );
        assert!(parse("not json").is_err());
    }

    #[test]
    fn the_client_sends_what_the_service_reads() {
        let calls = [
            Call::Watch {
                more: true,
                oneway: false,
            },
            Call::Scan,
            Call::Connect {
                network: "/net/connman/iwd/0/3/4142_psk".into(),
                passphrase: Some(Secret::new("pa\"ss\\".into())),
            },
            Call::Connect {
                network: "/n".into(),
                passphrase: None,
            },
            Call::Disconnect,
            Call::Forget { known: "/k".into() },
            Call::ShowPassword { known: "/k".into() },
            Call::SetRadio {
                radio: Radio::Wifi,
                on: true,
            },
            Call::SetRadio {
                radio: Radio::Bluetooth,
                on: false,
            },
        ];
        for sent in calls {
            let read = call(message(&sent).expose()).unwrap();
            assert_eq!(format!("{read:?}"), format!("{sent:?}"));
            if let (
                Call::Connect {
                    passphrase: Some(a),
                    ..
                },
                Call::Connect {
                    passphrase: Some(b),
                    ..
                },
            ) = (&read, &sent)
            {
                assert_eq!(a.expose(), b.expose());
            }
        }
    }

    /// The client against a service at a socket of the test's.
    #[test]
    fn follows_the_service_and_hears_its_answers() {
        use std::io::Write;
        use std::os::unix::net::UnixListener;
        let dir = std::env::temp_dir().join(format!("beize-wireless-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("io.beize.Wireless");
        let listener = UnixListener::bind(&socket).unwrap();

        let mut watch = Watch::at(&socket).unwrap();
        let (mut service, _) = listener.accept().unwrap();
        let sent = beize_varlink::read_message(&mut service, MAX_CALL)
            .unwrap()
            .unwrap();
        assert!(matches!(
            call(sent.expose()),
            Ok(Call::Watch { more: true, .. })
        ));
        assert_eq!(watch.take(), Ok(None));
        let now = Wifi {
            present: true,
            powered: true,
            connection: Connection::Connecting,
            scanning: true,
            networks: vec![Network {
                id: "/n".into(),
                name: "Café".into(),
                security: Security::Open,
                signal: 2,
                known: false,
                connected: false,
            }],
            known: vec![],
        };
        beize_varlink::write_message(&mut service, &reply(&Wifi::default(), true)).unwrap();
        beize_varlink::write_message(&mut service, &reply(&now, true)).unwrap();
        assert_eq!(watch.take(), Ok(Some(now)));
        assert!(watch.delivered());
        drop(service);
        assert!(watch.take().is_err());

        let mut request = Request::at(&socket, &Call::Disconnect).unwrap();
        let (mut service, _) = listener.accept().unwrap();
        beize_varlink::read_message(&mut service, MAX_CALL)
            .unwrap()
            .unwrap();
        assert_eq!(request.take(), None);
        let refused = error_reply("NotAuthorized", "not in a session");
        service.write_all(refused.as_bytes()).unwrap();
        service.write_all(&[0]).unwrap();
        assert_eq!(
            request.take(),
            Some(Err(Refused {
                error: "NotAuthorized".into(),
                reason: "not in a session".into()
            }))
        );
        let mut request = Request::at(&socket, &Call::Scan).unwrap();
        let (mut service, _) = listener.accept().unwrap();
        beize_varlink::write_message(&mut service, &done_reply()).unwrap();
        assert_eq!(request.take(), Some(Ok(())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replies_are_varlink_json() {
        let wifi = Wifi {
            present: true,
            powered: true,
            connection: Connection::Connected,
            scanning: false,
            networks: vec![Network {
                id: "/net/connman/iwd/0/3/4142_psk".into(),
                name: "A \"B\"".into(),
                security: Security::Psk,
                signal: 3,
                known: true,
                connected: true,
            }],
            known: vec![Known {
                id: "/net/connman/iwd/4142_psk".into(),
                name: "A \"B\"".into(),
                security: Security::Psk,
            }],
        };
        assert_eq!(
            wifi.to_string(),
            "on, connected to A \"B\"; 1 networks, 1 known"
        );
        let text = reply(&wifi, true);
        let json = Json::parse(&text, false).unwrap();
        let p = json.object().object("parameters").unwrap();
        assert_eq!(p.str("connection"), Some("connected"));
        assert_eq!(p.objects("networks")[0].str("name"), Some("A \"B\""));
        assert_eq!(p.objects("known")[0].str("security"), Some("psk"));
        assert_eq!(json.object().bool("continues"), Some(true));
        let secret = password_reply("pa\"ss");
        let json = Json::parse(secret.expose(), true).unwrap();
        let p = json.object().object("parameters").unwrap();
        assert_eq!(p.str("passphrase"), Some("pa\"ss"));
        let error = error_reply("NotAuthorized", "polkit said no");
        assert!(error.contains("io.beize.Wireless.NotAuthorized"), "{error}");
    }
}

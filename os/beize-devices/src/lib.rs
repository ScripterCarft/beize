//! `beize-devices`: Beize knows what is there (ADR 0035 §6). For sound,
//! Bluetooth and Wi-Fi each device goes through a chain – hardware there,
//! driver bound, device up, service sees it – and the control center shows
//! where it breaks, as Windows' Device Manager shows a device without a
//! driver or one that "cannot start" (Code 28, Code 10). Without the
//! hardware there is no tile.
//!
//! A system service reads the chain, not the shell (ADR 0035 §6.3): the
//! shell is only the surface, as macOS' control center asks IOKit and its
//! daemons over XPC, Windows' asks the Plug and Play service, ChromeOS' asks
//! its daemons over D-Bus. `beize-devicesd` (`src/bin`) follows udev, asks
//! libkmod and gives the chain over Varlink at [`SOCKET`]: `Watch` with
//! `more` answers with the chain now and again whenever it changed – events,
//! never polled. One process per connection (`beize-devices.socket`,
//! `Accept=yes`), as systemd's own Varlink services run. By hand:
//!
//! ```sh
//! varlinkctl call --more /run/beize-devices/io.beize.Devices io.beize.Devices.Watch '{}'
//! ```
//!
//! This library is what both sides share: the chain, the protocol and the
//! client the shell follows it with ([`Watch`]).

use std::fmt;
use std::io::{self, Read};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;

use beize_varlink::json::{self, Json, Object};

/// The service's interface.
pub const INTERFACE: &str = "io.beize.Devices";
/// Where it listens: its own directory, as the account service's.
pub const SOCKET: &str = "/run/beize-devices/io.beize.Devices";
/// The longest call read: `Watch` is some 70 bytes.
pub const MAX_CALL: usize = 4096;
/// The longest reply read: a few devices, each a few dozen bytes.
const MAX_REPLY: usize = 64 * 1024;

/// What kind of device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Sound,
    Bluetooth,
    WiFi,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Sound, Kind::Bluetooth, Kind::WiFi];

    /// Its name on the wire, in the journal and the tests.
    fn name(self) -> &'static str {
        match self {
            Kind::Sound => "sound",
            Kind::Bluetooth => "bluetooth",
            Kind::WiFi => "wifi",
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// How far a device got, worst first: the better of two devices of a kind
/// is the larger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// No driver in Beize takes it.
    NoDriver,
    /// A driver takes it, but the device is not up: it gave up.
    CannotStart,
    /// The driver registered it.
    Up,
}

impl Stage {
    const ALL: [Stage; 3] = [Stage::NoDriver, Stage::CannotStart, Stage::Up];

    /// As the control center says it.
    pub fn words(self) -> &'static str {
        match self {
            Stage::NoDriver => "No Driver",
            Stage::CannotStart => "Can't Start",
            Stage::Up => "",
        }
    }

    /// Its name on the wire: a Varlink enum's (letters, no hyphen).
    fn name(self) -> &'static str {
        match self {
            Stage::NoDriver => "noDriver",
            Stage::CannotStart => "cannotStart",
            Stage::Up => "up",
        }
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Stage::NoDriver => "no driver",
            Stage::CannotStart => "cannot start",
            Stage::Up => "up",
        })
    }
}

/// One device of a kind and how far it got.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Device {
    pub kind: Kind,
    /// Its name in `/sys`: a PCI function (`0000:00:14.3`), a USB device
    /// (`1-14`), a device without a bus by its class name (`hci0`).
    pub name: String,
    /// The driver bound, else the module that would take it.
    pub driver: Option<String>,
    pub stage: Stage,
}

/// Every device of the three kinds, in a fixed order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chain(Vec<Device>);

impl Chain {
    pub fn new(mut devices: Vec<Device>) -> Chain {
        devices.sort();
        Chain(devices)
    }

    /// How far the best device of `kind` got; `None` without one: no tile.
    pub fn stage(&self, kind: Kind) -> Option<Stage> {
        self.0
            .iter()
            .filter(|d| d.kind == kind)
            .map(|d| d.stage)
            .max()
    }
}

impl fmt::Display for Chain {
    /// For the journal and the tests: each device, or "none".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("none");
        }
        for (i, d) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{} {} ", d.kind, d.name)?;
            if let Some(driver) = &d.driver {
                write!(f, "({driver}) ")?;
            }
            write!(f, "{}", d.stage)?;
        }
        Ok(())
    }
}

/// A call the service answers.
#[derive(Debug, PartialEq, Eq)]
pub enum Call {
    /// The chain; with `more` again whenever it changed. A `oneway` call
    /// wants no reply.
    Watch { more: bool, oneway: bool },
}

/// The call in `request`, or the Varlink error it is refused with.
pub fn call(request: &str) -> Result<Call, &'static str> {
    let Ok(json) = Json::parse(request, false) else {
        return Err("org.varlink.service.InvalidParameter");
    };
    let request = json.object();
    match beize_varlink::method(request, INTERFACE) {
        Some("Watch") => Ok(Call::Watch {
            more: request.bool("more").unwrap_or(false),
            oneway: request.bool("oneway").unwrap_or(false),
        }),
        _ => Err("org.varlink.service.MethodNotFound"),
    }
}

/// The reply with `chain`; `continues` while more follow.
pub fn reply(chain: &Chain, continues: bool) -> String {
    let devices: Vec<String> = chain
        .0
        .iter()
        .map(|d| {
            let driver = d
                .driver
                .as_deref()
                .map(|driver| format!("\"driver\":{},", json::string(driver)))
                .unwrap_or_default();
            format!(
                "{{\"kind\":\"{}\",\"name\":{},{driver}\"stage\":\"{}\"}}",
                d.kind.name(),
                json::string(&d.name),
                d.stage.name()
            )
        })
        .collect();
    format!(
        "{{\"parameters\":{{\"devices\":[{}]}}{}}}",
        devices.join(","),
        if continues { ",\"continues\":true" } else { "" }
    )
}

/// An error reply: `error` names it.
pub fn error_reply(error: &str) -> String {
    format!("{{\"error\":{},\"parameters\":{{}}}}", json::string(error))
}

/// The chain in a reply and whether more follow.
fn parse_reply(text: &str) -> Result<(Chain, bool), String> {
    let json = Json::parse(text, false)?;
    let reply = json.object();
    if let Some(error) = reply.str("error") {
        return Err(error.to_owned());
    }
    let parameters = reply
        .object("parameters")
        .ok_or("a reply without parameters")?;
    let devices = parameters
        .objects("devices")
        .into_iter()
        .map(device)
        .collect::<Option<Vec<_>>>()
        .ok_or("a device the shell does not know")?;
    Ok((
        Chain::new(devices),
        reply.bool("continues").unwrap_or(false),
    ))
}

/// A device of a reply. Service and shell are built together: one they do
/// not both know is a bug.
fn device(object: Object) -> Option<Device> {
    let kind = object.str("kind")?;
    let stage = object.str("stage")?;
    Some(Device {
        kind: Kind::ALL.into_iter().find(|k| k.name() == kind)?,
        name: object.str("name")?.to_owned(),
        driver: object.str("driver").map(str::to_owned),
        stage: Stage::ALL.into_iter().find(|s| s.name() == stage)?,
    })
}

/// The shell's subscription: `fd` becomes readable when the chain changed
/// (the first time with the chain now), then [`take`](Watch::take) it.
pub struct Watch {
    stream: UnixStream,
    /// What came of a reply not yet ended.
    buffer: Vec<u8>,
    delivered: bool,
}

impl Watch {
    /// Subscribes at the service's socket.
    pub fn new() -> io::Result<Watch> {
        Watch::at(Path::new(SOCKET))
    }

    fn at(socket: &Path) -> io::Result<Watch> {
        let mut stream = UnixStream::connect(socket)?;
        // A few dozen bytes into an empty socket: written at once.
        beize_varlink::write_message(
            &mut stream,
            &format!("{{\"method\":\"{INTERFACE}.Watch\",\"parameters\":{{}},\"more\":true}}"),
        )?;
        stream.set_nonblocking(true)?;
        Ok(Watch {
            stream,
            buffer: Vec::new(),
            delivered: false,
        })
    }

    /// Readable when something came.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }

    /// Whether it ever gave a chain: a service that ends before its first
    /// is broken, one that ends later was stopped and may be asked again.
    pub fn delivered(&self) -> bool {
        self.delivered
    }

    /// The newest chain of what came, if a reply ended; an error once the
    /// service ended the subscription or refused it.
    pub fn take(&mut self) -> Result<Option<Chain>, String> {
        let mut ended = false;
        let mut chunk = [0u8; 4096];
        loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => {
                    ended = true;
                    break;
                }
                Ok(n) => self.buffer.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        let mut newest = None;
        while let Some(end) = self.buffer.iter().position(|&b| b == 0) {
            let message: Vec<u8> = self.buffer.drain(..=end).collect();
            let text = std::str::from_utf8(&message[..end]).map_err(|e| e.to_string())?;
            let (chain, continues) = parse_reply(text)?;
            newest = Some(chain);
            ended |= !continues;
        }
        if self.buffer.len() > MAX_REPLY {
            return Err("a reply too long".into());
        }
        if newest.is_some() {
            self.delivered = true;
            // An end that came with it shows on the next turn: the fd stays
            // readable.
            return Ok(newest);
        }
        if ended {
            return Err("the device service ended the subscription".into());
        }
        Ok(None)
    }
}

/// What an unprivileged caller sends the service before it answers: Varlink
/// messages and the calls in them, read as `beize-devicesd` reads them. For
/// the fuzzer (fuzz/) and its regression test; panics only on a bug.
#[doc(hidden)]
pub fn fuzz_request(bytes: &[u8]) {
    let mut stream = bytes;
    while let Ok(Some(message)) = beize_varlink::read_message(&mut stream, MAX_CALL) {
        let _ = call(message.expose());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    fn chain() -> Chain {
        Chain::new(vec![
            Device {
                kind: Kind::WiFi,
                name: "0000:00:14.3".into(),
                driver: Some("iwlwifi".into()),
                stage: Stage::CannotStart,
            },
            Device {
                kind: Kind::Sound,
                name: "1-2 \"odd\"".into(),
                driver: None,
                stage: Stage::NoDriver,
            },
            Device {
                kind: Kind::Bluetooth,
                name: "hci0".into(),
                driver: Some("hci_vhci".into()),
                stage: Stage::Up,
            },
        ])
    }

    #[test]
    fn a_reply_reads_back_as_written() {
        let chain = chain();
        assert_eq!(
            chain.to_string(),
            "sound 1-2 \"odd\" no driver, bluetooth hci0 (hci_vhci) up, \
             wifi 0000:00:14.3 (iwlwifi) cannot start"
        );
        assert_eq!(parse_reply(&reply(&chain, true)), Ok((chain.clone(), true)));
        assert_eq!(
            parse_reply(&reply(&Chain::default(), false)),
            Ok((Chain::default(), false))
        );
        assert_eq!(
            parse_reply(&error_reply("org.varlink.service.MethodNotFound")),
            Err("org.varlink.service.MethodNotFound".into())
        );
        assert!(
            parse_reply(
                "{\"parameters\":{\"devices\":[{\"kind\":\"tv\",\"name\":\"x\",\"stage\":\"up\"}]}}"
            )
            .is_err()
        );
    }

    #[test]
    fn the_best_device_of_a_kind_counts() {
        let mut devices = chain().0;
        devices.push(Device {
            kind: Kind::Sound,
            name: "0000:00:1f.3".into(),
            driver: Some("snd_hda_intel".into()),
            stage: Stage::Up,
        });
        let chain = Chain::new(devices);
        assert_eq!(chain.stage(Kind::Sound), Some(Stage::Up));
        assert_eq!(chain.stage(Kind::WiFi), Some(Stage::CannotStart));
        assert_eq!(Chain::default().stage(Kind::Sound), None);
    }

    #[test]
    fn reads_calls() {
        assert_eq!(
            call("{\"method\":\"io.beize.Devices.Watch\",\"parameters\":{},\"more\":true}"),
            Ok(Call::Watch {
                more: true,
                oneway: false
            })
        );
        // Parameters may be left out (Varlink).
        assert_eq!(
            call("{\"method\":\"io.beize.Devices.Watch\"}"),
            Ok(Call::Watch {
                more: false,
                oneway: false
            })
        );
        assert_eq!(
            call("{\"method\":\"io.beize.Devices.Load\"}"),
            Err("org.varlink.service.MethodNotFound")
        );
        assert_eq!(
            call("{\"method\":\"io.beize.Accounts.Watch\"}"),
            Err("org.varlink.service.MethodNotFound")
        );
        assert_eq!(call("{"), Err("org.varlink.service.InvalidParameter"));
    }

    /// The client against a service at a socket of the test's: the call it
    /// sends, a reply in pieces, two at once, the end.
    #[test]
    fn follows_the_service() {
        let dir = std::env::temp_dir().join(format!("beize-devices-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("io.beize.Devices");
        let listener = UnixListener::bind(&socket).unwrap();
        let mut watch = Watch::at(&socket).unwrap();
        let (mut service, _) = listener.accept().unwrap();
        let sent = beize_varlink::read_message(&mut service, MAX_CALL)
            .unwrap()
            .unwrap();
        assert_eq!(
            call(sent.expose()),
            Ok(Call::Watch {
                more: true,
                oneway: false
            })
        );
        assert_eq!(watch.take(), Ok(None));
        assert!(!watch.delivered());

        use std::io::Write;
        let first = reply(&Chain::default(), true);
        let (head, tail) = first.split_at(10);
        service.write_all(head.as_bytes()).unwrap();
        assert_eq!(watch.take(), Ok(None), "half a reply");
        service.write_all(tail.as_bytes()).unwrap();
        service.write_all(&[0]).unwrap();
        assert_eq!(watch.take(), Ok(Some(Chain::default())));
        assert!(watch.delivered());

        beize_varlink::write_message(&mut service, &reply(&Chain::default(), true)).unwrap();
        beize_varlink::write_message(&mut service, &reply(&chain(), true)).unwrap();
        assert_eq!(watch.take(), Ok(Some(chain())), "the newest of two");

        drop(service);
        assert!(watch.take().is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Every input the fuzzer keeps (fuzz/corpus, and what once crashed in
    /// fuzz/regressions) runs on every test, without a fuzzer.
    #[test]
    fn fuzz_inputs_still_pass() {
        let fuzz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz");
        let mut inputs = 0;
        for dir in ["corpus/devices_request", "regressions/devices_request"] {
            for entry in std::fs::read_dir(fuzz.join(dir)).into_iter().flatten() {
                fuzz_request(&std::fs::read(entry.unwrap().path()).unwrap());
                inputs += 1;
            }
        }
        assert!(inputs > 0);
    }
}

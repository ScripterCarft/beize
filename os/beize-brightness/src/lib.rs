//! `beize-brightness`: the brightness of external screens (ADR 0035 §5),
//! over DDC/CI – the monitor's own control, as KDE's PowerDevil, Windows'
//! Monitor Configuration API and MonitorControl on macOS set it.
//!
//! The shell is only the surface (ADR 0035 §6.3): `beize-brightnessd`
//! (`src/bin`) alone reaches the screens' I²C buses and answers at
//! [`SOCKET`], one process per connection (`beize-brightness.socket`,
//! `Accept=yes`), each call checked with polkit. `Watch` gives the screens
//! whose brightness can be set – one that does not answer is not among
//! them –, with `more` again whenever a screen came or went; `Set` sets
//! one's. A monitor says nothing when its own buttons change it, so the
//! shell asks again as the control center opens. By hand:
//!
//! ```sh
//! varlinkctl call /run/beize-brightness/io.beize.Brightness io.beize.Brightness.Watch '{}'
//! ```
//!
//! This library is what both sides share: the protocol and the client.

use std::io;
use std::os::fd::BorrowedFd;
use std::path::Path;

use beize_varlink::Replies;
use beize_varlink::follow::Following;
use beize_varlink::json::{self, Json, Object};

/// The service's interface.
pub const INTERFACE: &str = "io.beize.Brightness";
/// Where it listens: its own directory, as the device service's.
pub const SOCKET: &str = "/run/beize-brightness/io.beize.Brightness";
/// The polkit action each call needs.
pub const ACTION: &str = "io.beize.brightness.control";
/// The longest call read: `Set` is some 120 bytes.
pub const MAX_CALL: usize = 4096;
/// The longest reply read: a few screens.
const MAX_REPLY: usize = 16 * 1024;

/// A screen whose brightness can be set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    /// Its connector, as the compositor names it (`DP-1`).
    pub name: String,
    /// The brightness, 0 to `max`, in the monitor's own steps.
    pub value: u16,
    /// At least 1.
    pub max: u16,
}

/// A call the service answers.
#[derive(Debug, PartialEq, Eq)]
pub enum Call {
    /// The screens; with `more` again whenever one came or went.
    Watch { more: bool },
    /// Set `screen`'s brightness.
    Set { screen: String, value: u16 },
}

/// The call in `request`, or the Varlink error it is refused with.
pub fn call(request: &str) -> Result<Call, &'static str> {
    const INVALID: &str = "org.varlink.service.InvalidParameter";
    let json = Json::parse(request, false).map_err(|_| INVALID)?;
    let request = json.object();
    match beize_varlink::method(request, INTERFACE) {
        Some("Watch") => Ok(Call::Watch {
            more: request.bool("more").unwrap_or(false),
        }),
        Some("Set") => {
            let p = request.object("parameters").ok_or(INVALID)?;
            Ok(Call::Set {
                screen: p.str("screen").ok_or(INVALID)?.to_owned(),
                value: p
                    .unsigned("value")
                    .and_then(|v| u16::try_from(v).ok())
                    .ok_or(INVALID)?,
            })
        }
        _ => Err("org.varlink.service.MethodNotFound"),
    }
}

/// The reply with `screens`; `continues` while more follow.
pub fn reply(screens: &[Screen], continues: bool) -> String {
    let screens: Vec<String> = screens
        .iter()
        .map(|s| {
            format!(
                "{{\"name\":{},\"value\":{},\"max\":{}}}",
                json::string(&s.name),
                s.value,
                s.max
            )
        })
        .collect();
    format!(
        "{{\"parameters\":{{\"screens\":[{}]}}{}}}",
        screens.join(","),
        if continues { ",\"continues\":true" } else { "" }
    )
}

/// The reply to `Set`.
pub fn done_reply() -> String {
    "{\"parameters\":{}}".into()
}

/// An error of the interface (`NotAuthorized`, `NoSuchScreen`, `Failed`),
/// or a Varlink one by its full name.
pub fn error_reply(error: &str, reason: &str) -> String {
    if error.contains('.') {
        format!("{{\"error\":{},\"parameters\":{{}}}}", json::string(error))
    } else {
        beize_varlink::error_message(INTERFACE, error, reason)
    }
}

/// The screens in a reply – none in `Set`'s – and whether more follow.
fn parse_reply(text: &str) -> Result<(Vec<Screen>, bool), String> {
    let json = Json::parse(text, false)?;
    let reply = json.object();
    if let Some(error) = reply.str("error") {
        let reason = reply
            .object("parameters")
            .and_then(|p| p.str("reason"))
            .unwrap_or_default();
        return Err(format!("{error} {reason}").trim_end().to_owned());
    }
    let screens = reply
        .object("parameters")
        .ok_or("a reply without parameters")?
        .objects("screens")
        .into_iter()
        .map(screen)
        .collect::<Option<Vec<_>>>()
        .ok_or("a screen the client does not know")?;
    Ok((screens, reply.bool("continues").unwrap_or(false)))
}

fn screen(object: Object) -> Option<Screen> {
    let number = |key| u16::try_from(object.unsigned(key)?).ok();
    Some(Screen {
        name: object.str("name")?.to_owned(),
        value: number("value")?,
        max: number("max").filter(|&max| max > 0)?,
    })
}

/// The call's message, as the client sends it.
fn message(call: &Call) -> String {
    match call {
        Call::Watch { more } => format!(
            "{{\"method\":\"{INTERFACE}.Watch\",\"parameters\":{{}}{}}}",
            if *more { ",\"more\":true" } else { "" }
        ),
        Call::Set { screen, value } => format!(
            "{{\"method\":\"{INTERFACE}.Set\",\"parameters\":{{\"screen\":{},\"value\":{value}}}}}",
            json::string(screen)
        ),
    }
}

/// The shell's subscription to the screens (`beize_varlink::follow`).
pub type Watch = Following<Vec<Screen>>;

/// Subscribes at the service's socket, with the first `take`.
pub fn watch() -> Watch {
    let call = message(&Call::Watch { more: true });
    Following::new(Path::new(SOCKET), call, MAX_REPLY, parse_reply)
}

/// What a call brought: the screens (none for `Set`), or why it failed.
pub type Answer = Result<Vec<Screen>, String>;

/// A connection for one call after the other – a drag on the slider is
/// many –, so that each does not start a process of the service.
pub struct Connection {
    replies: Replies,
}

impl Connection {
    /// Connects and makes the first call.
    pub fn new(first: &Call) -> io::Result<Connection> {
        Connection::at(Path::new(SOCKET), first)
    }

    fn at(socket: &Path, first: &Call) -> io::Result<Connection> {
        Ok(Connection {
            replies: Replies::send(socket, &message(first), MAX_REPLY)?,
        })
    }

    /// The next call, once the one before was answered.
    pub fn call(&mut self, call: &Call) -> io::Result<()> {
        self.replies.call(&message(call))
    }

    /// Readable when the answer came.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.replies.fd()
    }

    /// The answer, once it came. An error: the connection ended.
    pub fn take(&mut self) -> Result<Option<Answer>, String> {
        let (replies, closed) = self.replies.take().map_err(|e| e.to_string())?;
        match replies.first() {
            Some(reply) => Ok(Some(
                parse_reply(reply.expose()).map(|(screens, _)| screens),
            )),
            None if closed => Err("the service closed the connection".into()),
            None => Ok(None),
        }
    }
}

/// What an unprivileged caller sends the service before polkit is asked.
/// For the fuzzer (fuzz/) and its regression test; panics only on a bug.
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

    fn set(value: u16) -> Call {
        Call::Set {
            screen: "DP-1 \"odd\"".into(),
            value,
        }
    }

    #[test]
    fn the_service_reads_what_the_client_sends() {
        for sent in [
            Call::Watch { more: true },
            Call::Watch { more: false },
            set(0),
            set(u16::MAX),
        ] {
            assert_eq!(call(&message(&sent)), Ok(sent));
        }
    }

    #[test]
    fn refuses_what_is_no_call() {
        let invalid = Err("org.varlink.service.InvalidParameter");
        assert_eq!(call("{"), invalid);
        for parameters in [
            "{}",
            "{\"screen\":\"DP-1\"}",
            "{\"screen\":\"DP-1\",\"value\":65536}",
            "{\"screen\":\"DP-1\",\"value\":-1}",
            "{\"value\":5}",
        ] {
            let text = format!("{{\"method\":\"{INTERFACE}.Set\",\"parameters\":{parameters}}}");
            assert_eq!(call(&text), invalid, "{parameters}");
        }
        assert_eq!(
            call("{\"method\":\"io.beize.Brightness.Other\"}"),
            Err("org.varlink.service.MethodNotFound")
        );
    }

    #[test]
    fn the_client_reads_what_the_service_answers() {
        let screens = vec![Screen {
            name: "DP-1".into(),
            value: 75,
            max: 100,
        }];
        assert_eq!(parse_reply(&reply(&screens, true)), Ok((screens, true)));
        assert_eq!(parse_reply(&reply(&[], false)), Ok((vec![], false)));
        assert_eq!(parse_reply(&done_reply()), Ok((vec![], false)));
        assert_eq!(
            parse_reply(&error_reply("NotAuthorized", "no")),
            Err("io.beize.Brightness.NotAuthorized no".into())
        );
        // A range of nothing would divide by zero.
        let odd = "{\"parameters\":{\"screens\":[{\"name\":\"a\",\"value\":0,\"max\":0}]}}";
        assert!(parse_reply(odd).is_err());
    }

    #[test]
    fn one_connection_carries_call_after_call() {
        let dir = std::env::temp_dir().join(format!("beize-brightness-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("socket");
        let listener = UnixListener::bind(&path).unwrap();
        let mut connection = Connection::at(&path, &set(1)).unwrap();
        let (mut service, _) = listener.accept().unwrap();
        for value in 1..4 {
            let got = beize_varlink::read_message(&mut service, MAX_CALL)
                .unwrap()
                .unwrap();
            assert_eq!(call(got.expose()), Ok(set(value)));
            assert_eq!(connection.take(), Ok(None));
            beize_varlink::write_message(&mut service, &done_reply()).unwrap();
            assert_eq!(connection.take(), Ok(Some(Ok(vec![]))));
            connection.call(&set(value + 1)).unwrap();
        }
        drop(service);
        assert!(connection.take().is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Every input the fuzzer keeps runs on every test, without a fuzzer.
    #[test]
    fn fuzz_inputs_still_pass() {
        let fuzz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz");
        let mut inputs = 0;
        for dir in [
            "corpus/brightness_request",
            "regressions/brightness_request",
        ] {
            for entry in std::fs::read_dir(fuzz.join(dir)).into_iter().flatten() {
                fuzz_request(&std::fs::read(entry.unwrap().path()).unwrap());
                inputs += 1;
            }
        }
        assert!(inputs > 0);
    }
}

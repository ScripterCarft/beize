//! The network as the menu bar, the control center (ADR 0028 §5) and the
//! greeter show it: networkd's links over Varlink (`io.systemd.Network.Describe`, which
//! anyone may call), asked again whenever networkd writes its state anew.
//!
//! When to ask is sd-network's way, as systemd's own daemons follow
//! networkd (resolved, timesyncd): inotify on its state files (sd-network
//! itself is not in libsystemd's public API). networkd's D-Bus would not
//! spare the call – its links name no kind, wired or Wi-Fi
//! (`networkd-link-bus.c`) – and its Varlink has no subscription. The call
//! goes without waiting: the answer comes on the shell's loop, so a slow
//! networkd never holds up a frame. A change while one is asked asks again
//! once the answer came, so the last state always shows. A call that fails
//! (networkd gone, its socket back without a change of its files) or a
//! watch that cannot be made is tried again by the one rule for services
//! (beize_varlink::retry), not left until the next change.

use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;
use std::time::Duration;

use beize_varlink::Replies;
use beize_varlink::json::Json;
use beize_varlink::retry::Retry;
use rustix::fs::inotify::{self, CreateFlags, WatchFlags};

const SOCKET: &str = "/run/systemd/netif/io.systemd.Network";
/// The longest answer read: a few links with their addresses and routes.
const MAX_ANSWER: usize = 1 << 20;

/// What kind of link the computer is online through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ethernet,
    WiFi,
}

/// The network now: the link it is online through, if any – else the one
/// that comes closest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub kind: Option<Kind>,
    /// Online: the link is routable.
    pub connected: bool,
}

/// Follows networkd: `fds` to wait on, then `changed` with which were
/// ready.
pub struct Watch {
    /// Without it the network shows as it was last asked.
    monitor: Option<OwnedFd>,
    /// The call under way.
    asking: Option<Replies>,
    /// Something changed while asking.
    again: bool,
    /// While asking or watching failed: when to try again.
    retry: Option<Retry>,
}

impl Default for Watch {
    fn default() -> Watch {
        Watch::new()
    }
}

impl Watch {
    /// Watches networkd and asks it for the first time.
    pub fn new() -> Watch {
        let mut watch = Watch {
            monitor: None,
            asking: None,
            again: false,
            retry: None,
        };
        watch.round();
        watch
    }

    /// Watches the files if not yet, and asks: what failed waits one pause.
    fn round(&mut self) {
        let mut why = Vec::new();
        if self.monitor.is_none() {
            match monitor() {
                Ok(monitor) => self.monitor = Some(monitor),
                Err(e) => why.push(format!("watching the network: {e}")),
            }
        }
        let asked = self.send();
        if let Err(e) = &asked {
            why.push(format!("asking networkd: {e}"));
        }
        if !why.is_empty() {
            self.failed(&why.join("; "));
        }
        // The watch alone: tried again after the pause, but networkd, which
        // was asked, does not fail – nothing greys for a moment.
        if asked.is_ok()
            && let Some(retry) = &mut self.retry
        {
            retry.answered();
        }
    }

    fn failed(&mut self, why: &str) {
        let retry = self.retry.get_or_insert_with(Retry::new);
        tracing::warn!("{why}{}", retry.failed());
    }

    /// Whether networkd fails: from a failed call until it answers
    /// (`Retry::failing`); a watch that cannot be made is tried again, but
    /// is no failure of networkd's.
    pub fn failing(&self) -> bool {
        self.retry.as_ref().is_some_and(Retry::failing)
    }

    /// Something the person did may have brought networkd: after a
    /// failure, asked at once.
    pub fn ask_now(&mut self) {
        if let Some(retry) = &mut self.retry {
            retry.ask_now();
        }
    }

    /// How long until asking again, after a failure.
    pub fn timeout(&self) -> Option<Duration> {
        self.retry
            .as_ref()
            .filter(|_| self.asking.is_none())
            .and_then(Retry::timeout)
    }

    /// The state files' watch and the answer's connection, if under way.
    pub fn fds(&self) -> (Option<BorrowedFd<'_>>, Option<BorrowedFd<'_>>) {
        (
            self.monitor.as_ref().map(AsFd::as_fd),
            self.asking.as_ref().map(Replies::fd),
        )
    }

    /// After a wait in which the state files (`changed`) or the answer
    /// (`answered`) were ready: the network, once an answer ended.
    pub fn changed(&mut self, changed: bool, answered: bool) -> Option<Status> {
        if self.asking.is_none() && self.retry.as_ref().is_some_and(Retry::due) {
            self.round();
        }
        if changed && let Some(monitor) = &self.monitor {
            let mut buffer = [0u8; 4096];
            while matches!(rustix::io::read(monitor, &mut buffer), Ok(n) if n > 0) {}
            if self.asking.is_some() {
                self.again = true;
            } else {
                self.ask();
            }
        }
        if !answered {
            return None;
        }
        let answer = match self.read() {
            Ok(None) => return None,
            Ok(Some(answer)) => parse(&answer),
            Err(e) => Err(e),
        };
        self.asking = None;
        let status = match answer {
            Ok(status) => {
                // networkd answers; without the watch it is asked again
                // all the same, but it does not fail.
                match &mut self.retry {
                    Some(_) if self.monitor.is_some() => self.retry = None,
                    Some(retry) => retry.answered(),
                    None => {}
                }
                status
            }
            Err(e) => {
                self.failed(&format!("asking networkd: {e}"));
                Status::default()
            }
        };
        if std::mem::take(&mut self.again) {
            self.ask();
        }
        Some(status)
    }

    /// Sends `Describe`; a networkd that cannot be asked is asked again
    /// after a pause.
    fn ask(&mut self) {
        if let Err(e) = self.send() {
            self.failed(&format!("asking networkd: {e}"));
        }
    }

    fn send(&mut self) -> Result<(), String> {
        let call = beize_varlink::call_message("io.systemd.Network", "Describe", "");
        let replies = Replies::send(Path::new(SOCKET), call.expose(), MAX_ANSWER)
            .map_err(|e| format!("{SOCKET}: {e}"))?;
        self.asking = Some(replies);
        Ok(())
    }

    /// The answer, once it ended.
    fn read(&mut self) -> Result<Option<String>, String> {
        let Some(asking) = &mut self.asking else {
            return Ok(None);
        };
        let (replies, closed) = asking.take().map_err(|e| e.to_string())?;
        match replies.first() {
            Some(answer) => Ok(Some(answer.expose().to_owned())),
            None if closed => Err("networkd closed the connection".into()),
            None => Ok(None),
        }
    }
}

/// Watches what sd-network's monitor watches (sd-network.c): the links'
/// files, which networkd replaces by renaming, and its overall state.
fn monitor() -> Result<OwnedFd, String> {
    let fd =
        inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).map_err(|e| e.to_string())?;
    for (dir, flags) in [
        (
            "/run/systemd/netif/links/",
            WatchFlags::MOVED_TO | WatchFlags::DELETE,
        ),
        ("/run/systemd/netif/", WatchFlags::MOVED_TO),
    ] {
        inotify::add_watch(&fd, dir, flags).map_err(|e| format!("{dir}: {e}"))?;
    }
    Ok(fd)
}

/// The network in `Describe`'s answer.
fn parse(answer: &str) -> Result<Status, String> {
    let json = Json::parse(answer, false)?;
    let reply = json.object();
    if let Some(error) = reply.str("error") {
        return Err(error.into());
    }
    let parameters = reply.object("parameters").ok_or("no parameters")?;
    let mut best: Option<(u8, Kind)> = None;
    for link in parameters.objects("Interfaces") {
        // Virtual links – bridges, veth, tunnels – name their kind: they
        // are no way online of their own (docker0 is routable without an
        // uplink).
        if link.str("Kind").is_some() {
            continue;
        }
        let kind = match link.str("Type") {
            Some("ether") => Kind::Ethernet,
            Some("wlan") => Kind::WiFi,
            _ => continue,
        };
        // How far the link is: routable is online.
        let rank = match link.str("OperationalState") {
            Some("routable") => 3,
            Some("degraded") => 2,
            Some("carrier" | "degraded-carrier") => 1,
            _ => 0,
        };
        // As far online both: the cable, as its route comes first
        // (metric 100 against Wi-Fi's 600, 80-beize-wlan.network).
        if best.is_none_or(|(r, k)| (rank, kind == Kind::Ethernet) > (r, k == Kind::Ethernet)) {
            best = Some((rank, kind));
        }
    }
    Ok(Status {
        kind: best.map(|(_, kind)| kind),
        connected: best.is_some_and(|(rank, _)| rank == 3),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_link_furthest_online() {
        let answer = r#"{"parameters":{"Interfaces":[
            {"Type":"loopback","OperationalState":"carrier"},
            {"Type":"ether","Kind":"bridge","OperationalState":"routable"},
            {"Type":"ether","OperationalState":"no-carrier"},
            {"Type":"wlan","OperationalState":"routable"}]}}"#;
        assert_eq!(
            parse(answer),
            Ok(Status {
                kind: Some(Kind::WiFi),
                connected: true
            })
        );
        let wired = r#"{"parameters":{"Interfaces":[
            {"Type":"ether","OperationalState":"carrier"}]}}"#;
        assert_eq!(
            parse(wired),
            Ok(Status {
                kind: Some(Kind::Ethernet),
                connected: false
            })
        );
        let both = r#"{"parameters":{"Interfaces":[
            {"Type":"wlan","OperationalState":"routable"},
            {"Type":"ether","OperationalState":"routable"}]}}"#;
        assert_eq!(parse(both).map(|s| s.kind), Ok(Some(Kind::Ethernet)));
        assert!(parse(r#"{"error":"io.systemd.System","parameters":{}}"#).is_err());
    }
}

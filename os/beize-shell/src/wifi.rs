//! Wi-Fi in the control center (ADR 0035 §7): `beize-wireless` – the only
//! client of iwd, which checks every action with polkit – on the shell's
//! loop. The shell is only the surface: what the network tile and its list
//! show, what a press there does, and the password dialog.
//!
//! Wi-Fi has no tile of its own: the network tile shows how the computer
//! is online (the cable first, as its route) and opens the list of Wi-Fi
//! networks, as Windows 11's quick settings and GNOME's. The list: the
//! saved networks in range, then the others, in iwd's order (its rank: the
//! known by when they were used, then by signal); it does not reorder
//! under the pointer while it is open, since the service sends iwd's order
//! only after a scan. A scan runs when the list opens, as macOS' Wi-Fi
//! menu scans while it is open.
//!
//! A press on a network joins it, on the connected one leaves it (as a
//! paired Bluetooth device's row). A protected network not saved yet asks
//! for its password in a dialog first, as macOS and GNOME; the password
//! goes to the service on the call to join, and from there straight to
//! iwd, which saves it for everyone (ADR 0035 §7). iwd says only "Failed"
//! when a password is wrong (`station.c`), and asks for it again on the
//! next try (`network_connect_failed`): so a protected network that fails
//! asks again, with a note, as GNOME does. Enterprise networks (eduroam)
//! and WEP need settings the control center has not: their rows say so.
//!
//! Forgetting a network and showing its password come with the settings,
//! as on macOS (Wi-Fi settings, Keychain): the service has them already.
//!
//! The tile's button switches Wi-Fi off and on, and Bluetooth's tile its
//! radio (`switch`): through the same service, which blocks every radio of
//! the kind in the kernel's rfkill – off stays off across restarts
//! (systemd-rfkill), as GNOME's switches through gsd-rfkill.
//!
//! The journal: the user's own networks by name, others – the neighbours' –
//! only how many; never a password.

use std::fmt;
use std::os::fd::BorrowedFd;

use beize_ui::dialog::{self, Dialog, Note};
use beize_ui::field::Field;
use beize_ui::text::printable;
use beize_ui::{App, Appearance, Events, Overlay, WindowId};
use beize_varlink::Secret;
use beize_wireless::{Call, Connection, Network, Radio, Refused, Request, Security, Watch};
use tracing::{info, warn};

use crate::control_center::{Row, heading, line};

/// The other networks the list shows at most, the first in iwd's order: in
/// a city dozens are in range, and the control center stays within a
/// small screen. A list that scrolls is the facelift's (Phase D).
const OTHERS: usize = 8;

const KNOWN_NETWORKS: &str = "Known Networks";
const OTHER_NETWORKS: &str = "Other Networks";

/// What a WPA password may be (iwd, `crypto_psk_from_passphrase`): 8 to 63
/// characters, or the key itself as 64 hex digits.
fn password_fits(password: &str) -> bool {
    let n = password.chars().count();
    (8..=63).contains(&n) || (n == 64 && password.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Wi-Fi now, as the control center shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Now {
    /// The service has a Wi-Fi device.
    pub present: bool,
    pub powered: bool,
    /// The network connected to, and its signal, 0 to 4.
    pub connected: Option<(String, u8)>,
    pub rows: Vec<Row>,
}

impl fmt::Display for Now {
    /// For the journal and the tests: `none`, `off`, or `on; connected to
    /// Home; known Home; others 3`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.present {
            return f.write_str("none");
        }
        f.write_str(if self.powered { "on" } else { "off" })?;
        if let Some((name, _)) = &self.connected {
            write!(f, "; connected to {name}")?;
        }
        let mut known = Vec::new();
        let mut others = 0;
        let mut mine = true;
        for row in &self.rows {
            if row.heading {
                mine = row.label == KNOWN_NETWORKS;
            } else if row.target.is_some() {
                if mine {
                    known.push(match &row.state {
                        Some(state) => format!("{} ({state})", row.label),
                        None => row.label.clone(),
                    });
                } else {
                    others += 1;
                }
            }
        }
        if !known.is_empty() {
            write!(f, "; known {}", known.join(", "))?;
        }
        if self.powered {
            write!(f, "; others {others}")?;
        }
        Ok(())
    }
}

/// What a press set going.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Doing {
    Joining,
    Leaving,
}

/// The password dialog on screen.
struct Asking {
    network: String,
    window: WindowId,
    dialog: Dialog,
    configured: bool,
    redraw: bool,
}

pub struct Wifi {
    /// The service's subscription; none without the service.
    watch: Option<Watch>,
    /// The Wi-Fi as the service last said it.
    said: beize_wireless::Wifi,
    /// The action under way, for its network, and the scan.
    doing: Option<(Doing, String, Request)>,
    scan: Option<Request>,
    /// A radio being switched: which, on or off.
    switching: Option<(Radio, bool, Request)>,
    /// The network that last failed to join, said in its row until it is
    /// tried again or the list closes.
    failed: Option<String>,
    asking: Option<Asking>,
}

impl Wifi {
    /// The service followed; without it, there is no Wi-Fi to show, which
    /// the journal says.
    pub fn new() -> Wifi {
        Wifi {
            watch: subscribe(),
            said: beize_wireless::Wifi::default(),
            doing: None,
            scan: None,
            switching: None,
            failed: None,
            asking: None,
        }
    }

    /// The service's subscription, ended for good – the service was not
    /// there yet, or failed –: asked again, perhaps it is there now (the
    /// control center opens).
    pub fn again(&mut self) {
        if self.watch.is_none() {
            self.watch = subscribe();
        }
    }

    /// The connections to wait on until readable.
    pub fn fds(&self) -> Vec<BorrowedFd<'_>> {
        let watch = self.watch.as_ref().and_then(Watch::fd);
        let doing = self.doing.as_ref().map(|(_, _, r)| r.fd());
        let scan = self.scan.as_ref().map(Request::fd);
        let switching = self.switching.as_ref().map(|(_, _, r)| r.fd());
        [watch, doing, scan, switching]
            .into_iter()
            .flatten()
            .collect()
    }

    /// Switches every radio of `radio` on or off; the outcome comes as iwd
    /// or BlueZ follow, its failure in the journal. One switch at a time:
    /// a press while one goes on does nothing, as a press on a row.
    pub fn switch(&mut self, radio: Radio, on: bool) {
        if self.switching.is_some() {
            return;
        }
        let how = if on { "on" } else { "off" };
        info!("{}: switched {how}", radio_name(radio));
        match Request::send(&Call::SetRadio { radio, on }) {
            Ok(request) => self.switching = Some((radio, on, request)),
            Err(e) => warn!("the Wi-Fi service: switching {how}: {e}"),
        }
    }

    /// The dialog's window, while it shows.
    pub fn window(&self) -> Option<WindowId> {
        self.asking.as_ref().map(|a| a.window)
    }

    /// What the service said, if one of its connections was `ready`, and
    /// the dialog's input: whether what the control center shows changed.
    pub fn handle(&mut self, app: &mut App, ready: bool, events: Option<Events>) -> bool {
        let mut changed = false;
        if ready {
            changed |= self.watched();
            changed |= self.done(app);
            if let Some(Some(outcome)) = self.scan.as_mut().map(Request::take) {
                self.scan = None;
                if let Err(e) = outcome {
                    info!("Wi-Fi: scanning: {e}");
                }
            }
            let switched = self.switching.as_mut().map(|(_, _, r)| r.take());
            if let Some(Some(outcome)) = switched
                && let Some((radio, on, _)) = self.switching.take()
                && let Err(e) = outcome
            {
                let how = if on { "on" } else { "off" };
                warn!("{}: switching {how}: {e}", radio_name(radio));
            }
        }
        if let Some(events) = events {
            self.input(app, events);
            // An answer sends a call: shown as under way at once.
            changed = true;
        }
        changed
    }

    /// The subscription's news. A subscription the service ended is asked
    /// again if it had worked (`beize_varlink::follow`); one that never
    /// answered is broken (the journal says why). Meanwhile there is no
    /// Wi-Fi to show.
    fn watched(&mut self) -> bool {
        let Some(watch) = &mut self.watch else {
            return false;
        };
        match watch.take() {
            Ok(Some(now)) => {
                let changed = now != self.said;
                self.said = now;
                changed
            }
            Ok(None) => false,
            Err(e) => {
                warn!("the Wi-Fi service: {e}");
                if watch.fd().is_none() {
                    self.watch = None;
                }
                self.said = beize_wireless::Wifi::default();
                true
            }
        }
    }

    /// The outcome of the action under way, once it came.
    fn done(&mut self, app: &mut App) -> bool {
        let Some(Some(outcome)) = self.doing.as_mut().map(|(_, _, r)| r.take()) else {
            return false;
        };
        let Some((doing, network, _)) = self.doing.take() else {
            return false;
        };
        let name = self.name(&network);
        let said = self.said_name(&network);
        match outcome {
            Ok(()) => info!("Wi-Fi: {doing:?} {said}: done"),
            Err(refused) => {
                info!("Wi-Fi: {doing:?} {said}: {refused}");
                if doing == Doing::Joining && self.asks_again(&network, &refused) {
                    self.ask(app, network, name, true);
                } else {
                    self.failed = Some(network);
                }
            }
        }
        true
    }

    /// Whether a join that failed asks for the password again: a protected
    /// network, refused by iwd – not by polkit, nor gone.
    fn asks_again(&self, network: &str, refused: &Refused) -> bool {
        refused.error == "Failed"
            && self
                .network(network)
                .is_some_and(|n| n.security == Security::Psk)
    }

    /// Wi-Fi as it is now.
    pub fn now(&self) -> Now {
        let w = &self.said;
        let connected = w
            .connected()
            .filter(|_| w.connection == Connection::Connected)
            .map(|n| (n.name.clone(), n.signal));
        let mut rows = Vec::new();
        if !w.powered {
            rows.push(line("Wi-Fi is off."));
        } else {
            let known: Vec<&Network> = w.networks.iter().filter(|n| n.known).collect();
            if !known.is_empty() {
                rows.push(heading(KNOWN_NETWORKS));
                rows.extend(known.iter().map(|n| self.row(n)));
            }
            rows.push(heading(OTHER_NETWORKS));
            let before = rows.len();
            rows.extend(
                w.networks
                    .iter()
                    .filter(|n| !n.known)
                    .take(OTHERS)
                    .map(|n| self.row(n)),
            );
            if rows.len() == before {
                rows.push(line("Searching…"));
            }
        }
        Now {
            present: w.present,
            powered: w.powered,
            connected,
            rows,
        }
    }

    /// A network's row: its signal, its name, what goes on.
    fn row(&self, n: &Network) -> Row {
        let doing = self
            .doing
            .as_ref()
            .filter(|(_, id, _)| *id == n.id)
            .map(|(d, ..)| *d);
        let state = match doing {
            Some(Doing::Joining) => Some("Joining…"),
            Some(Doing::Leaving) => Some("Leaving…"),
            None if n.connected => Some(match self.said.connection {
                Connection::Connected | Connection::Roaming => "Connected",
                Connection::Connecting => "Joining…",
                Connection::Disconnecting => "Leaving…",
                Connection::Disconnected => "",
            }),
            None if self.failed.as_deref() == Some(n.id.as_str()) => Some("Couldn't Join"),
            None if matches!(n.security, Security::Enterprise | Security::Wep) => {
                Some("Not Supported")
            }
            None => None,
        };
        Row {
            target: Some(n.id.clone()),
            label: printable(&n.name),
            symbol: Some(symbol(n.signal)),
            on: n.connected && self.said.connection == Connection::Connected,
            state: state.filter(|s| !s.is_empty()).map(str::to_owned),
            heading: false,
        }
    }

    /// A press on a row of the list: the connected network leaves, another
    /// joins – a protected one not saved asks for its password first.
    /// Nothing while an action goes on.
    pub fn press(&mut self, app: &mut App, row: &Row) {
        let Some(id) = &row.target else {
            return;
        };
        if self.doing.is_some() || self.asking.is_some() {
            return;
        }
        let Some(n) = self.network(id).cloned() else {
            return;
        };
        self.failed = None;
        if n.connected {
            self.send(Doing::Leaving, n.id, Call::Disconnect);
            return;
        }
        match n.security {
            Security::Enterprise | Security::Wep => {}
            Security::Psk if !n.known => self.ask(app, n.id, n.name, false),
            Security::Psk | Security::Open => {
                let call = Call::Connect {
                    network: n.id.clone(),
                    passphrase: None,
                };
                self.send(Doing::Joining, n.id, call);
            }
        }
    }

    /// The list is open or not: as it opens, the service scans.
    pub fn browse(&mut self, open: bool) {
        if !open {
            self.failed = None;
            return;
        }
        // Ended for good (the service failed to come back): asked again.
        if self.watch.is_none() {
            self.watch = subscribe();
        }
        if self.scan.is_some() || !self.said.powered {
            return;
        }
        match Request::send(&Call::Scan) {
            Ok(request) => self.scan = Some(request),
            Err(e) => warn!("Wi-Fi: scanning: {e}"),
        }
    }

    fn send(&mut self, doing: Doing, network: String, call: Call) {
        info!("Wi-Fi: {doing:?} {}", self.said_name(&network));
        match Request::send(&call) {
            Ok(request) => self.doing = Some((doing, network, request)),
            Err(e) => {
                warn!("the Wi-Fi service: {e}");
                self.failed = Some(network);
            }
        }
    }

    fn network(&self, id: &str) -> Option<&Network> {
        self.said.networks.iter().find(|n| n.id == id)
    }

    /// A network's name, for a dialog.
    fn name(&self, id: &str) -> String {
        self.network(id)
            .map_or_else(|| "the network".to_owned(), |n| printable(&n.name))
    }

    /// A network for the journal: a saved one by its name, another – a
    /// neighbour's – not.
    fn said_name(&self, id: &str) -> String {
        match self.network(id) {
            Some(n) if n.known => n.name.clone(),
            _ => "a network".to_owned(),
        }
    }

    /// The password dialog for `network`; `again` after a failed join.
    fn ask(&mut self, app: &mut App, network: String, name: String, again: bool) {
        let mut dialog = Dialog::new(
            format!("Join \u{201c}{name}\u{201d}?"),
            "Enter the network's password.",
            "Join",
        )
        .with_field(Field::password());
        if again {
            dialog.set_note(Some(Note {
                text: "Couldn't join. Check the password and try again.".into(),
                error: true,
            }));
        }
        let overlay = Overlay {
            namespace: "wifi-password",
            size: dialog.size(app.text()),
            keyboard: true,
            right: None,
        };
        match app.overlay(&overlay) {
            Ok(window) => {
                app.mark_dialog(window);
                info!(
                    "Wi-Fi dialog: password{}",
                    if again { ", again" } else { "" }
                );
                self.asking = Some(Asking {
                    network,
                    window,
                    dialog,
                    configured: false,
                    redraw: false,
                });
            }
            Err(e) => warn!("Wi-Fi: the dialog's window: {e}"),
        }
    }

    fn input(&mut self, app: &mut App, events: Events) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        asking.configured |= events.configured;
        asking.redraw |= events.configured;
        let mut close = events.closed;
        let mut password = None;
        let size = app.size(asking.window);
        for input in &events.input {
            match asking.dialog.input(input, size) {
                // Pasting comes when the dialogs share the clipboard's
                // reader with the authentication dialog (auth.rs).
                dialog::Outcome::None | dialog::Outcome::Paste => {}
                dialog::Outcome::Changed => asking.redraw = true,
                dialog::Outcome::Cancelled => close = true,
                dialog::Outcome::Confirmed => {
                    let typed = asking.dialog.take_answer().unwrap_or_default();
                    if password_fits(&typed) {
                        password = Some(Secret::new(typed.as_str().to_owned()));
                        close = true;
                    } else {
                        asking.dialog.set_note(Some(Note {
                            text: "A Wi-Fi password has 8 to 63 characters.".into(),
                            error: true,
                        }));
                        let size = asking.dialog.size(app.text());
                        if size != app.size(asking.window) {
                            app.set_panel_size(asking.window, size);
                        }
                        asking.redraw = true;
                    }
                }
            }
            if close {
                break;
            }
        }
        if !close {
            return;
        }
        let Some(asking) = self.asking.take() else {
            return;
        };
        app.close(asking.window);
        match password {
            Some(passphrase) => {
                let call = Call::Connect {
                    network: asking.network.clone(),
                    passphrase: Some(passphrase),
                };
                self.send(Doing::Joining, asking.network, call);
            }
            None => info!("Wi-Fi dialog: cancelled"),
        }
    }

    /// The dialog drawn, if it waits to be.
    pub fn draw(&mut self, app: &mut App, appearance: Appearance) -> Result<(), String> {
        let Some(asking) = &mut self.asking else {
            return Ok(());
        };
        if !(asking.configured && asking.redraw && app.ready(asking.window)) {
            return Ok(());
        }
        asking.redraw = false;
        let size = app.size(asking.window);
        app.set_glass(asking.window, Some(Dialog::glass(size)));
        let scene = asking.dialog.draw(app.text(), size, appearance);
        app.draw(asking.window, &scene).map_err(|e| e.to_string())
    }

    pub fn appearance_changed(&mut self) {
        if let Some(asking) = &mut self.asking {
            asking.redraw = true;
        }
    }
}

/// A radio's name in the journal: the `wifi:` and `bluetooth:` lines'.
fn radio_name(radio: Radio) -> &'static str {
    match radio {
        Radio::Wifi => "Wi-Fi",
        Radio::Bluetooth => "Bluetooth",
    }
}

fn subscribe() -> Option<Watch> {
    beize_wireless::watch()
        .inspect_err(|e| warn!("the Wi-Fi service: {e}"))
        .ok()
}

/// The symbol for a signal of 0 to 4 bars (Phosphor's three arcs).
pub fn symbol(signal: u8) -> &'static str {
    match signal {
        0 => "wifi-none",
        1 => "wifi-low",
        2 => "wifi-medium",
        _ => "wifi-high",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_what_wpa_takes() {
        assert!(!password_fits("1234567"));
        assert!(password_fits("12345678"));
        assert!(password_fits("äöüäöüäö"));
        assert!(password_fits(&"x".repeat(63)));
        assert!(!password_fits(&"x".repeat(64)));
        assert!(password_fits(&"0f".repeat(32)));
        assert!(!password_fits(&"x".repeat(65)));
    }

    #[test]
    fn says_known_networks_by_name_and_others_by_count() {
        let row = |label: &str, state: Option<&str>| Row {
            target: Some(format!("/net/connman/iwd/0/3/{label}_psk")),
            label: label.into(),
            symbol: Some("wifi-high"),
            on: state == Some("Connected"),
            state: state.map(str::to_owned),
            heading: false,
        };
        let now = Now {
            present: true,
            powered: true,
            connected: Some(("Home".into(), 4)),
            rows: vec![
                heading(KNOWN_NETWORKS),
                row("Home", Some("Connected")),
                heading(OTHER_NETWORKS),
                row("Neighbour", None),
                row("Café", None),
            ],
        };
        assert_eq!(
            now.to_string(),
            "on; connected to Home; known Home (Connected); others 2"
        );
        let none = Now {
            present: false,
            powered: false,
            connected: None,
            rows: vec![],
        };
        assert_eq!(none.to_string(), "none");
    }

    #[test]
    fn every_symbol_is_shipped() {
        let recipe = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../recipes/phosphor-icons.toml"
        ))
        .unwrap_or_default();
        let shipped: Vec<&str> = recipe.lines().flat_map(|l| l.split([' ', ';'])).collect();
        for signal in 0..=4 {
            assert!(shipped.contains(&symbol(signal)), "{signal}");
        }
        assert!(shipped.contains(&"wifi-slash"));
    }
}

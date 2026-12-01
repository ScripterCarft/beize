//! Bluetooth in the control center (ADR 0035 §2, §5): BlueZ through
//! `beize_systemd::bluez`, on the shell's loop – what its tile and its list
//! of devices show, what a press there does, and the questions a pairing
//! asks, in a dialog.
//!
//! The tile's button switches Bluetooth on and off; the rest of the tile
//! opens the list below it, as GNOME's quick settings and macOS 26's module.
//! The list has the paired devices – a press connects or disconnects one –
//! and, as Windows 11's quick settings, the devices nearby: a press pairs
//! one, which is then trusted and connected (`bluez`). While the list is
//! open the adapter searches and others can find the computer, as macOS'
//! and GNOME's Bluetooth settings while they are open. A nearby device that
//! never said its name is left out: to a person it is only an address
//! (macOS, Windows). The closest come first, by their signal.
//!
//! The shell is the adapter's: the first BlueZ lists (bluetoothctl's
//! default). Switched off, Bluetooth is off until it is switched on again –
//! for now only while the computer runs: that it stays off across a restart
//! comes with rfkill through a system service (ADR 0035 §2).
//!
//! A pairing's questions open one at a time, as polkit's: whether the
//! device shows the same code, whether a device may pair, its PIN or code;
//! a code to type on a keyboard shows until the pairing ends.
//!
//! The journal: what the list shows, once each time it changes, the names
//! of the user's own devices, but of nearby ones – other people's – only
//! how many.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::os::fd::BorrowedFd;
use std::time::Duration;

use beize_systemd::bluez::{Ask, Bluez, Device, Doing, Event, Question, Reply};
use beize_ui::dialog::{self, Dialog, Note};
use beize_ui::field::Field;
use beize_ui::{App, Appearance, Events, Overlay, WindowId};
use tracing::{info, warn};

/// The nearby devices the list shows at most, the closest: in a crowded
/// place dozens answer a search, and the control center stays within a
/// small screen. A list that scrolls is the facelift's (Phase D).
const NEARBY: usize = 8;

/// Whether Bluetooth is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    On,
    Off,
    /// rfkill holds it off.
    Blocked,
    /// BlueZ does not run, or has no adapter: the hardware is there
    /// (`devices`), its service has not taken it.
    Unavailable,
}

/// A row of the list: a heading, a device, or a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The device a press acts on.
    pub device: Option<String>,
    pub label: String,
    /// Its symbol (Phosphor), for a device.
    pub symbol: Option<&'static str>,
    /// What goes on, at the row's end.
    pub state: Option<&'static str>,
    pub heading: bool,
}

/// Bluetooth now, as the control center shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Now {
    pub power: Power,
    /// The names of the devices connected.
    pub connected: Vec<String>,
    pub rows: Vec<Row>,
}

impl fmt::Display for Now {
    /// For the journal and the tests: `on; paired AirPods (Connected);
    /// nearby 2`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let power = match self.power {
            Power::On => "on",
            Power::Off => "off",
            Power::Blocked => "blocked",
            Power::Unavailable => "unavailable",
        };
        f.write_str(power)?;
        let mut nearby = 0;
        let mut paired = Vec::new();
        let mut mine = true;
        for row in &self.rows {
            if row.heading {
                mine = row.label == MY_DEVICES;
                continue;
            }
            match (&row.device, mine) {
                (Some(_), true) => paired.push(match row.state {
                    Some(state) => format!("{} ({state})", row.label),
                    None => row.label.clone(),
                }),
                (Some(_), false) => nearby += 1,
                (None, _) => {}
            }
        }
        if !paired.is_empty() {
            write!(f, "; paired {}", paired.join(", "))?;
        }
        if self.power == Power::On {
            write!(f, "; nearby {nearby}")?;
        }
        Ok(())
    }
}

const MY_DEVICES: &str = "My Devices";
const NEARBY_DEVICES: &str = "Nearby Devices";

/// The question on screen.
struct Asking {
    ask: Ask,
    name: String,
    window: WindowId,
    dialog: Dialog,
    configured: bool,
    redraw: bool,
}

pub struct Bluetooth {
    bluez: Option<Bluez>,
    waiting: VecDeque<Ask>,
    asking: Option<Asking>,
    /// What last failed for a device, said in its row until it is tried
    /// again or the list closes.
    failed: BTreeMap<String, Doing>,
}

impl Bluetooth {
    /// BlueZ followed; without the system bus, Bluetooth stays unavailable,
    /// which the journal says.
    pub fn new() -> Bluetooth {
        Bluetooth {
            bluez: Bluez::new().inspect_err(|e| warn!("Bluetooth: {e}")).ok(),
            waiting: VecDeque::new(),
            asking: None,
            failed: BTreeMap::new(),
        }
    }

    /// The bus, to wait on: until it can be read, and written while it
    /// wants to.
    pub fn fd(&self) -> Option<(BorrowedFd<'_>, bool)> {
        let bluez = self.bluez.as_ref()?;
        Some((bluez.fd()?, bluez.wants_write()))
    }

    /// When BlueZ' calls must be looked at even if nothing arrives.
    pub fn timeout(&self) -> Option<Duration> {
        self.bluez.as_ref().and_then(Bluez::timeout)
    }

    /// The question's window, while it shows.
    pub fn window(&self) -> Option<WindowId> {
        self.asking.as_ref().map(|a| a.window)
    }

    /// What BlueZ said, if `ready`, and the dialog's input: whether what
    /// the control center shows may have changed.
    pub fn handle(&mut self, app: &mut App, ready: bool, events: Option<Events>) -> bool {
        let mut changed = false;
        if ready && let Some(bluez) = &mut self.bluez {
            match bluez.process() {
                Ok(happened) => {
                    for event in happened {
                        changed |= self.happened(app, event);
                    }
                }
                Err(e) => {
                    // The system bus is gone; so is the agent.
                    warn!("Bluetooth: {e}");
                    self.bluez = None;
                    self.waiting.clear();
                    if let Some(asking) = self.asking.take() {
                        app.close(asking.window);
                    }
                    changed = true;
                }
            }
        }
        if let Some(events) = events {
            self.input(app, events);
        }
        self.next(app);
        changed
    }

    /// Bluetooth as it is now.
    pub fn now(&self) -> Now {
        let Some(bluez) = &self.bluez else {
            return unavailable();
        };
        let Some(adapter) = bluez.adapters().into_iter().next() else {
            return unavailable();
        };
        let power = if adapter.powered {
            Power::On
        } else if adapter.blocked {
            Power::Blocked
        } else {
            Power::Off
        };
        let devices: Vec<Device> = bluez
            .devices()
            .into_iter()
            .filter(|d| d.adapter == adapter.path)
            .collect();
        let connected = devices
            .iter()
            .filter(|d| d.paired && d.connected)
            .map(|d| d.alias.clone())
            .collect();
        let mut rows = Vec::new();
        if power != Power::On {
            rows.push(line("Bluetooth is off."));
            return Now {
                power,
                connected,
                rows,
            };
        }
        let row = |d: &Device| Row {
            device: Some(d.path.clone()),
            label: d.alias.clone(),
            symbol: Some(symbol(d.icon.as_deref())),
            state: self.state(bluez, d),
            heading: false,
        };
        let mut paired: Vec<&Device> = devices.iter().filter(|d| d.paired).collect();
        paired.sort_by(|a, b| a.alias.cmp(&b.alias));
        if !paired.is_empty() {
            rows.push(heading(MY_DEVICES));
            rows.extend(paired.iter().map(|d| row(d)));
        }
        let mut nearby: Vec<&Device> = devices.iter().filter(|d| !d.paired && d.named).collect();
        // The closest first; one not heard in this search last.
        nearby.sort_by_key(|d| std::cmp::Reverse(d.rssi.unwrap_or(i16::MIN)));
        rows.push(heading(NEARBY_DEVICES));
        if nearby.is_empty() {
            rows.push(line("Searching…"));
        }
        rows.extend(nearby.iter().take(NEARBY).map(|d| row(d)));
        Now {
            power,
            connected,
            rows,
        }
    }

    /// What goes on with a device, for its row.
    fn state(&self, bluez: &Bluez, d: &Device) -> Option<&'static str> {
        match (bluez.doing(&d.path), self.failed.get(&d.path)) {
            (Some(Doing::Pairing), _) => Some("Pairing…"),
            (Some(Doing::Connecting), _) => Some("Connecting…"),
            (Some(Doing::Disconnecting), _) => Some("Disconnecting…"),
            (None, _) if d.connected && d.paired => Some("Connected"),
            (None, Some(Doing::Pairing)) => Some("Couldn't Pair"),
            (None, Some(_)) => Some("Couldn't Connect"),
            (None, None) => None,
        }
    }

    /// The tile's button: on, or off.
    pub fn toggle(&mut self) {
        let Some(bluez) = &mut self.bluez else {
            return;
        };
        let Some(adapter) = bluez.adapters().into_iter().next() else {
            return;
        };
        info!(
            "Bluetooth: switched {}",
            if adapter.powered { "off" } else { "on" }
        );
        bluez.set_powered(&adapter.path, !adapter.powered);
    }

    /// A press on a row of the list: a paired device connects or
    /// disconnects, a nearby one pairs. Nothing while one goes on.
    pub fn press(&mut self, row: &Row) {
        let (Some(bluez), Some(path)) = (&mut self.bluez, &row.device) else {
            return;
        };
        let Some(device) = bluez.devices().into_iter().find(|d| d.path == *path) else {
            return;
        };
        if bluez.doing(path).is_some() {
            return;
        }
        self.failed.remove(path);
        if !device.paired {
            info!("Bluetooth: pairing a nearby device");
            bluez.pair(path);
        } else if device.connected {
            info!("Bluetooth: disconnecting {}", device.alias);
            bluez.disconnect(path);
        } else {
            info!("Bluetooth: connecting {}", device.alias);
            bluez.connect(path);
        }
    }

    /// The list is open or not: while it is, the adapter searches and
    /// others find the computer.
    pub fn browse(&mut self, open: bool) {
        let Some(bluez) = &mut self.bluez else {
            return;
        };
        let adapter = bluez
            .adapters()
            .into_iter()
            .next()
            .filter(|a| open && a.powered);
        bluez.browse(adapter.as_ref().map(|a| a.path.as_str()));
        if !open {
            self.failed.clear();
        }
    }

    /// The question drawn, if it waits to be.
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

    /// Whether the control center may show something new.
    fn happened(&mut self, app: &mut App, event: Event) -> bool {
        match event {
            Event::Changed => {
                // A code to type shows until its device is paired.
                let paired: Vec<String> = self
                    .bluez
                    .as_ref()
                    .map(|b| b.devices())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.paired)
                    .map(|d| d.path)
                    .collect();
                self.close_shown(app, |device| paired.iter().any(|p| p == device));
                true
            }
            Event::Ask(ask) => {
                info!("Bluetooth asks: {}", said(&ask.question));
                match &mut self.asking {
                    // A code shown again, with more digits typed.
                    Some(asking) if asking.ask.id == ask.id => {
                        let name = asking.name.clone();
                        asking.dialog = dialog_for(&ask.question, &name);
                        asking.ask = ask;
                        asking.redraw = true;
                    }
                    _ => match self.waiting.iter_mut().find(|w| w.id == ask.id) {
                        Some(waiting) => *waiting = ask,
                        None => self.waiting.push_back(ask),
                    },
                }
                false
            }
            Event::Withdrawn(id) => {
                self.waiting.retain(|w| w.id != id);
                if self.asking.as_ref().is_some_and(|a| a.ask.id == id) {
                    info!("Bluetooth: the question was withdrawn");
                    if let Some(asking) = self.asking.take() {
                        app.close(asking.window);
                    }
                }
                false
            }
            Event::Ended {
                device,
                doing,
                result,
            } => {
                let name = self
                    .bluez
                    .as_ref()
                    .and_then(|b| b.devices().into_iter().find(|d| d.path == device))
                    .map_or_else(|| "a device".to_owned(), |d| d.alias);
                match result {
                    Ok(()) => {
                        info!("Bluetooth: {doing:?} {name}: done");
                        self.failed.remove(&device);
                    }
                    Err(e) => {
                        info!("Bluetooth: {doing:?} {name}: {e}");
                        self.failed.insert(device.clone(), doing);
                    }
                }
                if doing == Doing::Pairing {
                    self.close_shown(app, |d| d == device);
                }
                true
            }
        }
    }

    /// Closes the codes shown for the devices `done` picks: their pairing
    /// ended.
    fn close_shown(&mut self, app: &mut App, done: impl Fn(&str) -> bool) {
        let shown =
            |q: &Question| matches!(q, Question::ShowPinCode(_) | Question::ShowPasskey { .. });
        if let Some(asking) = &self.asking
            && shown(&asking.ask.question)
            && done(&asking.ask.device)
            && let Some(asking) = self.asking.take()
        {
            app.close(asking.window);
            self.answer(asking.ask.id, Reply::Yes);
        }
        let gone: Vec<u32> = self
            .waiting
            .iter()
            .filter(|w| shown(&w.question) && done(&w.device))
            .map(|w| w.id)
            .collect();
        self.waiting.retain(|w| !gone.contains(&w.id));
        for id in gone {
            self.answer(id, Reply::Yes);
        }
    }

    fn answer(&mut self, id: u32, reply: Reply) {
        if let Some(bluez) = &mut self.bluez {
            bluez.answer(id, reply);
        }
    }

    /// The next question that waits, on screen.
    fn next(&mut self, app: &mut App) {
        while self.asking.is_none() {
            let Some(ask) = self.waiting.pop_front() else {
                return;
            };
            let name = self
                .bluez
                .as_ref()
                .and_then(|b| b.devices().into_iter().find(|d| d.path == ask.device))
                .map_or_else(|| "A device".to_owned(), |d| d.alias);
            let dialog = dialog_for(&ask.question, &name);
            let overlay = Overlay {
                namespace: "bluetooth-pairing",
                size: dialog.size(app.text()),
                // A code to type goes to the device, not here.
                keyboard: !matches!(
                    ask.question,
                    Question::ShowPinCode(_) | Question::ShowPasskey { .. }
                ),
            };
            match app.overlay(&overlay) {
                Ok(window) => {
                    app.mark_dialog(window);
                    info!("Bluetooth dialog: {}", said(&ask.question));
                    self.asking = Some(Asking {
                        ask,
                        name,
                        window,
                        dialog,
                        configured: false,
                        redraw: false,
                    });
                }
                Err(e) => {
                    warn!("Bluetooth: the question's window: {e}");
                    self.answer(ask.id, Reply::Cancel);
                }
            }
        }
    }

    fn input(&mut self, app: &mut App, events: Events) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        asking.configured |= events.configured;
        asking.redraw |= events.configured;
        let mut reply = events.closed.then_some(Reply::Cancel);
        let size = app.size(asking.window);
        for input in &events.input {
            match asking.dialog.input(input, size) {
                // No pasting a code.
                dialog::Outcome::None | dialog::Outcome::Paste => {}
                dialog::Outcome::Changed => asking.redraw = true,
                dialog::Outcome::Cancelled => reply = Some(Reply::Cancel),
                dialog::Outcome::Confirmed => {
                    match confirmed(&mut asking.dialog, &asking.ask.question) {
                        Ok(answer) => reply = Some(answer),
                        Err(note) => {
                            let name = asking.name.clone();
                            asking.dialog.set_note(Some(Note {
                                text: note.replace("{name}", &name),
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
            }
            if reply.is_some() {
                break;
            }
        }
        if let Some(reply) = reply
            && let Some(asking) = self.asking.take()
        {
            info!("Bluetooth answered: {}", answered(&reply));
            app.close(asking.window);
            self.answer(asking.ask.id, reply);
        }
    }
}

fn unavailable() -> Now {
    Now {
        power: Power::Unavailable,
        connected: Vec::new(),
        rows: Vec::new(),
    }
}

fn heading(label: &str) -> Row {
    Row {
        device: None,
        label: label.to_owned(),
        symbol: None,
        state: None,
        heading: true,
    }
}

fn line(label: &str) -> Row {
    Row {
        heading: false,
        ..heading(label)
    }
}

/// The symbol for what a device is, by BlueZ' icon name (from its class
/// or appearance, `class_to_icon`, `gap_appearance_to_icon`).
fn symbol(icon: Option<&str>) -> &'static str {
    match icon.unwrap_or("") {
        "audio-headphones" => "headphones",
        "audio-headset" => "headset",
        "audio-card" | "multimedia-player" => "speaker-hifi",
        "phone" => "device-mobile",
        "computer" => "desktop",
        "input-keyboard" => "keyboard",
        "input-mouse" => "mouse-simple",
        "input-gaming" => "game-controller",
        "input-tablet" => "device-tablet",
        "video-display" => "monitor",
        "printer" => "printer",
        "camera-photo" | "camera-video" => "camera",
        _ => "bluetooth",
    }
}

/// The dialog for a question about the device `name`.
fn dialog_for(question: &Question, name: &str) -> Dialog {
    let title = format!("Pair with {name}?");
    match question {
        Question::Confirm(code) => Dialog::new(
            title,
            format!("Make sure {name} shows the code {code:06}."),
            "Pair",
        ),
        Question::Authorize => Dialog::new(
            title,
            format!("{name} wants to pair with this computer."),
            "Pair",
        ),
        Question::PinCode => Dialog::new(
            title,
            format!("Enter the PIN of {name}. Its manual says it; often it is 0000."),
            "Pair",
        )
        .with_field(Field::plain("PIN")),
        Question::Passkey => Dialog::new(title, format!("Enter the code {name} shows."), "Pair")
            .with_field(Field::plain("Code")),
        Question::ShowPinCode(pin) => Dialog::single(
            format!("Pair with {name}"),
            format!("Type {pin} on {name}, then press Return."),
            "Cancel",
        ),
        Question::ShowPasskey { passkey, .. } => Dialog::single(
            format!("Pair with {name}"),
            format!("Type {passkey:06} on {name}, then press Return."),
            "Cancel",
        ),
    }
}

/// The answer the dialog's action gives, or what is wrong with what was
/// typed (`{name}` the device's).
fn confirmed(dialog: &mut Dialog, question: &Question) -> Result<Reply, &'static str> {
    match question {
        Question::Confirm(_) | Question::Authorize => Ok(Reply::Yes),
        // The only button stops it.
        Question::ShowPinCode(_) | Question::ShowPasskey { .. } => Ok(Reply::Cancel),
        Question::PinCode => {
            let pin = dialog.take_answer().unwrap_or_default();
            // BlueZ takes 1 to 16 characters (Agent1).
            if (1..=16).contains(&pin.len()) {
                Ok(Reply::PinCode(pin.as_str().to_owned()))
            } else {
                Err("A PIN has 1 to 16 characters.")
            }
        }
        Question::Passkey => {
            let code = dialog.take_answer().unwrap_or_default();
            passkey(&code)
                .map(Reply::Passkey)
                .ok_or("Enter the six digits {name} shows.")
        }
    }
}

/// Six digits, as a device shows its code.
fn passkey(text: &str) -> Option<u32> {
    let text = text.trim();
    if text.len() != 6 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// A question for the journal: codes of a pairing are no secret after it.
fn said(question: &Question) -> String {
    match question {
        Question::Confirm(code) => format!("confirm {code:06}"),
        Question::Authorize => "authorize".into(),
        Question::PinCode => "PIN".into(),
        Question::Passkey => "code".into(),
        Question::ShowPinCode(_) => "show PIN".into(),
        Question::ShowPasskey { entered, .. } => format!("show code, {entered} typed"),
    }
}

/// An answer for the journal, without what was typed.
fn answered(reply: &Reply) -> &'static str {
    match reply {
        Reply::Yes => "yes",
        Reply::No => "no",
        Reply::Cancel => "cancel",
        Reply::PinCode(_) => "a PIN",
        Reply::Passkey(_) => "a code",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_six_digits() {
        assert_eq!(passkey("012345"), Some(12345));
        assert_eq!(passkey(" 999999 "), Some(999_999));
        assert_eq!(passkey("12345"), None);
        assert_eq!(passkey("1234567"), None);
        assert_eq!(passkey("12a456"), None);
        assert_eq!(passkey("+12345"), None);
    }

    #[test]
    fn says_paired_devices_by_name_and_nearby_ones_by_count() {
        let device = |label: &str, state| Row {
            device: Some(format!("/org/bluez/hci0/dev_{label}")),
            label: label.into(),
            symbol: Some("headphones"),
            state,
            heading: false,
        };
        let now = Now {
            power: Power::On,
            connected: vec!["AirPods".into()],
            rows: vec![
                heading(MY_DEVICES),
                device("AirPods", Some("Connected")),
                device("Keyboard", None),
                heading(NEARBY_DEVICES),
                device("Someone's Phone", None),
            ],
        };
        assert_eq!(
            now.to_string(),
            "on; paired AirPods (Connected), Keyboard; nearby 1"
        );
        let searching = Now {
            power: Power::On,
            connected: vec![],
            rows: vec![heading(NEARBY_DEVICES), line("Searching…")],
        };
        assert_eq!(searching.to_string(), "on; nearby 0");
        assert_eq!(unavailable().to_string(), "unavailable");
    }

    #[test]
    fn every_symbol_is_shipped() {
        // The names the recipe installs, in its script's lists.
        let recipe = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../recipes/phosphor-icons.toml"
        ))
        .unwrap_or_default();
        let shipped: Vec<&str> = recipe.lines().flat_map(|l| l.split([' ', ';'])).collect();
        for icon in [
            "audio-headphones",
            "audio-headset",
            "audio-card",
            "multimedia-player",
            "phone",
            "computer",
            "input-keyboard",
            "input-mouse",
            "input-gaming",
            "input-tablet",
            "video-display",
            "printer",
            "camera-photo",
            "camera-video",
            "modem",
        ] {
            assert!(shipped.contains(&symbol(Some(icon))), "{icon}");
        }
        assert_eq!(symbol(None), "bluetooth");
        // The tile's, switched off.
        assert!(shipped.contains(&"bluetooth-slash"));
    }
}

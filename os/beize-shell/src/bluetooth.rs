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
//! and GNOME's Bluetooth settings while they are open.
//!
//! The list never moves under the pointer: paired devices by name, nearby
//! ones in the order they were found, a new one below the last – not by
//! signal strength, which changes every second while the adapter searches.
//! A nearby device that never said its name is left out: to a person it is
//! only an address (macOS, Windows). A connected device's symbol is in the
//! accent, its battery at the row's end if it says it (macOS).
//!
//! The shell takes the default adapter (`Bluez::adapter`). Switched off,
//! Bluetooth is off until it is switched on again, across restarts too:
//! the button blocks the radio in rfkill through the Wi-Fi service (ADR
//! 0035 §2, `toggle`).
//!
//! A pairing's questions open one at a time, as polkit's: whether the
//! device shows the same code, whether a device may pair, its PIN or code;
//! a code to type on a keyboard shows until the pairing ends.
//!
//! A device is shown connected only while nothing failed since it last
//! connected: a Connect that failed may leave the link up without any of
//! its profiles – the AirPods in 0.5.138 stayed linked for a minute after
//! BlueZ' `br-connection-refused`, playing nothing – and the tile, the list
//! and the sound must not tell three stories. One whose link key the device
//! lost (it was reset or paired anew elsewhere – the AirPods in 0.5.138:
//! BlueZ' `br-connection-key-missing`, the controller's Authentication
//! Failure on Beize's key) is paired anew by the same press that tried to
//! connect it: the old key forgotten, then paired once the search finds it,
//! with the usual question (the owner, 12.12.: one press). Until it pairs,
//! its row stays among the user's devices, "Pairing…", even while BlueZ
//! has forgotten it and when the list closes and opens again: in 0.5.139
//! its row went, the AirPods came back as a stranger among the nearby ones
//! and the owner paired them by hand. Only after the
//! user's press, never on a connection the device began – a device that
//! merely claims the address must not make Beize forget a pairing on its
//! own (Android keeps the bond on an authentication failure,
//! `btif_dm_auth_cmpl_evt`).
//!
//! The journal: what the list shows, once each time it changes, the names
//! of the user's own devices, but of nearby ones – other people's – only
//! how many.

use std::collections::VecDeque;
use std::fmt;
use std::os::fd::BorrowedFd;
use std::time::{Duration, Instant};

use beize_systemd::bluez::{Ask, Bluez, Device, Doing, Event, Question, Reply};
use beize_ui::dialog::{self, Dialog, Note};
use beize_ui::field::Field;
use beize_ui::text::printable;
use beize_ui::{App, Appearance, Events, Overlay, Place, WindowId};
use beize_varlink::retry::Retry;

use crate::control_center::{Row, heading, line};
use tracing::{info, warn};

/// The nearby devices the list shows at most, the first found: in a
/// crowded place dozens answer a search, and the control center stays
/// within a small screen. A list that scrolls is the facelift's (Phase D).
const NEARBY: usize = 8;

const MY_DEVICES: &str = "My Devices";
const NEARBY_DEVICES: &str = "Nearby Devices";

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
            match (&row.target, mine) {
                (Some(_), true) => paired.push(match &row.state {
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

/// What last failed for a device: shown in its row until it is tried again,
/// connects anew or the list closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    Pair,
    Connect,
    /// It lost Beize's key and is paired anew: until BlueZ forgets it, its
    /// link without a key is no connection.
    Anew,
}

/// BlueZ' message when the device refused the link key it had (`device.c`,
/// `ERR_BREDR_CONN_KEY_MISSING`).
const KEY_MISSING: &str = "br-connection-key-missing";

struct Failed {
    path: String,
    failure: Failure,
    /// The link went down since: a link that comes up after it is a new
    /// connection, which ends the failure.
    went_down: bool,
}

/// How long headphones' link may be up before the sound server has them:
/// BlueZ connects their profiles after it, some with a second try.
const SOUND_WITHIN: Duration = Duration::from_secs(10);

/// Headphones or a speaker whose link is up, and nothing plays on them: the
/// link alone is no connection to a person (0.5.169: the AirPods came by
/// themselves, refused every profile and stood there "Connected").
struct Silent {
    path: String,
    /// Until when that is on its way; none once it came to nothing.
    until: Option<Instant>,
}

/// The same for a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sound {
    /// It plays, or is no such device.
    There,
    Coming,
    Missing,
}

/// Whether `d` is there to play or record.
fn sounds(d: &Device) -> bool {
    d.icon.as_deref().is_some_and(|i| i.starts_with("audio-"))
}

/// A device's state at its row's end and whether it shows connected – the
/// one judgement the tile, the list and the journal share.
fn shown(d: &Device, failure: Option<Failure>, sound: Sound) -> (Option<String>, bool) {
    let state = match (d.doing, failure) {
        (Some(Doing::Pairing), _) => Some("Pairing…".to_owned()),
        (Some(Doing::Connecting), _) => Some("Connecting…".to_owned()),
        (Some(Doing::Disconnecting), _) => Some("Disconnecting…".to_owned()),
        (None, Some(Failure::Pair)) => Some("Couldn't Pair".to_owned()),
        (None, Some(Failure::Connect)) => Some("Couldn't Connect".to_owned()),
        (None, Some(Failure::Anew)) => Some("Pairing…".to_owned()),
        (None, None) if d.connected && d.paired => match (sound, d.battery) {
            (Sound::There, Some(percent)) => Some(format!("{percent} %")),
            (Sound::There, None) => Some("Connected".to_owned()),
            (Sound::Coming, _) => Some("Connecting…".to_owned()),
            (Sound::Missing, _) => None,
        },
        (None, None) => None,
    };
    let connected = d.connected && d.paired && failure.is_none() && sound == Sound::There;
    (state, connected)
}

/// The question on screen.
struct Asking {
    ask: Ask,
    name: String,
    window: WindowId,
    dialog: Dialog,
    redraw: bool,
}

pub struct Bluetooth {
    /// BlueZ on the system bus; none while the bus is not there, asked
    /// again by Beize's rule for services (`beize_varlink::retry`).
    bluez: Option<Bluez>,
    retry: Retry,
    waiting: VecDeque<Ask>,
    asking: Option<Asking>,
    /// What last failed for a device (`Failed`).
    failed: Vec<Failed>,
    /// The device the user's press connects: only its failure may make
    /// Beize forget a key, not the connection after a pairing.
    pressed: Option<String>,
    /// The device paired anew, as it was before BlueZ forgot it: its row
    /// until its pairing ends (`Bluez::pairing_anew`).
    anew: Option<Device>,
    /// The addresses the sound server has (`sound::Now::bluetooth`), and the
    /// devices linked that it has not.
    playing: Vec<String>,
    silent: Vec<Silent>,
}

impl Bluetooth {
    /// BlueZ followed, from the first turn; without the system bus
    /// Bluetooth is unavailable until it comes, which the journal says.
    pub fn new() -> Bluetooth {
        Bluetooth {
            bluez: None,
            retry: Retry::new(),
            waiting: VecDeque::new(),
            asking: None,
            failed: Vec::new(),
            pressed: None,
            anew: None,
            playing: Vec::new(),
            silent: Vec::new(),
        }
    }

    /// The sound server has the devices of these addresses; whether what the
    /// control center shows may have changed.
    pub fn heard(&mut self, playing: Vec<String>) -> bool {
        if self.playing == playing {
            return false;
        }
        self.playing = playing;
        self.listen(Instant::now());
        true
    }

    /// Which devices are linked and silent, `now`; whether one came to
    /// nothing.
    fn listen(&mut self, now: Instant) -> bool {
        let devices = self.bluez.as_ref().map_or(&[][..], |b| b.devices());
        silent_now(&mut self.silent, devices, &self.playing, now)
    }

    fn sound(&self, d: &Device) -> Sound {
        match self.silent.iter().find(|s| s.path == d.path) {
            None => Sound::There,
            Some(Silent { until: Some(_), .. }) => Sound::Coming,
            Some(Silent { until: None, .. }) => Sound::Missing,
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
        let Some(bluez) = &self.bluez else {
            return self.retry.timeout();
        };
        let now = Instant::now();
        let silent = self.silent.iter().filter_map(|s| s.until);
        let silent = silent
            .min()
            .map(|until| until.saturating_duration_since(now));
        [bluez.timeout(), silent].into_iter().flatten().min()
    }

    /// The control center opens: without the bus, asked at once.
    pub fn ask_now(&mut self) {
        self.retry.ask_now();
    }

    /// Whether the system bus to BlueZ fails (`Retry::failing`).
    pub fn failing(&self) -> bool {
        self.retry.failing()
    }

    /// The question's window, while it shows.
    pub fn window(&self) -> Option<WindowId> {
        self.asking.as_ref().map(|a| a.window)
    }

    /// What BlueZ said, if `ready`, and the dialog's input: whether what
    /// the control center shows changed.
    pub fn handle(&mut self, app: &mut App, ready: bool, events: Option<Events>) -> bool {
        let mut changed = false;
        // Readable, or due: a call reached its deadline, or sd-bus holds
        // what it read already – it says so by a timeout of zero, and only
        // `process` empties it (else the loop would turn without end).
        let due = self.timeout().is_some_and(|t| t.is_zero());
        if (ready || due)
            && let Some(bluez) = &mut self.bluez
        {
            match bluez.process() {
                Ok(happened) => {
                    for event in happened {
                        changed |= self.happened(app, event);
                    }
                }
                Err(e) => {
                    // The system bus is gone; so is the agent.
                    match self.retry.ended(true) {
                        Ok(()) => warn!("Bluetooth: {e}; asked again"),
                        Err(pause) => warn!("Bluetooth: {e}{pause}"),
                    }
                    self.bluez = None;
                    self.waiting.clear();
                    if let Some(asking) = self.asking.take() {
                        app.close(asking.window);
                    }
                    changed = true;
                }
            }
        }
        if self.bluez.is_none() && self.retry.due() {
            match Bluez::new() {
                Ok(bluez) => {
                    self.bluez = Some(bluez);
                    self.retry.began();
                    // The bus answered: what Bluetooth gives comes over it.
                    self.retry.answered();
                    changed = true;
                }
                Err(e) => warn!("Bluetooth: {e}{}", self.retry.failed()),
            }
        }
        changed |= self.listen(Instant::now());
        if let Some(events) = events {
            self.input(app, events);
            // An answer sends a call: shown as under way at once.
            changed = true;
        }
        self.next(app);
        changed
    }

    /// Bluetooth as it is now.
    pub fn now(&self) -> Now {
        let unavailable = Now {
            power: Power::Unavailable,
            connected: Vec::new(),
            rows: Vec::new(),
        };
        let Some(bluez) = &self.bluez else {
            return unavailable;
        };
        let Some(adapter) = bluez.adapter() else {
            return unavailable;
        };
        let power = if adapter.powered {
            Power::On
        } else if adapter.blocked {
            Power::Blocked
        } else {
            Power::Off
        };
        let ours = |d: &&Device| d.adapter == adapter.path;
        let anew = |d: &&Device| self.anew.as_ref().is_some_and(|a| a.path == d.path);
        let mut paired: Vec<&Device> = bluez
            .devices()
            .iter()
            .filter(ours)
            .filter(|d| d.paired || anew(d))
            .collect();
        // Forgotten by BlueZ and not found again yet: as it was.
        if let Some(a) = &self.anew
            && bluez.device(&a.path).is_none()
        {
            paired.push(a);
        }
        paired.sort_by(|a, b| a.alias.cmp(&b.alias));
        let connected = paired
            .iter()
            .filter(|d| !anew(d) && shown(d, self.failure(&d.path), self.sound(d)).1)
            .map(|d| printable(&d.alias))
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
        if !paired.is_empty() {
            rows.push(heading(MY_DEVICES));
            rows.extend(paired.iter().map(|d| self.row(d)));
        }
        rows.push(heading(NEARBY_DEVICES));
        let nearby = bluez
            .devices()
            .iter()
            .filter(ours)
            .filter(|d| !d.paired && d.named && !anew(d))
            .take(NEARBY)
            .map(|d| self.row(d));
        let before = rows.len();
        rows.extend(nearby);
        if rows.len() == before {
            rows.push(line("Searching…"));
        }
        Now {
            power,
            connected,
            rows,
        }
    }

    /// A device's row.
    fn row(&self, d: &Device) -> Row {
        let (state, on) = if self.anew.as_ref().is_some_and(|a| a.path == d.path) {
            (Some("Pairing…".to_owned()), false)
        } else {
            shown(d, self.failure(&d.path), self.sound(d))
        };
        Row {
            target: Some(d.path.clone()),
            label: printable(&d.alias),
            symbol: Some(symbol(d.icon.as_deref())),
            on,
            state,
            heading: false,
        }
    }

    fn failure(&self, path: &str) -> Option<Failure> {
        self.failed
            .iter()
            .find(|f| f.path == path)
            .map(|f| f.failure)
    }

    /// The tile's button, as GNOME's: off blocks the radio in rfkill, which
    /// stays across restarts – through the Wi-Fi service, the shell never
    /// touches rfkill (ADR 0035 §6.3); the radio to switch on, if one is to.
    /// On unblocks it, and BlueZ powers the adapter by itself
    /// (`btd_adapter_restore_powered`); an adapter off without a block –
    /// BlueZ' `AutoEnable` off, or powered off elsewhere – is powered here.
    pub fn toggle(&mut self) -> Option<bool> {
        let bluez = self.bluez.as_mut()?;
        let adapter = bluez.adapter()?;
        let (path, powered, blocked) = (adapter.path.clone(), adapter.powered, adapter.blocked);
        if powered || blocked {
            return Some(!powered);
        }
        info!("Bluetooth: switched on");
        bluez.set_powered(&path, true);
        None
    }

    /// A press on a row of the list: a paired device connects or
    /// disconnects, a nearby one pairs. Nothing while one goes on.
    pub fn press(&mut self, row: &Row) {
        let known = |b: &Bluez| row.target.as_ref().and_then(|p| b.device(p).cloned());
        let Some(d) = self.bluez.as_ref().and_then(known) else {
            return;
        };
        let sound = self.sound(&d);
        if d.doing.is_some() || d.connected && sound == Sound::Coming {
            return;
        }
        let (Some(bluez), path) = (&mut self.bluez, &d.path) else {
            return;
        };
        let (paired, connected, alias) = (d.paired, d.connected, d.alias.clone());
        let failure = self
            .failed
            .iter()
            .find(|f| f.path == *path)
            .map(|f| f.failure);
        self.failed.retain(|f| f.path != *path);
        if !paired {
            info!("Bluetooth: pairing a nearby device");
            bluez.pair(path);
        } else if connected && failure.is_none() && sound == Sound::There {
            info!("Bluetooth: disconnecting {alias}");
            bluez.disconnect(path);
        } else {
            info!("Bluetooth: connecting {alias}");
            bluez.connect(path);
            self.pressed = Some(path.clone());
            // Linked already and silent: on its way once more.
            for silent in self.silent.iter_mut().filter(|s| s.path == *path) {
                silent.until = Some(Instant::now() + SOUND_WITHIN);
            }
        }
    }

    /// The list is open or not: while it is, the adapter searches and
    /// others find the computer.
    pub fn browse(&mut self, open: bool) {
        let Some(bluez) = &mut self.bluez else {
            return;
        };
        let adapter = bluez
            .adapter()
            .filter(|a| open && a.powered)
            .map(|a| a.path.clone());
        bluez.browse(adapter.as_deref());
        if !open {
            self.failed.clear();
        }
    }

    /// The question drawn, if it waits to be.
    pub fn draw(&mut self, app: &mut App, appearance: Appearance) -> Result<(), String> {
        let Some(asking) = &mut self.asking else {
            return Ok(());
        };
        if !(asking.redraw && app.ready(asking.window)) {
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
                // A link that came up again after it went down is a new
                // connection: what failed before is over.
                if let Some(bluez) = &self.bluez {
                    self.failed.retain_mut(|f| match bluez.device(&f.path) {
                        Some(d) if d.connected => !f.went_down,
                        Some(_) => {
                            f.went_down = true;
                            true
                        }
                        None => false,
                    });
                }
                // Paired anew no more: neither waiting to be found nor
                // pairing (BlueZ restarted, or the pairing began elsewhere).
                if let Some(bluez) = &self.bluez
                    && let Some(a) = &self.anew
                    && bluez.pairing_anew() != Some(a.path.as_str())
                    && bluez
                        .device(&a.path)
                        .is_none_or(|d| d.doing != Some(Doing::Pairing))
                {
                    self.anew = None;
                }
                // A code to type shows until its device is paired.
                if let Some(bluez) = &self.bluez {
                    let paired: Vec<String> = bluez
                        .devices()
                        .iter()
                        .filter(|d| d.paired)
                        .map(|d| d.path.clone())
                        .collect();
                    self.close_shown(app, |device| paired.iter().any(|p| p == device));
                }
                true
            }
            Event::Ask(ask) => {
                info!("Bluetooth asks: {}", said(&ask.question));
                match &mut self.asking {
                    // A code shown again, with more digits typed.
                    Some(asking) if asking.ask.id == ask.id => {
                        asking.dialog = dialog_for(&ask.question, &asking.name);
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
                let name = self.name(&device);
                self.failed.retain(|f| f.path != device);
                if doing == Doing::Pairing {
                    self.anew.take_if(|a| a.path == device);
                }
                let pressed =
                    doing == Doing::Connecting && self.pressed.take_if(|p| *p == device).is_some();
                match result {
                    Ok(()) => info!("Bluetooth: {doing:?} {name}: done"),
                    Err(e) => {
                        info!("Bluetooth: {doing:?} {name}: {e}");
                        // The device lost Beize's key: forget it and pair
                        // anew, in the same press (a Connect is always one).
                        if pressed
                            && e.message == KEY_MISSING
                            && let Some(bluez) = &mut self.bluez
                        {
                            info!("Bluetooth: pairing {name} anew, it lost Beize's key");
                            self.anew = bluez.device(&device).cloned();
                            bluez.pair_anew(&device);
                            self.failed.push(Failed {
                                path: device.clone(),
                                failure: Failure::Anew,
                                went_down: false,
                            });
                            return true;
                        }
                        let failure = match doing {
                            Doing::Pairing => Failure::Pair,
                            _ => Failure::Connect,
                        };
                        let went_down = self
                            .bluez
                            .as_ref()
                            .and_then(|b| b.device(&device))
                            .is_none_or(|d| !d.connected);
                        self.failed.push(Failed {
                            path: device.clone(),
                            failure,
                            went_down,
                        });
                    }
                }
                if doing == Doing::Pairing {
                    self.close_shown(app, |d| d == device);
                }
                true
            }
        }
    }

    /// A device's name, for a dialog and the journal.
    fn name(&self, path: &str) -> String {
        self.bluez
            .as_ref()
            .and_then(|b| b.device(path))
            .map_or_else(|| "A device".to_owned(), |d| printable(&d.alias))
    }

    /// Closes the codes shown for the devices `done` picks: their pairing
    /// ended.
    fn close_shown(&mut self, app: &mut App, done: impl Fn(&str) -> bool) {
        if let Some(asking) = &self.asking
            && asking.ask.question.shows()
            && done(&asking.ask.device)
            && let Some(asking) = self.asking.take()
        {
            app.close(asking.window);
            self.answer(asking.ask.id, Reply::Yes);
        }
        let gone: Vec<u32> = self
            .waiting
            .iter()
            .filter(|w| w.question.shows() && done(&w.device))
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
            let name = self.name(&ask.device);
            let dialog = dialog_for(&ask.question, &name);
            let overlay = Overlay {
                namespace: "bluetooth-pairing",
                size: dialog.size(app.text()),
                // A code to type goes to the device, not here.
                keyboard: !ask.question.shows(),
                at: Place::Centre,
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
        asking.redraw |= events.configured;
        let mut reply = events.closed.then_some(Reply::Cancel);
        let size = app.size(asking.window);
        for input in &events.input {
            match asking.dialog.input(input, size) {
                // No pasting a code.
                dialog::Outcome::None
                | dialog::Outcome::Paste
                | dialog::Outcome::Choose
                | dialog::Outcome::Chosen(_) => {}
                dialog::Outcome::Changed => asking.redraw = true,
                dialog::Outcome::Cancelled => reply = Some(Reply::Cancel),
                dialog::Outcome::Confirmed => {
                    match confirmed(&mut asking.dialog, &asking.ask.question) {
                        Ok(answer) => reply = Some(answer),
                        Err(note) => {
                            asking.dialog.set_note(Some(Note {
                                text: note.replace("{name}", &asking.name),
                                error: true,
                            }));
                            let size = asking.dialog.size(app.text());
                            app.set_panel_size(asking.window, size);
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

/// Brings `silent` up to `now`: those of `devices` linked that should play
/// and are not among `playing`. Whether the wait for one ended.
fn silent_now(
    silent: &mut Vec<Silent>,
    devices: &[Device],
    playing: &[String],
    now: Instant,
) -> bool {
    let mute = |d: &&Device| {
        let address = d
            .path
            .rsplit_once("dev_")
            .map_or("", |(_, address)| address);
        d.connected && d.paired && sounds(d) && !playing.iter().any(|p| p == address)
    };
    silent.retain(|s| devices.iter().filter(mute).any(|d| d.path == s.path));
    for d in devices.iter().filter(mute) {
        if !silent.iter().any(|s| s.path == d.path) {
            silent.push(Silent {
                path: d.path.clone(),
                until: Some(now + SOUND_WITHIN),
            });
        }
    }
    let mut ended = false;
    for s in silent.iter_mut() {
        if s.until.take_if(|until| *until <= now).is_some() {
            info!("Bluetooth: a device is linked, and has no sound");
            ended = true;
        }
    }
    ended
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

    /// A failed Connect that left the link up shows as failed, not
    /// connected, in the row and the tile alike (0.5.138: the AirPods
    /// "Connected" with no profile for a minute).
    #[test]
    fn a_failure_outranks_a_link_without_profiles() {
        let d = Device {
            path: "/org/bluez/hci0/dev_30_0E_43_3A_DD_2B".into(),
            adapter: "/org/bluez/hci0".into(),
            alias: "AirPods Pro".into(),
            named: true,
            icon: Some("audio-headphones".into()),
            paired: true,
            connected: true,
            resolved: true,
            battery: None,
            doing: None,
        };
        let shown = |d: &Device, failure| super::shown(d, failure, Sound::There);
        assert_eq!(shown(&d, None), (Some("Connected".into()), true));
        assert_eq!(
            shown(&d, Some(Failure::Connect)),
            (Some("Couldn't Connect".into()), false)
        );
        let down = Device {
            connected: false,
            ..d.clone()
        };
        assert_eq!(
            shown(&d, Some(Failure::Anew)),
            (Some("Pairing…".into()), false)
        );
        assert_eq!(shown(&down, None), (None, false));
        let connecting = Device {
            doing: Some(Doing::Connecting),
            ..d
        };
        assert_eq!(
            shown(&connecting, Some(Failure::Connect)),
            (Some("Connecting…".into()), false)
        );
    }

    /// Headphones linked are connected once the sound server has them, and
    /// not at all if it never does; a phone's link is all there is.
    #[test]
    fn headphones_are_connected_once_they_play() {
        let device = |address: &str, icon: &str| Device {
            path: format!("/org/bluez/hci0/dev_{address}"),
            adapter: "/org/bluez/hci0".into(),
            alias: address.into(),
            named: true,
            icon: Some(icon.into()),
            paired: true,
            connected: true,
            resolved: true,
            battery: None,
            doing: None,
        };
        let devices = [
            device("30_0E", "audio-headphones"),
            device("AA_BB", "phone"),
        ];
        let (now, mut silent) = (Instant::now(), Vec::new());
        let paths = |silent: &[Silent]| -> Vec<(String, bool)> {
            let each = silent.iter();
            each.map(|s| (s.path.clone(), s.until.is_some())).collect()
        };
        let pods = devices[0].path.clone();
        assert!(!silent_now(&mut silent, &devices, &[], now));
        assert_eq!(paths(&silent), [(pods.clone(), true)]);
        // They play; then their profiles go, the link stays.
        silent_now(&mut silent, &devices, &["30_0E".into()], now);
        assert!(silent.is_empty());
        silent_now(&mut silent, &devices, &[], now);
        assert!(!silent_now(
            &mut silent,
            &devices,
            &[],
            now + SOUND_WITHIN / 2
        ));
        assert!(silent_now(&mut silent, &devices, &[], now + SOUND_WITHIN));
        assert_eq!(paths(&silent), [(pods, false)]);
        assert!(!silent_now(
            &mut silent,
            &devices,
            &[],
            now + 2 * SOUND_WITHIN
        ));
        assert_eq!(
            [Sound::There, Sound::Coming, Sound::Missing].map(|s| shown(&devices[0], None, s)),
            [
                (Some("Connected".into()), true),
                (Some("Connecting…".into()), false),
                (None, false)
            ]
        );
        // The link gone, nothing is left of it.
        silent_now(&mut silent, &[], &[], now);
        assert!(silent.is_empty());
    }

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
        let device = |label: &str, state: Option<&str>| Row {
            target: Some(format!("/org/bluez/hci0/dev_{label}")),
            label: label.into(),
            symbol: Some("headphones"),
            on: state.is_some(),
            state: state.map(str::to_owned),
            heading: false,
        };
        let now = Now {
            power: Power::On,
            connected: vec!["AirPods".into()],
            rows: vec![
                heading(MY_DEVICES),
                device("AirPods", Some("80 %")),
                device("Keyboard", None),
                heading(NEARBY_DEVICES),
                device("Someone's Phone", None),
            ],
        };
        assert_eq!(
            now.to_string(),
            "on; paired AirPods (80 %), Keyboard; nearby 1"
        );
        let searching = Now {
            power: Power::On,
            connected: vec![],
            rows: vec![heading(NEARBY_DEVICES), line("Searching…")],
        };
        assert_eq!(searching.to_string(), "on; nearby 0");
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

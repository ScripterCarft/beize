//! The shell's state and one turn of its event loop (`Shell::turn`): what
//! the compositor, the minute's timer, networkd, the device service, the
//! sound server, BlueZ, the media players, the brightness service and polkit said, handled source by source in a fixed
//! order, then what changed drawn. Each panel and popup is drawn once the compositor has configured
//! it and it is ready for a frame.

use super::*;
use std::time::{Duration, Instant};

/// How long the pointer rests on a tile before its line, too long, scrolls
/// (`control_center`).
const SCROLL_AFTER: std::time::Duration = std::time::Duration::from_secs(1);

use beize_app_client::Right;
use beize_ui::{Motion, Spring};
use control_center::{Level, Module, Opened};

mod control;
mod hud;
mod notes;

/// What one dispatch brought: each window's events and the watches ready.
struct Turn {
    ready: Vec<usize>,
    /// Which of `ready` are networkd's watches (its state files, the
    /// answer under way) and the device service's.
    network_at: (Option<usize>, Option<usize>),
    /// Where libpulse's watches begin in `ready`, and how many.
    sound_at: (usize, usize),
    /// BlueZ' connection's watches: to read, and to write while it wants.
    bluetooth_at: Vec<usize>,
    /// The session bus' watches, as BlueZ'.
    media_at: Vec<usize>,
    /// The notifications' buses.
    notes_at: Vec<usize>,
    /// The Wi-Fi service's connections.
    wifi_at: Vec<usize>,
    /// The brightness service's.
    brightness_at: Vec<usize>,
    /// The updater's status and the check's answer.
    updates_at: Vec<usize>,
    /// The directory of the installed apps.
    installed_at: Option<usize>,
    desktop: bool,
    bar: beize_ui::Events,
    dock: beize_ui::Events,
    open: Option<beize_ui::Events>,
    submenu: Option<beize_ui::Events>,
    asking: Option<beize_ui::Events>,
    switching: Option<beize_ui::Events>,
    hud: Option<beize_ui::Events>,
    in_use_over: Option<beize_ui::Events>,
    notes: Option<beize_ui::Events>,
    auth: Option<beize_ui::Events>,
    question: Option<beize_ui::Events>,
    /// The authentication dialog's menu of who may answer.
    auth_menu: Option<beize_ui::Events>,
    bluetooth: Option<beize_ui::Events>,
    wifi: Option<beize_ui::Events>,
}

/// A menu to open once the one open is closed: which, its anchor, its
/// alignment.
type Opening = Option<(Open, Rect, Align)>;

/// An app's name and icon from its desktop file, read once each.
fn names(known: &mut HashMap<String, apps::App>, app_id: &str) -> apps::App {
    known
        .entry(app_id.to_owned())
        .or_insert_with(|| apps::app(app_id))
        .clone()
}

/// Whether `events` hold a press of the left or right button.
fn pressed(events: &beize_ui::Events) -> bool {
    events.input.iter().any(|i| {
        matches!(
            i,
            Input::Pointer(Pointer::Button {
                button: Button::Left | Button::Right,
                pressed: true,
            })
        )
    })
}

pub(crate) struct Shell {
    app: App,
    bar: WindowId,
    dock_panel: WindowId,
    known: HashMap<String, apps::App>,
    minutes: beize_ui::Minutes,
    // networkd, followed on this loop; the network as last answered,
    // offline until the first answer.
    network_watch: network::Watch,
    network: network::Status,
    // The chain of sound, Bluetooth and Wi-Fi devices (ADR 0035 §6), as the
    // device service sends it; none until its first answer, and as it was
    // last without the service.
    devices: beize_devices::Watch,
    chain: beize_devices::Chain,
    // Sound (ADR 0035 §5): libpulse on this loop, the one place the sound
    // is (`Sound::now`); what the journal last said of it, to say only what
    // changed; the slider dragged. `volume_shown` only glides to it.
    sound: sound::Sound,
    sound_said: Option<sound::Now>,
    drag: Option<Level>,
    // Bluetooth (ADR 0035 §2, §5): BlueZ on this loop, as last shown.
    bluetooth: bluetooth::Bluetooth,
    bluetooth_now: bluetooth::Now,
    // The media player (ADR 0035 §5), as last shown; none when nothing plays.
    media: media::Media,
    media_now: Option<media::Now>,
    // Wi-Fi (ADR 0035 §7): beize-wireless on this loop, as last shown; its
    // list open, which scans.
    wifi: wifi::Wifi,
    wifi_now: wifi::Now,
    wifi_browsing: bool,
    // The screen's brightness (ADR 0035 §5); the control center open, for it.
    brightness: brightness::Brightness,
    brightness_browsing: bool,
    // The control center's module open, how far it has grown out of its
    // tile (timed from `since`, slower by `BEIZE_ANIMATIONS_SLOWER`), its
    // row under the pointer, and where its rows were said to be.
    module_open: Option<Module>,
    module_grows: Motion,
    module_growing: bool,
    /// The module goes back into its tile (`back_from_module`).
    module_closing: bool,
    /// The slider whose value shows above its knob, and how far it has
    /// faded in (`control_center::value_bubble`).
    bubble_of: Option<Level>,
    bubble_shows: Motion,
    /// The volume and the brightness as their sliders show them: a change
    /// from elsewhere – a key, another output, the monitor – glides there
    /// (`glide`).
    volume_shown: Motion,
    brightness_shown: Motion,
    /// The level shown a moment with the control center closed (`hud`):
    /// its window, which level, until when it stays – none until its
    /// first frame is on the screen.
    hud: Option<WindowId>,
    hud_level: Level,
    hud_until: Option<std::time::Duration>,
    redraw_hud: bool,
    /// The pointer over it, and its knob faded in so far.
    hud_hover: bool,
    hud_x: f64,
    hud_knob: Motion,
    hud_bubble: Motion,
    hud_drag: bool,
    /// The device's symbol in the control center's button while it shows.
    bar_symbol: &'static str,
    bar_level: Motion,
    since: Instant,
    slower: f64,
    hover: Option<usize>,
    rows_said: Vec<(i32, i32)>,
    /// Its buttons, as last said.
    controls_said: Vec<(&'static str, (i32, i32))>,
    /// The dock's tiles, as last said.
    tiles_said: String,
    /// The services that do not answer, as the control center shows them.
    failing: control_center::Failing,
    /// The tile with a line under the pointer, and since when: its line
    /// scrolls after `SCROLL_AFTER` if too long; whether that is still to
    /// come.
    tile_hover: Option<(control_center::Tile, std::time::Duration)>,
    scroll_due: bool,
    /// A line scrolled in the last frame: said once as it begins.
    scrolling: bool,
    // The adapter searches for the open list.
    browsing: bool,
    look: BarLook,
    appearance: Appearance,
    backdrop: Appearance,

    // Once the bar and the dock are drawn, the compositor shows the
    // desktop (ADR 0028 §6).
    bar_drawn: bool,
    dock_drawn: bool,
    ready: bool,
    // What changed since a panel's last frame, drawn once it is ready.
    redraw_bar: bool,
    redraw_dock: bool,

    // The bar: the active window (its menus show, its app's windows in its
    // name's), the time it shows – the clock set within the minute (NTS at
    // boot) changes nothing to draw –, its buttons as last drawn and where
    // the pointer is on it, and where it last was, off the bar too: the
    // compositor repeats the place when a menu changes, and only moving
    // goes from menu to menu.
    active_name: Option<String>,
    active: Option<beize_ui::DesktopWindow>,
    shown_time: Option<String>,
    buttons: Buttons,
    on_bar: Option<(f64, f64)>,
    bar_pointer: (f64, f64),

    dock: Dock,
    dock_width: u32,
    // The apps told to quit, with the windows asked to close.
    quitting: Vec<(String, Vec<beize_ui::DesktopWindowId>)>,

    // The open menu: which, its popup, and whether it waits to be drawn;
    // the menu of a dock tile, an app or Window while it is open, with its
    // entries' commands; the menu of a command of the open menu (Move &
    // Resize), its popup and whether it waits to be drawn.
    open: Option<(Open, WindowId)>,
    redraw_open: bool,
    beize_menu: Menu,
    control_center: ControlCenter,
    dock_menu: Option<(Menu, Vec<Option<dock::Command>>)>,
    on_menu: Option<(f64, f64)>,
    submenu: Option<(WindowId, Menu, Vec<Option<dock::Command>>)>,
    redraw_submenu: bool,

    // The dialog open, what it confirms if anything, and whether it waits
    // to be drawn.
    asking: Option<(WindowId, Dialog, Option<Command>)>,
    // The version the question for a restart names.
    asked_for: Option<String>,
    // What the Beize menu asked for and did not get.
    refused: Refused,
    // What the updater does and what waits (ADR 0020).
    updates: updates::Updates,
    installed: installed::Installed,
    redraw_asking: bool,
    // Alt+Tab's window while it shows, and whether it waits to be drawn.
    switching: Option<(WindowId, Switcher)>,
    redraw_switching: bool,
    // polkit's agent and its dialog (ADR 0031).
    auth: auth::Auth,
    /// An app wants to hear the microphone or to film (ADR 0039 §4).
    questions: questions::Questions,
    /// Who hears or films, as the bar shows it, and the capsule over a window
    /// that fills the screen and hides the bar.
    in_use: questions::InUse,
    /// 1 as a capsule, 0 as a dot.
    in_use_wide: Motion,
    in_use_over: Option<(WindowId, [bool; 2])>,
    redraw_in_use_over: bool,
    /// It could not be shown: tried again then.
    in_use_again: Option<Duration>,
    /// The notifications (ADR 0040).
    notes: notes::Notes,
    /// Tells systemd that this loop runs.
    watchdog: beize_ui::watchdog::Watchdog,
}

impl Shell {
    pub(crate) fn new() -> Result<Shell, String> {
        let mut app = App::connect().map_err(|e| e.to_string())?;
        let bar = app
            .panel(&Panel {
                namespace: "menu-bar",
                edge: Edge::Top,
                width: 0,
                height: HEIGHT,
                margin: 0,
                translucent: true,
            })
            .map_err(|e| e.to_string())?;
        let mut known = HashMap::new();
        let installed = installed::Installed::new();
        let dock = Dock::new(installed.apps(), &mut |id: &str| names(&mut known, id));
        let dock_panel = app
            .panel(&Panel {
                namespace: "dock",
                edge: Edge::Bottom,
                width: dock.width(),
                height: dock::HEIGHT,
                margin: dock::MARGIN,
                translucent: true,
            })
            .map_err(|e| e.to_string())?;
        app.watch_desktop().map_err(|e| e.to_string())?;
        info!("menu bar and dock on {}", app.gpu_name());
        let minutes = beize_ui::Minutes::new().map_err(|e| format!("the minute's timer: {e}"))?;
        let network_watch = network::Watch::new();
        // The chain comes with the service's first answer, in a turn.
        let devices = beize_devices::watch();
        let chain = beize_devices::Chain::default();
        let look = BarLook::from_environment();
        info!("menu bar {look:?}");
        let bluetooth = bluetooth::Bluetooth::new();
        let wifi = wifi::Wifi::new();
        let updates = updates::Updates::new().map_err(|e| format!("a pipe of its own: {e}"))?;
        Ok(Shell {
            appearance: app.appearance(),
            backdrop: app.menu_bar_backdrop(),
            app,
            bar,
            dock_panel,
            known,
            minutes,
            network_watch,
            network: network::Status::default(),
            devices,
            control_center: ControlCenter::new(None, false),
            chain,
            sound: sound::Sound::new(),
            sound_said: None,
            drag: None,
            bluetooth_now: bluetooth.now(),
            bluetooth,
            media: media::Media::new(),
            media_now: None,
            wifi_now: wifi.now(),
            wifi,
            wifi_browsing: false,
            brightness: brightness::Brightness::new(),
            brightness_browsing: false,
            module_open: None,
            module_grows: Motion::new(1.0, 0.001),
            module_growing: false,
            module_closing: false,
            bubble_of: None,
            bubble_shows: Motion::new(0.0, 0.001),
            volume_shown: Motion::new(0.0, 0.001),
            brightness_shown: Motion::new(0.0, 0.001),
            hud: None,
            hud_level: Level::Volume,
            hud_until: None,
            redraw_hud: false,
            hud_hover: false,
            hud_x: 0.0,
            hud_knob: Motion::new(0.0, 0.001),
            hud_bubble: Motion::new(0.0, 0.001),
            hud_drag: false,
            bar_symbol: "speaker-high",
            bar_level: Motion::new(0.0, 0.001),
            since: Instant::now(),
            slower: std::env::var("BEIZE_ANIMATIONS_SLOWER")
                .ok()
                .and_then(|factor| factor.trim().parse::<f64>().ok())
                .filter(|factor| factor.is_finite() && *factor >= 1.0)
                .unwrap_or(1.0),
            hover: None,
            rows_said: Vec::new(),
            controls_said: Vec::new(),
            tiles_said: String::new(),
            failing: control_center::Failing::default(),
            tile_hover: None,
            scroll_due: false,
            scrolling: false,
            browsing: false,
            look,
            bar_drawn: false,
            dock_drawn: false,
            ready: false,
            redraw_bar: false,
            redraw_dock: false,
            active_name: None,
            active: None,
            shown_time: None,
            buttons: Buttons::default(),
            on_bar: None,
            bar_pointer: (-1.0, -1.0),
            dock_width: dock.width(),
            quitting: Vec::new(),
            dock,
            open: None,
            redraw_open: false,
            beize_menu: Menu::new(beize_menu_entries(updates.status())),
            updates,
            installed,
            asked_for: None,
            dock_menu: None,
            on_menu: None,
            submenu: None,
            redraw_submenu: false,
            asking: None,
            refused: Refused::new().map_err(|e| format!("a pipe of its own: {e}"))?,
            redraw_asking: false,
            switching: None,
            redraw_switching: false,
            auth: auth::Auth::new(),
            questions: questions::Questions::new(),
            in_use: questions::InUse::default(),
            in_use_wide: Motion::new(1.0, 0.002),
            in_use_over: None,
            redraw_in_use_over: false,
            in_use_again: None,
            notes: notes::Notes::new(),
            watchdog: beize_ui::watchdog::Watchdog::new(),
        })
    }

    /// One turn: waits for the compositor or a watch, handles what came,
    /// draws what changed.
    pub(crate) fn turn(&mut self) -> Result<(), String> {
        let mut watches = vec![Watch::Read(self.minutes.fd())];
        let (changes, answer) = self.network_watch.fds();
        let mut network_at = (None, None);
        for (fd, at) in [(changes, &mut network_at.0), (answer, &mut network_at.1)] {
            if let Some(fd) = fd {
                watches.push(Watch::Read(fd));
                *at = Some(watches.len() - 1);
            }
        }
        if let Some(fd) = self.devices.fd() {
            watches.push(Watch::Read(fd));
        }
        let sound_watches = self.sound.watches();
        let sound_at = (watches.len(), sound_watches.len());
        for (fd, wait) in sound_watches {
            // SAFETY: libpulse keeps the descriptor open while its event
            // lives, and frees events only from its callbacks, which run
            // after this turn's wait (`sound::mainloop`).
            let fd = unsafe { BorrowedFd::borrow_raw(fd) };
            watches.push(match wait {
                sound::Wait::Read => Watch::Read(fd),
                sound::Wait::Write => Watch::Write(fd),
            });
        }
        let mut bluetooth_at = Vec::new();
        if let Some((fd, write)) = self.bluetooth.fd() {
            watches.push(Watch::Read(fd));
            bluetooth_at.push(watches.len() - 1);
            if write {
                watches.push(Watch::Write(fd));
                bluetooth_at.push(watches.len() - 1);
            }
        }
        let mut media_at = Vec::new();
        if let Some((fd, write)) = self.media.fd() {
            watches.push(Watch::Read(fd));
            media_at.push(watches.len() - 1);
            if write {
                watches.push(Watch::Write(fd));
                media_at.push(watches.len() - 1);
            }
        }
        let mut notes_at = Vec::new();
        for (fd, write) in self.notes.fds() {
            watches.push(Watch::Read(fd));
            notes_at.push(watches.len() - 1);
            if write {
                watches.push(Watch::Write(fd));
                notes_at.push(watches.len() - 1);
            }
        }
        let mut wifi_at = Vec::new();
        for fd in self.wifi.fds() {
            watches.push(Watch::Read(fd));
            wifi_at.push(watches.len() - 1);
        }
        let mut brightness_at = Vec::new();
        for fd in self.brightness.fds() {
            watches.push(Watch::Read(fd));
            brightness_at.push(watches.len() - 1);
        }
        let mut updates_at = Vec::new();
        for fd in self.updates.fds() {
            watches.push(Watch::Read(fd));
            updates_at.push(watches.len() - 1);
        }
        let installed_at = self.installed.fd().map(|fd| {
            watches.push(Watch::Read(fd));
            watches.len() - 1
        });
        if let Some(fd) = self.questions.fd() {
            watches.push(Watch::Read(fd));
        }
        let (auth_fds, auth_watched) = self.auth.watches(watches.len());
        watches.extend(auth_fds);
        watches.push(Watch::Read(self.refused.fd()));
        let refused_at = watches.len() - 1;
        let timeout = [
            self.sound.timeout(),
            self.network_watch.timeout(),
            self.scroll_timeout(),
            self.bluetooth.timeout(),
            self.media.timeout(),
            self.auth.timeout(),
            self.hud_timeout(),
            self.in_use.timeout(self.since.elapsed()),
            self.in_use_again
                .map(|again| again.saturating_sub(self.since.elapsed())),
            self.notes.timeout(self.since.elapsed()),
            self.devices.timeout(),
            self.wifi.timeout(),
            self.brightness.timeout(),
            // What a question waited for went after the questions' turn.
            (self.questions.wait() && self.may_ask()).then_some(Duration::ZERO),
        ]
        .into_iter()
        .flatten()
        .min();
        let mut dispatched = self
            .app
            .dispatch(self.watchdog.wait(timeout), &watches)
            .map_err(|e| e.to_string())?;
        self.watchdog.beat();
        drop(watches);
        // Apps the dock starts, once their activation tokens are made.
        for (app_id, token) in self.app.take_activation_tokens() {
            if !self.token_for_note(&app_id, &token) {
                beize_systemd::apps::start(&app_id, Some(token));
            }
        }
        let mut turn = Turn {
            bar: dispatched.take(self.bar),
            dock: dispatched.take(self.dock_panel),
            open: self.open.map(|(_, id)| dispatched.take(id)),
            submenu: self.submenu.as_ref().map(|(id, ..)| dispatched.take(*id)),
            asking: self.asking.as_ref().map(|(id, ..)| dispatched.take(*id)),
            switching: self.switching.as_ref().map(|(id, _)| dispatched.take(*id)),
            hud: self.hud.map(|id| dispatched.take(id)),
            in_use_over: self.in_use_over.map(|(id, _)| dispatched.take(id)),
            notes: self.notes.window().map(|id| dispatched.take(id)),
            auth: self.auth.window().map(|id| dispatched.take(id)),
            question: self.questions.window().map(|id| dispatched.take(id)),
            auth_menu: self.auth.menu().map(|id| dispatched.take(id)),
            bluetooth: self.bluetooth.window().map(|id| dispatched.take(id)),
            wifi: self.wifi.window().map(|id| dispatched.take(id)),
            ready: std::mem::take(&mut dispatched.ready),
            network_at,
            sound_at,
            bluetooth_at,
            media_at,
            notes_at,
            wifi_at,
            brightness_at,
            updates_at,
            installed_at,
            desktop: dispatched.desktop,
        };
        if turn.bar.closed || turn.dock.closed {
            // Its screen went: a failure, so the service manager starts the
            // shell again.
            return Err("the compositor closed a panel".into());
        }
        self.timers(&turn)?;
        self.devices_changed();
        self.sound_changed(&turn);
        self.bluetooth_changed(&mut turn);
        self.media_changed(&turn);
        self.wifi_changed(&mut turn);
        self.brightness_changed(&turn);
        self.failing_changed();
        self.updates_changed(&turn);
        self.hud_turn(&turn);
        self.look_changes();
        let active_changed = self.desktop_changed(&turn);
        self.notes_turn(&turn);
        self.switcher(&turn);
        let mut opening = self.open_menu(&turn, active_changed)?;
        self.dialog(&turn)?;
        if turn.ready.contains(&refused_at)
            && let Some(command) = self.refused.take()
        {
            info!("refused: {command:?}");
            if show_dialog(&mut self.app, &mut self.asking, refusal(command), None) {
                self.redraw_asking = false;
            }
        }
        // A press elsewhere in the shell closes the open menu, as macOS'
        // (the compositor's grab closes it only for other apps' surfaces).
        let was = self.open.map(|(o, _)| o);
        if pressed(&turn.bar)
            || pressed(&turn.dock)
            || turn.asking.as_ref().is_some_and(pressed)
            || turn.auth.as_ref().is_some_and(pressed)
            || turn.question.as_ref().is_some_and(pressed)
        {
            self.close_menu();
        }
        // While the devices' module is open and Bluetooth on, the adapter
        // searches: told when that changes, not each turn.
        let browse = self.module_open == Some(Module::Devices)
            && self.bluetooth_now.power == bluetooth::Power::On;
        if browse != self.browsing {
            self.browsing = browse;
            self.bluetooth.browse(browse);
        }
        // Wi-Fi's list scans as it opens.
        let browse = self.module_open == Some(Module::Networks);
        if browse != self.wifi_browsing {
            self.wifi_browsing = browse;
            self.wifi.browse(browse);
        }
        if let Some(events) = turn.auth_menu.take() {
            self.auth.menu_input(&mut self.app, events);
        }
        let known = &mut self.known;
        self.auth.handle(
            &mut self.app,
            &turn.ready,
            &auth_watched,
            turn.auth.take(),
            &mut |id: &str| names(known, id),
        );
        let installed = &self.installed;
        self.questions.handle(
            self.since.elapsed(),
            &mut self.app,
            &mut self.sound,
            || installed.apps(),
            turn.question.take(),
        );
        if self.may_ask() {
            let known = &mut self.known;
            self.questions
                .ask_next(&mut self.app, &mut self.sound, &mut |id: &str| {
                    names(known, id)
                });
        }
        self.in_use_changes(&turn);
        for (id, right) in self.questions.take_lost() {
            self.answer_lost(id, right);
        }
        for (id, right) in self.questions.take_refused() {
            self.was_refused(id, right);
        }
        for app in self.app.take_pastes_without_keys() {
            self.paste_needs_keys(app);
        }
        self.bar_input(&turn, was, &mut opening);
        // A press beside the control center or the notifications, which the
        // compositor took: it does nothing below them. From an open module
        // back to the grid, as macOS'; else they close.
        if self.app.take_pressed_outside() {
            if self.module_open.is_some() && !self.module_closing {
                self.back_from_module();
            } else {
                self.close_menu();
            }
        }
        // Super+R: the Beize menu, or closed if it is open.
        if self.app.take_beize_menu_key() {
            if matches!(self.open, Some((Open::BeizeMenu, _))) {
                self.close_menu();
            } else {
                opening = self
                    .buttons
                    .along_bar()
                    .into_iter()
                    .find(|(to, ..)| *to == Open::BeizeMenu);
            }
        }
        if let Some(opening) = opening {
            self.open_next(opening);
        }
        self.dock_input(&turn);
        // The brightness is read as the control center opens.
        let browse = matches!(self.open, Some((Open::ControlCenter, _)));
        if browse != self.brightness_browsing {
            self.brightness_browsing = browse;
            self.brightness.browse(browse);
            if browse {
                self.ask_again();
            }
        }
        self.draw()
    }

    /// Whether an app's wish may become a question now: not over the lock screen, nor a
    /// dialog the person may be typing a password into.
    fn may_ask(&self) -> bool {
        !self.app.locked()
            && self.auth.window().is_none()
            && self.wifi.window().is_none()
            && self.bluetooth.window().is_none()
    }

    /// Closes the open menu with its submenu; the bar draws its button
    /// without the pill.
    fn close_menu(&mut self) {
        let Some((which, id)) = self.open.take() else {
            return;
        };
        if let Some((sub_id, ..)) = self.submenu.take() {
            self.app.close(sub_id);
        }
        info!("{which:?} closed");
        self.app.close(id);
        // The control center opens again with its grid, as macOS'.
        if which == Open::ControlCenter {
            self.drag = None;
            self.hover = None;
            self.tile_hover = None;
            self.scroll_due = false;
            self.scrolling = false;
            self.module_closing = false;
            self.bubble_of = None;
            self.bubble_shows.jump(0.0);
            if self.module_open.take().is_some() {
                self.control_center_changed();
            }
        }
        self.on_menu = None;
        self.beize_menu = Menu::new(beize_menu_entries(self.updates.status()));
        self.dock_menu = None;
        self.redraw_bar = true;
    }

    /// The minute's tick and the network's changes.
    fn timers(&mut self, turn: &Turn) -> Result<(), String> {
        let tick = turn.ready.contains(&0);
        if tick {
            self.minutes
                .take()
                .map_err(|e| format!("the minute's timer: {e}"))?;
        }
        let ready = |at: Option<usize>| at.is_some_and(|i| turn.ready.contains(&i));
        if let Some(now) = self
            .network_watch
            .changed(ready(turn.network_at.0), ready(turn.network_at.1))
            && now != self.network
        {
            info!("network: {now:?}");
            self.network = now;
            self.redraw_bar = true;
            self.redraw_open |= self.open.is_some_and(|(o, _)| o == Open::ControlCenter);
        }
        self.redraw_bar |= turn.bar.configured || (tick && clock::now() != self.shown_time);
        self.redraw_dock |= turn.dock.configured;
        // How long ago.
        self.redraw_open |= tick && self.open.is_some_and(|(o, _)| o == Open::Notifications);
        Ok(())
    }

    /// The updater's news: the bar's dot, the Beize menu – not while it is
    /// open: its rows stay where they are –, and About Beize.
    fn updates_changed(&mut self, turn: &Turn) {
        let ready = turn.updates_at.iter().any(|at| turn.ready.contains(at));
        if !ready {
            return;
        }
        let dot = self.updates.status().wants_attention();
        if !self.updates.changed() {
            return;
        }
        self.redraw_bar |= self.updates.status().wants_attention() != dot;
        if !matches!(self.open, Some((Open::BeizeMenu, _))) {
            self.beize_menu = Menu::new(beize_menu_entries(self.updates.status()));
        }
        self.show_about(false);
        self.question_changed();
    }

    /// The open question for a restart, if another version waits now or none
    /// does any more: it names the one that starts.
    fn question_changed(&mut self) {
        const RESTART: Command = Command::Power(Power::Restart);
        let ready = self.updates.status().ready.as_deref();
        if self.asked_for.as_deref() == ready {
            return;
        }
        if let Some((id, dialog, Some(RESTART))) = &mut self.asking {
            self.asked_for = ready.map(str::to_owned);
            *dialog = confirmation(RESTART, ready).after_another();
            let size = dialog.size(self.app.text());
            self.app.set_panel_size(*id, size);
            self.redraw_asking = true;
        }
    }

    /// About Beize as things are: opened, or brought up to date if it is.
    fn show_about(&mut self, open: bool) {
        let is_open = matches!(self.asking, Some((_, _, Some(Command::About))));
        if open && !is_open {
            self.updates.opens();
        }
        let about = self.updates.about();
        if is_open {
            let Some((id, dialog, command)) = self.asking.take() else {
                return;
            };
            let dialog = updates::dialog(about, Some(dialog), String::new());
            let size = dialog.size(self.app.text());
            self.app.set_panel_size(id, size);
            self.asking = Some((id, dialog, command));
            self.redraw_asking = true;
        } else if open {
            info!("about Beize: {}", about.lines.join(" "));
            let dialog = updates::dialog(about, None, system_name());
            if show_dialog(
                &mut self.app,
                &mut self.asking,
                dialog,
                Some(Command::About),
            ) {
                self.redraw_asking = false;
            }
        }
    }

    /// The appearance and the background behind the bar, as the compositor
    /// says them.
    fn look_changes(&mut self) {
        if self.app.appearance() != self.appearance {
            self.appearance = self.app.appearance();
            info!("appearance {:?}", self.appearance);
            self.redraw_bar = true;
            self.redraw_dock = true;
            self.redraw_open = self.open.is_some();
            self.auth.appearance_changed();
            self.questions.appearance_changed();
            self.notes.appearance_changed();
            self.bluetooth.appearance_changed();
            self.wifi.appearance_changed();
        }
        if self.app.menu_bar_backdrop() != self.backdrop {
            self.backdrop = self.app.menu_bar_backdrop();
            info!("menu bar on a {:?} background", self.backdrop);
            self.redraw_bar = true;
        }
    }

    /// The desktop's windows: the dock's tiles and the active app in the
    /// bar. Whether another window became active.
    fn desktop_changed(&mut self, turn: &Turn) -> bool {
        let installed = turn.installed_at.is_some_and(|at| turn.ready.contains(&at))
            && self.installed.changed();
        if installed {
            self.dock.installed = self.installed.apps();
            self.questions.installed(&self.dock.installed);
            // Names and icons may be others now.
            self.known.clear();
        }
        if !turn.desktop && !installed {
            return false;
        }
        let windows = self.app.desktop_windows();
        // Quit (macOS): once its windows are gone, so is the app, also one that
        // would go on without any. Not while one still asks whether to save, nor
        // when the person went on with it in a new one.
        self.quitting.retain(|(app_id, asked)| {
            let mut left = windows.iter().filter(|w| w.app_id == *app_id).peekable();
            if left.peek().is_none() {
                beize_systemd::apps::end(app_id);
                return false;
            }
            left.all(|w| asked.contains(&w.id))
        });
        let before = self.dock.summary();
        let known = &mut self.known;
        self.dock.update(&windows, &mut |id: &str| names(known, id));
        if self.dock.summary() != before || installed {
            info!("dock: {}", self.dock.summary());
            self.redraw_dock = true;
        }
        let now = windows.iter().find(|w| w.active).cloned();
        let name = now.as_ref().map(|w| names(&mut self.known, &w.app_id).name);
        if name != self.active_name {
            info!("menu bar: {}", name.as_deref().unwrap_or("(no app)"));
            self.active_name = name;
            self.redraw_bar = true;
        }
        let titles = |w: &Option<beize_ui::DesktopWindow>| {
            w.as_ref()
                .map(|w| w.menus.iter().map(|m| m.title.clone()).collect::<Vec<_>>())
        };
        self.redraw_bar |= titles(&now) != titles(&self.active);
        let changed = now.as_ref().map(|w| w.id) != self.active.as_ref().map(|w| w.id);
        self.active = now;
        changed
    }

    /// Alt+Tab: its window follows what the compositor says; the pointer
    /// selects and chooses in it.
    fn switcher(&mut self, turn: &Turn) {
        if turn.desktop {
            match (self.app.desktop_switcher(), &mut self.switching) {
                (None, Some((id, _))) => {
                    self.app.close(*id);
                    self.switching = None;
                }
                (Some(news), None) => {
                    let mut switcher = Switcher::new(news.room);
                    switcher.update(news.entries, news.selected);
                    let overlay = Overlay {
                        namespace: "switcher",
                        size: switcher.size(),
                        keyboard: false,
                        at: Place::Centre,
                    };
                    match self.app.overlay(&overlay) {
                        Ok(id) => {
                            // In at its first frame, gone at once (macOS').
                            self.app.mark_fades(id, false);
                            self.switching = Some((id, switcher));
                            self.redraw_switching = false;
                        }
                        Err(e) => warn!("the switcher: {e}"),
                    }
                }
                (Some(news), Some((id, switcher))) => {
                    let before = switcher.size();
                    self.redraw_switching |= switcher.update(news.entries, news.selected);
                    if switcher.size() != before {
                        self.app.set_panel_size(*id, switcher.size());
                    }
                }
                (None, None) => {}
            }
        }
        if let (Some(events), Some((_, switcher))) = (&turn.switching, &mut self.switching) {
            self.redraw_switching |= events.configured;
            for input in &events.input {
                match input {
                    // Moved, not only there: a pointer lying where the window
                    // opens selects nothing.
                    Input::Pointer(Pointer::Motion(x, y)) => {
                        if let Some(window) = switcher.pointer(Some((*x, *y))) {
                            self.app.switcher_hover(window);
                        }
                    }
                    Input::Pointer(Pointer::Enter(x, y)) => {
                        switcher.pointer(Some((*x, *y)));
                    }
                    Input::Pointer(Pointer::Leave) => {
                        switcher.pointer(None);
                    }
                    Input::Pointer(Pointer::Button {
                        button: Button::Left,
                        pressed: false,
                    }) => {
                        if let Some(window) = switcher.under() {
                            self.app.switcher_choose(window);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// The open menu and its submenu: what happened to them, and the
    /// command chosen once it closes. The menu beside it, if the arrows
    /// asked for it.
    fn open_menu(&mut self, turn: &Turn, active_changed: bool) -> Result<Opening, String> {
        let (Some((which, id)), Some(events)) = (self.open, &turn.open) else {
            return Ok(None);
        };
        self.redraw_open |= events.configured;
        let mut close = events.closed;
        let mut chosen = None;
        let mut tile_command = None;
        let mut neighbour = None;
        let width = self.app.size(id).0;
        // The app's and Window's menus are of the window active when they
        // opened, and their place in the bar goes with it.
        close |=
            active_changed && matches!(which, Open::AppName | Open::AppMenu(_) | Open::WindowMenu);
        // Its submenu first: a command there ends both.
        if let (Some(events), Some((sub, menu, commands))) = (&turn.submenu, &mut self.submenu) {
            self.redraw_submenu |= events.configured;
            close |= events.closed;
            let sub_width = self.app.size(*sub).0;
            for input in &events.input {
                match menu.input(input, sub_width) {
                    Outcome::None => {}
                    Outcome::Changed => self.redraw_submenu = true,
                    Outcome::Dismissed => close = true,
                    // Left: back to the menu; Right: the next along the bar.
                    Outcome::Neighbour(by) => {
                        if by > 0 {
                            neighbour = Some(by);
                        }
                        if let Some((parent, _)) = &mut self.dock_menu {
                            parent.hold(None);
                        }
                    }
                    Outcome::Chosen(i) => {
                        close = true;
                        tile_command = commands.get(i).cloned().flatten();
                    }
                }
            }
        }
        for input in &events.input {
            match input {
                Input::Pointer(Pointer::Enter(x, y) | Pointer::Motion(x, y)) => {
                    self.on_menu = Some((*x, *y));
                }
                Input::Pointer(Pointer::Leave) => self.on_menu = None,
                _ => {}
            }
            match which {
                Open::BeizeMenu => match self.beize_menu.input(input, width) {
                    Outcome::None => {}
                    Outcome::Neighbour(by) => neighbour = Some(by),
                    Outcome::Changed => self.redraw_open = true,
                    Outcome::Dismissed => close = true,
                    Outcome::Chosen(i) => {
                        close = true;
                        chosen = command_at(i);
                    }
                },
                Open::DockMenu
                | Open::AppName
                | Open::AppMenu(_)
                | Open::WindowMenu
                | Open::InUse => {
                    if let Some((menu, commands)) = &mut self.dock_menu {
                        match menu.input(input, width) {
                            Outcome::None => {}
                            Outcome::Neighbour(by) => {
                                if which.along_bar() {
                                    neighbour = Some(by);
                                }
                            }
                            Outcome::Changed => self.redraw_open = true,
                            Outcome::Dismissed => close = true,
                            Outcome::Chosen(i) => {
                                close = true;
                                tile_command = commands.get(i).cloned().flatten();
                            }
                        }
                    }
                }
                Open::Notifications => {
                    if self.sheet_input(input, id) {
                        close = true;
                        break;
                    }
                }
                Open::ControlCenter => {
                    self.control_center_input(input);
                    // Pressed, as the Beize menu's (`Menu::input`): the
                    // release of an Escape that closed that menu comes
                    // here when this opened while it was held.
                    if let Input::Key(key) = input
                        && key.sym == beize_ui::Keysym::Escape
                        && key.state != KeyState::Released
                    {
                        // With a module open, back to the grid first.
                        if self.module_open.is_some() && !self.module_closing {
                            self.back_from_module();
                        } else {
                            close = true;
                        }
                    }
                }
            }
        }
        // The command with a menu: it opens beside its row, or closes when
        // the pointer goes to another row.
        if let Some((menu, _)) = &mut self.dock_menu {
            match (menu.opening(), &self.submenu) {
                (Some(row), None) if !close => {
                    let window = self.active.as_ref().map(|w| w.id);
                    let anchor = menu.row(row, width);
                    if let (Some(window), Some(anchor)) = (window, anchor) {
                        let (entries, commands) = move_and_resize_menu(window);
                        let sub = Menu::new(entries);
                        let popup = Popup {
                            anchor,
                            size: sub.size(self.app.text()),
                            align: Align::Beside,
                            above: false,
                        };
                        match self.app.popup(id, &popup) {
                            Ok(sub_id) => {
                                info!("submenu open");
                                info!("menu rows: {}", sub.places_said(popup.size.0));
                                menu.hold(Some(row));
                                self.submenu = Some((sub_id, sub, commands));
                                self.redraw_submenu = false;
                            }
                            Err(e) => {
                                menu.hold(None);
                                warn!("opening a submenu: {e}");
                            }
                        }
                    }
                }
                (None, Some((sub_id, ..))) => {
                    info!("submenu closed");
                    self.app.close(*sub_id);
                    self.submenu = None;
                    menu.hold(None);
                }
                _ => {}
            }
        }
        // The arrows: the menu beside it in the bar.
        let mut opening = None;
        if let Some(by) = neighbour {
            let order = self.buttons.along_bar();
            if let Some(i) = order.iter().position(|(o, ..)| *o == which) {
                let n = order.len() as isize;
                opening = Some(order[(i as isize + by).rem_euclid(n) as usize]);
            }
        }
        if close {
            self.close_menu();
            self.act(tile_command, chosen)?;
        }
        Ok(opening)
    }

    /// What a menu that closed chose: a dock or app command, or one of the
    /// Beize menu's (asked first, but Sleep).
    fn act(
        &mut self,
        tile_command: Option<dock::Command>,
        chosen: Option<Command>,
    ) -> Result<(), String> {
        let mut allowed = None;
        let app = &mut self.app;
        let mut about = None;
        match tile_command {
            Some(dock::Command::Activate(window)) => app.activate_desktop_window(window),
            Some(dock::Command::Show(windows)) => {
                for window in windows {
                    app.activate_desktop_window(window);
                }
            }
            Some(dock::Command::Minimize(windows)) => {
                for window in windows {
                    app.minimize_desktop_window(window);
                }
            }
            Some(dock::Command::Hide(windows)) => {
                for window in windows {
                    app.hide_desktop_app(window);
                }
            }
            Some(dock::Command::Zoom(window)) => app.zoom_desktop_window(window),
            Some(dock::Command::MoveTo(window, place)) => {
                app.move_desktop_window(window, place);
            }
            Some(dock::Command::About(name)) => about = Some(name),
            Some(dock::Command::App(window, command)) => {
                app.activate_menu(window, command);
            }
            Some(dock::Command::Start(app_id)) => {
                start(app, self.dock_panel, &app_id);
                self.dock.starts(&app_id, self.since.elapsed(), self.slower);
                self.redraw_dock = true;
            }
            Some(dock::Command::May(app_id, right, may)) => {
                let now = self.since.elapsed();
                self.questions
                    .set(now, &mut self.sound, &app_id, right, may);
                if may {
                    allowed = Some((app_id, right));
                } else {
                    self.in_use.stopped(&(app_id, right));
                }
            }
            Some(dock::Command::Quit(app_id, windows)) => {
                info!("quit {app_id}");
                for &window in &windows {
                    app.close_desktop_window(window);
                }
                self.quitting.retain(|(quits, _)| *quits != app_id);
                if !app_id.is_empty() {
                    self.quitting.push((app_id, windows));
                }
            }
            None => {}
        }
        // Gone from the screen before logind acts – it may take a while, and
        // sleep would keep the menu to the wake.
        app.flush().map_err(|e| e.to_string())?;
        match chosen {
            Some(Command::Power(Power::Sleep)) => choose(chosen, false, &self.refused),
            Some(Command::About) => self.show_about(true),
            Some(Command::Lock) => {
                info!("Beize menu: Lock");
                app.lock();
            }
            Some(command) => self.confirm(command, false),
            None => {}
        }
        if let Some(name) = about {
            let dialog = Dialog::info(name, system_name());
            info!("about");
            if show_dialog(&mut self.app, &mut self.asking, dialog, None) {
                self.redraw_asking = false;
            }
        }
        if let Some((app_id, right)) = allowed {
            self.is_allowed(app_id, right);
        }
        Ok(())
    }

    /// Asks before `command`; `again` if another dialog's button led here.
    fn confirm(&mut self, command: Command, again: bool) {
        self.asked_for.clone_from(&self.updates.status().ready);
        let mut dialog = confirmation(command, self.asked_for.as_deref());
        if again {
            dialog = dialog.after_another();
        }
        info!("asking: {command:?}");
        if show_dialog(&mut self.app, &mut self.asking, dialog, Some(command)) {
            self.redraw_asking = false;
        }
    }

    /// The confirmation or About: its answer.
    fn dialog(&mut self, turn: &Turn) -> Result<(), String> {
        let (Some(events), Some((id, dialog, command))) = (&turn.asking, &mut self.asking) else {
            return Ok(());
        };
        self.redraw_asking |= events.configured;
        let mut answer = events.closed.then_some(false);
        let size = self.app.size(*id);
        for input in &events.input {
            match dialog.input(input, size) {
                // No field in these.
                dialog::Outcome::None
                | dialog::Outcome::Paste
                | dialog::Outcome::Choose
                | dialog::Outcome::Chosen(_) => {}
                dialog::Outcome::Changed => self.redraw_asking = true,
                dialog::Outcome::Confirmed => answer = Some(true),
                dialog::Outcome::Cancelled => answer = Some(false),
            }
        }
        if let Some(answer) = answer {
            let (id, command) = (*id, *command);
            if command == Some(Command::About) {
                return self.about_answered(id, answer);
            }
            match command {
                Some(command) => {
                    info!("asked: {command:?}, {}", if answer { "yes" } else { "no" });
                }
                None => info!("about closed"),
            }
            self.app.close(id);
            self.asking = None;
            self.app.flush().map_err(|e| e.to_string())?;
            if answer {
                let update = self.updates.status().ready.is_some();
                choose(command, update, &self.refused);
            }
        }
        Ok(())
    }

    /// About Beize's button: the restart into the version that waits, asked
    /// for like the menu's, or a check, which it shows; or it was closed.
    fn about_answered(&mut self, id: WindowId, answer: bool) -> Result<(), String> {
        if answer && self.updates.status().ready.is_none() {
            info!("about Beize: check");
            self.updates.check();
            self.show_about(false);
            return Ok(());
        }
        info!("about Beize closed");
        self.app.close(id);
        self.asking = None;
        self.updates.read();
        self.app.flush().map_err(|e| e.to_string())?;
        if answer {
            self.confirm(Command::Power(Power::Restart), true);
        }
        Ok(())
    }

    /// The bar's buttons: a press opens their menu, or closes it; with a
    /// menu open along the bar, moving onto another's button goes there.
    /// `was` is the menu open before this turn's presses closed it.
    fn bar_input(&mut self, turn: &Turn, was: Option<Open>, opening: &mut Opening) {
        for input in &turn.bar.input {
            let Input::Pointer(pointer) = input else {
                continue;
            };
            match *pointer {
                Pointer::Enter(x, y) => {
                    self.on_bar = Some((x, y));
                    self.bar_pointer = (x, y);
                }
                Pointer::Motion(x, y) => {
                    self.on_bar = Some((x, y));
                    let moved = self.bar_pointer != (x, y);
                    self.bar_pointer = (x, y);
                    // A menu open along the bar: moved onto another's button
                    // goes there (macOS).
                    if let (Some((now, _)), Some((to, anchor, align))) =
                        (self.open, self.buttons.at((x, y)))
                        && moved
                        && now.along_bar()
                        && to.along_bar()
                        && to != now
                    {
                        *opening = Some((to, anchor, align));
                    }
                }
                Pointer::Leave => self.on_bar = None,
                Pointer::Button {
                    button: Button::Left,
                    pressed: true,
                } => {
                    let alt = self.app.take_alt_press();
                    let Some(at) = self.on_bar else {
                        continue;
                    };
                    let Some((pressed, anchor, align)) = self.buttons.at(at) else {
                        continue;
                    };
                    // With Alt the clock is Do Not Disturb's switch (macOS).
                    if alt && pressed == Open::Notifications {
                        self.set_quiet(!self.notes.quiet);
                        continue;
                    }
                    // Its own button again: closed above, it stays closed.
                    if was == Some(pressed) {
                        continue;
                    }
                    *opening = Some((pressed, anchor, align));
                }
                _ => {}
            }
        }
    }

    /// Opens `to` below its button. From a menu along the bar to another,
    /// the open popup moves there and shows the new menu, as macOS changes
    /// menus at once while the pointer or the arrows go along the bar: no
    /// menu fading out (ADR 0032 §5 is for a menu that goes), no new popup
    /// and grab. Else after the one open is gone: the compositor refuses a
    /// new grab over a popup still there.
    fn open_next(&mut self, (to, anchor, align): (Open, Rect, Align)) {
        let along = self
            .open
            .filter(|(now, _)| now.along_bar() && to.along_bar());
        if along.is_none() {
            self.close_menu();
        }
        let known = &mut self.known;
        let commands = match to {
            Open::AppName => self.active.as_ref().map(|window| {
                app_name_menu(window, &self.app.desktop_windows(), &mut |id: &str| {
                    names(known, id)
                })
            }),
            Open::AppMenu(i) => self
                .active
                .as_ref()
                .and_then(|window| Some((window.id, window.menus.get(i)?)))
                .map(|(window, menu)| app_menu_commands(window, menu)),
            Open::WindowMenu => self
                .active
                .as_ref()
                .map(|window| window_menu(window, &self.dock)),
            Open::InUse if !self.in_use.is_empty() => {
                Some(in_use_menu(&self.in_use, &mut |id: &str| names(known, id)))
            }
            _ => None,
        };
        let size = match (to, &commands) {
            (Open::ControlCenter, _) => Some(self.control_center.size()),
            (Open::Notifications, _) => Some(self.sheet_opens()),
            (Open::BeizeMenu, _) => Some(self.beize_menu.size(self.app.text())),
            (_, Some((entries, _))) => Some(Menu::new(entries.clone()).size(self.app.text())),
            // The bar still drawn for a window no longer active: nothing to
            // show, so no popup that would hold the keyboard.
            _ => None,
        };
        let Some(size) = size else {
            self.close_menu();
            return;
        };
        let popup = Popup {
            anchor,
            size,
            align,
            above: false,
        };
        if let Some((now, id)) = along {
            if let Some((sub_id, ..)) = self.submenu.take() {
                self.app.close(sub_id);
            }
            if self.app.move_popup(id, &popup) {
                info!("{now:?} closed");
                info!("{to:?} open");
                self.beize_menu = Menu::new(beize_menu_entries(self.updates.status()));
                self.dock_menu = commands.map(|(entries, list)| (Menu::new(entries), list));
                self.open = Some((to, id));
                self.say_menu_rows(size.0);
                self.on_menu = None;
                self.redraw_bar = true;
                return;
            }
            self.close_menu();
        }
        match self.app.popup(self.bar, &popup) {
            Ok(id) => {
                info!("{to:?} open");
                if to == Open::ControlCenter {
                    self.app.set_input(id, Some(&self.control_center.input()));
                    // Out of its button (ADR 0032 §5).
                    self.app.mark_grows(id);
                }
                if to == Open::Notifications {
                    self.app.mark_grows(id);
                }
                if matches!(to, Open::ControlCenter | Open::Notifications) {
                    self.app.hold_outside(id, true);
                }
                self.dock_menu = commands.map(|(entries, list)| (Menu::new(entries), list));
                self.open = Some((to, id));
                self.say_menu_rows(size.0);
                self.redraw_open = false;
                self.redraw_bar = true;
            }
            Err(e) => warn!("opening {to:?}: {e}"),
        }
    }

    /// Where to click in the open menu, `width` wide, for the tests.
    fn say_menu_rows(&self, width: u32) {
        let menu = match self.open {
            Some((Open::BeizeMenu, _)) => Some(&self.beize_menu),
            Some((Open::ControlCenter | Open::Notifications, _)) | None => None,
            Some(_) => self.dock_menu.as_ref().map(|(menu, _)| menu),
        };
        if let Some(menu) = menu {
            info!("menu rows: {}", menu.places_said(width));
        }
    }

    /// The dock: hover, a click that starts or brings forward, a tile's
    /// menu above it.
    fn dock_input(&mut self, turn: &Turn) {
        for input in &turn.dock.input {
            let Input::Pointer(pointer) = input else {
                continue;
            };
            if matches!(pointer, Pointer::Button { pressed: true, .. }) {
                self.app.take_alt_press();
            }
            match *pointer {
                Pointer::Enter(x, y) | Pointer::Motion(x, y) => self.dock.hover(Some((x, y))),
                Pointer::Leave => self.dock.hover(None),
                Pointer::Button {
                    button: Button::Left,
                    pressed: true,
                } => self.redraw_dock |= self.dock.press(),
                Pointer::Button {
                    button: Button::Right,
                    pressed: true,
                } => {
                    let questions = &self.questions;
                    let Some(tile) = self.dock.menu(|id| questions.rights(id)) else {
                        continue;
                    };
                    let menu = Menu::new(tile.entries);
                    // Above the dock, on its top edge – as the bar's menus
                    // hang from the bar –, centred on the tile.
                    let popup = Popup {
                        anchor: Rect {
                            y: 0.0,
                            h: 1.0,
                            ..tile.tile
                        },
                        size: menu.size(self.app.text()),
                        align: Align::Centre,
                        above: true,
                    };
                    match self.app.popup(self.dock_panel, &popup) {
                        Ok(id) => {
                            info!("{:?} open", Open::DockMenu);
                            self.dock_menu = Some((menu, tile.commands));
                            self.open = Some((Open::DockMenu, id));
                            self.say_menu_rows(popup.size.0);
                            self.redraw_open = false;
                        }
                        Err(e) => warn!("opening a tile's menu: {e}"),
                    }
                }
                Pointer::Button {
                    button: Button::Left,
                    pressed: false,
                } => {
                    self.redraw_dock = true;
                    match self.dock.release() {
                        Some(Action::Start(app_id)) => {
                            let now = self.since.elapsed();
                            self.dock.starts(&app_id, now, self.slower);
                            start(&mut self.app, self.dock_panel, &app_id);
                        }
                        Some(Action::Activate(windows)) => {
                            for window in windows {
                                self.app.activate_desktop_window(window);
                            }
                        }
                        None => {}
                    }
                }
                _ => {}
            }
        }
        if self.dock.width() != self.dock_width {
            self.dock_width = self.dock.width();
            self.app
                .set_panel_size(self.dock_panel, (self.dock_width, dock::HEIGHT));
        }
    }

    /// Draws what changed, each window once it is ready; tells the
    /// compositor once the bar and the dock are drawn.
    fn draw(&mut self) -> Result<(), String> {
        if self.redraw_bar && self.app.ready(self.bar) {
            self.draw_bar()?;
        }
        // Back in its tile: the grid again.
        if self.module_closing && !self.module_grows.moving() {
            self.module_closing = false;
            self.module_growing = false;
            if let Some(module) = self.module_open.take() {
                info!("control center: back from module {module:?}");
                self.control_center_changed();
            }
        }
        // The line under the pointer begins to scroll.
        if self.scroll_due
            && self
                .tile_hover
                .is_some_and(|(_, since)| self.since.elapsed() >= since + SCROLL_AFTER)
        {
            self.scroll_due = false;
            self.redraw_open = true;
        }
        if let Some((which, id)) = self.open
            && self.redraw_open
            && self.app.ready(id)
        {
            self.redraw_open = false;
            let size = self.app.size(id);
            let appearance = self.appearance;
            let drawn = match which {
                Open::BeizeMenu => Some((
                    Menu::glass(size),
                    self.beize_menu.draw(self.app.text(), size, appearance),
                )),
                // Opened only with its entries (`open_next`).
                Open::DockMenu
                | Open::AppName
                | Open::AppMenu(_)
                | Open::WindowMenu
                | Open::InUse => self.dock_menu.as_ref().map(|(menu, _)| {
                    (
                        Menu::glass(size),
                        menu.draw(self.app.text(), size, appearance),
                    )
                }),
                Open::Notifications => self.draw_sheet(size.1),
                Open::ControlCenter => {
                    // Where to click, for the tests.
                    let rows = self.control_center.rows();
                    if rows != self.rows_said {
                        let at: Vec<String> =
                            rows.iter().map(|(x, y)| format!("{x},{y}")).collect();
                        info!("control center rows: {}", at.join(" "));
                        self.rows_said = rows;
                    }
                    let controls = self.control_center.controls();
                    if !controls.is_empty() && controls != self.controls_said {
                        let at: Vec<String> = controls
                            .iter()
                            .map(|(name, (x, y))| format!("{name} {x},{y}"))
                            .collect();
                        let width = self.control_center.size().0;
                        info!("control center controls in {width}: {}", at.join("; "));
                        self.controls_said = controls;
                    }
                    let live = self.live();
                    // It grows: again once it is ready. Grown, the tests
                    // see it whole.
                    let moving = self.module_grows.moving();
                    if self.module_growing
                        && !moving
                        && !self.module_closing
                        && let Some(module) = self.control_center.module()
                    {
                        info!("control center: module {module:?} shown");
                    }
                    self.module_growing = moving;
                    self.redraw_open |= moving
                        || self.bubble_shows.moving()
                        || self.volume_shown.moving()
                        || self.brightness_shown.moving();
                    let now = self.since.elapsed();
                    // The sliders where they glide (`glide`).
                    let sound = self.sound.now().map(|mut sound| {
                        sound.volume = self.volume_shown.at(now) as f32;
                        sound
                    });
                    let brightness = self
                        .brightness
                        .level()
                        .map(|_| self.brightness_shown.at(now) as f32);
                    Some((
                        self.control_center.glass(live.grown),
                        self.control_center.draw(
                            self.app.text(),
                            control_center::Shown {
                                network: self.network,
                                chain: &self.chain,
                                failing: self.failing,
                                sound: sound.as_ref(),
                                bluetooth: &self.bluetooth_now,
                                wifi: &self.wifi_now,
                                media: self.media_now.as_ref(),
                                brightness,
                                quiet: self.notes.quiet,
                            },
                            live,
                            appearance,
                        ),
                    ))
                }
            };
            if let Some((glass, scene)) = drawn {
                self.app.set_glass(id, Some(glass));
                self.app.draw(id, &scene).map_err(|e| e.to_string())?;
            }
            // A line scrolled: it moves on with the next frame.
            let scrolls = which == Open::ControlCenter && self.control_center.scrolls();
            if scrolls
                && !self.scrolling
                && let Some((tile, _)) = self.tile_hover
            {
                info!("control center: the line of {tile:?} scrolls");
            }
            self.scrolling = scrolls;
            self.redraw_open |= scrolls;
        }
        if let Some((id, menu, _)) = &self.submenu
            && self.redraw_submenu
            && self.app.ready(*id)
        {
            self.redraw_submenu = false;
            let id = *id;
            let size = self.app.size(id);
            self.app.set_glass(id, Some(Menu::glass(size)));
            let scene = menu.draw(self.app.text(), size, self.appearance);
            self.app.draw(id, &scene).map_err(|e| e.to_string())?;
        }
        if let Some((id, dialog, _)) = &self.asking
            && self.redraw_asking
            && self.app.ready(*id)
        {
            self.redraw_asking = false;
            let id = *id;
            let size = self.app.size(id);
            self.app.set_glass(id, Some(Dialog::glass(size)));
            let scene = dialog.draw(self.app.text(), size, self.appearance);
            self.app.draw(id, &scene).map_err(|e| e.to_string())?;
        }
        self.auth.draw(&mut self.app, self.appearance)?;
        self.questions.draw(&mut self.app, self.appearance)?;
        self.bluetooth.draw(&mut self.app, self.appearance)?;
        self.wifi.draw(&mut self.app, self.appearance)?;
        self.draw_switcher()?;
        self.draw_hud()?;
        self.draw_notes()?;
        self.draw_in_use_over()?;
        if self.redraw_dock && self.app.ready(self.dock_panel) {
            self.redraw_dock = false;
            let size = self.app.size(self.dock_panel);
            self.app.set_glass(self.dock_panel, Some(Dock::glass(size)));
            self.app
                .show_dock_icons(self.dock_panel, &self.dock.icons());
            let now = self.since.elapsed();
            self.redraw_dock = self.dock.moves(now);
            let text = self.app.text();
            let scene = self.dock.draw(text, size, self.appearance, now);
            self.app
                .draw(self.dock_panel, &scene)
                .map_err(|e| e.to_string())?;
            self.dock_drawn = true;
            // Where to click, for the tests.
            let tiles: Vec<String> = self
                .dock
                .places()
                .iter()
                .map(|(app, (x, y))| format!("{app} {x},{y}"))
                .collect();
            let tiles = format!("{}: {}", size.0, tiles.join(" | "));
            if tiles != self.tiles_said {
                info!("dock tiles in {tiles}");
                self.tiles_said = tiles;
            }
        }
        if self.bar_drawn && self.dock_drawn && !self.ready {
            self.app.desktop_ready();
            beize_ui::watchdog::ready();
            self.ready = true;
            info!("ready: menu bar and dock drawn");
            // Once, for the journal, after the desktop shows: what logind
            // lets the Beize menu do.
            on_the_side(|| info!("Beize menu may: {}", may()));
        }
        Ok(())
    }

    /// Who hears or films, in the bar, and over a window that hides the bar:
    /// nothing an app does hides it.
    fn in_use_changes(&mut self, turn: &Turn) {
        let now = self.since.elapsed();
        let has = self.questions.in_use(&self.sound);
        let shown = !self.in_use.is_empty();
        let changed = self.in_use.turn(now, &has, self.sound.wishes().known());
        let wide = self.in_use.wide(now);
        if !shown {
            self.in_use_wide.jump(1.0);
        } else if (self.in_use_wide.target() == 1.0) != wide {
            let spring = Spring::new(0.4 * self.slower, 0.0);
            self.in_use_wide.to(f64::from(u8::from(wide)), spring, now);
            if !wide && !self.in_use.is_empty() {
                info!("in use: a dot from here on");
            }
        }
        if self.in_use_wide.moving() {
            self.redraw_bar = true;
            self.redraw_in_use_over = true;
        }
        if changed {
            let said: Vec<String> = self
                .in_use
                .iter()
                .map(|(id, right)| format!("{id} {}", right.name()))
                .collect();
            let said = if said.is_empty() {
                "nothing".to_owned()
            } else {
                said.join(", ")
            };
            info!("in use: {said}");
            self.redraw_bar = true;
            // An open menu stays: an app that begins and ends would close it before
            // the person reaches what stops it.
        }
        if let Some(events) = &turn.in_use_over {
            self.redraw_in_use_over |= events.configured;
            if events.closed
                && let Some((id, _)) = self.in_use_over.take()
            {
                self.app.close(id);
            }
        }
        if !self.app.menu_bar_covered() || self.in_use.is_empty() {
            // Else its time, long past, would never let the turn wait.
            self.in_use_again = None;
        }
        let shows = (self.app.menu_bar_covered() && !self.in_use.is_empty())
            .then(|| [Right::Microphone, Right::Camera].map(|right| self.in_use.any(right)));
        if self.in_use_over.map(|(_, what)| what) == shows {
            return;
        }
        if let Some((id, _)) = self.in_use_over.take() {
            self.app.close(id);
        }
        let Some([hears, films]) = shows else {
            return;
        };
        if self.in_use_again.is_some_and(|again| now < again) {
            return;
        }
        self.in_use_again = None;
        let overlay = Overlay {
            namespace: "in-use",
            size: bar::in_use_size(hears, films),
            keyboard: false,
            // Out of the way of a game's map, a call's faces.
            at: Place::Corner(6),
        };
        match self.app.overlay(&overlay) {
            Ok(id) => {
                // Clicks are the window's below.
                self.app.set_input(id, Some(&[]));
                self.in_use_over = Some((id, [hears, films]));
                self.redraw_in_use_over = true;
            }
            Err(e) => {
                warn!("who hears or films, over a fullscreen window: {e}");
                self.in_use_again = Some(now + Duration::from_secs(1));
            }
        }
    }

    fn draw_in_use_over(&mut self) -> Result<(), String> {
        let Some((id, [hears, films])) = self.in_use_over else {
            return Ok(());
        };
        if !(self.redraw_in_use_over && self.app.ready(id)) {
            return Ok(());
        }
        self.redraw_in_use_over = false;
        let (w, h) = self.app.size(id);
        let all = Rect {
            x: 0.0,
            y: 0.0,
            w: w as f32,
            h: h as f32,
        };
        let mut scene = Scene::new();
        scene.clear(all);
        let wide = self.in_use_wide.at(self.since.elapsed()) as f32;
        self.redraw_in_use_over = self.in_use_wide.moving();
        bar::in_use(&mut scene, all, hears, films, wide, true);
        self.app.draw(id, &scene).map_err(|e| e.to_string())?;
        if !self.redraw_in_use_over {
            info!("in use: shown over the fullscreen window");
        }
        Ok(())
    }

    fn draw_bar(&mut self) -> Result<(), String> {
        // The device's symbol coming or going: again once it is ready.
        let wide = self.in_use_wide.at(self.since.elapsed()) as f32;
        self.redraw_bar = self.bar_level.moving() || self.in_use_wide.moving();
        let size = self.app.size(self.bar);
        // On glass the ink follows the appearance, as the dock's.
        let behind = match self.look {
            BarLook::Transparent => self.backdrop,
            BarLook::Glass => {
                self.app.set_glass(self.bar, Some(bar_glass(size)));
                self.appearance
            }
        };
        self.shown_time = clock::now();
        let menus: Vec<String> = self
            .active
            .as_ref()
            .map(|w| w.menus.iter().map(|m| m.title.clone()).collect())
            .unwrap_or_default();
        let [hears, films] = [Right::Microphone, Right::Camera].map(|right| self.in_use.any(right));
        let (scene, drawn) = menu_bar(
            self.app.text(),
            size,
            &BarContent {
                app: self.active_name.as_deref(),
                menus: &menus,
                time: self.shown_time.clone(),
                network: self.network,
                hears,
                films,
                wide,
                quiet: self.notes.quiet,
                open: self.open.map(|(o, _)| o),
                dot: self.updates.status().wants_attention(),
                level: Some((
                    self.bar_symbol,
                    self.bar_level.at(self.since.elapsed()) as f32,
                ))
                .filter(|(_, t)| *t > 0.0),
            },
            behind,
        );
        if drawn.centres() != self.buttons.centres() {
            // Where to click, for tests (the clock's width moves the control
            // center's).
            let [beize, centre] = drawn.centres();
            info!("menu bar buttons: Beize menu at {beize:?}, control center at {centre:?}");
        }
        if drawn.clock != self.buttons.clock
            && let Some(r) = drawn.clock
        {
            let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            info!("menu bar clock: {},{}", x as i32, y as i32);
        }
        if drawn.in_use != self.buttons.in_use
            && let Some(r) = drawn.in_use
        {
            let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            info!("menu bar in use: {},{}", x as i32, y as i32);
        }
        if drawn.along != self.buttons.along {
            // Where to click, for tests.
            let places: Vec<String> = drawn
                .along
                .iter()
                .map(|(_, r, _)| {
                    format!("{},{}", (r.x + r.w / 2.0) as i32, (r.y + r.h / 2.0) as i32)
                })
                .collect();
            info!("menu bar menus: {}", places.join(" "));
        }
        self.buttons = drawn;
        self.app.draw(self.bar, &scene).map_err(|e| e.to_string())?;
        self.bar_drawn = true;
        Ok(())
    }

    fn draw_switcher(&mut self) -> Result<(), String> {
        let Some((id, switcher)) = &mut self.switching else {
            return Ok(());
        };
        if !self.redraw_switching || !self.app.ready(*id) {
            return Ok(());
        }
        let id = *id;
        let size = self.app.size(id);
        self.app.set_glass(id, Some(Switcher::glass(size)));
        self.app.show_thumbnails(id, &switcher.pictures());
        let windows = self.app.desktop_windows();
        let known = &mut self.known;
        let scene = switcher.draw(
            self.app.text(),
            size,
            self.appearance,
            |wanted| windows.iter().find(|w| w.id == wanted).cloned(),
            &mut |id: &str| names(known, id),
        );
        // Once at rest, not each frame of the ring's move.
        if !switcher.moving() {
            info!(
                "switcher: {}x{} with {} windows, their pictures at {:?}",
                size.0,
                size.1,
                switcher.pictures().len(),
                switcher
                    .pictures()
                    .iter()
                    .map(|(_, r)| [r.x, r.y, r.w, r.h])
                    .collect::<Vec<_>>()
            );
        }
        self.app.draw(id, &scene).map_err(|e| e.to_string())?;
        // Its ring moves: again once it is ready.
        self.redraw_switching = switcher.moving();
        Ok(())
    }
}

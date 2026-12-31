//! The gallery (`bz smoke --only gallery`, never in the gate): every state
//! of the desktop as a picture, light and dark, on three screens, into
//! `build/gallery/<screen>/` – the evidence the design auditor judges each
//! design step by, the same states each time instead of screenshots taken
//! by hand. It checks nothing beyond what it needs to get there; the
//! scenarios test.

use super::*;

/// How long a state settles before its picture: the longest spring the
/// shell's popups and dialogs open with is 0.25 s (ADR 0032 §5), drawn on
/// the VM's CPU at a few frames a second. A picture, not a check: a state
/// caught a frame early shows it, nothing fails.
const SETTLE: Duration = Duration::from_millis(1500);
/// When the level display is in full view and not yet going.
const LEVEL_SHOWS: Duration = Duration::from_millis(500);

/// The screens of ADR 0034 (step 5), each at the factor a real one gets by
/// default: a 24" HD and the owner's 27" 1440p 1, a 27" 4K 1.5 – Beize as
/// big on each, a 4K as sharp as its pixels allow. Set, not left to the
/// default: QEMU's EDID says 100 ppi at any size (a 4K of 44"), which
/// would draw the 4K at 1.
const SCREENS: [(&str, (u32, u32), &str); 3] = [
    ("hd", (1920, 1080), "1"),
    ("1440p", (2560, 1440), "1"),
    ("4k", (3840, 2160), "1.5"),
];

pub(in crate::vm::smoke) fn gallery(paths: &Paths, installed: &Installed) -> Result<()> {
    for (name, size, scale) in SCREENS {
        let dir = emptied(paths, name)?;
        let taken = pictures(paths, installed, (name, size, scale), &dir, States::All)?;
        say!(
            "  ok: {taken} pictures at {}x{}, scale {scale}, in {}",
            size.0,
            size.1,
            dir.display()
        );
    }
    Ok(())
}

/// The directory `name` for pictures, empty. Each scenario has its own, and
/// a machine of that name: run side by side, the gallery and the control
/// center emptied each other's.
fn emptied(paths: &Paths, name: &str) -> Result<PathBuf> {
    let dir = paths.root.join("build/gallery").join(name);
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// What the pictures show.
#[derive(Clone, Copy, PartialEq, Eq)]
enum States {
    All,
    ControlCenter,
}

/// The control center alone, on the owner's screen, into
/// `build/gallery/control-center/` (`bz smoke --only control-center`): to
/// look at a change to it without the whole gallery.
pub(in crate::vm::smoke) fn control_center_pictures(
    paths: &Paths,
    installed: &Installed,
) -> Result<()> {
    let (_, size, scale) = SCREENS[1];
    let screen = ("control-center", size, scale);
    let dir = emptied(paths, screen.0)?;
    let taken = pictures(paths, installed, screen, &dir, States::ControlCenter)?;
    say!("  ok: {taken} pictures in {}", dir.display());
    Ok(())
}

/// Over a window full of text, where a blur's edge shows first, and menus
/// beside the text they belong to.
fn over_text(
    shell: &Shell,
    qmp: &Path,
    screen: (usize, usize),
    shot: &mut dyn FnMut(&str) -> Result<()>,
) -> Result<()> {
    keys(qmp, &["ctrl+alt+t"])?;
    wait_for_terminals(shell, 1)?;
    pause::on_purpose(SETTLE, "a window opens, for pictures");
    keys(qmp, &["meta_l+up"])?;
    for portion in german_presses("ls /usr/bin /usr/lib")?.chunks(5) {
        keys(qmp, portion)?;
    }
    for look in ["light", "dark"] {
        set_dark(shell, qmp, screen, look == "dark")?;
        let (beize, centre) = bar_buttons(shell)?;
        open(shell, qmp, screen, centre, "ControlCenter open")?;
        shot(&format!("control-center-over-text-{look}"))?;
        close(shell, qmp, "ControlCenter closed")?;
        open(shell, qmp, screen, beize, "BeizeMenu open")?;
        shot(&format!("beize-menu-over-text-{look}"))?;
        close(shell, qmp, "BeizeMenu closed")?;
        right_click(qmp, screen, (900, 500))?;
        shot(&format!("context-menu-over-text-{look}"))?;
        keys(qmp, &["esc"])?;
    }
    Ok(())
}

/// The `states` on a screen of `size` pixels at `scale`, into `dir`; how
/// many pictures.
fn pictures(
    paths: &Paths,
    installed: &Installed,
    (name, size, scale): (&str, (u32, u32), &str),
    dir: &Path,
    states: States,
) -> Result<usize> {
    let mut machine = installed
        .machine
        .copy_as(paths, &format!("smoke-gallery-{name}"))?;
    machine.test_medium = test_medium(paths)?;
    machine.tablet = true;
    // As on a real computer: a sound card, and Bluetooth (the test's
    // controllers, after the login), so every tile of the control center
    // shows working.
    machine.sound = true;
    machine.drawing = true;
    machine.screen = Some(size);
    machine.scale = scale.parse()?;
    // run0 asks for the owner's password: to unplug the screen before the
    // login and plug it in after, to mount the test medium, to bring up
    // the Bluetooth test devices, and to stop networkd and start it again
    // (`failing`).
    let shell = Shell::boot(
        &machine,
        &Answers::owner(),
        &OWNER_CONSOLE_CREDENTIALS,
        false,
    )?;
    let qmp = machine.qmp();
    // The factor as a user sets it until the settings choose it (ADR 0034
    // §3); the owner's service manager runs since the serial login and
    // reads environment.d anew on a reload.
    let (status, lines) = shell.attempt(&format!(
        "mkdir -p ~/.config/environment.d && \
         echo BEIZE_SCALE={scale} > ~/.config/environment.d/60-beize-scale.conf && \
         systemctl --user daemon-reload"
    ))?;
    ensure!(
        status == 0,
        "could not set the scale {scale} (exit status {status}): {lines:?}"
    );
    sign_in(&shell, &machine, &qmp)?;
    let (status, lines) = shell.attempt(
        "run0 sh -c 'modprobe hci_vhci && systemd-run --quiet --unit=beize-btvirt /run/t/btvirt -l2'",
    )?;
    ensure!(
        status == 0,
        "could not bring up the Bluetooth test devices: {lines:?}"
    );
    wait_for_shell_line(&shell, |l| l.starts_with("bluetooth: on"))?;
    wait_for_compositor_line(
        &shell,
        &format!(
            "scale {scale} on {}x{} (BEIZE_SCALE {scale})",
            size.0, size.1
        ),
    )?;
    let pixels = screen_size(&machine)?;
    ensure!(
        pixels == (size.0 as usize, size.1 as usize),
        "the screen is {pixels:?}, not {size:?}"
    );
    // Clicks in points: the shell and the compositor say where things are
    // in points, and the tablet places the pointer as a share of the
    // screen – of its points, the same share as of its pixels.
    let screen = (
        (pixels.0 as f64 / machine.scale).round() as usize,
        (pixels.1 as f64 / machine.scale).round() as usize,
    );
    let mut taken = 0;
    let mut shot = |name: &str| -> Result<()> {
        pause::on_purpose(SETTLE, "a picture; what plays or scrolls is never still");
        self::screen(&machine, "gallery")?.write_png(&dir.join(format!("{name}.png")))?;
        taken += 1;
        Ok(())
    };

    if states == States::ControlCenter {
        for name in ["control-center", "control-center-playing"] {
            if name == "control-center-playing" {
                let (status, lines) = shell.attempt(
                    "systemd-run --user --quiet --unit=beize-media-player -p SyslogIdentifier=beize-media-player \
                     /run/t/beize-media-player",
                )?;
                ensure!(status == 0, "the media player did not start: {lines:?}");
                wait_for_shell_line(&shell, |l| l == "media: playing in Smoke Player")?;
            }
            for look in ["light", "dark"] {
                set_dark(&shell, &qmp, screen, look == "dark")?;
                let (_, centre) = bar_buttons(&shell)?;
                open(&shell, &qmp, screen, centre, "ControlCenter open")?;
                shot(&format!("{name}-{look}"))?;
                close(&shell, &qmp, "ControlCenter closed")?;
            }
        }
        modules(&shell, &qmp, screen, &mut shot)?;
        failing(&shell, &qmp, screen, &mut shot)?;
        over_text(&shell, &qmp, screen, &mut shot)?;
        // The level shown a moment with the control center closed (the
        // shell's `hud`): caught while it stays, not after `SETTLE`.
        for look in ["light", "dark"] {
            set_dark(&shell, &qmp, screen, look == "dark")?;
            let gone = shell_mark(&shell, "level display gone")?;
            until_shell_says(&shell, "level display: Volume shown", || {
                keys(&qmp, &["volumedown"])
            })?;
            pause::on_purpose(LEVEL_SHOWS, "a picture, taken before the level goes");
            self::screen(&machine, "gallery")?
                .write_png(&dir.join(format!("control-center-level-{look}.png")))?;
            taken += 1;
            // The pointer on it: its knob shows, and it stays.
            let (_, centre) = bar_buttons(&shell)?;
            let on = (centre.0 - 80, centre.1 * 2 + 50);
            drag(&qmp, screen, on, on, false)?;
            pause::on_purpose(LEVEL_SHOWS, "a picture, taken before the level goes");
            self::screen(&machine, "gallery")?
                .write_png(&dir.join(format!("control-center-level-hover-{look}.png")))?;
            taken += 1;
            park(&qmp, screen)?;
            gone.again()?;
        }
        shell.stop()?;
        remove_screens(&machine.screens)?;
        machine.remove()?;
        return Ok(taken);
    }

    park(&qmp, screen)?;
    shot("01-desktop-light")?;
    set_dark(&shell, &qmp, screen, true)?;
    park(&qmp, screen)?;
    shot("01-desktop-dark")?;
    set_dark(&shell, &qmp, screen, false)?;

    // Two terminals: the second in front, active; the first behind it.
    keys(&qmp, &["ctrl+alt+t"])?;
    wait_for_terminals(&shell, 1)?;
    keys(&qmp, &["ctrl+alt+t"])?;
    wait_for_terminals(&shell, 2)?;
    let front = placed(&shell, "beize-terminal", 2)?;

    for look in ["light", "dark"] {
        if look == "dark" {
            set_dark(&shell, &qmp, screen, true)?;
        }
        park(&qmp, screen)?;
        shot(&format!("02-windows-{look}"))?;
        let (beize, centre) = bar_buttons(&shell)?;

        open(&shell, &qmp, screen, beize, "BeizeMenu open")?;
        shot(&format!("03-beize-menu-{look}"))?;
        close(&shell, &qmp, "BeizeMenu closed")?;

        // The bar's menus: the Beize menu, the app's name, File, Edit, Window.
        let menus = bar_menus(&shell)?;
        if let Some(&file) = menus.get(2) {
            open(&shell, &qmp, screen, file, "AppMenu(0) open")?;
            shot(&format!("04-app-menu-{look}"))?;
            close(&shell, &qmp, "AppMenu(0) closed")?;
        }
        if let Some(&window) = menus.get(4) {
            open(&shell, &qmp, screen, window, "WindowMenu open")?;
            shot(&format!("05-window-menu-{look}"))?;
            close(&shell, &qmp, "WindowMenu closed")?;
        }

        open(&shell, &qmp, screen, centre, "ControlCenter open")?;
        shot(&format!("06-control-center-{look}"))?;
        close(&shell, &qmp, "ControlCenter closed")?;

        // The terminal's context menu, inside its text.
        let ((x, y), (w, h)) = front;
        let inside = (i32::try_from(x + w / 2)?, i32::try_from(y + h / 2)?);
        right_click(&qmp, screen, inside)?;
        shot(&format!("07-context-menu-{look}"))?;
        keys(&qmp, &["esc"])?;

        // The dock and its tile's menu.
        let tile = tile(&shell, screen, "beize-terminal")?;
        shell_menu(&shell, "DockMenu open", || right_click(&qmp, screen, tile))?;
        shot(&format!("08-dock-menu-{look}"))?;
        close(&shell, &qmp, "DockMenu closed")?;

        // The confirmation: Restart… in the Beize menu.
        let menu = shell_menu(&shell, "BeizeMenu open", || click(&qmp, screen, beize, 1))?;
        until_shell_says(&shell, "asking: Power(Restart)", || {
            click(&qmp, screen, menu.row("Restart…")?, 1)
        })?;
        park(&qmp, screen)?;
        shot(&format!("09-confirmation-{look}"))?;
        close(&shell, &qmp, "asked: Power(Restart), no")?;

        // Alt+Tab, held.
        hold(&qmp, "alt", true)?;
        keys(&qmp, &["tab"])?;
        shot(&format!("10-switcher-{look}"))?;
        keys(&qmp, &["esc"])?;
        hold(&qmp, "alt", false)?;

        // A window minimized: the dock's menu lists it.
        let minimize = (
            i32::try_from(x + CLOSE_X + CIRCLE_STEP)?,
            i32::try_from(y + TITLE_BAR / 2)?,
        );
        until_compositor_says(&shell, "minimized beize-terminal", || {
            click(&qmp, screen, minimize, 1)
        })?;
        park(&qmp, screen)?;
        shot(&format!("11-minimized-{look}"))?;
        shell_menu(&shell, "DockMenu open", || right_click(&qmp, screen, tile))?;
        shot(&format!("12-dock-menu-minimized-{look}"))?;
        close(&shell, &qmp, "DockMenu closed")?;
        // Back by Alt+Tab: it starts on the minimized window, the only
        // one not active (a click on the tile would not, while the other
        // shows: the gap the plan's B4 closes).
        until_compositor_says(&shell, "brought back beize-terminal", || {
            hold(&qmp, "alt", true)?;
            keys(&qmp, &["tab"])?;
            hold(&qmp, "alt", false)
        })?;
        park(&qmp, screen)?;
    }
    // Three apps in the dock, their windows over the terminals, below the
    // control center: the test client and Beize UI's sample, to the end.
    let said = shell.capture(
        "systemd-run --user --unit=gallery-client -p SyslogIdentifier=gallery-client /run/t/beize-testclient; \
         systemd-run --user --unit=gallery-ui -p SyslogIdentifier=gallery-ui /run/t/beize-ui-test; echo STARTED",
    )?;
    ensure!(
        said.iter().any(|l| l == "STARTED"),
        "the apps for the dock did not start: {said:?}"
    );
    wait_for_dock(&shell, |apps| apps.len() >= 3)?;
    for look in ["dark", "light"] {
        set_dark(&shell, &qmp, screen, look == "dark")?;
        let (_, centre) = bar_buttons(&shell)?;
        open(&shell, &qmp, screen, centre, "ControlCenter open")?;
        shot(&format!("13-control-center-over-windows-{look}"))?;
        close(&shell, &qmp, "ControlCenter closed")?;
    }
    bluetooth(&shell, &qmp, screen, &mut shot)?;
    modules(&shell, &qmp, screen, &mut shot)?;
    shell.stop()?;
    remove_screens(&machine.screens)?;
    machine.remove()?;
    Ok(taken)
}

/// Clicks `at` and waits until the shell says `opened` once more.
fn open(
    shell: &Shell,
    qmp: &Path,
    screen: (usize, usize),
    at: (i32, i32),
    opened: &str,
) -> Result<()> {
    if opened == "ControlCenter open" {
        open_control_center(shell, qmp, screen)?;
    } else {
        until_shell_says(shell, opened, || click(qmp, screen, at, 1))?;
    }
    park(qmp, screen)
}

/// Escape twice with `module` open: back to the grid, then closed.
fn back_and_close(shell: &Shell, qmp: &Path, module: &str) -> Result<()> {
    close(
        shell,
        qmp,
        &format!("control center: back from module {module}"),
    )?;
    close(shell, qmp, "ControlCenter closed")
}

/// Escape, and waits until the shell says `closed` once more.
fn close(shell: &Shell, qmp: &Path, closed: &str) -> Result<()> {
    until_shell_says(shell, closed, || keys(qmp, &["esc"]))
}

/// Services that do not answer (os/beize-shell/src/control_center.rs): the
/// sound server and networkd stopped with their sockets, their tiles
/// greyed, saying why – the network's line, too long, cut; with the
/// pointer resting on that tile, scrolled on – in each look; then both
/// back.
fn failing(
    shell: &Shell,
    qmp: &Path,
    screen: (usize, usize),
    shot: &mut dyn FnMut(&str) -> Result<()>,
) -> Result<()> {
    const NETWORKD: &str = "systemd-networkd.socket systemd-networkd-varlink.socket \
         systemd-networkd-varlink-metrics.socket systemd-networkd-resolve-hook.socket";
    const BOTH: &str = "not responding: sound, network";
    let failing = shell_mark(shell, BOTH)?;
    let answering = shell_mark(shell, "not responding: none")?;
    let (status, lines) = shell.attempt(&format!(
        "systemctl --user stop pipewire-pulse.socket pipewire-pulse.service && \
         run0 sh -c 'systemctl stop {NETWORKD} systemd-networkd.service \
         && cp /run/systemd/netif/state /run/systemd/netif/.beize-state \
         && mv /run/systemd/netif/.beize-state /run/systemd/netif/state'"
    ))?;
    ensure!(
        status == 0,
        "could not stop the sound server and networkd: {lines:?}"
    );
    failing.again()?;
    for look in ["light", "dark"] {
        set_dark(shell, qmp, screen, look == "dark")?;
        let (_, centre) = bar_buttons(shell)?;
        open(shell, qmp, screen, centre, "ControlCenter open")?;
        shot(&format!("control-center-failing-{look}"))?;
        // Resting on the tile: after a second the line scrolls; caught on
        // its way, `SETTLE` later.
        let scrolls = "control center: the line of Network scrolls";
        let network = control(shell, screen, "network")?;
        until_shell_says(shell, scrolls, || {
            drag(qmp, screen, network, network, false)
        })?;
        shot(&format!("control-center-failing-scrolled-{look}"))?;
        park(qmp, screen)?;
        close(shell, qmp, "ControlCenter closed")?;
    }
    let (status, lines) = shell.attempt(&format!(
        "systemctl --user start pipewire-pulse.socket && run0 systemctl start {NETWORKD}"
    ))?;
    ensure!(
        status == 0,
        "could not start the sound server and networkd: {lines:?}"
    );
    // Opening asks at once, not after the pause grown meanwhile.
    let (_, centre) = bar_buttons(shell)?;
    open(shell, qmp, screen, centre, "ControlCenter open")?;
    answering.again()?;
    close(shell, qmp, "ControlCenter closed")?;
    Ok(())
}

/// The control center's modules, grown out of their tiles, in each look:
/// the sound's – its slider, outputs and inputs –, Bluetooth's with its
/// switch, the network's – here without Wi-Fi, with the cable.
fn modules(
    shell: &Shell,
    qmp: &Path,
    screen: (usize, usize),
    shot: &mut dyn FnMut(&str) -> Result<()>,
) -> Result<()> {
    let modules = [
        ("18-sound-module", "Outputs", "outputs"),
        ("19-bluetooth-module", "Devices", "bluetooth"),
        ("20-network-module", "Networks", "network"),
    ];
    for look in ["light", "dark"] {
        set_dark(shell, qmp, screen, look == "dark")?;
        let (_, centre) = bar_buttons(shell)?;
        open(shell, qmp, screen, centre, "ControlCenter open")?;
        // The sound tile's slider, held down halfway along: its value above
        // the knob (`control_center::value_bubble`).
        let halfway = slider(shell, screen, "volume", 50)?;
        button(qmp, screen, halfway, true)?;
        pause::on_purpose(SETTLE, "a picture; what plays or scrolls is never still");
        shot(&format!("17b-slider-held-{look}"))?;
        button(qmp, screen, halfway, false)?;
        close(shell, qmp, "ControlCenter closed")?;
        for (name, module, opens) in modules {
            let (_, centre) = bar_buttons(shell)?;
            open(shell, qmp, screen, centre, "ControlCenter open")?;
            let at = control(shell, screen, opens)?;
            open(
                shell,
                qmp,
                screen,
                at,
                &format!("control center: module {module} shown"),
            )?;
            shot(&format!("{name}-{look}"))?;
            back_and_close(shell, qmp, module)?;
        }
    }
    Ok(())
}

/// Bluetooth (ADR 0035 §2): the test's two controllers, the other one named
/// as people name things – long, so the module cuts it –; in each look the
/// devices' module with it nearby, the pairing's question, the grid with it
/// paired and connected and the sound's outputs' module; then the pairing
/// is undone on both sides for the next look.
fn bluetooth(
    shell: &Shell,
    qmp: &Path,
    screen: (usize, usize),
    shot: &mut dyn FnMut(&str) -> Result<()>,
) -> Result<()> {
    let lines = shell.capture(
        "for i in $(seq 300); do busctl get-property org.bluez /org/bluez/hci1 \
         org.bluez.Adapter1 Powered 2>/dev/null | grep -q true && break; sleep 0.2; [ $i -lt 300 ]; done; \
         busctl set-property org.bluez /org/bluez/hci1 org.bluez.Adapter1 Alias s \
         'Wireless Studio Headphones (Living Room)' && \
         systemd-run --user --quiet --unit=beize-bluetooth-peer -p SyslogIdentifier=beize-bluetooth-peer \
         /run/t/beize-bluetooth-peer /org/bluez/hci1 && \
         systemd-run --user --quiet --unit=beize-media-player -p SyslogIdentifier=beize-media-player /run/t/beize-media-player && \
         echo STARTED",
    )?;
    ensure!(
        lines.iter().any(|l| l == "STARTED"),
        "the other side of the pairing or the media player did not start: {lines:?}"
    );
    let list = |shell: &Shell| -> Result<()> {
        let (_, centre) = bar_buttons(shell)?;
        open(shell, qmp, screen, centre, "ControlCenter open")?;
        let tile = control(shell, screen, "bluetooth")?;
        until_shell_says(shell, "control center: module Devices", || {
            click(qmp, screen, tile, 1)
        })?;
        park(qmp, screen)
    };
    for look in ["light", "dark"] {
        set_dark(shell, qmp, screen, look == "dark")?;
        let nearby = said(shell, |l| l == "bluetooth: on; nearby 1")?;
        list(shell)?;
        wait_until(|| Ok(said(shell, |l| l == "bluetooth: on; nearby 1")? > nearby))?;
        shot(&format!("14-bluetooth-nearby-{look}"))?;

        // The pairing's question: a press on the device, below its heading.
        let at = rows(shell, screen, 2)?[1];
        let asked = said(shell, |l| l.starts_with("Bluetooth dialog: confirm "))?;
        click(qmp, screen, at, 1)?;
        wait_until(|| Ok(said(shell, |l| l.starts_with("Bluetooth dialog: confirm "))? > asked))?;
        park(qmp, screen)?;
        shot(&format!("15-bluetooth-pairing-{look}"))?;
        let connected = said(shell, |l| l.contains("(Connected)"))?;
        keys(qmp, &["ret"])?;
        wait_until(|| Ok(said(shell, |l| l.contains("(Connected)"))? > connected))?;

        // Paired and connected: the tile names it; beside the grid's sound
        // tile.
        let (_, centre) = bar_buttons(shell)?;
        open(shell, qmp, screen, centre, "ControlCenter open")?;
        shot(&format!("16-bluetooth-paired-{look}"))?;
        let outputs = control(shell, screen, "outputs")?;
        open(
            shell,
            qmp,
            screen,
            outputs,
            "control center: module Outputs",
        )?;
        shot(&format!("17-sound-outputs-{look}"))?;
        back_and_close(shell, qmp, "Outputs")?;

        // Undone on both sides, for the next look's pairing.
        // The devices alone: what lies below one goes with it.
        let lines = shell.capture(
            "for a in hci0 hci1; do for d in $(busctl tree org.bluez --list \
             | grep -x \"/org/bluez/$a/dev_[0-9A-F_]*\"); do busctl call org.bluez /org/bluez/$a \
             org.bluez.Adapter1 RemoveDevice o $d; done; done; echo REMOVED",
        )?;
        ensure!(
            lines.iter().any(|l| l == "REMOVED"),
            "could not undo the pairing: {lines:?}"
        );
    }
    Ok(())
}

/// How many of the shell's lines `wanted` picks.
fn said(shell: &Shell, wanted: impl Fn(&str) -> bool) -> Result<usize> {
    let lines = shell.capture(SHELL_SAID)?;
    Ok(lines.iter().filter(|l| wanted(l)).count())
}

/// Waits until `done`, as long as a screen may take.
fn wait_until(mut done: impl FnMut() -> Result<bool>) -> Result<()> {
    let deadline = Instant::now() + SCREEN_TIMEOUT;
    while !done()? {
        ensure!(Instant::now() < deadline, "waited in vain");
        pause::look_again(Duration::from_millis(200));
    }
    Ok(())
}

/// The appearance: dark or light, by the control center's tile.
pub(super) fn set_dark(
    shell: &Shell,
    qmp: &Path,
    screen: (usize, usize),
    dark: bool,
) -> Result<()> {
    let wanted = if dark {
        "appearance Dark"
    } else {
        "appearance Light"
    };
    let lines = shell.capture(&format!("{SHELL_SAID} | grep '^appearance ' | tail -n 1"))?;
    let now = lines
        .iter()
        .rfind(|l| l.starts_with("appearance "))
        .map_or("appearance Light", String::as_str);
    if now == wanted {
        return Ok(());
    }
    let (_, centre) = bar_buttons(shell)?;
    open(shell, qmp, screen, centre, "ControlCenter open")?;
    // The light/dark tile (as `menus`).
    let tile = control(shell, screen, "appearance")?;
    until_shell_says(shell, wanted, || click(qmp, screen, tile, 1))?;
    close(shell, qmp, "ControlCenter closed")
}

/// Where the bar's menus are, as the shell said last.
pub(super) fn bar_menus(shell: &Shell) -> Result<Vec<(i32, i32)>> {
    let line = wait_for_shell_line(shell, |l| l.starts_with("menu bar menus: "))?;
    let lines = shell.capture(&format!(
        "{SHELL_SAID} | grep '^menu bar menus: ' | tail -n 1"
    ))?;
    let line = lines
        .iter()
        .rfind(|l| l.starts_with("menu bar menus: "))
        .cloned()
        .unwrap_or(line);
    line.strip_prefix("menu bar menus: ")
        .context("not the bar's menus")?
        .split(' ')
        .map(|p| {
            let (x, y) = p.split_once(',').context("not a place")?;
            Ok((x.parse()?, y.parse()?))
        })
        .collect()
}

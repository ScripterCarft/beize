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
    let root = paths.root.join("build/gallery");
    if root.exists() {
        fs::remove_dir_all(&root)?;
    }
    for (name, size, scale) in SCREENS {
        let dir = root.join(name);
        fs::create_dir_all(&dir)?;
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

/// What the pictures show.
#[derive(Clone, Copy, PartialEq, Eq)]
enum States {
    All,
    ControlCenter,
}

/// The control center alone, on the owner's screen, into `build/gallery/`
/// beside what the gallery left there (`bz smoke --only control-center`):
/// to look at a change to it without the whole gallery.
pub(in crate::vm::smoke) fn control_center_pictures(
    paths: &Paths,
    installed: &Installed,
) -> Result<()> {
    let screen = SCREENS[1];
    let dir = paths.root.join("build/gallery").join(screen.0);
    fs::create_dir_all(&dir)?;
    let taken = pictures(paths, installed, screen, &dir, States::ControlCenter)?;
    say!("  ok: {taken} pictures in {}", dir.display());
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
        // The level shown a moment with the control center closed (the
        // shell's `hud`): caught while it stays, not after `SETTLE`.
        for look in ["light", "dark"] {
            set_dark(&shell, &qmp, screen, look == "dark")?;
            let shown = shell_count(&shell, "level display: Volume shown")?;
            let gone = shell_count(&shell, "level display gone")?;
            keys(&qmp, &["volumedown"])?;
            wait_for_shell_count(&shell, "level display: Volume shown", shown + 1)?;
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
            wait_for_shell_count(&shell, "level display gone", gone + 1)?;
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
        let apps = last_dock(&shell)?;
        let tile = dock_tile(screen, apps.len(), 0)?;
        let opened = shell_count(&shell, "DockMenu open")?;
        right_click(&qmp, screen, tile)?;
        wait_for_shell_count(&shell, "DockMenu open", opened + 1)?;
        shot(&format!("08-dock-menu-{look}"))?;
        close(&shell, &qmp, "DockMenu closed")?;

        // The confirmation: Restart… in the Beize menu.
        open(&shell, &qmp, screen, beize, "BeizeMenu open")?;
        let asked = shell_count(&shell, "asking: Power(Restart)")?;
        // As `confirmation`: the menu takes a click once it is drawn.
        pause::until_still(&machine)?;
        click(&qmp, screen, beize_menu_row(beize, 1, false), 1)?;
        wait_for_shell_count(&shell, "asking: Power(Restart)", asked + 1)?;
        park(&qmp, screen)?;
        shot(&format!("09-confirmation-{look}"))?;
        let answered = shell_count(&shell, "asked: Power(Restart), no")?;
        keys(&qmp, &["esc"])?;
        wait_for_shell_count(&shell, "asked: Power(Restart), no", answered + 1)?;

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
        let minimized = compositor_count(&shell, "minimized beize-terminal")?;
        click(&qmp, screen, minimize, 1)?;
        wait_for_compositor_count(&shell, "minimized beize-terminal", minimized + 1)?;
        park(&qmp, screen)?;
        shot(&format!("11-minimized-{look}"))?;
        let opened = shell_count(&shell, "DockMenu open")?;
        right_click(&qmp, screen, tile)?;
        wait_for_shell_count(&shell, "DockMenu open", opened + 1)?;
        shot(&format!("12-dock-menu-minimized-{look}"))?;
        close(&shell, &qmp, "DockMenu closed")?;
        // Back by Alt+Tab: it starts on the minimized window, the only
        // one not active (a click on the tile would not, while the other
        // shows: the gap the plan's B4 closes).
        let back = compositor_count(&shell, "brought back beize-terminal")?;
        hold(&qmp, "alt", true)?;
        keys(&qmp, &["tab"])?;
        hold(&qmp, "alt", false)?;
        wait_for_compositor_count(&shell, "brought back beize-terminal", back + 1)?;
        park(&qmp, screen)?;
    }
    // Three apps in the dock, their windows over the terminals, below the
    // control center: the test client and Beize UI's sample, for a minute.
    let said = shell.capture(
        "systemd-run --user --unit=gallery-client -p SyslogIdentifier=gallery-client /run/t/beize-testclient --seconds 60; \
         systemd-run --user --unit=gallery-ui -p SyslogIdentifier=gallery-ui /run/t/beize-ui-test --seconds 60; echo STARTED",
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
    let before = shell_count(shell, opened)?;
    click(qmp, screen, at, 1)?;
    wait_for_shell_count(shell, opened, before + 1)?;
    if opened == "ControlCenter open" {
        wait_for_control_center_grown(shell, before + 1)?;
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
    let before = shell_count(shell, closed)?;
    keys(qmp, &["esc"])?;
    wait_for_shell_count(shell, closed, before + 1)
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
    let (failing, answering) = (
        shell_count(shell, BOTH)?,
        shell_count(shell, "not responding: none")?,
    );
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
    wait_for_shell_count(shell, BOTH, failing + 1)?;
    let (left, top) = control_center_at(screen);
    let network = (
        i32::try_from(left + CONTROL_CENTER_TILE + CONTROL_CENTER_GAP / 2)?,
        i32::try_from(top + CONTROL_CENTER_TILE / 2)?,
    );
    for look in ["light", "dark"] {
        set_dark(shell, qmp, screen, look == "dark")?;
        let (_, centre) = bar_buttons(shell)?;
        open(shell, qmp, screen, centre, "ControlCenter open")?;
        shot(&format!("control-center-failing-{look}"))?;
        // Resting on the tile: after a second the line scrolls; caught on
        // its way, `SETTLE` later.
        let scrolls = "control center: the line of Network scrolls";
        let before = shell_count(shell, scrolls)?;
        drag(qmp, screen, network, network, false)?;
        wait_for_shell_count(shell, scrolls, before + 1)?;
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
    wait_for_shell_count(shell, "not responding: none", answering + 1)?;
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
    let (left, top) = control_center_at(screen);
    let row = |n: usize| top + n * (CONTROL_CENTER_TILE + CONTROL_CENTER_GAP);
    // The sound tile's button for its module (`bluetooth`); the Bluetooth
    // and the network tile beside their buttons.
    let sound = (left + CONTROL_CENTER_WIDTH - 32, row(3) + 48);
    let tile = |n: usize| {
        (
            left + 2 * CONTROL_CENTER_TILE,
            row(n) + CONTROL_CENTER_TILE / 2,
        )
    };
    let modules = [
        ("18-sound-module", "Outputs", sound),
        ("19-bluetooth-module", "Devices", tile(1)),
        ("20-network-module", "Networks", tile(0)),
    ];
    // The sound tile's slider, held down halfway along: its value above
    // the knob (`control_center::value_bubble`).
    let slider = (
        i32::try_from(left + CONTROL_CENTER_WIDTH / 2)?,
        i32::try_from(row(3) + 48)?,
    );
    for look in ["light", "dark"] {
        set_dark(shell, qmp, screen, look == "dark")?;
        let (_, centre) = bar_buttons(shell)?;
        open(shell, qmp, screen, centre, "ControlCenter open")?;
        button(qmp, screen, slider, true)?;
        pause::on_purpose(SETTLE, "a picture; what plays or scrolls is never still");
        shot(&format!("17b-slider-held-{look}"))?;
        button(qmp, screen, slider, false)?;
        close(shell, qmp, "ControlCenter closed")?;
        for (name, module, (x, y)) in modules {
            let (_, centre) = bar_buttons(shell)?;
            open(shell, qmp, screen, centre, "ControlCenter open")?;
            let at = (i32::try_from(x)?, i32::try_from(y)?);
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
    let (left, top) = control_center_at(screen);
    // The Bluetooth tile beside its button, the second row.
    let tile = (
        i32::try_from(left + 2 * CONTROL_CENTER_TILE)?,
        i32::try_from(top + CONTROL_CENTER_TILE + CONTROL_CENTER_GAP + CONTROL_CENTER_TILE / 2)?,
    );
    let list = |shell: &Shell| -> Result<()> {
        let (_, centre) = bar_buttons(shell)?;
        open(shell, qmp, screen, centre, "ControlCenter open")?;
        let opened = shell_count(shell, "control center: module Devices")?;
        click(qmp, screen, tile, 1)?;
        wait_for_shell_count(shell, "control center: module Devices", opened + 1)?;
        park(qmp, screen)
    };
    for look in ["light", "dark"] {
        set_dark(shell, qmp, screen, look == "dark")?;
        let nearby = said(shell, |l| l == "bluetooth: on; nearby 1")?;
        list(shell)?;
        wait_until(|| Ok(said(shell, |l| l == "bluetooth: on; nearby 1")? > nearby))?;
        shot(&format!("14-bluetooth-nearby-{look}"))?;

        // The pairing's question: a press on the device, below its heading.
        let rows = last_rows(shell)?;
        let row = rows.get(1).context("the list has no device row")?;
        let at = (
            i32::try_from(left)? + row.0,
            i32::try_from(MENU_BAR)? + row.1,
        );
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
        // The sound's outputs: the button at the end of the sound tile, the
        // fourth row – 16 from its side, 32 across, 12 above its bottom
        // (os/beize-shell/src/control_center.rs: `Slider`).
        let outputs = (
            i32::try_from(left + CONTROL_CENTER_WIDTH - 32)?,
            i32::try_from(top + 3 * (CONTROL_CENTER_TILE + CONTROL_CENTER_GAP) + 48)?,
        );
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
        let lines = shell.capture(
            "for a in hci0 hci1; do for d in $(busctl tree org.bluez --list \
             | grep \"^/org/bluez/$a/dev_\"); do busctl call org.bluez /org/bluez/$a \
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

/// The centres of the control center's list's rows, in the popup, as the
/// shell said them last.
fn last_rows(shell: &Shell) -> Result<Vec<(i32, i32)>> {
    let lines = shell.capture(&format!(
        "{SHELL_SAID} | grep '^control center rows: ' | tail -n 1"
    ))?;
    let line = lines
        .iter()
        .find_map(|l| l.strip_prefix("control center rows: "))
        .context("the shell said no rows")?;
    line.split(' ')
        .map(|p| {
            let (x, y) = p.split_once(',').context("not a place")?;
            Ok((x.parse()?, y.parse()?))
        })
        .collect()
}

/// The appearance: dark or light, by the control center's tile.
fn set_dark(shell: &Shell, qmp: &Path, screen: (usize, usize), dark: bool) -> Result<()> {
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
    let tile = appearance_tile(screen)?;
    let before = shell_count(shell, wanted)?;
    click(qmp, screen, tile, 1)?;
    wait_for_shell_count(shell, wanted, before + 1)?;
    close(shell, qmp, "ControlCenter closed")
}

/// Where the bar's menus are, as the shell said last.
fn bar_menus(shell: &Shell) -> Result<Vec<(i32, i32)>> {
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

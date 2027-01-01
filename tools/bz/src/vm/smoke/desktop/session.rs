//! The session: signing in, the screen going and coming back, the shell
//! restarting, the layout, idling, the screen off, signing out; screenshots.

use super::*;
use crate::vm::console;

/// The VM's screen, as the kernel and the compositor name its connector.
pub(super) const VM_SCREEN: &str = "Virtual-1";

/// The screen goes and comes back (ADR 0029): unplugged, the compositor
/// lets it go – nothing on it, the CRTC off – and keeps the window; plugged
/// in again, it takes the screen anew and shows the window in its place.
/// The test unplugs it and plugs it in with `off` and `detect` on its
/// connector's status and a change of the GPU's udev device, the event a
/// hotplug sends: virtio-gpu sends none for that itself (the kernel's probe
/// fires one only for drivers that poll,
/// `drm_helper_probe_single_connector_modes`).
pub(super) fn screen_comes_back(
    shell: &Shell,
    machine: &Machine,
    at: (usize, usize),
    size: (usize, usize),
) -> Result<()> {
    let restored = Image::read_ppm(&fs::read(machine.screens.join("restored-screen.ppm"))?)?;
    let shown = restored.crop(at, size)?;
    // Twice, the second time in the mode of the first (virtio-gpu has 75 Hz
    // until probed): the compositor draws the returned screen itself.
    for round in ["", "-again"] {
        set_screen(shell, "off")?;
        wait_for_compositor_line(shell, &format!("screen {VM_SCREEN} is gone"))?;
        wait_for_gone(machine, (at, size), &shown, &format!("screen-gone{round}"))?;
        set_screen(shell, "detect")?;
        wait_for_compositor_line(shell, &format!("screen {VM_SCREEN}: .*, it had none"))?;
        wait_for_pattern(shell, machine, at, size, &format!("screen-back{round}"))?;
    }
    say!(
        "  ok: unplugged, the screen went dark and the window stayed; plugged in, it came back \
         with the window in its place, twice"
    );
    Ok(())
}

/// For `sh -c '…'` as root: `hotplug <the card's directory in /sys>` tells
/// what the kernel tells of a plug, a change with `HOTPLUG=1`. A made-up
/// event's words come as `SYNTH_ARG_…` (`kobject_uevent.c`); the rule gives
/// them their name. A change without is logind's, at each switch of the
/// session, and concerns no screen.
pub(super) const HOTPLUG: &str = "hotplug() { mkdir -p /run/udev/rules.d; \
    printf \"ACTION==\\\"change\\\", SUBSYSTEM==\\\"drm\\\", ENV{SYNTH_ARG_HOTPLUG}==\\\"1\\\", \
    ENV{HOTPLUG}=\\\"1\\\"\\n\" > /run/udev/rules.d/99-smoke-hotplug.rules; \
    udevadm control --reload; \
    echo \"change $(cat /proc/sys/kernel/random/uuid) HOTPLUG=1\" > $1/uevent; };";

/// Unplugs the VM's screen (`off`) or plugs it in (`detect`), as root
/// (`screen_comes_back` says how).
pub(super) fn set_screen(shell: &Shell, status: &str) -> Result<()> {
    let (code, lines) = shell.attempt(&format!(
        "run0 sh -c '{HOTPLUG} c=$(echo /sys/class/drm/card*-{VM_SCREEN}) && echo {status} > \
         $c/status && hotplug $(dirname $(readlink -f $c))'"
    ))?;
    ensure!(
        code == 0,
        "could not set the screen {status} (exit status {code}): {lines:?}"
    );
    Ok(())
}

/// The owner signs in at the greeter: the desktop is there, the pointer in the
/// corner. How it comes `sign_in_checked` looks at, once.
pub(super) fn sign_in(shell: &Shell, machine: &Machine, qmp: &Path) -> Result<()> {
    wait_for_login_status(shell, "the greeter shows")?;
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    desktop_there(shell, machine)?;
    park(qmp, screen_size(machine)?)
}

/// Waits for the desktop after a sign-in: the greeter gone, the panels drawn;
/// mounts the test medium.
fn desktop_there(shell: &Shell, machine: &Machine) -> Result<()> {
    wait_for_login_status(shell, &format!("{SMOKE_USER}'s desktop shows"))?;
    let lines = shell.capture(
        "for i in $(seq 300); do g=$(systemctl is-active beize-greeter.service || true); \
         [ \"$g\" = inactive ] && break; sleep 0.2; [ $i -lt 300 ]; done; echo BEIZE-GREETER-$g",
    )?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-GREETER-inactive"),
        "the greeter still runs behind the desktop: {lines:?}"
    );
    let (status, lines) = shell.attempt(
        "run0 sh -c 'mkdir -p /run/t && mount -o ro /dev/disk/by-id/virtio-beize-test /run/t'",
    )?;
    ensure!(
        status == 0,
        "could not mount the test medium (exit status {status}): {lines:?}"
    );
    wait_for_panels(machine)
}

/// `sign_in`, and all of it as it should be: a Wayland session, the
/// compositor and the shell sandboxed, the shell known as such, the desktop
/// shown in one piece with its panels. Without a screen the compositor waits,
/// and the desktop starts once one comes.
pub(super) fn sign_in_checked(shell: &Shell, machine: &Machine, qmp: &Path) -> Result<()> {
    // With no screen connected, the compositor starts and waits for one;
    // the desktop starts once it comes (ADR 0029). The greeter shows
    // first, and keeps the keyboard while the screen is gone.
    wait_for_login_status(shell, "the greeter shows")?;
    set_screen(shell, "off")?;
    // At the keyboard, as the owner would: the password, Return.
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    wait_for_compositor_line(shell, "no screen connected: the desktop starts once one is")?;
    // The mouse moves meanwhile: no screen to keep it on (the compositor once
    // died of this). From a place it is not at: the same place is no event.
    drag(qmp, (1280, 800), (100, 100), (200, 200), false)?;
    let lines = shell.capture(
        "systemctl --user is-active beize-session.target beize-compositor.service \
         beize-shell.service || true",
    )?;
    ensure!(
        lines == ["inactive", "activating", "inactive"],
        "without a screen, the compositor should wait and the desktop not start yet \
         (target, compositor, shell): {lines:?}"
    );
    set_screen(shell, "detect")?;
    let lines = shell.capture(
        "for i in $(seq 300); do systemctl --user -q is-active beize-session.target && break; \
         sleep 0.2; [ $i -lt 300 ]; done; systemctl --user is-active beize-session.target",
    )?;
    ensure!(
        lines.iter().any(|l| l == "active"),
        "the desktop did not start after the login at the greeter: {lines:?}"
    );

    // The session: beize-login's, on a VT of its own, active, of type
    // wayland from the start (ADR 0036 §1.3); the greeter went once the
    // desktop showed (§1.4).
    desktop_there(shell, machine)?;
    let lines = shell.capture(
        "s=$(systemctl --user show-environment | sed -n 's/^XDG_SESSION_ID=//p'); \
         loginctl show-session \"$s\" -p TTY -p Active -p Type -p Name",
    )?;
    ensure!(
        lines
            .iter()
            .any(|l| l.starts_with("TTY=tty") && l != "TTY=tty1"),
        "the desktop's session has no VT of its own: {lines:?}"
    );
    for wanted in ["Active=yes", "Type=wayland", "Name=smoke"] {
        ensure!(
            lines.iter().any(|l| l == wanted),
            "the desktop's session is not {wanted}: {lines:?}"
        );
    }
    // The compositor: the owner's process, in its system call filter, with
    // room for its clients' buffers (open files; 1024 ran out, 0.5.105).
    let lines = shell.capture(
        "p=$(systemctl --user show -P MainPID beize-compositor.service); \
         echo BEIZE-OWNER-$(stat -c %U /proc/$p); \
         while read -r k v; do [ \"$k\" != Seccomp: ] || echo BEIZE-SECCOMP-$v; \
         done < /proc/$p/status; \
         echo BEIZE-FILES-$(awk '/^Max open files/ {print $4}' /proc/$p/limits)",
    )?;
    ensure!(
        lines
            .iter()
            .any(|l| l == &format!("BEIZE-OWNER-{SMOKE_USER}"))
            && lines.iter().any(|l| l == "BEIZE-SECCOMP-2"),
        "the compositor does not run as the owner in its system call filter: {lines:?}"
    );
    ensure!(
        lines.iter().any(|l| l == "BEIZE-FILES-524288"),
        "the compositor may not open 524288 files (its clients' buffers): {lines:?}"
    );
    say!(
        "  ok: the login at the greeter started the desktop: a Wayland session on a VT of its \
         own, the greeter gone, the compositor as the \
         owner, sandboxed, with room for 524288 open files"
    );
    // The shell: its own process in its system call filter, which the
    // compositor knows as the shell by its unit; its menu bar on the screen.
    let lines = shell.capture(&format!(
        "for i in $(seq 300); do [ \"$({SHELL_CONNECTED})\" -ge 1 ] && break; sleep 0.2; [ $i -lt 300 ]; done; \
         echo BEIZE-SHELL-$({SHELL_CONNECTED}); \
         p=$(systemctl --user show -P MainPID beize-shell.service); \
         while read -r k v; do [ \"$k\" != Seccomp: ] || echo BEIZE-SECCOMP-$v; \
         done < /proc/$p/status"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-SHELL-1") && lines.iter().any(|l| l == "BEIZE-SECCOMP-2"),
        "the shell did not connect once as the shell, in its system call filter: {lines:?}"
    );
    say!(
        "  ok: the shell runs sandboxed, the compositor knows it, its menu bar shows the time, \
         its dock floats along the bottom with round corners"
    );
    pointer_starts_in_the_middle(machine, qmp)?;
    say!(
        "  ok: the pointer, hidden after signing in, showed in the middle of the screen as it moved"
    );
    // In one piece: the desktop showed once the shell said its panels were
    // drawn, not without them after the wait (a warning, which fails).
    let shown = wait_for_compositor_line(
        shell,
        "desktop shown with the shell, [0-9]* ms after the screen",
    )?;
    say!("  ok: the desktop appeared with the shell's panels: {shown}");
    // The service manager read every unit of the session as written: a key
    // it does not know there is ignored, quietly but for this line
    // (beize-shell's start limit sat under [Service] until 0.6).
    let lines = shell.capture(
        "journalctl --user -b -t systemd -o cat | grep -E 'Unknown (key|section)|Failed to parse' \
         | sort -u",
    )?;
    ensure!(
        lines.is_empty(),
        "the service manager ignored settings of the session's units: {lines:?}"
    );
    say!("  ok: the service manager took every setting of the session's units");

    Ok(())
}

/// The desktop's compositor started the pointer in the middle of the screen
/// (it moved last while there was none), hidden until it moves: it shows there
/// then, and is gone from there once parked in the corner, where the tests keep
/// it from now on.
fn pointer_starts_in_the_middle(machine: &Machine, qmp: &Path) -> Result<()> {
    let size = screen_size(machine)?;
    let middle = (size.0 / 2, size.1 / 2);
    // Once what is behind it stands still.
    let mut hidden = screen(machine, "pointer-start")?;
    let deadline = Instant::now() + DEADLINE;
    loop {
        pause::look_again(Duration::from_millis(300));
        let now = screen(machine, "pointer-start")?;
        let still = same_around(&hidden, &now, middle);
        hidden = now;
        if still {
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "the middle of the screen never stood still"
        );
    }
    console::mouse(qmp, 2, 0, false)?;
    wait_until_screen(machine, "pointer-moved", |now| {
        ensure!(
            !same_around(&hidden, now, middle),
            "no pointer in the middle of the screen as it first moved: the compositor did not \
             start it there (the screens are in the logs as pointer-start and pointer-moved)"
        );
        Ok(())
    })?;
    park(qmp, size)?;
    wait_until_screen(machine, "pointer-parked", |now| {
        ensure!(
            same_around(&hidden, now, middle),
            "the pointer showed before it moved, or did not leave the middle (the screens are \
             in the logs as pointer-start and pointer-parked)"
        );
        Ok(())
    })
}

/// Whether two screens look the same around `at`, as far as a pointer there
/// reaches.
fn same_around(a: &Image, b: &Image, at: (usize, usize)) -> bool {
    let near = |at: usize| at - POINTER_SIZE..at + POINTER_SIZE;
    near(at.1).all(|y| near(at.0).all(|x| a.pixel(x, y) == b.pixel(x, y)))
}

/// At the greeter: the pointer goes with a key and comes back as it moves. The
/// key is taken back.
fn typing_hides_the_pointer(machine: &Machine, qmp: &Path) -> Result<()> {
    let size = screen_size(machine)?;
    let at = (size.0 / 8, size.1 / 2);
    let (x, y) = (at.0 as i32, at.1 as i32);
    let without = screen(machine, "greeter-pointer-away")?;
    let shows = |name: &str| {
        wait_until_screen(machine, name, |now| {
            ensure!(
                !same_around(&without, now, at),
                "the greeter's pointer does not show where it moved to"
            );
            Ok(())
        })
    };
    drag(qmp, size, (x + 60, y), (x, y), false)?;
    shows("greeter-pointer-there")?;
    keys(qmp, &["a"])?;
    wait_until_screen(machine, "greeter-pointer-typed", |now| {
        ensure!(
            same_around(&without, now, at),
            "the greeter's pointer still shows once someone types"
        );
        Ok(())
    })?;
    drag(qmp, size, (x + 60, y), (x, y), false)?;
    shows("greeter-pointer-back")?;
    keys(qmp, &["backspace"])
}

/// A screenshot equals the screen; Ctrl+Alt+T opens terminals, the typed
/// sample shows as its reference has it, the pointer over its text is the
/// text cursor. The second terminal's window.
pub(super) fn screenshot_and_terminals(
    paths: &Paths,
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
) -> Result<Window> {
    // Super+Shift+3 saves the screen as it shows it: the PNG equals QEMU's
    // own screendump of the still desktop.
    let size = screenshot(shell, machine)?;
    say!(
        "  ok: Super+Shift+3 saved a screenshot, {}x{}, as the screen shows it",
        size.0,
        size.1
    );

    // The desktop starts with no terminal, as macOS' with no window;
    // Ctrl+Alt+T opens one and another: each in a unit of its own, with the
    // owner's shell in it.
    let none = terminals(shell)?;
    ensure!(
        none.is_empty(),
        "a terminal opened with the desktop: {none:?}"
    );
    keys(qmp, &["ctrl+alt+t"])?;
    let first = wait_for_terminals(shell, 1)?;
    keys(qmp, &["ctrl+alt+t"])?;
    let both = wait_for_terminals(shell, 2)?;
    ensure!(
        both.contains(&first[0]),
        "the first terminal ended when the second opened: {both:?}"
    );
    wait_for_shell_line(shell, |l| l == "dock: beize-terminal running")?;
    wait_for_shell_line(shell, |l| l == "menu bar: Terminal")?;
    say!(
        "  ok: the desktop started with no terminal, Ctrl+Alt+T opened one and another, each \
         with its shell; the dock shows the terminal running, the menu bar names it"
    );

    // The new terminal has the keyboard: typed into once its window is on
    // the screen (placed, it is active in the same step) and its shell
    // reads, the sample's command runs and the screen shows what it
    // printed. Typed before the window shows, as no one would, the first
    // keys went to the first terminal on a slow VM.
    let second = both
        .iter()
        .find(|u| **u != first[0])
        .context("no second terminal")?;
    let terminal = placed(shell, "beize-terminal", 2)?;
    wait_for_prompt(shell, second)?;
    type_text(shell, qmp, TERMINAL_SAMPLE_COMMAND)?;
    wait_for_screen(paths, machine, terminal, TERMINAL_SAMPLE, "terminal")?;
    say!(
        "  ok: the typed command ran in the terminal, its window shows the sample as the \
         reference has it"
    );
    // Over its text, the text cursor the terminal names.
    let ((x, y), (w, h)) = terminal;
    let middle = (i32::try_from(x + w / 2)?, i32::try_from(y + h / 2)?);
    drag(qmp, screen_size(machine)?, middle, middle, false)?;
    wait_for_compositor_line(shell, "cursor text: 1 frame at 24 px")?;
    park(qmp, screen_size(machine)?)?;
    say!("  ok: over the terminal's text the pointer is the theme's text cursor");

    Ok(terminal)
}

/// The shell killed and stopped comes back; its panels stay meanwhile and
/// Beize UI's window `ui` with them.
pub(super) fn shell_restarts(
    paths: &Paths,
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    ui: Window,
) -> Result<()> {
    // Killed, the shell starts again (ADR 0028 §1): the compositor knows
    // it once more and keeps the old one's panels until the new one is
    // ready (§6, a warning if it is not within the wait), the bar comes
    // back, the desktop and the window stay.
    let lines = shell.capture(&format!(
        "systemctl --user kill -s KILL beize-shell.service; \
         for i in $(seq 300); do [ \"$({SHELL_CONNECTED})\" -ge 2 ] \
         && systemctl --user -q is-active beize-shell.service && break; sleep 0.2; [ $i -lt 300 ]; done; \
         echo BEIZE-SHELL-$({SHELL_CONNECTED}); \
         systemctl --user is-active beize-shell.service beize-compositor.service \
         beize-session.target"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-SHELL-2")
            && lines.iter().filter(|l| *l == "active").count() == 3,
        "the shell did not come back after it was killed, or the desktop went: {lines:?}"
    );
    wait_for_compositor_line(
        shell,
        "the shell failed: its 2 panels stay until a new one is ready",
    )?;
    let replaced = wait_for_compositor_line(
        shell,
        "a new shell is ready [0-9]* ms after the old one failed: its panels replace the kept ones",
    )?;
    wait_for_panels(machine)?;
    wait_for_screen(
        paths,
        machine,
        content(ui),
        UI_SAMPLE,
        "beize-ui-after-shell",
    )?;
    say!(
        "  ok: killed, the shell came back with its menu bar and dock, kept until then; the \
         desktop and the window stayed: {replaced}"
    );
    // Stopped, with no new shell yet, its panels are still on the screen
    // once the compositor has drawn without the shell – it said so, and
    // half a second of frames followed, well within the wait of seconds –,
    // and a shell started then replaces them.
    let lines = shell.capture(
        "k() { journalctl --user -b -u beize-compositor.service -o cat \
         | grep -c '^the shell failed: '; }; systemctl --user stop beize-shell.service; \
         for i in $(seq 300); do [ \"$(k)\" -ge 2 ] && break; sleep 0.1; [ $i -lt 300 ]; done; sleep 0.5; \
         echo BEIZE-KEPT-$(k); systemctl --user is-active beize-shell.service || true",
    )?;
    ensure!(
        lines.iter().any(|l| l == "inactive") && lines.iter().any(|l| l == "BEIZE-KEPT-2"),
        "the shell did not stop, or the compositor did not keep its panels: {lines:?}"
    );
    let file = machine.screens.join("kept-screen.ppm");
    screendump(qmp, &file)?;
    let kept = Image::read_ppm(&fs::read(&file)?)?;
    if let Err(e) =
        menu_bar(&kept, machine.scale).and_then(|()| dock(&kept, machine.scale).map(|_| ()))
    {
        let shown = machine.screens.join("kept-screen.png");
        kept.write_png(&shown)?;
        return Err(e.context(format!(
            "the stopped shell's panels did not stay; the screen is {}",
            shown.display()
        )));
    }
    let lines = shell.capture(
        "r() { journalctl --user -b -u beize-compositor.service -o cat \
         | grep -c '^a new shell is ready '; }; systemctl --user start beize-shell.service; \
         for i in $(seq 300); do [ \"$(r)\" -ge 2 ] && break; sleep 0.2; [ $i -lt 300 ]; done; \
         echo BEIZE-REPLACED-$(r)",
    )?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-REPLACED-2"),
        "a shell started after one stopped did not replace its kept panels: {lines:?}"
    );
    wait_for_panels(machine)?;
    say!("  ok: stopped, the shell's panels stayed on the screen until a new one replaced them");

    Ok(())
}

/// The layout set with localectl applies at once, and the next one too:
/// localed renames a new file over the watched one, which is watched anew
/// (`keyboard::Watch`). Back to the owner's layout after.
pub(super) fn layout_follows(shell: &Shell) -> Result<()> {
    let lines = shell.capture(
        "( n() { journalctl --user -b -u beize-compositor.service -o cat \
         | grep -c '^keyboard layout '; }; \
         w() { for i in $(seq 300); do [ \"$(n)\" -gt \"$1\" ] && break; sleep 0.2; [ $i -lt 300 ]; done; \
         journalctl --user -b -u beize-compositor.service -o cat | grep '^keyboard layout ' \
         | tail -n 1 | sed 's/^/BEIZE-LAYOUT /'; }; \
         . /etc/vconsole.conf; s=$(n); \
         a=$(n); run0 localectl set-x11-keymap --no-convert fr pc105; w $a; \
         a=$(n); run0 localectl set-x11-keymap --no-convert \"$XKBLAYOUT\" \"${XKBMODEL:-pc105}\" \
         \"$XKBVARIANT\" \"$XKBOPTIONS\"; w $a; sleep 0.5; echo BEIZE-APPLIED $(( $(n) - s )) )",
    )?;
    let said: Vec<&str> = lines
        .iter()
        .filter_map(|l| l.strip_prefix("BEIZE-LAYOUT "))
        .collect();
    ensure!(
        said.len() == 2 && said[0] == "keyboard layout fr" && said[1] != said[0],
        "the compositor did not follow two layouts set in a row: {lines:?}"
    );
    // localed's one write is two events (`State::reload_layout`).
    ensure!(
        lines.iter().any(|l| l == "BEIZE-APPLIED 2"),
        "the compositor applied two layouts other than twice: {lines:?}"
    );
    say!(
        "  ok: a keyboard layout set with localectl applied at once, and the next one too ({})",
        said[1]
    );
    Ok(())
}

/// This desktop warned of nothing, lost no input, and drew every text whole.
pub(super) fn no_warnings(shell: &Shell) -> Result<()> {
    // This desktop's compositor, its run since the login: the one before,
    // kept from starting on purpose (`greeter_refuses`), rightly failed.
    let lines = shell.capture(
        "journalctl --user -b -u beize-compositor.service --invocation=0 -p warning -o cat",
    )?;
    let unexpected = unexpected_warnings(&lines);
    ensure!(
        unexpected.is_empty(),
        "the compositor warned: {unexpected:?}"
    );
    say!("  ok: no warnings from the compositor (but Smithay's known ones)");
    // Nothing typed, pressed or moved was lost: the kernel keeps 64 events
    // of a device, and libinput says when it had to drop some.
    let lines = shell.capture(
        "journalctl --user -b -o cat | grep -E 'SYN_DROPPED|-FAST-MOUSE (begins|ends)' || true",
    )?;
    let dropped = lost_input(lines.iter().map(String::as_str));
    ensure!(
        dropped.is_empty(),
        "the compositor read its input too late, the kernel dropped some: {dropped:?}"
    );
    // Every text drawn so far – menus, the control center, dialogs, the
    // terminal's title – shows as itself: no box for a character without a
    // glyph, no invisible character in a string (beize-draw `said_unseen`).
    let lines = shell.capture(
        "journalctl --user -b -p warning -o cat | grep -E '^text \".*\" \\([0-9]+ characters\\) (holds|has)' || true",
    )?;
    let unseen: Vec<&String> = lines.iter().filter(|l| l.starts_with("text \"")).collect();
    ensure!(
        unseen.is_empty(),
        "text that does not show as itself: {unseen:?}"
    );
    say!("  ok: every text drawn has its glyphs and no invisible characters");
    // On glass a window starts from nothing: else what its image held shows
    // through (Beize UI's `Window::show`).
    let lines = shell.capture(
        "journalctl --user -b -p warning -o cat | grep -F 'is drawn without its ground' | sort -u || true",
    )?;
    ensure!(
        lines.is_empty(),
        "a window on glass shows what was there before: {lines:?}"
    );
    Ok(())
}

/// A program watched still (`still`): its name in /usr/lib/beize, and the
/// unit whose watchdog it pings, if any.
pub(super) struct Watched {
    pub name: &'static str,
    pub watchdog: Option<&'static str>,
}

/// The desktop: the compositor, the shell and the terminal.
pub(super) const DESKTOP: [Watched; 3] = [
    Watched {
        name: "beize-compositor",
        watchdog: Some("beize-compositor.service"),
    },
    Watched {
        name: "beize-shell",
        watchdog: Some("beize-shell.service"),
    },
    Watched {
        name: "beize-terminal",
        watchdog: None,
    },
];

/// Locked: the compositor and the lock screen, and the desktop behind it.
pub(super) const LOCKED: [Watched; 4] = [
    Watched {
        name: "beize-compositor",
        watchdog: Some("beize-compositor.service"),
    },
    Watched {
        name: "beize-login-ui",
        watchdog: Some("beize-lock.service"),
    },
    Watched {
        name: "beize-shell",
        watchdog: Some("beize-shell.service"),
    },
    Watched {
        name: "beize-terminal",
        watchdog: None,
    },
];

/// The still desktop – or the still lock screen – does not wake.
pub(super) fn still(shell: &Shell, what: &str, watched: &[Watched]) -> Result<()> {
    // Still, nothing of it wakes (ADR 0027 §6: events, no polling): for
    // IDLE_SECONDS the programs watched switch to no other task, not one of
    // their threads – measured off the minute, when the menu bar's clock
    // and the lock screen's tick (measured again if one began meanwhile:
    // the run0 below lengthens the window by its password, and once, 27.10.,
    // it ended past the minute; again if ntp-daemon set the clock, which
    // rightly wakes the shell's clock, CANCEL_ON_SET: 867 ms on 31.10.; the
    // journal is marked before the first count, or a clock set between the
    // two is missed: 20.12.; the minute is looked at after the last count, or
    // one that begins between the two is: 23.12.), once the terminal's first frames are done –
    // and with no test program left, whose window going by itself would
    // wake them rightly (a test client did, 25.10.) – nor one still
    // stopping. Woken, each thread that switched is named (`BEIZE-WOKE`)
    // with what the journal says meanwhile (`BEIZE-JOURNAL`).
    // Meanwhile the system goes on: a service with DynamicUser= starts, for
    // which systemd takes /etc/.pwd.lock – while the compositor watched all
    // of /etc for its keyboard layout, that woke it (main thread once, in
    // ~1 of 9 runs 25.–27.10., when ntpd-rs or another such service started).
    // The pings' times and the main threads' wakes are taken before the
    // totals: a ping between would otherwise count in them but not here.
    // One wake of a program is its own, and only one: its watchdog ping
    // every 10 s (ADR 0036 §1.4: a hung desktop or lock screen ends).
    // Systemd notes each ping's time; only if one fell into the window may
    // that program's main thread – and no other thread – have woken once:
    // one voluntary switch. Awake for it, the busy host may preempt it too
    // (involuntary switches, which a thread that sleeps cannot have).
    let left = shell.capture(
        "systemctl --user list-units --state=active,activating,deactivating,reloading --plain \
         --no-legend 'beize-testclient*' 'beize-ui-test*' 'beize-load-test*' \
         | sed 's/^/BEIZE-LEFT /'",
    )?;
    let left: Vec<&String> = left
        .iter()
        .filter(|l| l.starts_with("BEIZE-LEFT "))
        .collect();
    ensure!(
        left.is_empty(),
        "test programs still run before the {what} is watched still: {left:?}"
    );
    // The looks for a newer Beize and newer apps come by themselves, the
    // first 2 to 7 minutes after the start, and the shell rightly wakes to
    // show them: on 27.12. one fell into the window. They stay off for the
    // rest of this machine; one that is under way ends first.
    shell.capture(
        "run0 systemctl stop beize-update-check.timer beize-app-update.timer && \
         while systemctl list-units --state=active,activating,deactivating --plain --no-legend \
         'beize-update-check.service' 'beize-app-update.service' | grep -q .; do sleep 0.2; done",
    )?;
    pause::on_purpose(RUN_ENDED, "the run of frames before this has to end");
    let names = watched.iter().map(|w| w.name).collect::<Vec<_>>().join(" ");
    // Per program with a watchdog: its main thread's voluntary switches and
    // its unit's last ping, before and after.
    let (mut before, mut after) = (String::new(), String::new());
    for (i, w) in watched.iter().enumerate() {
        let Some(unit) = w.watchdog else { continue };
        let n = w.name;
        before.push_str(&format!(
            "m{i}=$(pgrep -u $(id -u) -f \"^/usr/lib/beize/{n}( |\\$)\" | head -n 1); \
             v{i}=$(v $m{i}); w{i}=$(systemctl --user show -P WatchdogTimestampMonotonic {unit}); "
        ));
        after.push_str(&format!(
            "[ \"$(systemctl --user show -P WatchdogTimestampMonotonic {unit})\" != \"$w{i}\" ] \
             && echo BEIZE-PINGED {n}; \
             echo BEIZE-MAIN-VOLUNTARY {n} $(( $(v $m{i}) - v{i} )); "
        ));
    }
    let lines = shell.capture(&format!(
        "c() {{ cat /proc/$1/task/*/status | awk '/ctxt_switches/ {{s += $2}} END {{print s}}'; }}; \
         v() {{ awk '/^voluntary_ctxt_switches/ {{print $2}}' /proc/$1/task/$1/status; }}; \
         for try in 1 2; do \
         while s=$((10#$(date +%S))); [ $s -gt $((58 - {IDLE_SECONDS})) ] || [ $s -lt {AFTER_TICK} ]; \
         do sleep 0.5; done; \
         here=$({JOURNAL_HERE}); minute=$(date +%H%M); \
         {before}\
         : > /tmp/idle-threads; for n in {names}; do \
         p=$(pgrep -u $(id -u) -f \"^/usr/lib/beize/$n( |\\$)\" | head -n 1); \
         [ -n \"$p\" ] || {{ echo \"BEIZE-NOT-RUNNING $n\" >&2; continue; }}; echo \"$n $p $(c $p)\"; \
         for t in /proc/$p/task/*; do echo \"$n ${{t##*/}} $(tr ' ' _ < $t/comm) \
         $(awk '/ctxt_switches/ {{s += $2}} END {{print s}}' $t/status)\" >> /tmp/idle-threads; \
         done; done > /tmp/idle; \
         run0 systemd-run -q -p DynamicUser=yes true; \
         sleep {IDLE_SECONDS}; \
         {{ while read -r n p s; do echo \"BEIZE-IDLE $n $(( $(c $p) - s ))\"; done < /tmp/idle; \
         {after}\
         while read -r n t name s; do \
         now=$(awk '/ctxt_switches/ {{s += $2}} END {{print s}}' /proc/*/task/$t/status 2>/dev/null) \
         || {{ echo \"BEIZE-WOKE $n $name/$t and ended\"; continue; }}; \
         [ \"${{now:-$s}}\" != \"$s\" ] && echo \"BEIZE-WOKE $n $name/$t $(( ${{now:-$s}} - s ))\"; \
         done < /tmp/idle-threads; }} > /tmp/idle-said; \
         [ \"$(date +%H%M)\" = \"$minute\" ] \
         && ! journalctl --after-cursor=\"$here\" -q -o cat | grep -q 'Jumped offset' && break; \
         echo BEIZE-NEW-MINUTE; \
         sleep {settle}; done; cat /tmp/idle-said; \
         journalctl --after-cursor=\"$here\" -o short-monotonic --no-pager -q | sed 's/^/BEIZE-JOURNAL /'; \
         true",
        // Before measuring again, what the new minute drew settles, as
        // before the first.
        settle = RUN_ENDED.as_secs()
    ))?;
    // One that does not run wakes nothing: no proof of a still desktop.
    let missing: Vec<&str> = lines
        .iter()
        .filter_map(|l| l.strip_prefix("BEIZE-NOT-RUNNING "))
        .collect();
    ensure!(
        missing.is_empty(),
        "not running while the still {what} was watched: {missing:?}"
    );
    let woke: Vec<(&str, u64)> = lines
        .iter()
        .filter_map(|l| {
            let (name, switches) = l.strip_prefix("BEIZE-IDLE ")?.split_once(' ')?;
            Some((name, switches.parse().ok()?))
        })
        .collect();
    let pinged = |name: &str| lines.iter().any(|l| l == &format!("BEIZE-PINGED {name}"));
    let main_woke = |name: &str| -> Option<u64> {
        lines
            .iter()
            .find_map(|l| l.strip_prefix(&format!("BEIZE-MAIN-VOLUNTARY {name} ")))
            .and_then(|n| n.parse().ok())
    };
    // The main thread's name is the program's, cut to 15 bytes by the kernel.
    let only_main = |name: &str| {
        let main = format!("{}/", &name[..name.len().min(15)]);
        lines
            .iter()
            .filter_map(|l| l.strip_prefix(&format!("BEIZE-WOKE {name} ")))
            .all(|thread| thread.starts_with(&main))
    };
    let pinging = |name: &str| {
        watched
            .iter()
            .any(|w| w.name == name && w.watchdog.is_some())
    };
    let still = |name: &str, n: u64| {
        n == 0
            || (pinging(name)
                && pinged(name)
                && only_main(name)
                && main_woke(name).is_some_and(|m| m <= 1))
    };
    ensure!(
        woke.len() == watched.len() && woke.iter().all(|&(name, n)| still(name, n)),
        "the still {what} woke: task switches in {IDLE_SECONDS} s {woke:?}; {lines:?}"
    );
    let pings: Vec<&str> = watched
        .iter()
        .map(|w| w.name)
        .filter(|name| pinged(name))
        .collect();
    say!(
        "  ok: the still {what}: {} did not wake in {IDLE_SECONDS} s{}",
        names.replace(' ', ", "),
        if pings.is_empty() {
            String::new()
        } else {
            format!(" but for the watchdog ping of {}, once", pings.join(", "))
        }
    );
    Ok(())
}

/// Signing out stops the desktop.
pub(super) fn signed_out(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    // Signing out, from the Beize menu with its confirmation: beize-login
    // brings the greeter to the front first, then logind ends the session
    // (ADR 0036 §1.4); beize-session stops the desktop and, last of all,
    // takes the environment back. The apps may take longer: a terminal goes
    // with its shell, and graphical-session.target after them (22.12.: 0.7 s
    // after the compositor on a busy host).
    // Before, the desktop is what shows – the greeter's line below is news.
    // lavapipe prepares behind only with /dev/udmabuf, which logind gives
    // the session in front alone (`gpu::preparable`): the first sign-in
    // took the GPU once in front. From here on – signing out to the greeter,
    // signing in again (`screen_goes_off`) – everyone may open it, as a
    // GPU's own render node, and both compositors prepare in full.
    let (status, lines) = shell.attempt(
        "run0 sh -c 'mkdir -p /etc/udev/rules.d && \
         echo KERNEL==\\\"udmabuf\\\", MODE=\\\"0666\\\" \
         > /etc/udev/rules.d/99-beize-smoke-udmabuf.rules && udevadm control --reload && \
         udevadm trigger --settle --name-match=udmabuf' && ls -l /dev/udmabuf",
    )?;
    ensure!(
        status == 0 && lines.iter().any(|l| l.starts_with("crw-rw-rw-")),
        "could not let everyone open /dev/udmabuf: {lines:?}"
    );
    let before = shell.capture("systemctl show -P StatusText beize-login.service")?;
    ensure!(
        before
            .iter()
            .any(|l| l == &format!("{SMOKE_USER}'s desktop shows")),
        "before signing out, beize-login should say the desktop shows: {before:?}"
    );
    // An app that takes its time to end, as one that saves: the compositor is
    // there until it has (`graphical-session.target.d`).
    shell.capture(
        "systemd-run --user --quiet --expand-environment=no --unit=app-beize-slow \
         -p SyslogIdentifier=app-beize-slow \
         -p PartOf=graphical-session.target -p After=graphical-session.target \
         sh -c 'trap \"sleep 1; exit\" TERM; while :; do sleep 0.1; done'",
    )?;
    let lines = sign_out(shell, qmp, screen)?;
    let ends = shell.capture(
        "journalctl --user -b -q -o cat USER_UNIT=app-beize-slow.service \
         USER_UNIT=beize-compositor.service | found -E '^(Stopped .*(slow|trap)|Stopping .*compositor)' \
         | tail -n 2",
    )?;
    ensure!(
        ends.len() == 2 && ends[0].starts_with("Stopped"),
        "the compositor ended before an app had: {ends:?}"
    );
    ensure!(
        lines.iter().filter(|l| *l == "inactive").count() == 4,
        "signing out did not stop the desktop: {lines:?}"
    );
    ensure!(
        !lines
            .iter()
            .any(|l| l.starts_with("WAYLAND_DISPLAY=") || l.starts_with("XDG_SESSION_ID=")),
        "the session's environment stayed with the service manager: {lines:?}"
    );
    let left = terminals(shell)?;
    ensure!(
        left.is_empty(),
        "terminals still run after signing out: {left:?}"
    );
    wait_for_login_status(shell, "the greeter shows")?;
    say!(
        "  ok: signing out brought the greeter back, then stopped the desktop, its shell and \
         terminals and took its environment back"
    );
    // Asked twice (`sign_out`), the desktop still stayed until the greeter
    // was prepared: ended at the second, it would have gone first.
    prepared_first(shell, false)?;
    // From the desktop, not from black (ADR 0036 §1.4).
    let lines = shell.capture(
        "said() { journalctl -b -q -o cat _UID=$(id -u beize-greeter) \
         | grep -oE 'fades in from .*|animation: cover came'; }; \
         for i in $(seq 150); do said | tail -n 1 | grep -q 'cover came' && break; sleep 0.2; \
         [ $i -lt 150 ]; done; said",
    )?;
    ensure!(
        lines.ends_with(&[STANDING.to_owned(), "animation: cover came".to_owned()]),
        "the greeter should have come back from the desktop's last picture: {lines:?}"
    );
    let twice = shell
        .capture("journalctl -b -q -o cat -u beize-login.service | found -c 'logs out already'")?;
    ensure!(
        twice.iter().any(|l| l.parse::<u32>().is_ok_and(|n| n > 0)),
        "asked to log out twice, beize-login should have said it logs out already: {twice:?}"
    );
    say!("  ok: asked twice to log out, beize-login logged out once");
    Ok(())
}

/// What a compositor says that takes over the screen of another session.
const STANDING: &str = "fades in from the picture that stands";

/// Signs out from the Beize menu with its confirmation, and waits until
/// beize-session took the environment back: the desktop's units' states and
/// the environment after.
pub(super) fn sign_out(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<Vec<String>> {
    let (beize, _) = bar_buttons(shell)?;
    // Until the confirmation has the keyboard.
    until_compositor_says(shell, "animation: dialog appeared", || {
        let menu = shell_menu(shell, "BeizeMenu open", || click(qmp, screen, beize, 1))?;
        let log_out = menu.row("Log Out")?;
        until_shell_says(shell, "asking: LogOut", || click(qmp, screen, log_out, 1))
    })?;
    // Asked twice, as by a second click while the greeter prepares (Logik
    // A9): it ends once the greeter shows, not at once. The second comes
    // from the shell's own cgroup, the only one besides the compositor's
    // that may ask; a helper moves there before the first – from a unit of
    // the user's service manager, which the user owns (delegated) – and asks
    // the moment beize-login says the greeter prepares.
    let (status, moved) = shell.attempt(
        "systemd-run --user --quiet --expand-environment=no --unit=beize-test-logout -p SyslogIdentifier=beize-test-logout \
         sh -c 'c=/sys/fs/cgroup$(systemctl --user show -P ControlGroup beize-shell.service); \
         echo $$ > $c/cgroup.procs || exit 1; \
         for i in $(seq 1000); do [ \"$(systemctl show -P StatusText beize-login.service)\" = \
         \"the greeter prepares\" ] && exec varlinkctl call /run/beize-login/session \
         io.beize.Session.Logout {}; sleep 0.01; [ $i -lt 1000 ]; done; exit 2'; \
         sleep 0.5; systemctl --user show -P SubState beize-test-logout.service; \
         journalctl --user -q -o cat -t beize-test-logout.service",
    )?;
    ensure!(
        status == 0 && moved.iter().any(|l| l == "running"),
        "a helper should wait in the shell's cgroup to log out a second time: {moved:?}"
    );
    keys(qmp, &["ret"])?;
    let asked = shell.capture(
        "for i in $(seq 300); do systemctl --user -q is-active beize-test-logout.service \
         || break; sleep 0.05; [ $i -lt 300 ]; done; systemctl --user show -P Result beize-test-logout.service; \
         journalctl --user -q -o cat -t beize-test-logout.service",
    )?;
    ensure!(
        asked.iter().any(|r| r == "success"),
        "the second Logout from the shell's cgroup was not taken: {asked:?}"
    );
    let lines = shell.capture(
        "for i in $(seq 300); do systemctl --user show-environment | grep -q '^XDG_SESSION_ID=' \
         || break; sleep 0.2; [ $i -lt 300 ]; done; \
         u='beize-session.target beize-compositor.service beize-shell.service graphical-session.target'; \
         for i in $(seq 300); do s=$(systemctl --user is-active $u || true); \
         [ \"$(echo \"$s\" | sort -u)\" = inactive ] && break; sleep 0.2; [ $i -lt 300 ]; done; echo \"$s\"; \
         systemctl --user show-environment",
    )?;
    Ok(lines)
}

/// The screen goes off without input (os/beize-compositor, `idle`), in a
/// session of its own with `SCREEN_OFF_AFTER` – the desktop's other
/// checks would see it go off. The owner signs in again at the greeter. Without
/// input the screen fades to black, darker a while in, and a key takes
/// the fade back: the desktop as it was. The test client's window with an
/// idle inhibitor keeps the screen from fading for twice the time; once
/// the client ends, the screen fades, goes off – the kernel says the
/// connector is off (DPMS) – and a key turns it on with the desktop.
/// Nothing warns but Smithay's known warnings.
pub(super) fn screen_goes_off(shell: &Shell, machine: &Machine, qmp: &Path) -> Result<()> {
    let after = SCREEN_OFF_AFTER.as_secs();
    let fade = SCREEN_FADE.as_secs();
    let lines = shell.capture(&format!(
        "systemctl --user set-environment BEIZE_SCREEN_OFF_AFTER={after} \
         BEIZE_SCREEN_FADE={fade}; \
         echo BEIZE-SINCE-$({JOURNAL_HERE})"
    ))?;
    let since = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SINCE-"))
        .with_context(|| format!("no time to look from: {lines:?}"))?
        .to_owned();
    // At the greeter again, as at the first sign-in.
    wait_for_login_status(shell, "the greeter shows")?;
    typing_hides_the_pointer(machine, qmp)?;
    say!("  ok: at the greeter a key hid the pointer, and moving brought it back");
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    let said =
        |line: &str, count: usize, within: Duration| said_since(shell, &since, line, count, within);
    said(
        &format!("the screen goes off after {after} s without input"),
        1,
        SCREEN_TIMEOUT,
    )?;
    said(
        "desktop shown with the shell, [0-9]* ms after the screen",
        1,
        SCREEN_TIMEOUT,
    )?;
    ensure!(
        dpms(shell)? == "On",
        "the screen is not on after signing in"
    );
    // From the greeter's last picture, not from black; the panels land.
    said("animation: desktop arrived", 1, DEADLINE)?;
    // The greeter stood until then and is that picture: gone as the password
    // was right, the bare background stood for half a second (24.12.).
    let lines = shell.capture(&format!(
        "journalctl -q -o cat --after-cursor='{since}' \
         | found -oE 'animation: (cover goes|desktop arrived)|{STANDING}'"
    ))?;
    ensure!(
        lines == [STANDING, "animation: desktop arrived"],
        "the desktop should have come from the greeter's last picture, the greeter not have \
         gone before: {lines:?}"
    );
    // Once the desktop has faded in (its opening): the screen to compare with.
    wait_for_panels(machine)?;
    let desktop = screen(machine, "desktop-before-fade")?;

    // Without input it fades; darker a while in; a key takes it back.
    const FADES: &str = "no input for [0-9]* s: the screen fades to black";
    // The key has to come while it fades: a frame that hangs in lavapipe
    // (3.3 s, 19.12.) can outlast the fade, then the screen went off and the
    // key turned it on. Which of both, the compositor says; tried again then.
    let mut fades = 0;
    let darker = loop {
        fades += 1;
        said(FADES, fades, DEADLINE)?;
        wait_until_screen(machine, "fading", |shown| {
            let darker = centre_mean(&desktop) - centre_mean(shown);
            ensure!(
                darker >= FADE_DARKER,
                "the screen is not darker than the desktop by {FADE_DARKER} but by {darker:.1}"
            );
            Ok(())
        })?;
        let faded = screen(machine, "faded")?;
        keys(qmp, &["shift"])?;
        said(
            "input: the \\(fade to black is taken back\\|screen is on again\\)",
            fades,
            DEADLINE,
        )?;
        let back = "input: the fade to black is taken back";
        if said(back, 0, Duration::ZERO)? == 1 {
            break centre_mean(&desktop) - centre_mean(&faded);
        }
        ensure!(
            fades < FADE_TRIES,
            "a key never came in time to take the fade back, in {fades} tries: each time the \
             screen was off already"
        );
        say!("  the fade was over before the key came: the VM hung; once more");
        // Off, it locked.
        lock_screen_shows(shell, &since, fades)?;
        unlock(shell, qmp, &since, fades)?;
        wait_for_panels(machine)?;
    };
    // The screen went off in each try but the last.
    let offs = fades - 1;
    wait_for_panels(machine)?;
    // The desktop as the fade left it: what the screen shows again later.
    let desktop = screen(machine, "fade-taken-back")?;
    say!(
        "  ok: without input for {after} s the screen faded to black, {darker:.0} darker, \
         and a key took the fade back"
    );

    // A window with an idle inhibitor keeps it from fading, for twice the
    // time; ended, the screen fades and goes off – though another that wants
    // it on is in the dock, where nobody sees it.
    let ((x, y), _) = super::animations::opened_with(shell, "beize-testclient-video", "--inhibit")?;
    let minimize = (
        i32::try_from(x + CLOSE_X + CIRCLE_STEP)?,
        i32::try_from(y.saturating_sub(TITLE_BAR / 2))?,
    );
    let minimized = compositor_mark(shell, "minimized beize-testclient")?;
    click(qmp, screen_size(machine)?, minimize, 1)?;
    minimized.again()?;
    let lines = shell.capture(
        "systemd-run --user --unit=beize-testclient-inhibit -p SyslogIdentifier=beize-testclient-inhibit /run/t/beize-testclient --inhibit; \
         for i in $(seq 300); do journalctl --user -t beize-testclient-inhibit \
         -o cat | grep -q '^configure ' && break; sleep 0.2; [ $i -lt 300 ]; done; \
         journalctl --user -t beize-testclient-inhibit -o cat",
    )?;
    ensure!(
        lines.iter().any(|l| l.starts_with("configure ")),
        "the test client with an idle inhibitor got no window: {lines:?}"
    );
    // One that began before the windows were there counts with the others.
    let fades = said(FADES, 0, Duration::ZERO)?;
    pause::nothing_happens(2 * SCREEN_OFF_AFTER + SCREEN_OFF_SLACK / 5);
    let faded = said(FADES, 0, Duration::ZERO)?;
    ensure!(
        faded == fades,
        "the screen faded with a window that inhibits idling on it ({faded} fades, not {fades})"
    );
    shell.capture("systemctl --user stop beize-testclient-inhibit || true")?;
    said(FADES, fades + 1, DEADLINE)?;
    said("the screen is off", offs + 1, DEADLINE)?;
    let state = dpms(shell)?;
    ensure!(
        state == "Off",
        "the compositor said the screen is off, the kernel says {state}"
    );
    say!(
        "  ok: a window with an idle inhibitor kept the screen on for {} s; once it ended, the \
         screen faded and went off (DPMS Off), though one in the dock had an inhibitor, too",
        2 * after
    );
    shell.capture("systemctl --user stop beize-testclient-video || true")?;

    // Off, the screen is gone for clients: one drawing as Mesa's FIFO does
    // may draw as hidden windows do, not in the screen's pace.
    let lines = shell.capture(&format!(
        "systemd-run --user --wait --unit=beize-testclient-off -p SyslogIdentifier=beize-testclient-off /run/t/beize-testclient \
         --fifo 1000 --seconds {}; journalctl --user -t beize-testclient-off -o cat \
         | found '^drawing: '",
        OFF_DRAWING.as_secs()
    ))?;
    let drawn: usize = lines
        .iter()
        .find_map(|l| l.strip_prefix("drawing: ")?.split_once(' ')?.0.parse().ok())
        .with_context(|| format!("the client said nothing of its drawing: {lines:?}"))?;
    ensure!(
        (1..=OFF_FRAMES_MOST).contains(&drawn),
        "with the screen off a client drew {drawn} frames in {} s, not between 1 and \
         {OFF_FRAMES_MOST}",
        OFF_DRAWING.as_secs()
    );
    ensure!(
        dpms(shell)? == "Off",
        "a client's window turned the screen on"
    );
    say!(
        "  ok: off, a client drew {drawn} frames in {} s, as hidden windows do",
        OFF_DRAWING.as_secs()
    );

    // A key turns it on, locked; the password brings the desktop as it was.
    // It goes off again `SCREEN_OFF_AFTER` later: a frame that hangs in
    // lavapipe (10.8 s, 27.12.) can outlast that, too. Once more then.
    let mut on = offs;
    loop {
        on += 1;
        keys(qmp, &["shift"])?;
        said("input: the screen is on again", on, DEADLINE)?;
        // It locked as it went off.
        said("locked", on, DEADLINE)?;
        lock_screen_shows(shell, &since, on)?;
        unlock(shell, qmp, &since, on)?;
        said("animation: desktop arrived", on + 1, DEADLINE)?;
        let panels = wait_for_panels(machine);
        if said("the screen is off", 0, Duration::ZERO)? == on {
            panels?;
            break;
        }
        ensure!(
            on - offs < FADE_TRIES,
            "the screen went off again before the desktop was looked at, {FADE_TRIES} times"
        );
        say!("  the screen went off again before the desktop was looked at: once more");
    }
    let state = dpms(shell)?;
    ensure!(
        state == "On",
        "after a key the kernel says the screen is {state}"
    );
    let back = screen(machine, "screen-on")?;
    ensure!(
        (centre_mean(&back) - centre_mean(&desktop)).abs() < 1.0,
        "the desktop did not come back as it was; the screens are in the logs as \
         fade-taken-back and screen-on"
    );
    let lines = shell.capture(&format!(
        "journalctl --user -u beize-compositor.service --after-cursor='{since}' -p warning -o cat"
    ))?;
    let unexpected = unexpected_warnings(&lines);
    ensure!(
        unexpected.is_empty(),
        "the compositor warned: {unexpected:?}"
    );
    say!("  ok: a key turned the screen on, locked; the password brought the desktop as it was");
    prepared_first(shell, true)?;
    Ok(())
}

/// The hand-over went "erst vorbereiten, dann umschalten" (ADR 0036 §1.4,
/// Gutachten Architektur 2, Logik A8): signing in, the desktop prepared in
/// the background – its compositor said so before its session became
/// active, which only beize-login's switch makes it –, and the greeter
/// stayed in front, alive, until then; signing out, the greeter prepared
/// before the desktop was paused, which stayed alive until then. Read from
/// beize-login's journal and this session's compositor (its last run).
fn prepared_first(shell: &Shell, signing_in: bool) -> Result<()> {
    let lines = shell.capture(
        "journalctl -b -q -o short-monotonic -u beize-login.service \
         | grep -E 'beize-login: (.*s desktop|the greeter) is prepared|logs out$|s desktop shows$' \
         | sed 's/^/BEIZE-LOGIN /'; \
         journalctl --user -b -q -o short-monotonic -u beize-compositor.service --invocation=0 \
         | grep -E 'session (active|paused)$|not in front: preparing|prepared: beize-login|: mode: \
         |not using input device' \
         | sed 's/^/BEIZE-COMPOSITOR /'",
    )?;
    // "[   45.015148] host ident[pid]: text": the seconds and the text.
    let said = |prefix: &str| -> Vec<(f64, String)> {
        lines
            .iter()
            .filter_map(|l| {
                let rest = l.strip_prefix(prefix)?.strip_prefix('[')?;
                let (time, rest) = rest.split_once(']')?;
                let text = rest.splitn(3, ' ').nth(2)?;
                Some((time.trim().parse().ok()?, text.to_owned()))
            })
            .collect()
    };
    let login = said("BEIZE-LOGIN ");
    let compositor = said("BEIZE-COMPOSITOR ");
    let first = |list: &[(f64, String)], part: &str| {
        list.iter()
            .find(|(_, text)| text.contains(part))
            .map(|(time, _)| *time)
    };
    let last = |list: &[(f64, String)], part: &str| {
        list.iter()
            .rev()
            .find(|(_, text)| text.contains(part))
            .map(|(time, _)| *time)
    };
    if signing_in {
        let preparing = first(&compositor, "not in front: preparing");
        let ready = first(&compositor, "prepared: beize-login");
        let active = first(&compositor, "session active");
        let prepared = last(&login, "desktop is prepared");
        let shows = last(&login, "desktop shows");
        let (Some(preparing), Some(ready), Some(active), Some(prepared), Some(shows)) =
            (preparing, ready, active, prepared, shows)
        else {
            bail!(
                "signing in, the desktop should prepare in the background and beize-login switch \
                 to it then: {lines:?}"
            );
        };
        ensure!(
            preparing <= ready && ready <= active && prepared <= active,
            "signing in, the desktop's session became active before it was prepared (preparing \
             {preparing}, prepared {ready}, told {prepared}, active {active}): {lines:?}"
        );
        // logind gives the input devices to the session in front alone:
        // asked behind, it refuses each, 0.17 s on the owner's PC.
        let refused = first(&compositor, "not using input device");
        ensure!(
            refused.is_none(),
            "signing in, the desktop asked for input devices it cannot have yet: {lines:?}"
        );
        say!(
            "  ok: signing in, the desktop prepared behind the greeter in {:.0} ms, asking for no \
             input device; switched to, it showed {:.0} ms later",
            (ready - preparing) * 1000.0,
            (shows - active) * 1000.0
        );
        // The greeter set the screen's mode; the desktop takes it over, the
        // monitor does not lock on anew (Gutachten Architektur 3, ADR 0036
        // §2). The kernel's own verdict: a commit tested without a modeset.
        // Only the first commit after the switch: later ones may set it
        // rightly (the screen was off).
        let mode = compositor
            .iter()
            .find(|(time, text)| *time >= active && text.contains(": mode: "))
            .map(|(_, text)| text.as_str());
        ensure!(
            mode.is_some_and(|m| m.contains(": mode: taken over")),
            "signing in, the desktop should take over the greeter's mode, not set one: {mode:?}"
        );
        say!(
            "  ok: signing in, the desktop took over the greeter's mode: {}",
            mode.unwrap_or_default()
        );
    } else {
        let out = last(&login, "logs out");
        let prepared = last(&login, "the greeter is prepared");
        let paused = last(&compositor, "session paused");
        let (Some(out), Some(prepared), Some(paused)) = (out, prepared, paused) else {
            bail!(
                "signing out, the greeter should prepare behind the desktop and beize-login \
                 switch to it then: {lines:?}"
            );
        };
        ensure!(
            out <= prepared && prepared <= paused,
            "signing out, the desktop was paused before the greeter was prepared (logs out {out}, \
             greeter prepared {prepared}, paused {paused}): {lines:?}"
        );
        say!(
            "  ok: signing out, the desktop stayed in front, alive, until the greeter was \
             prepared behind it ({:.0} ms)",
            (prepared - out) * 1000.0
        );
    }
    Ok(())
}

/// Waits until the compositor has said `line` (a pattern, as grep's) at
/// least `count` times since `since` (seconds since the epoch), at most
/// `within`; how often it has. `count` 0: only how often.
pub(super) fn said_since(
    shell: &Shell,
    since: &str,
    line: &str,
    count: usize,
    within: Duration,
) -> Result<usize> {
    let deadline = Instant::now() + within;
    loop {
        let lines = shell.capture(&format!(
            "echo BEIZE-COUNT-$(journalctl --user -u beize-compositor.service --after-cursor='{since}' \
             -o cat | grep -cx '{line}')"
        ))?;
        let said: usize = lines
            .iter()
            .find_map(|l| l.strip_prefix("BEIZE-COUNT-"))
            .and_then(|n| n.parse().ok())
            .with_context(|| format!("could not count \"{line}\": {lines:?}"))?;
        if said >= count {
            return Ok(said);
        }
        if Instant::now() >= deadline {
            let last = shell.capture(&format!(
                "journalctl --user -u beize-compositor.service --after-cursor='{since}' \
                 -o short-monotonic | grep -v ': pointer at ' | tail -n 30"
            ))?;
            bail!(
                "the compositor said \"{line}\" {said} times, not {count}, within {} s; last \
                 said:\n{}",
                within.as_secs(),
                last.join("\n")
            );
        }
        pause::look_again(Duration::from_millis(200));
    }
}

/// The VM screen's connector state as the kernel has it: `On` or `Off`.
pub(super) fn dpms(shell: &Shell) -> Result<String> {
    let lines = shell.capture(&format!(
        "echo BEIZE-DPMS-$(cat /sys/class/drm/card*-{VM_SCREEN}/dpms)"
    ))?;
    lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-DPMS-"))
        .map(str::to_owned)
        .with_context(|| format!("no DPMS state: {lines:?}"))
}

/// The screen dumps of a passed run go (3 MB each, some 30 a run); a failed
/// run keeps them beside its logs, with the PNGs it wrote for the owner.
pub(super) fn remove_screens(screens: &Path) -> Result<()> {
    for entry in fs::read_dir(screens)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "ppm") {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

/// Takes a screenshot with Super+Shift+3 of the still screen and compares
/// it with QEMU's screendump before and after (again if the clock's minute
/// changed in between); returns its size.
pub(super) fn screenshot(shell: &Shell, machine: &Machine) -> Result<(usize, usize)> {
    let qmp = machine.qmp();
    park(&qmp, screen_size(machine)?)?;
    pause::until_still(machine)?;
    let dump = |name: &str| -> Result<Image> {
        let file = machine.screens.join(format!("{name}.ppm"));
        screendump(&qmp, &file)?;
        Image::read_ppm(&fs::read(&file)?)
    };
    let wanted = "screenshot [0-9]*x[0-9]*: .*[.]png";
    let mut last: Option<String> = None;
    let mut taken = None;
    for _ in 0..2 {
        let before = dump("screenshot-before")?;
        keys(&qmp, &["meta_l+shift+3"])?;
        // The compositor's newest line, not the one of the last try.
        let deadline = Instant::now() + SCREEN_TIMEOUT;
        let said = loop {
            let said = wait_for_compositor_line(shell, wanted)?;
            if last.as_ref() != Some(&said) {
                break said;
            }
            ensure!(Instant::now() < deadline, "no second screenshot");
            pause::look_again(Duration::from_millis(200));
        };
        let after = dump("screenshot-after")?;
        if before.pixels == after.pixels {
            taken = Some((said, after));
            break;
        }
        last = Some(said);
    }
    let (said, after) = taken.context("the screen changed while each screenshot was taken")?;
    let file = said
        .split_once(": ")
        .map(|(_, f)| f)
        .context("no file in the compositor's line")?;
    let png = crate::vm::serve::receive(|to| {
        let (status, lines) = shell.attempt(&format!("cat '{file}' > {to}"))?;
        ensure!(status == 0, "could not read {file}: {lines:?}");
        Ok(())
    })?;
    let shot = Image::read_png(&png).context("reading the screenshot")?;
    ensure!(
        (shot.width, shot.height) == (after.width, after.height),
        "the screenshot is {}x{}, the screen {}x{}",
        shot.width,
        shot.height,
        after.width,
        after.height
    );
    shot.write_png(&machine.screens.join("screenshot.png"))?;
    compare(
        &after,
        |x, y| shot.pixel(x, y),
        "the screenshot",
        &machine.screens.join("screenshot-difference.ppm"),
    )?;
    Ok((shot.width, shot.height))
}

/// Signing in and out, again and again, at once each time: the password
/// typed as soon as the greeter shows, signing out as soon as the desktop
/// does. Every sign-in reaches its desktop, every sign-out the greeter, and
/// no compositor – the greeter's handing over or the desktop's going – warns:
/// races between the two (a frame committed as the screen goes to the
/// other, 16.12.) show here, not once in a while.
pub(super) fn again_and_again(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    const ROUNDS: usize = 8;
    let lines = shell.capture(&format!("echo BEIZE-SINCE-$({JOURNAL_HERE})"))?;
    let since = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SINCE-"))
        .with_context(|| format!("no time to look from: {lines:?}"))?
        .to_owned();
    let shows = format!("{SMOKE_USER}'s desktop shows");
    for round in 1..=ROUNDS {
        wait_for_login_status(shell, "the greeter shows")?;
        keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
        wait_for_login_status(shell, &shows)
            .with_context(|| format!("round {round}: the sign-in did not reach the desktop"))?;
        let lines =
            sign_out(shell, qmp, screen).with_context(|| format!("round {round}: signing out"))?;
        ensure!(
            lines.iter().filter(|l| *l == "inactive").count() == 4,
            "round {round}: signing out did not stop the desktop: {lines:?}"
        );
    }
    wait_for_login_status(shell, "the greeter shows")?;
    let lines = shell.capture(&format!(
        "journalctl --user -u beize-compositor.service --after-cursor='{since}' -p warning -o cat; \
         journalctl -q -o cat -u beize-login.service --after-cursor='{since}' \
         | grep -E 'ended before|cannot|: [A-Za-z].*: ' | sed 's/^/BEIZE-LOGIN /'"
    ))?;
    let (login, compositor): (Vec<String>, Vec<String>) = lines
        .into_iter()
        .partition(|l| l.starts_with("BEIZE-LOGIN "));
    let unexpected = unexpected_warnings(&compositor);
    ensure!(
        unexpected.is_empty() && login.is_empty(),
        "signing in and out {ROUNDS} times: the compositors warned {unexpected:?}, beize-login \
         said {login:?}"
    );
    say!(
        "  ok: signed in and out {ROUNDS} times at once, each reached its desktop and the greeter, no warning"
    );
    crash_while_the_greeter_prepares(shell, qmp)
}

/// The desktop crashes while the greeter prepares behind it to sign out:
/// the greeter comes, VT 1 is in front. A helper in the shell's cgroup asks
/// to log out and kills the compositor the moment beize-login says the
/// greeter prepares.
fn crash_while_the_greeter_prepares(shell: &Shell, qmp: &Path) -> Result<()> {
    wait_for_login_status(shell, "the greeter shows")?;
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    wait_for_login_status(shell, &format!("{SMOKE_USER}'s desktop shows"))?;
    let lines = shell.capture(&format!(
        "echo BEIZE-SINCE-$({JOURNAL_HERE}); \
         systemd-run --user --quiet --expand-environment=no --unit=beize-test-crash -p SyslogIdentifier=beize-test-crash \
         sh -c 'echo $$ > /sys/fs/cgroup$(systemctl --user show -P ControlGroup \
         beize-shell.service)/cgroup.procs || exit 1; varlinkctl call /run/beize-login/session \
         io.beize.Session.Logout {{}} > /dev/null || exit 2; for i in $(seq 2000); do \
         [ \"$(systemctl show -P StatusText beize-login.service)\" = \"the greeter prepares\" ] \
         && exec systemctl --user kill -s KILL beize-compositor.service; sleep 0.005; [ $i -lt 2000 ]; done; exit 3'"
    ))?;
    let since = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SINCE-"))
        .with_context(|| format!("no time to look from: {lines:?}"))?
        .to_owned();
    wait_for_login_status(shell, "the greeter shows")
        .context("the desktop crashed while the greeter prepared: the greeter never showed")?;
    let lines = shell.capture(&format!(
        "journalctl -q -o cat -u beize-login.service --after-cursor='{since}' \
         | grep -E 'logs out$|session ended|the greeter is prepared|the greeter shows' \
         | sed 's/^/BEIZE-LOGIN /'; sed 's/^/BEIZE-VT /' /sys/class/tty/tty0/active"
    ))?;
    // The greeter may come either way: prepared behind and then switched
    // to, or – the switch at the crash taken – cold in front.
    ensure!(
        lines.iter().any(|l| l.contains("session ended")),
        "the desktop's crash should show in beize-login's journal: {lines:?}"
    );
    ensure!(
        lines.iter().any(|l| l == "BEIZE-VT tty1"),
        "after the crash VT 1 should be in front: {lines:?}"
    );
    say!(
        "  ok: the desktop crashed while the greeter prepared to sign out; the greeter came to \
         the front once prepared"
    );
    restart_while_a_session_stops(shell, qmp)
}

/// beize-login restarts while a logged-out session's unit still stops: it
/// finds the session ending, and its person, signing in again at once,
/// gets the new session only once it has ended – never a second one beside
/// it (Logik A9: the stopping unit was not listed, the sign-in started
/// another session at once). A process in the session's unit that ignores
/// SIGTERM holds the unit stopping until the sign-in is seen to wait: held
/// for a time instead, a slow computer had it ended before (20.12., 10 s).
fn restart_while_a_session_stops(shell: &Shell, qmp: &Path) -> Result<()> {
    const HELD: &str = "/run/beize-test-held";
    const RELEASED: &str = "/run/beize-test-released";
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    wait_for_login_status(shell, &format!("{SMOKE_USER}'s desktop shows"))?;
    let lines = shell.capture(&format!(
        "echo BEIZE-SINCE-$({JOURNAL_HERE}); \
         u=$(systemctl list-units --plain --no-legend --state=active \
         'beize-session-{SMOKE_USER}-*.service' | awk '{{print $1}}'); echo BEIZE-UNIT $u; \
         run0 systemd-run --quiet --expand-environment=no --unit=beize-test-slow \
         -E C=/sys/fs/cgroup$(systemctl show -P ControlGroup $u) \
         sh -c 'echo $$ > $C/cgroup.procs || exit 1; trap \"\" TERM; \
         touch {HELD}; while [ ! -e {RELEASED} ]; do sleep 0.1; done'; \
         for i in $(seq 100); do [ -e {HELD} ] && break; sleep 0.05; [ $i -lt 100 ]; done; \
         systemd-run --user --quiet --expand-environment=no --unit=beize-test-out -p SyslogIdentifier=beize-test-out \
         sh -c 'echo $$ > /sys/fs/cgroup$(systemctl --user show -P ControlGroup \
         beize-shell.service)/cgroup.procs || exit 1; \
         exec varlinkctl call /run/beize-login/session io.beize.Session.Logout {{}}'"
    ))?;
    let since = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SINCE-"))
        .with_context(|| format!("no time to look from: {lines:?}"))?
        .to_owned();
    let unit = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-UNIT "))
        .filter(|u| u.ends_with(".service"))
        .with_context(|| format!("no session unit: {lines:?}"))?
        .to_owned();
    wait_for_login_status(shell, "the greeter shows")?;
    let lines = shell.capture(&format!(
        "for i in $(seq 60); do s=$(systemctl show -P ActiveState {unit}); \
         [ \"$s\" = deactivating ] && break; sleep 0.05; [ $i -lt 60 ]; done; echo BEIZE-STATE $s; \
         run0 sh -c 'pid=$(systemctl show -P MainPID beize-login.service); kill -KILL $pid; \
         for i in $(seq 100); do n=$(systemctl show -P MainPID beize-login.service); \
         [ \"$n\" != 0 ] && [ \"$n\" != \"$pid\" ] && break; sleep 0.05; \
         [ $i -lt 100 ] || echo BEIZE-IN-VAIN; done'"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-STATE deactivating"),
        "logged out, {unit} should still stop when beize-login restarts: {lines:?}"
    );
    wait_for_login_status(shell, "the greeter shows")?;
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    // It waits, or wrongly starts a session at once: either way seen below.
    shell.capture(&format!(
        "for i in $(seq 300); do journalctl -q -o cat -u beize-login.service \
         --after-cursor='{since}' | grep -qE 'signs in once|session starts' && break; \
         sleep 0.2; [ $i -lt 300 ]; done; run0 touch {RELEASED}"
    ))?;
    wait_for_login_status(shell, &format!("{SMOKE_USER}'s desktop shows"))
        .context("signed in again while the session before stopped")?;
    let lines = shell.capture(&format!(
        "journalctl -q -o cat -u beize-login.service --after-cursor='{since}' \
         | grep -E 'session is there|signs in once|session ended|session starts' \
         | sed 's/^/BEIZE-LOGIN /'"
    ))?;
    let at = |part: &str| lines.iter().position(|l| l.contains(part));
    ensure!(
        at(&format!("session is there ({unit}, Ending)")).is_some()
            && at("signs in once the session before has ended").is_some(),
        "restarted while {unit} stopped, beize-login should have found it ending and let the \
         sign-in wait: {lines:?}"
    );
    let (Some(ended), Some(starts)) = (at("session ended"), at("session starts")) else {
        bail!("the old session's end and the new one's start should show: {lines:?}");
    };
    ensure!(
        ended < starts,
        "the new session should start only once the one before has ended: {lines:?}"
    );
    // Out again: the greeter, as the steps after this one expect.
    shell.capture(
        "systemd-run --user --quiet --expand-environment=no --unit=beize-test-out-again -p SyslogIdentifier=beize-test-out-again \
         sh -c 'echo $$ > /sys/fs/cgroup$(systemctl --user show -P ControlGroup \
         beize-shell.service)/cgroup.procs || exit 1; \
         exec varlinkctl call /run/beize-login/session io.beize.Session.Logout {}'",
    )?;
    wait_for_login_status(shell, "the greeter shows")?;
    say!(
        "  ok: beize-login restarted while a logged-out session still stopped; it found it ending, \
         and signing in again waited until it had ended"
    );
    restart_while_a_desktop_starts(shell, qmp)
}

/// beize-login dies while a desktop starts, once it switched to its VT
/// (the desktop prepared, not yet shown; Logik A3): systemd starts it
/// again, it finds the session starting, and the desktop comes to the
/// front, the greeter goes – never VT 1 dead in front, never a status that
/// stays at "starts". Killed before the switch, the compositor's Prepared
/// goes to the new one and switches anyway; this window is the one only
/// `adopt` gets right. A root helper waits for beize-login's word that the
/// desktop is prepared and kills it.
fn restart_while_a_desktop_starts(shell: &Shell, qmp: &Path) -> Result<()> {
    let lines = shell.capture(&format!(
        "echo BEIZE-SINCE-$({JOURNAL_HERE}); \
         run0 systemd-run --quiet --expand-environment=no --unit=beize-test-killer \
         sh -c 'n() {{ journalctl -b -q -o cat -u beize-login.service \
         | grep -c \"desktop is prepared\"; }}; b=$(n); for i in $(seq 2000); do \
         [ $(n) -gt $b ] && exec kill -KILL $(systemctl show -P MainPID beize-login.service); \
         sleep 0.01; [ $i -lt 2000 ]; done; exit 3'; \
         systemctl show -P SubState beize-test-killer.service | sed 's/^/BEIZE-KILLER /'"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-KILLER running"),
        "a helper should wait to kill beize-login: {lines:?}"
    );
    let since = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SINCE-"))
        .with_context(|| format!("no time to look from: {lines:?}"))?
        .to_owned();
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    wait_for_login_status(shell, &format!("{SMOKE_USER}'s desktop shows"))
        .context("beize-login died as the desktop started: the desktop never showed")?;
    let lines = shell.capture(&format!(
        "for i in $(seq 100); do [ $(systemctl is-active beize-greeter.service) = inactive ] \
         && break; sleep 0.05; [ $i -lt 100 ]; done; \
         systemctl show -P Result beize-test-killer.service | sed 's/^/BEIZE-KILLER /'; \
         systemctl is-active beize-greeter.service | sed 's/^/BEIZE-GREETER /'; \
         sed 's/^/BEIZE-VT /' /sys/class/tty/tty0/active; \
         journalctl -q -o cat -u beize-login.service --after-cursor='{since}' \
         | grep -E 'session starts|session is there|desktop shows' | sed 's/^/BEIZE-LOGIN /'"
    ))?;
    let vt = lines
        .iter()
        .find_map(|l| l.split(" starts on VT ").nth(1)?.split(' ').next())
        .with_context(|| format!("the session should have started on a VT: {lines:?}"))?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-KILLER success")
            && lines
                .iter()
                .any(|l| l.contains(&format!("{SMOKE_USER}'s session is there"))
                    && l.ends_with(", Starting)")),
        "beize-login should have died as the desktop started and found it starting: {lines:?}"
    );
    ensure!(
        lines.iter().any(|l| l == &format!("BEIZE-VT tty{vt}"))
            && lines.iter().any(|l| l == "BEIZE-GREETER inactive"),
        "after the restart the desktop on VT {vt} should be in front, the greeter gone: {lines:?}"
    );
    // Out again: the greeter, as the steps after this one expect.
    shell.capture(
        "systemd-run --user --quiet --expand-environment=no --unit=beize-test-out-last -p SyslogIdentifier=beize-test-out-last \
         sh -c 'echo $$ > /sys/fs/cgroup$(systemctl --user show -P ControlGroup \
         beize-shell.service)/cgroup.procs || exit 1; \
         exec varlinkctl call /run/beize-login/session io.beize.Session.Logout {}'",
    )?;
    wait_for_login_status(shell, "the greeter shows")?;
    say!(
        "  ok: beize-login died as the desktop started; back, it found it starting, the desktop \
         came to the front and the greeter went"
    );
    two_accounts(shell, qmp)
}

/// Two people's accounts: the owner adds "guest"; the next greeter lists
/// both, the right arrow chooses the guest, whose password opens the guest's own
/// desktop on a VT of its own; signed out, the greeter comes back and the
/// owner signs in again. The guest stays for the steps after this one: the
/// greeter asks for the first account (the owner) as before.
fn two_accounts(shell: &Shell, qmp: &Path) -> Result<()> {
    const GUEST: &str = "guest";
    let (status, lines) = shell.attempt("beize-account add guest")?;
    ensure!(
        status == 0 && lines.iter().any(|l| l.contains("Account guest created.")),
        "the owner could not add an account (exit status {status}): {lines:?}"
    );
    // A greeter that starts now lists it: signed in and out once.
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    wait_for_login_status(shell, &format!("{SMOKE_USER}'s desktop shows"))?;
    let lines = shell.capture(&format!("echo BEIZE-SINCE-$({JOURNAL_HERE})"))?;
    let since = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SINCE-"))
        .with_context(|| format!("no time to look from: {lines:?}"))?
        .to_owned();
    log_out_from_the_shell(shell, "beize-test-out-owner")?;
    wait_for_login_status(shell, "the greeter shows")?;
    let greeter_said = |shell: &Shell| -> Result<Vec<String>> {
        let lines = shell.capture(&format!(
            "journalctl -q -o cat _UID=$(id -u beize-greeter) --after-cursor='{since}' \
             | grep -E 'greeter: ([0-9]+ accounts|asks for)' | sed 's/^/BEIZE-UI /'"
        ))?;
        Ok(lines)
    };
    let said = greeter_said(shell)?;
    ensure!(
        said.iter().any(|l| l.ends_with("greeter: 2 accounts"))
            && said
                .iter()
                .any(|l| l.ends_with(&format!("greeter: asks for {SMOKE_USER}"))),
        "the greeter should list both accounts and ask for the owner first: {said:?}"
    );
    keys(qmp, &["right"])?;
    let mut said = Vec::new();
    for _ in 0..50 {
        said = greeter_said(shell)?;
        if said
            .iter()
            .any(|l| l.ends_with(&format!("asks for {GUEST}")))
        {
            break;
        }
        pause::look_again(Duration::from_millis(100));
    }
    ensure!(
        said.iter()
            .any(|l| l.ends_with(&format!("asks for {GUEST}"))),
        "the right arrow should have chosen the guest: {said:?}"
    );
    keys(qmp, &german_presses(GUEST_PASSWORD)?)?;
    wait_for_login_status(shell, &format!("{GUEST}'s desktop shows"))
        .context("the guest's password should open the guest's desktop")?;
    let lines = shell.capture(&format!(
        "journalctl -q -o cat -u beize-login.service --after-cursor='{since}' \
         | grep -E 'session starts on VT' | sed 's/^/BEIZE-LOGIN /'; \
         sed 's/^/BEIZE-VT /' /sys/class/tty/tty0/active; \
         loginctl list-sessions --no-legend | awk '$3 == \"{GUEST}\" {{print $1}}' \
         | while read s; do loginctl show-session $s -p Class -p Active -p VTNr \
         | tr '\\n' ' ' | sed 's/^/BEIZE-GUEST /'; echo; done"
    ))?;
    let vt = lines
        .iter()
        .filter(|l| l.contains(&format!("{GUEST}'s session starts on VT ")))
        .find_map(|l| l.split(" starts on VT ").nth(1)?.split(' ').next())
        .with_context(|| format!("the guest's session should have started on a VT: {lines:?}"))?
        .to_owned();
    ensure!(
        lines.iter().any(|l| l == &format!("BEIZE-VT tty{vt}"))
            && lines.iter().any(|l| {
                l.starts_with("BEIZE-GUEST ")
                    && l.contains("Class=user ")
                    && l.contains("Active=yes")
                    && l.contains(&format!("VTNr={vt} "))
            }),
        "the guest's desktop should be in front on VT {vt}, its session active there: {lines:?}"
    );
    // The guest logs out from its own shell: a helper in the guest's
    // service manager (started as root, it runs as the guest) moves into
    // the guest's shell's cgroup, as the owner's helpers do.
    shell.capture(&format!(
        "run0 systemd-run --user -M {GUEST}@ --quiet --expand-environment=no \
         --unit=beize-test-out-guest -p SyslogIdentifier=beize-test-out-guest sh -c 'echo $$ > /sys/fs/cgroup$(systemctl --user show -P \
         ControlGroup beize-shell.service)/cgroup.procs || exit 1; \
         exec varlinkctl call /run/beize-login/session io.beize.Session.Logout {{}}'"
    ))?;
    wait_for_login_status(shell, "the greeter shows")
        .context("the guest logged out: the greeter should come back")?;
    // The owner again, as the first account – and the computer sleeps before
    // the session is there: it hears nothing of that sleep, and must not be
    // open for whoever wakes the computer.
    sleep_while_the_desktop_starts(shell, qmp)
        .context("after the guest, the owner should sign in again, locked")?;
    log_out_from_the_shell(shell, "beize-test-out-owner-again")?;
    wait_for_login_status(shell, "the greeter shows")?;
    say!(
        "  ok: two accounts: the greeter listed both, the right arrow chose the guest, \
         whose desktop came on VT {vt}; signed out, the owner signed in again; asleep before \
         that desktop was there, it came locked"
    );
    Ok(())
}

/// Signs in, and the computer sleeps while the session starts: held up by a
/// drop-in, its compositor starts after waking. `core` plays the sleep up to
/// where the clocks stand still, which the levels before do not.
fn sleep_while_the_desktop_starts(shell: &Shell, qmp: &Path) -> Result<()> {
    const HELD: &str = "/run/systemd/user/beize-compositor.service.d";
    let lines = shell.capture(&format!(
        "run0 sh -c 'echo 2 > /sys/module/suspend/parameters/pm_test_delay \
         && echo core > /sys/power/pm_test && mkdir -p {HELD} \
         && printf \"[Service]\\nExecStartPre=/usr/bin/sleep 3\\n\" > {HELD}/smoke.conf' \
         && systemctl --user daemon-reload && echo BEIZE-SINCE-$({JOURNAL_HERE})"
    ))?;
    let since = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SINCE-"))
        .with_context(|| format!("no time to look from: {lines:?}"))?
        .to_owned();
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    shell.capture(
        "for i in $(seq 150); do s=$(systemctl --user show -P SubState beize-compositor.service); \
         [ \"$s\" = start-pre ] && break; sleep 0.2; [ $i -lt 150 ]; done",
    )?;
    crate::vm::console::power_button(qmp)?;
    wait_for_login_status(shell, &format!("{SMOKE_USER}'s desktop shows"))?;
    let lines = shell.capture(&format!(
        "echo BEIZE-SLEPT $(journalctl -k -q -o cat --after-cursor='{since}' \
         | grep -c 'PM: suspend exit'); \
         journalctl --user -q -o cat -u beize-compositor.service --after-cursor='{since}' \
         | found -xE 'starting|locked|prepared: .*|the computer slept since .*' | sed 's/^/BEIZE-SAID /'; \
         run0 sh -c 'echo none > /sys/power/pm_test && rm -r {HELD}' && systemctl --user daemon-reload"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-SLEPT 1"),
        "the computer should have slept once: {lines:?}"
    );
    let at = |what: &str| {
        lines.iter().position(|l| {
            l.strip_prefix("BEIZE-SAID ")
                .is_some_and(|l| l.starts_with(what))
        })
    };
    ensure!(
        at("locked").is_some_and(|locked| at("prepared").is_some_and(|p| locked < p)),
        "the session should have been locked before it was prepared: {lines:?}"
    );
    Ok(())
}

/// Asks beize-login to log the owner's desktop out, from the owner's
/// shell's cgroup (the only callers besides the compositor it takes), by a
/// helper in the owner's service manager called `unit`.
fn log_out_from_the_shell(shell: &Shell, unit: &str) -> Result<()> {
    shell.capture(&format!(
        "systemd-run --user --quiet --expand-environment=no --unit={unit} -p SyslogIdentifier={unit} \
         sh -c 'echo $$ > /sys/fs/cgroup$(systemctl --user show -P ControlGroup \
         beize-shell.service)/cgroup.procs || exit 1; \
         exec varlinkctl call /run/beize-login/session io.beize.Session.Logout {{}}'"
    ))?;
    Ok(())
}

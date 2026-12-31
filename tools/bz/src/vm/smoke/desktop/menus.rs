//! Menus: the Beize menu, context menus, the confirmation dialog, the app
//! menus in the bar and the system's own.

use super::*;

/// The confirmation's answers to Restart, as the shell says them.
const NO: &str = "asked: Power(Restart), no";
const YES: &str = "asked: Power(Restart), yes";

/// Restart asks first (ADR 0028 §3). Escape says no. A click on a window takes
/// the keyboard, so Return there answers nothing (the review's case: typing
/// must not restart the computer); a click on the dialog gives it back. On
/// Log Out, `still_and_signed_out` says yes with Return.
pub(super) fn confirmation(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
) -> Result<()> {
    let (beize, _) = bar_buttons(shell)?;
    let middle = (
        screen.0 / 2,
        MENU_BAR + (screen.1 - MENU_BAR - DOCK_ZONE) / 2,
    );
    let spot = |image: &Image| image.pixel(middle.0, middle.1);
    let before = spot(&self::screen(machine, "confirm-before")?);
    let brightness = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>() / 3;
    // Until the dialog has its final look, and the keyboard.
    let ask = || -> Result<()> {
        until_compositor_says(shell, "animation: dialog appeared", || {
            let menu = shell_menu(shell, "BeizeMenu open", || click(qmp, screen, beize, 1))?;
            let restart = menu.row("Restart…")?;
            until_shell_says(shell, "asking: Power(Restart)", || {
                click(qmp, screen, restart, 1)
            })?;
            wait_until_screen(machine, "confirm-open", |shown| {
                let p = spot(shown);
                ensure!(
                    brightness(p) > brightness(before) + 8,
                    "no dialog on glass at {middle:?}: {p:?}, {before:?} before"
                );
                Ok(())
            })
        })
    };
    ask()?;
    let asked = self::screen(machine, "confirm")?;
    asked.write_png(&machine.screens.join("confirm.png"))?;
    // Side by side (ADR 0031): Cancel on the left not in the accent colour,
    // the action on the right in it, beside their labels (os/beize-ui's
    // dialog, 148 px high, its buttons 19 to 54 px below the middle).
    let (cancel, action) = (
        asked.pixel(middle.0 - 125, middle.1 + 36),
        asked.pixel(middle.0 + 125, middle.1 + 36),
    );
    ensure!(
        leads(action, 2) && !leads(cancel, 2),
        "the dialog's buttons are not side by side: {cancel:?} left of {action:?}"
    );
    // The first arrow leaves the action: Return then says no, with an outline
    // above Cancel.
    keys(qmp, &["down"])?;
    let outlined = (middle.0 - 73, middle.1 + 19 - 3);
    wait_until_screen(machine, "confirm-picked", |shown| {
        ensure!(
            !same(
                shown.pixel(outlined.0, outlined.1),
                asked.pixel(outlined.0, outlined.1)
            ),
            "no outline around Cancel at {outlined:?} after an arrow"
        );
        Ok(())
    })?;
    until_shell_says(shell, NO, || keys(qmp, &["ret"]))?;

    ask()?;
    let answers =
        || -> Result<(usize, usize)> { Ok((shell_count(shell, YES)?, shell_count(shell, NO)?)) };
    let answered = answers()?;
    // Alt+F4 does not reach the window behind a dialog with the keyboard.
    let open_terminals = terminals(shell)?.len();
    keys(qmp, &["alt+f4"])?;
    pause::nothing_happens(Duration::from_millis(500));
    ensure!(
        terminals(shell)?.len() == open_terminals,
        "Alt+F4 closed the window behind the dialog"
    );
    // In the terminal where the compositor placed it, near its top left, far
    // from the dialog in the middle: Return goes there. A fixed point hit the
    // terminal only as long as the windows before it happened to stack so.
    let ((x, y), _) = last_placed(shell, "beize-terminal")?;
    click(
        qmp,
        screen,
        (i32::try_from(x + 40)?, i32::try_from(y + TITLE_BAR + 40)?),
        1,
    )?;
    // The click's focus comes before the key: the compositor takes input in
    // order.
    keys(qmp, &["ret"])?;
    pause::nothing_happens(Duration::from_millis(500));
    ensure!(
        answers()? == answered,
        "Return with a window active answered the dialog"
    );
    // Above the buttons, on the dialog: the keyboard is its again.
    let on_dialog = (i32::try_from(middle.0)?, i32::try_from(middle.1)? - 40);
    click(qmp, screen, on_dialog, 1)?;
    until_shell_says(shell, NO, || keys(qmp, &["esc"]))?;
    // An app's window ending, the active one, under the open dialog: Return must
    // not go past it to what lies behind (it did).
    until_shell_says(shell, "menu bar: beize-testclient", || {
        shell.capture(
            "systemd-run --user --unit=beize-testclient-under -p SyslogIdentifier=beize-testclient-under /run/t/beize-testclient \
             --frames 100000",
        )
    })?;
    ask()?;
    // The window under the dialog is gone in the compositor before the key.
    until_compositor_says(shell, "destroyed beize-testclient", || {
        shell.capture("systemctl --user stop beize-testclient-under || true")
    })?;
    until_shell_says(shell, NO, || keys(qmp, &["esc"]))?;
    // What keeps the computer from restarting: a dialog says it.
    shell.capture(
        "run0 systemd-run --quiet --unit=beize-test-inhibit systemd-inhibit --what=shutdown \
         --mode=block --who=Test --why=Test sleep infinity; \
         for i in $(seq 100); do systemd-inhibit --list --no-legend | grep -q '^Test ' && break; \
         sleep 0.1; [ $i -lt 100 ]; done",
    )?;
    ask()?;
    until_compositor_says(shell, "animation: dialog appeared", || {
        until_shell_says(shell, "refused: Power(Restart)", || keys(qmp, &["ret"]))
    })?;
    self::screen(machine, "refused")?.write_png(&machine.screens.join("refused.png"))?;
    until_shell_says(shell, "about closed", || keys(qmp, &["ret"]))?;
    shell.capture("run0 systemctl stop beize-test-inhibit")?;
    park(qmp, screen)?;
    say!("  ok: a restart something kept from happening said so in a dialog");
    say!(
        "  ok: Restart asked first; an arrow and Return said no; with a window clicked Return did not answer \
         the dialog, a click on it gave it the keyboard back, and a window ending left it there"
    );
    Ok(())
}

/// The active terminal's menus in the bar (ADR 0028 §3): moving from one open
/// menu to the next opens that, as do the arrows; Select All reaches the app;
/// File's New Window and Close Window work. A shell started anew shows them
/// again: they are kept with the window.
pub(super) fn app_menus(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
) -> Result<()> {
    let menus = |line: String| -> Result<Vec<(i32, i32)>> {
        line.strip_prefix("menu bar menus: ")
            .context("not the bar's menus")?
            .split(' ')
            .map(|p| {
                let (x, y) = p.split_once(',').context("not a place")?;
                Ok((x.parse()?, y.parse()?))
            })
            .collect()
    };
    let places = |least: usize| -> Result<Vec<(i32, i32)>> {
        let lines = shell.capture(
            "journalctl --user -b -u beize-shell.service -o cat | grep '^menu bar menus: ' \
             | tail -n 1",
        )?;
        let found = lines
            .iter()
            .find(|l| l.starts_with("menu bar menus: "))
            .cloned()
            .context("the shell named no menus")?;
        let found = menus(found)?;
        ensure!(
            found.len() >= least,
            "the bar has {} menus: {found:?}",
            found.len()
        );
        Ok(found)
    };
    // The Beize menu, the app's name, File, Edit, Window.
    let bar = places(5)?;
    self::screen(machine, "app-menus-bar")?
        .write_png(&machine.screens.join("app-menus-bar.png"))?;
    let (file, edit) = (bar[2], bar[3]);
    let (edit_open, file_open) = ("AppMenu(1) open", "AppMenu(0) open");
    shell_menu(shell, edit_open, || click(qmp, screen, edit, 1))?;
    self::screen(machine, "app-menu")?.write_png(&machine.screens.join("app-menu.png"))?;
    // Onto File's title: File opens, Edit closes.
    let fades = compositor_count(shell, "animation: menu closes")?;
    shell_menu(shell, file_open, || drag(qmp, screen, edit, file, false))?;
    // The right arrow: Edit again.
    let menu = shell_menu(shell, edit_open, || keys(qmp, &["right"]))?;
    // Along the bar the one popup moved and changed its menu (macOS): none
    // closed, so none faded out (ADR 0032 §5 is for a menu that goes).
    let faded = compositor_count(shell, "animation: menu closes")? - fades;
    ensure!(
        faded == 0,
        "{faded} menus faded out going along the bar: closed and opened, not moved"
    );
    // Select All reaches the app: the moved popup shows Edit at Edit's place.
    let select_all = menu.row("Select All")?;
    until_session_says(shell, "menu: SelectAll", || {
        click(qmp, screen, select_all, 1)
    })?;
    // New Window, then Close Window on that new window, once it is there and
    // active: its menus are the bar's.
    let count = terminals(shell)?.len();
    until_compositor_says(shell, "animation: beize-terminal opened", || {
        let menu = shell_menu(shell, file_open, || click(qmp, screen, file, 1))?;
        click(qmp, screen, menu.row("New Window")?, 1)?;
        wait_for_terminals(shell, count + 1)
    })?;
    let file_now = places(5)?[2];
    let menu = shell_menu(shell, file_open, || click(qmp, screen, file_now, 1))?;
    click(qmp, screen, menu.row("Close Window")?, 1)?;
    wait_for_terminals(shell, count)?;
    park(qmp, screen)?;
    say!(
        "  ok: the terminal's menus showed in the bar; moving and the arrows moved one menu \
         along the bar, none faded; Select All, New Window and Close Window reached the app"
    );

    // A new shell hears them again.
    let said = |lines: Vec<String>| {
        lines
            .into_iter()
            .filter(|l| l.starts_with("menu bar menus: "))
            .count()
    };
    let before = shell.capture(
        "journalctl --user -b -u beize-shell.service -o cat | found '^menu bar menus: '",
    )?;
    let before = said(before);
    let drawn = "ready: menu bar and dock drawn";
    let ready = shell_mark(shell, drawn)?;
    let bar = compositor_mark(shell, "panel shown menu-bar .*")?;
    shell.capture("systemctl --user kill -s KILL beize-shell.service")?;
    let mut now = before;
    let deadline = Instant::now() + DEADLINE;
    while Instant::now() < deadline {
        let lines = shell.capture(
            "journalctl --user -b -u beize-shell.service -o cat | found '^menu bar menus: '",
        )?;
        now = said(lines);
        if now > before && places(5).is_ok() {
            break;
        }
        pause::look_again(Duration::from_millis(200));
    }
    ensure!(
        now > before && places(5).is_ok(),
        "a shell started anew did not show the app's menus"
    );
    say!("  ok: a shell started anew showed the terminal's menus again");
    // Until the new bar's first picture the compositor shows the old
    // panels, which hear no click.
    ready.again()?;
    bar.again()?;
    system_menus(shell, machine, qmp, screen, places(5)?)
}

/// The menus the system adds to every app's (ADR 0028 §3): Window's Move &
/// Resize opens beside its row, by the pointer or the keys, and moves the
/// window; Zoom and Minimize; the app's name has About.
pub(super) fn system_menus(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
    bar: Vec<(i32, i32)>,
) -> Result<()> {
    let (name, window) = (bar[1], bar[4]);
    let open_window = || shell_menu(shell, "WindowMenu open", || click(qmp, screen, window, 1));
    let open_name = || shell_menu(shell, "AppName open", || click(qmp, screen, name, 1));
    // Beside the Window menu's row.
    let open_move = || {
        let row = open_window()?.row("Move & Resize")?;
        shell_menu(shell, "submenu open", || {
            drag(qmp, screen, window, row, false)
        })
    };
    let dark = |at: (usize, usize), name: &str, want: bool| -> Result<()> {
        wait_until_screen(machine, name, |shown| {
            let p = shown.pixel(at.0, at.1);
            let brightness = p.iter().map(|&c| u32::from(c)).sum::<u32>() / 3;
            ensure!(
                (brightness < WINDOW_DARK) == want,
                "{name}: {p:?} at {at:?}, the terminal {} there",
                if want { "should be" } else { "should not be" }
            );
            Ok(())
        })
    };
    let area_h = screen.1 - MENU_BAR - DOCK_ZONE;
    let right_half = (screen.0 * 3 / 4, MENU_BAR + area_h / 2);
    // Low in the left half, beside the prompt: no text of the terminal.
    let low_left = (320, MENU_BAR + area_h - 40);

    // By the keys: Right opens it, Escape closes all.
    let mut presses = vec!["down"; open_window()?.steps_to("Move & Resize")?];
    presses.push("right");
    shell_menu(shell, "submenu open", || keys(qmp, &presses))?;
    until_shell_says(shell, "WindowMenu closed", || keys(qmp, &["esc"]))?;

    // By the pointer: Left, then back.
    let menu = open_move()?;
    self::screen(machine, "window-menu")?.write_png(&machine.screens.join("window-menu.png"))?;
    let left = menu.row("Left")?;
    until_compositor_says(shell, "snapped beize-terminal Left", || {
        click(qmp, screen, left, 1)
    })?;
    park(qmp, screen)?;
    dark(right_half, "window-left", false)?;
    dark(low_left, "window-left-low", true)?;
    let menu = open_move()?;
    click(qmp, screen, menu.row("Return to Previous Size")?, 1)?;
    park(qmp, screen)?;
    dark(low_left, "window-back", false)?;
    let menu = open_window()?;
    click(qmp, screen, menu.row("Zoom")?, 1)?;
    park(qmp, screen)?;
    dark(right_half, "window-zoom", true)?;
    // Minimize; the dock's tile brings it back. The shell knows it minimized
    // (macOS, GNOME).
    let minimize = || -> Result<()> {
        let row = open_window()?.row("Minimize")?;
        until_compositor_says(shell, "minimized beize-terminal", || {
            click(qmp, screen, row, 1)
        })?;
        park(qmp, screen)
    };
    until_shell_says(shell, "dock minimized: beize-terminal", minimize)?;
    dark(right_half, "window-minimized", false)?;
    let terminal = tile(shell, screen, "beize-terminal")?;
    click(qmp, screen, terminal, 1)?;
    park(qmp, screen)?;
    dark(right_half, "window-unminimized", true)?;
    say!(
        "  ok: the Window menu's Move & Resize opened by keys and pointer and moved the window, \
         back again; Zoom, Minimize"
    );

    // The app's name: About, closed with Escape.
    // It has the keyboard, for Escape, once it appeared.
    let about = open_name()?.row("About")?;
    until_compositor_says(shell, "animation: dialog appeared", || {
        until_shell_says(shell, "about", || click(qmp, screen, about, 1))
    })?;
    self::screen(machine, "about")?.write_png(&machine.screens.join("about.png"))?;
    until_shell_says(shell, "about closed", || keys(qmp, &["esc"]))?;
    park(qmp, screen)?;
    say!("  ok: the app's name menu's About showed the dialog, Escape closed it");

    // Hide: the terminal leaves the screen
    // hidden, not minimized (no genie); the dock's tile shows it again,
    // without coming out of the symbol.
    let genies = compositor_count(shell, "animation: beize-terminal minimizes")?;
    let back = compositor_count(shell, "brought back beize-terminal")?;
    let hide = || -> Result<()> {
        let row = open_name()?.row("Hide Terminal")?;
        until_compositor_says(shell, "hid beize-terminal", || click(qmp, screen, row, 1))
    };
    hide()?;
    park(qmp, screen)?;
    dark(right_half, "app-hidden", false)?;
    let terminal = tile(shell, screen, "beize-terminal")?;
    until_compositor_says(shell, "unhid beize-terminal", || {
        click(qmp, screen, terminal, 1)
    })?;
    park(qmp, screen)?;
    dark(right_half, "app-shown", true)?;
    let genies = compositor_count(shell, "animation: beize-terminal minimizes")? - genies;
    let back = compositor_count(shell, "brought back beize-terminal")? - back;
    ensure!(
        genies == 0 && back == 0,
        "hiding went the minimizing way: {genies} genies, {back} brought back"
    );
    say!("  ok: Hide took the terminal off the screen without the genie; the dock showed it again");

    // A second terminal, minimized; then Hide. Alt+Tab onto the minimized
    // one (the second tile: the hidden one comes first) shows the hidden
    // one too – any activation shows a hidden app (macOS).
    let count = terminals(shell)?.len();
    // The new window is there and active: the Window menu is its.
    until_compositor_says(shell, "animation: beize-terminal opened", || {
        keys(qmp, &["ctrl+alt+t"])?;
        wait_for_terminals(shell, count + 1)
    })?;
    minimize()?;
    hide()?;
    until_compositor_says(shell, "unhid beize-terminal", || {
        until_compositor_says(shell, "switcher chose beize-terminal", || {
            hold(qmp, "alt", true)?;
            keys(qmp, &["tab", "tab"])?;
            hold(qmp, "alt", false)
        })
    })?;
    park(qmp, screen)?;
    dark(right_half, "app-shown-by-minimized", true)?;
    // The second terminal, active again, goes.
    keys(qmp, &["alt+f4"])?;
    wait_for_terminals(shell, count)?;
    say!("  ok: Alt+Tab onto a minimized window of a hidden app showed the app too");
    Ok(())
}

/// Context menus (ADR 0028 §3, §4): a right click in the terminal opens a
/// menu on the compositor's glass, over the dark terminal light as a menu is;
/// Escape closes it. A disabled command chooses nothing; with something
/// selected it does. A drag on its title bar closes the menu and moves the
/// window, as beside the shell's. The dock's tile has a menu above it: New
/// Window opens one, and Alt+F4 closes it.
pub(super) fn context_menus(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
) -> Result<()> {
    // Maximized, as the control center's test left it.
    let (x, y, w) = (0, i32::try_from(MENU_BAR)?, i32::try_from(screen.0)?);
    let at = (x + 200, y + i32::try_from(TITLE_BAR)? + 200);
    // In the menu, beside its titles.
    let inside = (at.0 + 180, at.1 + 51);
    let open_context = || menu(shell, || right_click(qmp, screen, at));
    let brightness = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>() / 3;
    let spot = |image: &Image| image.pixel(inside.0 as usize, inside.1 as usize);
    let before = spot(&self::screen(machine, "context-before")?);
    ensure!(
        brightness(before) < WINDOW_DARK,
        "the terminal is not at {inside:?} ({before:?}): the check would prove nothing"
    );
    let menu = open_context()?;
    wait_until_screen(machine, "context-open", |shown| {
        let p = spot(shown);
        ensure!(
            brightness(p) > brightness(before) + 8,
            "no menu on glass over the terminal: {p:?}, {before:?} before"
        );
        Ok(())
    })?;
    self::screen(machine, "context-menu")?.write_png(&machine.screens.join("context-menu.png"))?;
    // Copy with nothing selected: nothing; the menu stays.
    click(qmp, screen, menu.row("Copy")?, 1)?;
    pause::nothing_happens(Duration::from_millis(300));
    ensure!(
        brightness(spot(&self::screen(machine, "context-disabled")?)) > brightness(before) + 8,
        "a disabled command closed the menu"
    );
    keys(qmp, &["esc"])?;
    wait_until_screen(machine, "context-closed", |shown| {
        ensure!(same(spot(shown), before), "Escape left the menu open");
        Ok(())
    })?;
    // Select All, then Copy is enabled.
    let select_all = open_context()?.row("Select All")?;
    until_session_says(shell, "menu: SelectAll", || {
        click(qmp, screen, select_all, 1)
    })?;
    park(qmp, screen)?;
    let copy = open_context()?.row("Copy")?;
    until_session_says(shell, "menu: Copy", || click(qmp, screen, copy, 1))?;
    // With the menu open, a drag on the title bar closes it and moves the
    // window (`press_ends_popup_grab`), off its maximized place; maximized
    // again after.
    let grip = (x + w / 2, y + i32::try_from(TITLE_BAR / 2)?);
    let moved = by(grip, (0, 60));
    // Shown, and holding the pointer: the drag on the title bar ends its
    // grab (`press_ends_popup_grab`) – a drag before it took nothing.
    open_context()?;
    let over_bar = (x + w - 40, grip.1);
    let was = self::screen(machine, "context-bar-before")?
        .pixel(usize::try_from(over_bar.0)?, usize::try_from(over_bar.1)?);
    drag_window(shell, qmp, screen, grip, moved)?;
    park(qmp, screen)?;
    wait_until_screen(machine, "context-dragged", |shown| {
        let p = shown.pixel(usize::try_from(over_bar.0)?, usize::try_from(over_bar.1)?);
        ensure!(
            !same(p, was),
            "the window did not move with the drag that closed its menu: {p:?} where its title bar was"
        );
        Ok(())
    })?;
    keys(qmp, &["meta_l+up"])?;
    say!(
        "  ok: a right click opened the terminal's menu on glass; a disabled command did nothing, \
         Escape closed it, with a selection Copy chose; a drag on the title bar closed it and \
         moved the window"
    );

    // The dock's tile: New Window, then Alt+F4 closes that window. Its menu
    // names the terminal after the shell's folder, from the next prompt on.
    // Off its maximized place, which the dock gives way to.
    keys(qmp, &["meta_l+down"])?;
    let count = terminals(shell)?.len();
    let tile = tile(shell, screen, "beize-terminal")?;
    keys(qmp, &german_presses("cd /usr")?)?;
    // The shell reads the folder as the menu opens (`/proc/<shell>/cwd`):
    // asked until bash has run `cd`, not after a guessed pause.
    let open_tile = || shell_menu(shell, "DockMenu open", || right_click(qmp, screen, tile));
    let deadline = Instant::now() + DEADLINE;
    loop {
        let menu = open_tile()?;
        until_shell_says(shell, "DockMenu closed", || keys(qmp, &["esc"]))?;
        if menu.has("usr") {
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "the terminal in /usr is not named after it in the dock's menu: {:?}",
            menu.names()
        );
        pause::look_again(Duration::from_millis(200));
    }
    // Home again, where the next tests' scripts lie.
    keys(qmp, &german_presses("cd")?)?;
    // Above the dock, on its top edge.
    let menu = open_tile()?;
    self::screen(machine, "dock-menu")?.write_png(&machine.screens.join("dock-menu.png"))?;
    let new_window = menu.row("New Window")?;
    until_shell_says(shell, "DockMenu closed", || {
        click(qmp, screen, new_window, 1)
    })?;
    wait_for_terminals(shell, count + 1)?;
    // Closed as the red button closes it (`xdg_toplevel.close`), the app
    // ends: it still takes its window down first, which animates (ADR 0032
    // §2; an app whose connection just drops goes without).
    until_compositor_says(shell, "animation: beize-terminal closed", || {
        keys(qmp, &["alt+f4"])?;
        wait_for_terminals(shell, count)
    })?;
    park(qmp, screen)?;
    say!(
        "  ok: the dock's tile opened its menu, New Window a window, and Alt+F4 closed it, \
         animated"
    );
    quits(shell, qmp, screen)
}

/// Quit ends the app, also one that goes on without its window: 1Password did,
/// and was still there (owner, 30.12.).
fn quits(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    const APP: &str = "beize-testclient";
    const UNIT: &str = r"app-beize\x2dtestclient@quits.service";
    shell.capture(&format!(
        "systemd-run --user --quiet --collect --unit='{UNIT}' -p SyslogIdentifier=quits \
             sh -c '/run/t/beize-testclient --server-side; exec sleep infinity'"
    ))?;
    let state = || shell.attempt(&format!("systemctl --user is-active '{UNIT}'"));
    wait_for_dock(shell, |apps| {
        apps.iter().any(|a| *a == "beize-testclient running")
    })?;
    let tile = tile(shell, screen, APP)?;
    let menu = shell_menu(shell, "DockMenu open", || right_click(qmp, screen, tile))?;
    ensure!(
        state()?.1 == ["active"],
        "the app to quit does not run: {:?}",
        state()?
    );
    click(qmp, screen, menu.row("Quit")?, 1)?;
    let deadline = Instant::now() + DEADLINE;
    while state()?.1 == ["active"] {
        ensure!(
            Instant::now() < deadline,
            "Quit closed the app's window, and the app still runs"
        );
        pause::look_again(Duration::from_millis(200));
    }
    park(qmp, screen)?;
    say!("  ok: Quit ended an app that goes on without its window");
    Ok(())
}

/// The bar's menus (ADR 0028 §3, §5). The Beize menu opens on its glass –
/// light where the background showed before –, and logind lets the session
/// act; Escape closes it (the keyboard is the menu's), a click elsewhere
/// does too (the pointer is), and with it open a press on the control
/// center's button opens that. Its light/dark tile switches the appearance
/// and back; the compositor keeps the choice. With the menu open, a drag
/// on a window's title bar closes it and moves the window (owner, 28.10.:
/// the press went to the menu's grab, the move was refused). The release of
/// an Escape that closed the menu leaves the control center open. The screens of
/// the open
/// menus are in the logs for the owner (`beize-menu.png`,
/// `control-center-*.png`).
pub(super) fn menus(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
) -> Result<()> {
    let (beize, centre) = bar_buttons(shell)?;
    // Inside the menu, below its first row's text.
    let inside = (usize::try_from(beize.0)? + 40, MENU_BAR + 10);
    let before = self::screen(machine, "menu-before")?.pixel(inside.0, inside.1);
    let brightness = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>() / 3;
    ensure!(
        brightness(before) < MENU_LIGHT,
        "the background at {},{} is {before:?}, as light as a menu: the check would prove nothing",
        inside.0,
        inside.1
    );
    let open_beize = || shell_menu(shell, "BeizeMenu open", || click(qmp, screen, beize, 1));
    open_beize()?;
    let may = wait_for_shell_line(shell, |l| l.starts_with("Beize menu may: "))?;
    let allowed = may.contains("restart yes") && may.contains("shut down yes");
    // polkit takes the user's display session for the shell, which runs
    // outside any session (sd_uid_get_display). The serial console signed
    // in first; the desktop's session is a Wayland session from the start
    // (ADR 0036), on a VT of its own, so logind elects it and polkit sees
    // the active local session and lets it act.
    let said = shell.capture(
        "d=$(loginctl show-user $(id -u) -p Display --value); loginctl show-session $d \
         -p TTY -p Seat | paste -sd ' ' | sed 's/^/BEIZE-SAID /'",
    )?;
    let display = said
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SAID "))
        .unwrap_or_default()
        .trim()
        .to_owned();
    let fields: Vec<&str> = display.split_whitespace().collect();
    ensure!(
        allowed
            && fields
                .iter()
                .any(|f| f.starts_with("TTY=tty") && *f != "TTY=tty1")
            && fields.contains(&"Seat=seat0"),
        "logind does not let the session act: {may} (display session: {display})"
    );
    wait_until_screen(machine, "beize-menu", |shown| {
        let p = shown.pixel(inside.0, inside.1);
        ensure!(
            brightness(p) >= MENU_LIGHT,
            "the menu at {},{} shows {p:?}, not its light glass",
            inside.0,
            inside.1
        );
        Ok(())
    })?;
    self::screen(machine, "beize-menu")?.write_png(&machine.screens.join("beize-menu.png"))?;
    until_shell_says(shell, "BeizeMenu closed", || keys(qmp, &["esc"]))?;
    // Elsewhere: the screen's middle (the terminal), far from the shell.
    let elsewhere = (i32::try_from(screen.0 / 2)?, i32::try_from(screen.1 / 2)?);
    open_beize()?;
    until_shell_says(shell, "BeizeMenu closed", || {
        click(qmp, screen, elsewhere, 1)
    })?;
    say!(
        "  ok: the Beize menu opened on its glass, logind answered ({}), and Escape or a click \
         elsewhere closed it",
        may.trim_start_matches("Beize menu may: ")
    );

    open_beize()?;
    until_compositor_says(shell, "animation: control center appeared", || {
        until_shell_says(shell, "ControlCenter open", || {
            until_shell_says(shell, "BeizeMenu closed", || click(qmp, screen, centre, 1))
        })
    })?;
    let tile = control(shell, screen, "appearance")?;
    self::screen(machine, "control-center")?
        .write_png(&machine.screens.join("control-center-light.png"))?;
    let light = left_mean(&self::screen(machine, "light")?);
    click(qmp, screen, tile, 1)?;
    wait_for_compositor_line(shell, "appearance Dark, chosen")?;
    wait_for_shell_line(shell, |l| l == "appearance Dark")?;
    let kept = keep_says(shell)?;
    ensure!(kept == "dark", "the compositor kept {kept:?}, not dark");
    wait_until_screen(machine, "dark", |shown| {
        let dark = left_mean(shown);
        ensure!(
            dark < light,
            "the background is no darker in dark ({dark:.0}) than in light ({light:.0})"
        );
        Ok(())
    })?;
    pause::on_purpose(
        Duration::from_millis(500),
        "a picture to look at; a long name scrolls, so it is never still",
    );
    self::screen(machine, "control-center")?
        .write_png(&machine.screens.join("control-center-dark.png"))?;
    click(qmp, screen, tile, 1)?;
    wait_for_compositor_line(shell, "appearance Light, chosen")?;
    let kept = keep_says(shell)?;
    ensure!(kept == "light", "the compositor kept {kept:?}, not light");
    until_shell_says(shell, "ControlCenter closed", || keys(qmp, &["esc"]))?;
    say!(
        "  ok: a press on the control center's button closed the Beize menu and opened it; its \
         tile switched to dark and back, and the compositor kept the choice"
    );

    // With the menu open, a press on a window's title bar closes the menu
    // and drags the window at once (owner, 28.10.): the press is not the
    // menu's grab's but the window's, which asks to move with it.
    let lines = shell.capture(PLACED)?;
    let ((x, y), (w, _)) = lines
        .iter()
        .rev()
        .find_map(|l| placement(l, "beize-terminal"))
        .ok_or_else(|| anyhow::anyhow!("no terminal's window was placed"))?;
    let (x, y, w) = (i32::try_from(x)?, i32::try_from(y)?, i32::try_from(w)?);
    let grip = (x + w / 2, y + i32::try_from(TITLE_BAR / 2)?);
    // In the title bar's right end before, the desktop once moved off; left
    // of the window before, in its title bar once moved.
    let left_behind = (x + w - 40, grip.1);
    let arrived = (x - 40, grip.1 + MENU_DRAG_BY.1);
    let dark = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>() / 3 < WINDOW_DARK;
    let at = |image: &Image, (px, py): (i32, i32)| -> Result<[u8; 3]> {
        Ok(image.pixel(usize::try_from(px)?, usize::try_from(py)?))
    };
    let before = self::screen(machine, "drag-before")?;
    ensure!(
        dark(at(&before, left_behind)?) && !dark(at(&before, arrived)?),
        "the terminal's title bar is not where it was placed ({}x{} at {x},{y}): the check \
         would prove nothing",
        w,
        TITLE_BAR
    );
    open_beize()?;
    until_shell_says(shell, "BeizeMenu closed", || {
        drag_window(shell, qmp, screen, grip, by(grip, MENU_DRAG_BY))?;
        park(qmp, screen)
    })?;
    wait_until_screen(machine, "dragged-from-menu", |shown| {
        let (gone, there) = (at(shown, left_behind)?, at(shown, arrived)?);
        ensure!(
            !dark(gone) && dark(there),
            "the terminal did not move with the drag that closed the menu: {gone:?} where its \
             title bar was, {there:?} where it should be"
        );
        Ok(())
    })?;
    say!(
        "  ok: with the Beize menu open, a drag on a window's title bar closed it and moved the window"
    );
    // Not so the control center and the notifications: a press beside them
    // closes them and does nothing below (owner, 30.12.: it paused a video).
    let grip = by(grip, MENU_DRAG_BY);
    let clock = super::notes::clock(shell)?;
    for (which, opens) in [("ControlCenter", centre), ("Notifications", clock)] {
        until_shell_says(shell, &format!("{which} open"), || {
            click(qmp, screen, opens, 1)
        })?;
        let before = compositor_count(shell, "drag: .*")?;
        until_shell_says(shell, &format!("{which} closed"), || {
            button(qmp, screen, grip, true)?;
            drag(qmp, screen, grip, by(grip, (40, 40)), false)?;
            button(qmp, screen, by(grip, (40, 40)), false)
        })?;
        pause::nothing_happens(Duration::from_millis(500));
        let after = compositor_count(shell, "drag: .*")?;
        ensure!(
            before == after,
            "a press beside the {which} moved the window below it: {before} drags, then {after}"
        );
    }
    park(qmp, screen)?;
    say!("  ok: a press beside the control center or the notifications only closed them");

    // Escape closes the menu, the control center opens while it is still
    // held: its release goes to the control center, which stays (owner,
    // 29.10.: it closed on the release).
    open_beize()?;
    until_shell_says(shell, "BeizeMenu closed", || hold(qmp, "esc", true))?;
    until_shell_says(shell, "ControlCenter open", || {
        click(qmp, screen, centre, 1)
    })?;
    let closed = shell_count(shell, "ControlCenter closed")?;
    hold(qmp, "esc", false)?;
    pause::nothing_happens(Duration::from_secs(1));
    ensure!(
        shell_count(shell, "ControlCenter closed")? == closed,
        "the control center closed when the Escape that closed the Beize menu was let go"
    );
    until_shell_says(shell, "ControlCenter closed", || keys(qmp, &["esc"]))?;
    say!(
        "  ok: the control center, opened while the Escape that closed the Beize menu was held, \
         stayed when it was let go"
    );
    closing_blurs_once(shell)?;
    control_center_glass(shell, machine, qmp, screen)
}

/// Closing, the control center keeps the blur it had: over a still
/// background nothing behind it changes. Dropped with its surface, its glass
/// was blurred anew in each of the 46 frames (owner's PC, 23.12.).
fn closing_blurs_once(shell: &Shell) -> Result<()> {
    const CLOSES: &str = "animation: control center closes";
    let since = format!(
        "journalctl --user -b -u beize-compositor.service -o cat | tac | sed '/^{CLOSES}$/q' | tac"
    );
    let lines = shell.capture(&format!(
        "for i in $(seq 100); do {since} | grep -q '^pacing: ' && break; sleep 0.2; \
         [ $i -lt 100 ]; done; {since} | grep '^pacing: ' | head -n 1"
    ))?;
    let pacing = lines
        .iter()
        .find(|l| l.starts_with("pacing: "))
        .context("the control center's closing was not summed up")?;
    let number = |before: &str, after: &str| -> Option<u32> {
        pacing
            .split_once(before)?
            .1
            .split_once(after)?
            .0
            .trim()
            .parse()
            .ok()
    };
    let frames = number("pacing: ", " frames in ").context("no frames in the summary")?;
    let blurred = pacing
        .split_once("; blur median ")
        .and_then(|(_, rest)| {
            rest.split_once(" frames; busy")?
                .0
                .rsplit(' ')
                .next()?
                .parse::<u32>()
                .ok()
        })
        .with_context(|| format!("no blur in the summary: {pacing}"))?;
    ensure!(
        blurred <= 1.max(frames / 3),
        "the control center closed in {frames} frames and blurred its glass in {blurred}: {pacing}"
    );
    say!("  ok: the control center closed in {frames} frames, its glass blurred in {blurred}");
    Ok(())
}

/// How far the drag with the Beize menu open moves the terminal: clear of
/// where its title bar's right end was, over 40 px left of where it began.
pub(super) const MENU_DRAG_BY: (i32, i32) = (-160, 100);
/// A terminal's title bar is darker than this (mean of the channels); the
/// desktop in light is lighter.
pub(super) const WINDOW_DARK: u32 = 90;

/// The mean of the channels at the screen's left edge, 100 pixels a side
/// at half its height: the background, beside the windows in the middle.
pub(super) fn left_mean(screen: &Image) -> f64 {
    let y = screen.height / 2;
    let rows = y.saturating_sub(50)..(y + 50).min(screen.height);
    let n = rows.len().max(1) as f64;
    rows.map(|row| row_mean(screen, row, 8..108.min(screen.width)))
        .sum::<f64>()
        / n
}

/// How light a menu's glass is at least, as the mean of a pixel's channels:
/// its tint (#F2F2F2 at 85 %) over anything.
pub(super) const MENU_LIGHT: u32 = 200;
/// Where the bar's buttons are, as the shell said last: the Beize menu's
/// and the control center's (the clock's width moves it).
pub(in crate::vm::smoke) fn bar_buttons(shell: &Shell) -> Result<((i32, i32), (i32, i32))> {
    let line = wait_for_shell_line(shell, |l| l.starts_with("menu bar buttons: "))?;
    let lines = shell.capture(&format!("{SHELL_SAID} | found '^menu bar buttons: '"))?;
    let line = lines
        .iter()
        .rfind(|l| l.starts_with("menu bar buttons: "))
        .unwrap_or(&line);
    let points: Vec<(i32, i32)> = line
        .split("Some((")
        .skip(1)
        .filter_map(|part| {
            let (x, rest) = part.split_once(", ")?;
            let (y, _) = rest.split_once("))")?;
            Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
        })
        .collect();
    match points[..] {
        [beize, centre] => Ok((beize, centre)),
        _ => bail!("the shell said no buttons: {line}"),
    }
}

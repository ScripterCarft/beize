//! Animations (ADR 0032 §7), on a desktop of their own where every spring
//! is `SLOWER` times longer (`BEIZE_ANIMATIONS_SLOWER`, as GNOME's
//! `slow-down-factor`): "while it runs" is then seconds, longer than a stall
//! of the VM's vCPUs, so the checks never depend on the VM's timing. They
//! check what happens and in which order, by the compositor's journal
//! lines, never how fast (ADR 0027). That no animation wakes the compositor
//! once it ended is the desktop's stillness check (`still_and_signed_out`),
//! after many windows opened and closed there: with animations that never
//! end, the compositor switched 239 times in its 3 s (17.11.).

use super::*;

/// How many times longer every spring is: opening in place then takes
/// some 9 s, closing some 7 s.
const SLOWER: u32 = 20;
/// A run of frames summed up without its end: every 30 s (`pacing`).
const PIECE: f64 = 30.0;

pub(in crate::vm::smoke) fn animations(paths: &Paths, installed: &Installed) -> Result<()> {
    let mut machine = installed.machine.copy_as(paths, "smoke-animations")?;
    machine.test_medium = test_medium(paths)?;
    // The sign-in moves the pointer to a place (`console::drag`).
    machine.tablet = true;
    machine.drawing = true;
    ensure!(
        machine.test_medium.is_some(),
        "no test medium: the test client is missing"
    );
    // run0 asks for the owner's password: to unplug the screen before the
    // login and plug it in after, and to mount the test medium.
    let shell = Shell::boot(
        &machine,
        &Answers::owner(),
        &OWNER_CONSOLE_CREDENTIALS,
        false,
    )?;
    let mut journal = JournalOnFailure {
        shell: &shell,
        passed: false,
    };
    let qmp = machine.qmp();
    let (status, lines) = shell.attempt(&format!(
        "systemctl --user set-environment BEIZE_ANIMATIONS_SLOWER={SLOWER}"
    ))?;
    ensure!(status == 0, "could not slow the animations down: {lines:?}");
    sign_in(&shell, &machine, &qmp)?;
    wait_for_compositor_line(&shell, &format!("animations {SLOWER} times slower"))?;
    key_while_opening(&shell, &qmp)?;
    closing(&shell)?;
    let screen = screen_size(&machine)?;
    click_while_minimizing(&shell, &machine, screen)?;
    open_from_dock(&shell, &qmp, screen)?;
    click_while_snapping(&shell, &qmp, screen)?;
    key_while_menu_fades(&shell, &qmp, screen)?;
    key_while_control_center_grows(&shell, &qmp, screen)?;
    list_in_the_control_centers_place(&shell, &qmp, screen)?;
    ring_while_switching(&shell, &machine, &qmp, screen)?;
    list_while_the_desktop_lands(&shell, &machine, &qmp, screen)?;
    timed_while_vblanks_are_late(&shell, &qmp, screen)?;
    journal.passed = true;
    drop(journal);
    drop(shell);
    machine.remove()
}

/// The compositor takes each vblank for 45 % of a refresh earlier than it is,
/// as if its interrupt always came late (`BEIZE_VBLANKS_LATE`; less than half:
/// the client's times lie half a refresh after a vblank): no client's frame shows
/// before its time all the same, for each waits until KMS counted the vblank
/// before. By luck alone, a VM's CPU held up at the right moment, this was
/// found once (27.12.).
fn timed_while_vblanks_are_late(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    shell.capture(
        "systemctl --user unset-environment BEIZE_ANIMATIONS_SLOWER; \
         systemctl --user set-environment BEIZE_VBLANKS_LATE=45",
    )?;
    sign_out(shell, qmp, screen)?;
    wait_for_login_status(shell, "the greeter shows")?;
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    wait_for_login_status(shell, &format!("{SMOKE_USER}'s desktop shows"))?;
    wait_for_compositor_line(shell, "vblanks 45 % of a refresh late, for a test")?;
    let timed = none_before_its_time(shell)?;
    let lines = shell.capture(
        "echo BEIZE-WAITED $(journalctl --user -b -q -o cat -u beize-compositor.service \
         --invocation=0 | grep -c '^a vblank was counted late: content waited')",
    )?;
    let waited: u32 = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-WAITED ")?.parse().ok())
        .with_context(|| format!("no count of waits: {lines:?}"))?;
    ensure!(
        waited > 0,
        "no content waited for a vblank to be counted: the check forced nothing"
    );
    say!(
        "  ok: with every vblank 45 % of a refresh late, content waited {waited} times for one and never came early: {timed}"
    );
    Ok(())
}

/// The dock starts the terminal, which does not run: with the shell's
/// activation token in its transient unit, its window grows out of its
/// symbol (ADR 0032 §4) and has the keyboard.
fn open_from_dock(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    let apps = last_dock(shell)?;
    ensure!(
        apps.iter().any(|a| a == "beize-terminal"),
        "the terminal is not in the dock, or runs: {apps:?}"
    );
    click(qmp, screen, tile(shell, screen, "beize-terminal")?, 1)?;
    park(qmp, screen)?;
    wait_for_compositor_line(shell, "activated beize-terminal")?;
    wait_for_compositor_line(shell, "animation: beize-terminal opens from its symbol")?;
    wait_for_compositor_line(shell, "animation: beize-terminal opened")?;
    ensure!(
        compositor_count(shell, "animation: beize-terminal opens")? == 0,
        "the terminal grew in where it is as well"
    );
    let lines = shell.capture(
        "systemctl --user list-units 'app-beize\\x2dterminal@*' --state=active --plain \
         --no-legend | wc -l",
    )?;
    ensure!(
        lines.iter().any(|l| l.trim() == "1"),
        "the terminal does not run in a unit of its own: {lines:?}"
    );
    say!("  ok: the dock started the terminal in a unit of its own, it grew out of its symbol");
    shell.capture("systemctl --user stop 'app-beize\\x2dterminal@*'")?;
    Ok(())
}

/// A key pressed while a window opens reaches it: the window has the
/// keyboard from its first frame on, the animation is only what is drawn
/// (ADR 0032 §2). Then the animation ends.
fn key_while_opening(shell: &Shell, qmp: &Path) -> Result<()> {
    let lines = shell.capture(
        "systemd-run --user --unit=animations-open -p SyslogIdentifier=animations-open /run/t/beize-testclient; \
         for i in $(seq 300); do journalctl --user -t animations-open -o cat \
         | grep -q '^keyboard focus' && break; sleep 0.2; [ $i -lt 300 ]; done; \
         journalctl --user -t animations-open -o cat | found '^keyboard focus'",
    )?;
    ensure!(
        lines.iter().any(|l| l == "keyboard focus"),
        "the window opening got no keyboard: {lines:?}"
    );
    ensure!(
        compositor_count(shell, "animation: beize-testclient opens")? == 1,
        "the compositor did not say the window opens"
    );
    keys(qmp, &["a"])?;
    let lines = shell.capture(
        "for i in $(seq 300); do journalctl --user -t animations-open -o cat \
         | grep -q '^key 30 pressed' && break; sleep 0.2; [ $i -lt 300 ]; done; \
         journalctl --user -t animations-open -o cat | found '^key '",
    )?;
    let opened = compositor_count(shell, "animation: beize-testclient opened")?;
    ensure!(
        lines.iter().any(|l| l == "key 30 pressed"),
        "a key pressed while the window opened did not reach it: {lines:?}"
    );
    ensure!(
        opened == 0,
        "the window had opened before the key reached it: the check did not run while it opened"
    );
    wait_for_compositor_line(shell, "animation: beize-testclient opened")?;
    say!("  ok: a key pressed while a window opened reached it, then the opening ended");
    shell.capture("systemctl --user stop animations-open || true")?;
    Ok(())
}

/// A window that closes while it opens leaves its picture, which fades from
/// where the opening was and ends; its run of frames ends with it, summed
/// up, not every 30 s.
fn closing(shell: &Shell) -> Result<()> {
    // It ends itself after `CLOSES_AFTER`, as an app closes its window (its toplevel,
    // then its surface): while it still opens, so its picture fades from
    // where its opening was.
    const CLOSES_AFTER: u64 = 3;
    let (status, lines) = shell.attempt(&format!(
        "systemd-run --user --unit=animations-close -p SyslogIdentifier=animations-close /run/t/beize-testclient --seconds {CLOSES_AFTER}"
    ))?;
    ensure!(
        status == 0,
        "could not start the test client (exit status {status}): {lines:?}"
    );
    wait_for_compositor_line(shell, "animation: beize-testclient stopped opening")?;
    wait_for_compositor_line(shell, "animation: beize-testclient closes")?;
    wait_for_compositor_line(shell, "animation: beize-testclient closed")?;
    let pacing = frames_stop_after(shell, "animation: beize-testclient closed")?;
    say!(
        "  ok: a window closed while it opened, its picture faded from there and ended, and \
         the frames stopped: {pacing}"
    );
    Ok(())
}

/// Once the compositor said `line`, the last of an animation, nothing draws:
/// the run of frames ends, summed up, not every 30 s. Returns the summary.
pub(super) fn frames_stop_after(shell: &Shell, line: &str) -> Result<String> {
    let after = format!(
        "journalctl --user -b -u beize-compositor.service -o cat \
         | sed -n '/^{line}$/,$p' | grep '^pacing: ' | head -n 1"
    );
    let lines = shell.capture(&format!(
        "for i in $(seq 300); do [ -n \"$({after})\" ] && break; \
         sleep 0.2; [ $i -lt 300 ]; done; {after}"
    ))?;
    let pacing = lines
        .iter()
        .find(|l| l.starts_with("pacing: "))
        .with_context(|| format!("the frames did not stop after \"{line}\""))?;
    let seconds: f64 = pacing
        .split(" in ")
        .nth(1)
        .and_then(|s| s.split(' ').next())
        .and_then(|s| s.parse().ok())
        .with_context(|| format!("no length in the summary: {pacing}"))?;
    ensure!(
        seconds < PIECE - 1.0,
        "the frames went on after \"{line}\": {pacing}"
    );
    Ok(pacing.clone())
}

/// Starts the test client in the unit `unit`, in the compositor's frame,
/// and waits until its window opened: where its content lies.
fn opened_window(shell: &Shell, unit: &str) -> Result<Window> {
    opened_with(shell, unit, "")
}

/// As `opened_window`, the client with `more` of its options.
pub(super) fn opened_with(shell: &Shell, unit: &str, more: &str) -> Result<Window> {
    let opened = compositor_mark(shell, "animation: beize-testclient opened")?;
    let (status, lines) = shell.attempt(&format!(
        "systemd-run --user --unit={unit} -p SyslogIdentifier={unit} /run/t/beize-testclient --server-side {more}"
    ))?;
    ensure!(
        status == 0,
        "could not start the test client (exit status {status}): {lines:?}"
    );
    opened.again()?;
    last_placed(shell, "beize-testclient")
}

/// A key and a click while a window goes into its symbol in the dock reach the
/// window below: minimized, the window is gone from the screen at once,
/// only its picture moves (ADR 0032 §2). Then it goes into its symbol, and
/// the dock brings it back out of it, its shadow with it, though nothing moves
/// or draws any more.
fn click_while_minimizing(shell: &Shell, machine: &Machine, screen: (usize, usize)) -> Result<()> {
    let qmp = &machine.qmp();
    let below = opened_window(shell, "animations-below")?;
    // It opens a cascade's step down and right of the first: over it.
    let front = opened_window(shell, "animations-front")?;
    let ((bx, by), (bw, bh)) = below;
    let ((fx, fy), (fw, fh)) = front;
    let (left, top) = (bx.max(fx), by.max(fy));
    let (right, bottom) = ((bx + bw).min(fx + fw), (by + bh).min(fy + fh));
    ensure!(
        left + 40 < right && top + 40 < bottom,
        "the two windows do not overlap: {below:?}, {front:?}"
    );
    let over_both = (
        i32::try_from((left + right) / 2)?,
        i32::try_from((top + bottom) / 2)?,
    );
    // The test client's content lies below the compositor's title bar.
    let minimize = (
        i32::try_from(fx + CLOSE_X + CIRCLE_STEP)?,
        i32::try_from(fy.saturating_sub(TITLE_BAR / 2))?,
    );
    click(qmp, screen, minimize, 1)?;
    wait_for_compositor_line(shell, "animation: beize-testclient minimizes")?;
    // The key first: the click gives the window the keyboard by itself.
    keys(qmp, &["a"])?;
    click(qmp, screen, over_both, 1)?;
    let lines = shell.capture(
        "for i in $(seq 300); do journalctl --user -t animations-below -o cat \
         | grep -q '^button 0x110 pressed' && break; sleep 0.2; [ $i -lt 300 ]; done; \
         journalctl --user -t animations-below -o cat | found '^button \\|^key '",
    )?;
    ensure!(
        lines.iter().any(|l| l == "key 30 pressed"),
        "a key while the window went into the dock did not reach the window below: {lines:?}"
    );
    let minimized = compositor_count(shell, "animation: beize-testclient minimized")?;
    ensure!(
        lines.iter().any(|l| l == "button 0x110 pressed"),
        "a click while the window went into the dock did not reach the window below: {lines:?}"
    );
    ensure!(
        minimized == 0,
        "the window was in the dock before the click reached the one below: the check did not \
         run while it went"
    );
    let lines = shell.capture(
        "journalctl --user -t animations-front -o cat | grep '^button \\|^key ' || true",
    )?;
    ensure!(
        !lines
            .iter()
            .any(|l| l == "button 0x110 pressed" || l == "key 30 pressed"),
        "what was typed or clicked while the window went into the dock reached it: {lines:?}"
    );
    wait_for_compositor_line(shell, "animation: beize-testclient minimized")?;
    say!(
        "  ok: a key and a click while a window went into the dock reached the window below, then \
         it was in its symbol"
    );
    // With the other window gone, the dock brings the minimized one back.
    // Stopped, its client is gone at once: its window goes without an
    // animation (ADR 0032 §2); `stop` returns once its process ended.
    let (status, lines) = shell.attempt(
        "systemctl --user stop animations-below; systemctl --user is-active animations-below",
    )?;
    ensure!(
        status != 0 && !lines.iter().any(|l| l == "active"),
        "the window below did not end: {lines:?}"
    );
    // A strip just below the window: the background, then its shadow on it.
    let strip = |image: &Image| row_mean(image, fy + fh + 6, fx + fw / 4..fx + fw / 2);
    let without = strip(&self::screen(machine, "in-the-dock")?);
    click(qmp, screen, tile(shell, screen, "beize-testclient")?, 1)?;
    park(qmp, screen)?;
    wait_for_compositor_line(shell, "animation: beize-testclient comes back")?;
    wait_for_compositor_line(shell, "animation: beize-testclient came back")?;
    wait_until_screen(machine, "came-back", |shown| {
        let with = strip(shown);
        ensure!(
            with < without - 2.0,
            "the window came back without its shadow: {with:.1} below it, {without:.1} before"
        );
        Ok(())
    })?;
    say!("  ok: the dock brought the window back out of its symbol, with its shadow");
    shell.capture("systemctl --user stop animations-front || true")?;
    Ok(())
}

/// A click while a window snaps to the left half, where only its new place
/// is, reaches it: the model has the new place with the commit of its new
/// size, only the frame drawn springs there (ADR 0032 §2, §5). Then the
/// frame rests.
fn click_while_snapping(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    let ((x, y), (_, h)) = opened_window(shell, "animations-snap")?;
    // Inside the left half (10 px from the screen's edge, `SNAP_MARGIN`),
    // left of where the window is.
    let only_new = (30, y + h / 2);
    ensure!(
        only_new.0 + 20 < x,
        "the window reaches the left edge already: at {x},{y}"
    );
    keys(qmp, &["meta_l+left"])?;
    wait_for_compositor_line(shell, "snapped beize-testclient Left")?;
    wait_for_compositor_line(shell, "animation: beize-testclient moves")?;
    click(
        qmp,
        screen,
        (i32::try_from(only_new.0)?, i32::try_from(only_new.1)?),
        1,
    )?;
    let lines = shell.capture(
        "for i in $(seq 300); do journalctl --user -t animations-snap -o cat \
         | grep -q '^button 0x110 pressed' && break; sleep 0.2; [ $i -lt 300 ]; done; \
         journalctl --user -t animations-snap -o cat | found '^button '",
    )?;
    let moved = compositor_count(shell, "animation: beize-testclient moved")?;
    ensure!(
        lines.iter().any(|l| l == "button 0x110 pressed"),
        "a click on its new place while the window snapped did not reach it: {lines:?}"
    );
    ensure!(
        moved == 0,
        "the frame rested before the click reached the window: the check did not run while it \
         moved"
    );
    wait_for_compositor_line(shell, "animation: beize-testclient moved")?;
    say!("  ok: a click on its new place while a window snapped reached it, then its frame rested");
    shell.capture("systemctl --user stop animations-snap || true")?;
    Ok(())
}

/// A key pressed while the Beize menu fades out reaches the window: the
/// menu's popup and its grab are gone at once, only its picture fades
/// (ADR 0032 §2, §5). Then the fading ends.
fn key_while_menu_fades(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    opened_window(shell, "animations-menu")?;
    let (beize, _) = super::menus::bar_buttons(shell)?;
    until_shell_says(shell, "BeizeMenu open", || click(qmp, screen, beize, 1))?;
    keys(qmp, &["esc"])?;
    wait_for_compositor_line(shell, "animation: menu closes")?;
    keys(qmp, &["a"])?;
    let lines = shell.capture(
        "for i in $(seq 300); do journalctl --user -t animations-menu -o cat \
         | grep -q '^key 30 pressed' && break; sleep 0.2; [ $i -lt 300 ]; done; \
         journalctl --user -t animations-menu -o cat | found '^key '",
    )?;
    let closed = compositor_count(shell, "animation: menu closed")?;
    ensure!(
        lines.iter().any(|l| l == "key 30 pressed"),
        "a key pressed while the menu faded did not reach the window: {lines:?}"
    );
    ensure!(
        closed == 0,
        "the menu had faded before the key reached the window: the check did not run while it \
         faded"
    );
    wait_for_compositor_line(shell, "animation: menu closed")?;
    say!("  ok: a key pressed while the Beize menu faded out reached the window, then it ended");
    shell.capture("systemctl --user stop animations-menu || true")?;
    Ok(())
}

/// Escape while the control center grows out of its button closes it: it
/// has the keyboard from its first frame on (ADR 0032 §2); it goes back
/// into its button from where it had grown, and that ends.
fn key_while_control_center_grows(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    let (_, centre) = super::menus::bar_buttons(shell)?;
    until_shell_says(shell, "ControlCenter open", || {
        click(qmp, screen, centre, 1)
    })?;
    wait_for_compositor_line(shell, "animation: control center appears")?;
    close_control_center(shell, qmp)?;
    ensure!(
        compositor_count(shell, "animation: control center appeared")? == 0,
        "the control center had grown before Escape reached it: the check did not run while it \
         grew"
    );
    wait_for_compositor_line(shell, "animation: control center closes")?;
    wait_for_compositor_line(shell, "animation: control center closed")?;
    say!(
        "  ok: Escape while the control center grew out of its button closed it, and it went \
         back into it"
    );
    Ok(())
}

/// From the open control center to the list below the clock: it is gone as the
/// list comes, not fading over it (hardware test 28.12.).
fn list_in_the_control_centers_place(
    shell: &Shell,
    qmp: &Path,
    screen: (usize, usize),
) -> Result<()> {
    const GONE: &str = "animation: control center closed";
    const THERE: &str = "animation: control center appeared";
    let (_, centre) = super::menus::bar_buttons(shell)?;
    let clock = super::notes::clock(shell)?;
    until_compositor_says(shell, THERE, || click(qmp, screen, centre, 1))?;
    let (gone, there) = (
        compositor_count(shell, GONE)?,
        compositor_count(shell, THERE)?,
    );
    until_compositor_says(shell, "animation: control center appears", || {
        click(qmp, screen, clock, 1)
    })?;
    // Slowed down, its fading takes seconds.
    pause::on_purpose(Duration::from_millis(300), "a frame or two");
    let now = (
        compositor_count(shell, GONE)?,
        compositor_count(shell, THERE)?,
    );
    ensure!(
        now.1 == there,
        "the list had come before it was looked at: the check did not run while it came"
    );
    ensure!(
        now.0 == gone + 1,
        "the control center still fades over the list that came in its place"
    );
    say!("  ok: from the control center to the list, the first is gone as the second comes");
    until_shell_says(shell, "Notifications closed", || keys(qmp, &["esc"]))?;
    wait_for_compositor_line(shell, GONE)?;
    Ok(())
}

/// The windows' pictures in Alt+Tab, as it `comes` and once it is `there`: in
/// front the client's fine squares, behind it one with its quadrants. They fade
/// in with it (whole from its first frame on, until 0.5.168), and each of their
/// pixels is the mean of what lies below it: read once, half of them were black
/// or white, whichever they met.
fn pictures_of_the_switcher(
    shell: &Shell,
    screen: (usize, usize),
    comes: &Image,
    there: &Image,
) -> Result<()> {
    let shows = super::windows::pictures(shell, screen, 2)?;
    let (x, y, w, h) = shows[1];
    let (cx, cy) = (x + w / 2, y + h / 2);
    let (dx, dy) = (w / 8, h / 8);
    let quadrants = [
        (cx - dx, cy - dy),
        (cx + dx, cy - dy),
        (cx - dx, cy + dy),
        (cx + dx, cy + dy),
    ];
    let whole = |shown: &Image| {
        let mut all = quadrants.iter().zip(QUADRANTS);
        all.all(|(at, colour)| same(shown.pixel(at.0, at.1), colour))
    };
    ensure!(
        whole(there),
        "Alt+Tab's second tile does not show the client"
    );
    ensure!(
        !whole(comes),
        "a window's picture is whole while Alt+Tab still fades in around it"
    );
    // Its lower left corner is cut as the window's own, some five pixels round
    // at this size: at twelve, until 30.12., this one was gone.
    let (mut left, mut low) = quadrants[2];
    let lower = |x, y| same(there.pixel(x, y), QUADRANTS[2]);
    while left > 0 && lower(left - 1, low) {
        left -= 1;
    }
    while low + 1 < screen.1 && lower(quadrants[2].0, low + 1) {
        low += 1;
    }
    ensure!(
        lower(left + 2, low - 2),
        "a window's picture is rounder than its window: {:?} at its corner {left},{low}",
        there.pixel(left + 2, low - 2)
    );
    // The first one's middle, clear of the title bar and the corners.
    let (x, y, w, h) = shows[0];
    let pixels =
        (y + h / 3..y + 2 * h / 3).flat_map(|y| (x + w / 4..x + 3 * w / 4).map(move |x| (x, y)));
    let pixels: Vec<u8> = pixels.map(|(x, y)| there.pixel(x, y)[1]).collect();
    let mean = pixels.iter().map(|p| f64::from(*p)).sum::<f64>() / pixels.len().max(1) as f64;
    let met = pixels.iter().filter(|p| **p < 48 || **p > 207).count() * 100 / pixels.len().max(1);
    ensure!(
        (100.0..155.0).contains(&mean),
        "Alt+Tab's first tile does not show the squares: {mean:.0} in the mean"
    );
    ensure!(
        met < 10,
        "{met} % of a small picture's pixels are what one read met, not the mean below them"
    );
    say!(
        "  ok: the windows' pictures fade in with Alt+Tab, and show the mean of what they shrink \
         ({met} % black or white)"
    );
    Ok(())
}

/// Unlocked, the bar and the dock land; the list below the clock, opened
/// meanwhile, comes in its place and stays there. Until 0.5.168 it landed with
/// them once it had come: it jumped and crept back in each unlock (the owner
/// on hardware, 30.12.).
fn list_while_the_desktop_lands(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
) -> Result<()> {
    const LANDED: &str = "animation: desktop arrived";
    let clock = super::notes::clock(shell)?;
    let since = shell.capture(JOURNAL_HERE)?.pop().context("no time")?;
    keys(qmp, &["meta_l+l"])?;
    super::lock::lock_screen_shows(shell, &since, 1)?;
    super::lock::unlock(shell, qmp, &since, 1)?;
    let landed = compositor_count(shell, LANDED)?;
    until_compositor_says(shell, "animation: control center appeared", || {
        click(qmp, screen, clock, 1)
    })?;
    let came = heading(&super::image::screen(machine, "list-came")?)?;
    ensure!(
        compositor_count(shell, LANDED)? == landed,
        "the desktop had landed before the list came: the check did not run while it landed"
    );
    wait_for_compositor_line(shell, LANDED)?;
    let rests = heading(&super::image::screen(machine, "list-rests")?)?;
    ensure!(
        came == rests,
        "the list moved after it had come, as the desktop landed: its heading from {came:?} to \
         {rests:?}"
    );
    say!(
        "  ok: the list opened while an unlocked desktop lands comes in its place and stays there"
    );
    until_shell_says(shell, "Notifications closed", || keys(qmp, &["esc"]))?;
    Ok(())
}

/// Where the white of the list's heading begins, its left and its top: below
/// the menu bar, left of the button beside it.
fn heading(screen: &Image) -> Result<(usize, usize)> {
    let (xs, ys) = (screen.width - 420..screen.width - 60, 36..80);
    let white = |x: usize, y: usize| screen.pixel(x, y).iter().all(|c| *c > 245);
    let left = xs.clone().find(|&x| ys.clone().any(|y| white(x, y)));
    let top = ys.clone().find(|&y| xs.clone().any(|x| white(x, y)));
    left.zip(top).context("the list has no heading")
}

/// Alt+Tab's ring springs from tile to tile in the shell, driven by its
/// frame callbacks to its rest (ADR 0032 §4, §5); Alt let go while it
/// moves chooses at once – the compositor keeps the selection, the ring is
/// only drawn (§2). The windows' pictures come with it.
fn ring_while_switching(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
) -> Result<()> {
    opened_window(shell, "animations-ring-a")?;
    opened_with(shell, "animations-ring-b", "--fine")?;
    let tab = || keys(qmp, &["tab"]);
    let there = compositor_mark(shell, "animation: surface appeared")?;
    let before = compositor_count(shell, "animation: surface appeared")?;
    until_compositor_says(shell, "panel shown switcher .*", || {
        hold(qmp, "alt", true)?;
        tab()
    })?;
    let comes = super::image::screen(machine, "switcher-comes")?;
    ensure!(
        compositor_count(shell, "animation: surface appeared")? == before,
        "Alt+Tab was there before it was looked at: the check did not run while it came"
    );
    there.again()?;
    pictures_of_the_switcher(
        shell,
        screen,
        &comes,
        &super::image::screen(machine, "switcher-there")?,
    )?;
    until_shell_says(shell, "switcher: ring rests", || {
        until_shell_says(shell, "switcher: ring moves", tab)
    })?;
    let rests = shell_count(shell, "switcher: ring rests")?;
    until_shell_says(shell, "switcher: ring moves", tab)?;
    until_compositor_says(shell, "switcher chose beize-testclient", || {
        hold(qmp, "alt", false)
    })?;
    ensure!(
        shell_count(shell, "switcher: ring rests")? == rests,
        "the ring rested before Alt let go chose: the check did not run while it moved"
    );
    say!(
        "  ok: Alt+Tab's ring sprang to the next tile and rested there; Alt let go while it \
         moved chose at once"
    );
    shell.capture("systemctl --user stop animations-ring-a animations-ring-b || true")?;
    Ok(())
}

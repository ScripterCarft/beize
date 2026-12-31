//! Windows: snap, fullscreen, Alt+Tab, frames of other apps, viewports,
//! activation and who comes to the front, hidden windows, resizing.

use super::*;

/// A window's picture in Alt+Tab: x, y, width, height.
type Picture = (usize, usize, usize, usize);

/// Where Alt+Tab, open with `count` windows, shows their pictures.
pub(super) fn pictures(
    shell: &Shell,
    screen: (usize, usize),
    count: usize,
) -> Result<Vec<Picture>> {
    let line = wait_for_shell_line(shell, |l| {
        l.starts_with("switcher: ") && l.contains(" their pictures at ")
    })?;
    let shows = pictures_said(&line, screen)?;
    ensure!(
        shows.len() == count,
        "the switcher has not {count} windows: {line:?}"
    );
    Ok(shows)
}

/// "switcher: WxH with N windows, their pictures at [[x, y, w, h], …]"
fn pictures_said(line: &str, screen: (usize, usize)) -> Result<Vec<Picture>> {
    let numbers: Vec<f64> = line
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter_map(|n| n.parse().ok())
        .collect();
    let numbers: Vec<usize> = numbers.into_iter().map(|n| n as usize).collect();
    ensure!(
        numbers.len() > 3 && numbers.len() == 3 + 4 * numbers[2],
        "the switcher said {line:?}"
    );
    let area_h = screen.1 - MENU_BAR - DOCK_ZONE;
    ensure!(
        numbers[0] < screen.0 && numbers[1] < area_h,
        "the switcher has no room on {screen:?}: {line:?}"
    );
    let (left, top) = (
        (screen.0 - numbers[0]) / 2,
        MENU_BAR + (area_h - numbers[1]) / 2,
    );
    let each = numbers[3..].as_chunks::<4>().0.iter();
    Ok(each
        .map(|r| (left + r[0], top + r[1], r[2], r[3]))
        .collect())
}

/// The test client's window fills its picture's place to the edges, whether it
/// has a title bar or not: else there is a hole between it and the ring.
fn filled(shown: &Image, (x, y, w, h): Picture) -> Result<()> {
    for (at, colour) in [
        ((x + 1, y + 3 * h / 4), QUADRANTS[2]),
        ((x + w - 2, y + 3 * h / 4), QUADRANTS[3]),
        ((x + w / 4, y + h - 2), QUADRANTS[2]),
    ] {
        let p = shown.pixel(at.0, at.1);
        ensure!(
            same(p, colour),
            "a window's picture does not fill its place: {p:?} at {at:?}, not {colour:?}"
        );
    }
    Ok(())
}

/// Which of the pictures have the accent around them: on all four sides, six
/// off the edge, in the middle of the ring. On some sides only is a fault.
fn ringed(shown: &Image, shows: &[Picture]) -> Result<Vec<usize>> {
    let mut found = Vec::new();
    for (i, (x, y, w, h)) in shows.iter().enumerate() {
        let around = [
            (x - 6, y + h / 2),
            (x + w + 5, y + h / 2),
            (x + w / 2, y - 6),
            (x + w / 2, y + h + 5),
        ];
        let accent = around
            .iter()
            .filter(|at| same(shown.pixel(at.0, at.1), ACCENT));
        match accent.count() {
            0 => {}
            4 => found.push(i),
            some => bail!("the ring is on {some} sides of picture {i}, {:?}", shows[i]),
        }
    }
    Ok(found)
}

/// Alt+Tab (ADR 0028 §7), with the client's window in front of the two
/// terminals: a tap goes to the window before and back, whatever shows. Held,
/// the switcher shows the client's live picture first, and the accent around the
/// selected one alone; Escape changes nothing; Tab, Tab, Shift+Tab selects, the release of Alt chooses; a
/// click on a tile chooses.
pub(super) fn switcher(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
) -> Result<()> {
    let chose = |app: &str| format!("switcher chose {app}");
    let tap = |app: &str| -> Result<()> {
        until_compositor_says(shell, &chose(app), || keys(qmp, &["alt+tab"]))
    };
    let show = || {
        until_compositor_says(shell, "switcher shown", || {
            hold(qmp, "alt", true)?;
            keys(qmp, &["tab"])
        })
    };
    let let_go = || hold(qmp, "alt", false);
    tap("beize-terminal")?;
    tap("beize-testclient")?;
    say!("  ok: Alt+Tab went to the window used before, and again back");

    // Held: shown, the client's picture in the first tile.
    show()?;
    let shows = pictures(shell, screen, 3)?;
    let picture = shows[0];
    let (cx, cy) = (picture.0 + picture.2 / 2, picture.1 + picture.3 / 2);
    // Two thirds out from the middle of the picture lie the client's four
    // colours; the window's own height keeps them inside however it fits.
    let (dx, dy) = (picture.2 / 8, picture.3 / 8);
    wait_until_screen(machine, "switcher", |shown| {
        for (at, colour) in [
            ((cx - dx, cy - dy), QUADRANTS[0]),
            ((cx + dx, cy - dy), QUADRANTS[1]),
            ((cx - dx, cy + dy), QUADRANTS[2]),
            ((cx + dx, cy + dy), QUADRANTS[3]),
        ] {
            let p = shown.pixel(at.0, at.1);
            ensure!(
                same(p, colour),
                "the switcher's first tile does not show the client: {p:?} at {at:?}, not {colour:?}"
            );
        }
        filled(shown, picture)?;
        let ringed = ringed(shown, &shows)?;
        ensure!(
            ringed == [1],
            "the second is selected, and the ring is around {ringed:?}"
        );
        Ok(())
    })?;
    self::screen(machine, "switcher-open")?.write_png(&machine.screens.join("switcher.png"))?;
    // Escape: nothing chosen, nothing raised.
    let chosen = compositor_count(shell, &chose("beize-terminal"))?;
    until_compositor_says(shell, "switcher hidden", || keys(qmp, &["esc"]))?;
    let_go()?;
    pause::nothing_happens(Duration::from_millis(300));
    ensure!(
        compositor_count(shell, &chose("beize-terminal"))? == chosen,
        "Escape chose a window"
    );
    // A window that opens while it shows joins it; the selection stays: Alt let
    // go chooses the terminal it was on, not the new client.
    show()?;
    until_compositor_says(shell, "switcher gained beize-testclient", || {
        shell.capture(
            "systemd-run --user --unit=beize-switcher-late -p SyslogIdentifier=beize-switcher-late /run/t/beize-testclient",
        )
    })?;
    wait_for_shell_line(shell, |l| {
        l.starts_with("switcher: ") && l.contains(" with 4 windows")
    })?;
    self::screen(machine, "switcher-joined")?
        .write_png(&machine.screens.join("switcher-joined.png"))?;
    until_compositor_says(shell, &chose("beize-terminal"), let_go)?;
    until_compositor_says(shell, "destroyed beize-testclient", || {
        shell.capture("systemctl --user stop beize-switcher-late || true")
    })?;
    tap("beize-testclient")?;
    // Tab, Tab, Shift+Tab: on the second window; Alt let go chooses it.
    until_compositor_says(shell, &chose("beize-terminal"), || {
        hold(qmp, "alt", true)?;
        keys(qmp, &["tab", "tab", "shift+tab"])?;
        let_go()
    })?;
    tap("beize-testclient")?;
    // Tab held goes through by itself, round and round; let go, it stays.
    show()?;
    let stepped = || compositor_count(shell, "switcher selected [0-9]*");
    let before = stepped()?;
    hold(qmp, "tab", true)?;
    // 1 for the press, the others by themselves.
    let deadline = Instant::now() + SCREEN_TIMEOUT;
    while stepped()? - before < 6 {
        ensure!(
            Instant::now() < deadline,
            "Tab held went only {} windows on",
            stepped()? - before
        );
        pause::look_again(Duration::from_millis(200));
    }
    hold(qmp, "tab", false)?;
    // The release is read like any key: a moment, then nothing more comes.
    pause::nothing_happens(Duration::from_millis(400));
    let went = stepped()?;
    pause::nothing_happens(Duration::from_millis(400));
    ensure!(stepped()? == went, "Alt+Tab went on with Tab let go");
    until_compositor_says(shell, "switcher hidden", || keys(qmp, &["esc"]))?;
    let_go()?;
    say!("  ok: Tab held went on by itself, and stayed once let go");
    // A click on the last tile chooses its terminal: once the shell's
    // switcher is on the screen (its first picture), not when the compositor
    // asked for it.
    until_compositor_says(shell, "panel shown switcher .*", show)?;
    let (x, y, w, h) = shows[2];
    let tile = (i32::try_from(x + w / 2)?, i32::try_from(y + h / 2)?);
    until_compositor_says(shell, &chose("beize-terminal"), || {
        click(qmp, screen, tile, 1)
    })?;
    let_go()?;
    park(qmp, screen)?;
    tap("beize-testclient")?;
    say!(
        "  ok: held, the switcher showed the client's live picture first, the accent around the \
         selected one alone; Escape \
         chose nothing, a window opening meanwhile joined it, the release of Alt chose the \
         selected window, a click its tile"
    );
    Ok(())
}

/// The windows there are before `switcher_with_many`, and the most with it.
const BEFORE: usize = 3;
const MANY: usize = 45;

/// Alt+Tab with more windows than anybody has: 8 and 20 show all at once, 45 as
/// many as there is room for, and the rows go along to the last one and back to
/// the first. The ring is around the selected one and no other.
pub(super) fn switcher_with_many(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
) -> Result<()> {
    let newest = || -> Result<Vec<Picture>> {
        let lines = shell.capture(&format!(
            "{SHELL_SAID} | grep '^switcher: .* their pictures at ' | tail -n 1"
        ))?;
        pictures_said(lines.last().context("no switcher")?, screen)
    };
    // The client and the two terminals of the checks before are there.
    let mut there = BEFORE;
    let mut said = Vec::new();
    for count in [8, 20, MANY] {
        let opened = compositor_mark(shell, "window beize-many .*")?;
        // Of different shapes: every third one maximized.
        shell.capture(&format!(
            "for i in $(seq {there} {}); do more=; [ $((i % 3)) = 0 ] && more=--maximized; \
             systemd-run --user -q --unit=beize-many-$i -p SyslogIdentifier=beize-many-$i /run/t/beize-testclient --many --server-side $more; done",
            count - 1
        ))?;
        opened.times(count - there)?;
        there = count;
        until_compositor_says(shell, "switcher shown", || {
            hold(qmp, "alt", true)?;
            keys(qmp, &["tab"])
        })?;
        let mut show = 0;
        for (step, name) in [
            (None, "second"),
            (Some(["shift+tab", "shift+tab"]), "last"),
            (Some(["tab", "tab"]), "second-again"),
        ] {
            if let Some(step) = step {
                keys(qmp, &step)?;
            }
            wait_until_screen(machine, &format!("switcher-{count}-{name}"), |shown| {
                let shows = newest()?;
                ensure!(
                    if count <= 20 {
                        shows.len() == count
                    } else {
                        (20..count).contains(&shows.len())
                    },
                    "of {count} windows Alt+Tab shows {}",
                    shows.len()
                );
                filled(shown, shows[0])?;
                let selected = if name == "last" { shows.len() - 1 } else { 1 };
                let ringed = ringed(shown, &shows)?;
                ensure!(
                    ringed == [selected],
                    "the {name} of {count} is selected, and the ring is around {ringed:?}"
                );
                Ok(())
            })?;
            show = newest()?.len();
            self::screen(machine, "switcher-many")?
                .write_png(&machine.screens.join(format!("switcher-{count}-{name}.png")))?;
        }
        said.push(format!("{show} of {count}"));
        until_compositor_says(shell, "miniatures: .*", || keys(qmp, &["esc"]))?;
        hold(qmp, "alt", false)?;
        // Windows that stand still: each picture is drawn once, and once more
        // for a title bar that changes. With every frame (0.5.169) it was
        // dozens of times, up to 4.6 ms of the GPU each time on hardware.
        let line = shell
            .capture(
                "journalctl --user -b -u beize-compositor -o cat | grep '^miniatures: ' | tail -n 1",
            )?
            .pop()
            .context("no miniatures")?;
        let numbers: Vec<usize> = line.split(' ').filter_map(|w| w.parse().ok()).collect();
        let &[pictures, drawn] = &numbers[..] else {
            bail!("what is this: {line:?}");
        };
        ensure!(
            drawn <= 3 * pictures,
            "Alt+Tab drew the pictures of windows that stood still again and again: {line}"
        );
    }
    let gone = compositor_mark(shell, "destroyed beize-many")?;
    shell.capture("systemctl --user stop 'beize-many-*' || true")?;
    gone.times(MANY - BEFORE)?;
    say!(
        "  ok: Alt+Tab showed {}; its rows went along to the last window and back, the ring \
         around the selected one alone",
        said.join(", ")
    );
    Ok(())
}

/// Stops or continues the test client's process.
fn signal_client(shell: &Shell, signal: &str) -> Result<()> {
    let (status, lines) = shell.attempt(&format!(
        "systemctl --user kill --signal={signal} beize-testclient.service"
    ))?;
    ensure!(status == 0, "could not send the client {signal}: {lines:?}");
    Ok(())
}

/// The client's window at `moved`, `grown`, while its process is stopped, as
/// an app that hangs: the compositor keeps it, and its drag and its resize
/// end where the pointer took them once it goes on.
pub(super) fn hung(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
    moved: (usize, usize),
    grown: (usize, usize),
) -> Result<()> {
    let grip = (
        i32::try_from(moved.0 + grown.0 / 2)?,
        i32::try_from(moved.1 + CLIENT_TITLE / 2)?,
    );
    // Hung for seconds under a fast mouse it is not cut off: what it has not
    // read waits for it (the compositor's buffer per client).
    signal_client(shell, "STOP")?;
    let (from, to) = (point(moved, (50, 200))?, point(moved, (650, 200))?);
    fast_drag(shell, qmp, screen, &[from, to, from, to, from, to, from])?;
    signal_client(shell, "CONT")?;
    pause::nothing_happens(Duration::from_secs(1));
    let lines = shell.capture("systemctl --user is-active beize-testclient.service")?;
    ensure!(
        lines == ["active"],
        "the client that hung under the moving pointer is gone: {lines:?}"
    );
    // A whole drag while it is held: it asks for the move late, and twice.
    // The window lies where the pointer took it, once, and the pointer is
    // on the window where it holds it, without another motion.
    let away = (-60, -40);
    let beside = (moved.0 - 30, moved.1 + 100);
    let before = self::screen(machine, "late-before")?.pixel(beside.0, beside.1);
    signal_client(shell, "STOP")?;
    button(qmp, screen, grip, true)?;
    drag(qmp, screen, grip, by(grip, away), false)?;
    signal_client(shell, "CONT")?;
    wait_until_screen(machine, "late", |shown| {
        let now = shown.pixel(beside.0, beside.1);
        ensure!(
            !same(now, before),
            "the window did not move: {now:?} at {beside:?}"
        );
        Ok(())
    })?;
    button(qmp, screen, by(grip, away), false)?;
    let held = format!("{},{}", grown.0 / 2, CLIENT_TITLE / 2);
    let lines = shell.capture(&format!(
        "p() {{ journalctl --user -b -t beize-testclient -o cat \
         | grep -E '^pointer (enter|at) ' | tail -n 1; }}; \
         for i in $(seq 50); do p | grep -q ' {held}$' && break; sleep 0.2; [ $i -lt 50 ]; done; p"
    ))?;
    ensure!(
        lines.iter().any(|l| l.ends_with(&format!(" {held}"))),
        "after the drag the pointer is not where it holds the window, {held}: {lines:?}"
    );
    park(qmp, screen)?;
    let late = (moved.0 - 60, moved.1 - 40);
    wait_for_pattern(shell, machine, late, grown, "late-moved")?;
    drag_window(shell, qmp, screen, by(grip, away), grip)?;
    park(qmp, screen)?;
    wait_for_pattern(shell, machine, moved, grown, "late-back")?;
    // Resized while it is held, the pointer passes over the window, which
    // stays as it is: it keeps the resize arrow all the way.
    let corner = point((moved.0 + grown.0, moved.1 + grown.1), (2, 2))?;
    let inside = by(corner, (-80, -80));
    signal_client(shell, "STOP")?;
    button(qmp, screen, corner, true)?;
    drag(qmp, screen, corner, inside, false)?;
    let body = arrow_body(machine, qmp, screen, inside, "resize-pointer")?;
    drag(qmp, screen, inside, corner, false)?;
    button(qmp, screen, corner, false)?;
    signal_client(shell, "CONT")?;
    ensure!(
        body < ARROW_SHOWS,
        "resizing, the pointer over the window is the plain arrow (its body differs in \
         {body} of 30 pixels); the screen is in the logs as resize-pointer"
    );
    park(qmp, screen)?;
    wait_for_pattern(shell, machine, moved, grown, "late-resized")?;
    say!(
        "  ok: a client that hung was not cut off; its drag, asked for late and twice, took \
         the window along once, the pointer on it where it held it; resizing kept its arrow"
    );
    Ok(())
}

/// Snap (ADR 0028 §2, §7), on the client's window at `moved`, `grown`:
/// Super+arrows take the halves from anywhere and maximize, and only down goes
/// back to where it was. Held on the screen's edge in
/// a drag a preview shows, inset and with round corners, and the release takes
/// the half, the margin (os/beize-compositor's `SNAP_MARGIN`) all round;
/// dragged off, the window is its size from before under the pointer; into
/// the menu bar's strip it is maximized.
pub(super) fn snap(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
    moved: (usize, usize),
    grown: (usize, usize),
) -> Result<()> {
    let area_h = screen.1 - MENU_BAR - DOCK_ZONE;
    const MARGIN: usize = 10;
    let room = screen.0 - 3 * MARGIN;
    let (top, high) = (MENU_BAR + MARGIN, area_h - 2 * MARGIN);
    let left = ((MARGIN, top), (room / 2, high));
    let right = ((2 * MARGIN + room / 2, top), (room - room / 2, high));
    let whole = ((0, MENU_BAR), (screen.0, screen.1 - MENU_BAR));
    let steps: [(&str, Window, &str); 8] = [
        ("meta_l+left", left, "snap-left"),
        ("meta_l+right", right, "snap-right"),
        ("meta_l+down", (moved, grown), "snap-back"),
        ("meta_l+right", right, "snap-right-again"),
        ("meta_l+up", whole, "snap-maximized"),
        ("meta_l+left", left, "snap-left-maximized"),
        ("meta_l+down", (moved, grown), "snap-down"),
        ("meta_l+down", (moved, grown), "snap-down-again"),
    ];
    for (key, (at, size), name) in steps {
        keys(qmp, &[key])?;
        wait_for_pattern(shell, machine, at, size, name)?;
    }
    say!(
        "  ok: Super+arrows took each half, also from the other, maximized, from maximized \
         took a half, and only Super+Down went back"
    );

    // The drag: over the title strip, to the left edge, and held there.
    let grip = (
        i32::try_from(moved.0 + grown.0 / 2)?,
        i32::try_from(moved.1 + CLIENT_TITLE / 2)?,
    );
    // High in the left half, far above the window and its shadow.
    let inside = (screen.0 / 4, MENU_BAR + 40);
    // The preview's corner, and beside its edge.
    let corner = (MARGIN + 1, top + 1);
    let beside = (MARGIN / 2, inside.1);
    // Just right of the dragged window, level with its green quarter, on the
    // preview: what lies behind the glass, not the window in front of it.
    let window_right = usize::try_from(edge_of_drag(grip, moved, grown)?)?;
    let by_green = (window_right + 14, moved.1 + 60);
    let before = self::screen(machine, "snap-before")?;
    let edge = (0, grip.1);
    // The client is held meanwhile: it asks for the move only after the
    // pointer's last motion, as one does whose press waited behind a slow
    // frame. The window goes where the pointer is all the same.
    signal_client(shell, "STOP")?;
    button(qmp, screen, grip, true)?;
    drag(qmp, screen, grip, edge, false)?;
    signal_client(shell, "CONT")?;
    wait_until_screen(machine, "snap-preview", |shown| {
        let (lit, was) = (
            shown.pixel(inside.0, inside.1),
            before.pixel(inside.0, inside.1),
        );
        ensure!(
            !same(lit, was),
            "no preview at {inside:?} with the pointer on the screen's edge: {lit:?}, {was:?} before"
        );
        let (out, was) = (
            shown.pixel(beside.0, beside.1),
            before.pixel(beside.0, beside.1),
        );
        ensure!(
            same(out, was),
            "the preview reaches the screen's edge: {out:?} at {beside:?}, {was:?} before"
        );
        let by = shown.pixel(by_green.0, by_green.1);
        ensure!(
            by[1] <= by[2],
            "the preview blurred the window in front of it: {by:?} at {by_green:?}"
        );
        let (tip, was) = (
            shown.pixel(corner.0, corner.1),
            before.pixel(corner.0, corner.1),
        );
        ensure!(
            same(tip, was),
            "the preview's corner is not round: {tip:?} at {corner:?}, {was:?} before"
        );
        Ok(())
    })?;
    // Off the edge again it goes, and the release leaves the window floating.
    let off = (120, grip.1);
    drag(qmp, screen, edge, off, false)?;
    wait_until_screen(machine, "snap-preview-gone", |shown| {
        let (now, was) = (
            shown.pixel(inside.0, inside.1),
            before.pixel(inside.0, inside.1),
        );
        ensure!(
            same(now, was),
            "the preview stayed: {now:?}, {was:?} before"
        );
        Ok(())
    })?;
    drag(qmp, screen, off, edge, false)?;
    button(qmp, screen, edge, false)?;
    park(qmp, screen)?;
    wait_for_pattern(shell, machine, left.0, left.1, "snap-dragged")?;
    // Off the half by its title strip: the size from before, under the pointer.
    let grip = (
        i32::try_from(left.0.0 + left.1.0 / 2)?,
        i32::try_from(left.0.1 + CLIENT_TITLE / 2)?,
    );
    // Where all of it stays clear of the dock.
    let middle = (i32::try_from(screen.0 / 2)?, i32::try_from(MENU_BAR + 100)?);
    drag_window(shell, qmp, screen, grip, middle)?;
    park(qmp, screen)?;
    // As far across it as the pointer was across the half (`leave_maximized`).
    let across = f64::from(grip.0 - i32::try_from(left.0.0)?) / left.1.0 as f64;
    let start = (f64::from(grip.0) - across * grown.0 as f64).round() as i32;
    let centred = (
        usize::try_from(start + middle.0 - grip.0)?,
        MENU_BAR + 100 - CLIENT_TITLE / 2,
    );
    wait_for_pattern(shell, machine, centred, grown, "snap-off")?;
    // Into the menu bar's strip: maximized; down, back to where that drag began.
    drag_window(shell, qmp, screen, middle, (middle.0, 4))?;
    park(qmp, screen)?;
    wait_for_pattern(shell, machine, whole.0, whole.1, "snap-top")?;
    keys(qmp, &["meta_l+down"])?;
    wait_for_pattern(shell, machine, centred, grown, "snap-top-back")?;
    // Back to where the test goes on from, by its strip.
    let home = (
        middle.0 + i32::try_from(moved.0)? - i32::try_from(centred.0)?,
        i32::try_from(moved.1 + CLIENT_TITLE / 2)?,
    );
    drag_window(shell, qmp, screen, middle, home)?;
    park(qmp, screen)?;
    wait_for_pattern(shell, machine, moved, grown, "snap-end")?;
    say!(
        "  ok: on the screen's edge in a drag a round preview showed and went with the pointer, \
         the release took the half; dragged off, the window had its size from before; into the \
         menu bar's strip it was maximized"
    );
    Ok(())
}

/// Where the right edge of a window `grown` wide at `moved` lies with the
/// pointer, which held it at `grip`, on the screen's left edge.
pub(super) fn edge_of_drag(
    grip: (i32, i32),
    moved: (usize, usize),
    grown: (usize, usize),
) -> Result<i32> {
    Ok(i32::try_from(moved.0 + grown.0)? - grip.0)
}

/// With the client's window `maximized` nothing of the background is left: the
/// menu bar is of one colour, the dock out of the way. The pointer thrown to
/// the bottom edge brings it, and a click right after, while it still comes, is
/// on it; the pointer away, it goes.
pub(super) fn dock_gives_way(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
    maximized: &Image,
) -> Result<()> {
    /// A title bar's colour, light (`tokens::CHROME_LIGHT`).
    const PLAIN: [u8; 3] = [0xf3; 3];
    let tile = tile(shell, screen, "beize-terminal")?;
    let at = (usize::try_from(tile.0)?, usize::try_from(tile.1)?);
    let pattern = |(x, y): (usize, usize)| expected(x, y - MENU_BAR, screen.0, screen.1 - MENU_BAR);
    // Clear of the bar's text; the last row of the screen too.
    for x in [screen.0 / 3, screen.0 / 2, screen.0 * 3 / 5] {
        let p = maximized.pixel(x, MENU_BAR / 2);
        ensure!(
            same(p, PLAIN),
            "the menu bar over a maximized window is not of one colour: {p:?} at {x}"
        );
    }
    for spot in [at, (at.0, screen.1 - 1), (10, screen.1 - 1)] {
        let p = maximized.pixel(spot.0, spot.1);
        ensure!(
            same(p, pattern(spot)),
            "the maximized window does not reach the screen's bottom: {p:?} at {spot:?}"
        );
    }
    let middle = (i32::try_from(screen.0 / 2)?, i32::try_from(screen.1 / 2)?);
    let edge = (tile.0, i32::try_from(screen.1 - 1)?);
    // Text marked down to the edge means no dock.
    let came = || compositor_count(shell, "panels at an edge: Some(Bottom)");
    let before = came()?;
    button(qmp, screen, middle, true)?;
    drag(qmp, screen, middle, edge, false)?;
    drag(qmp, screen, edge, middle, false)?;
    button(qmp, screen, middle, false)?;
    until_compositor_says(shell, "panels at an edge: Some(Bottom)", || {
        drag(qmp, screen, middle, edge, false)
    })?;
    ensure!(
        came()? == before + 1,
        "a held button at the bottom edge brought the dock"
    );
    menu(shell, || right_click(qmp, screen, tile))?;
    let glass = |shown: &Image| shown.pixel(at.0, screen.1 - DOCK_MARGIN - 3);
    let below = pattern((at.0, screen.1 - DOCK_MARGIN - 3));
    wait_until_screen(machine, "maximized-dock", |shown| {
        ensure!(
            !same(glass(shown), below),
            "the dock did not come at the bottom edge over the maximized window"
        );
        Ok(())
    })?;
    keys(qmp, &["esc"])?;
    drag(qmp, screen, tile, middle, false)?;
    wait_until_screen(machine, "maximized-dock-gone", |shown| {
        ensure!(
            same(glass(shown), below),
            "the dock stayed over the maximized window with the pointer away"
        );
        Ok(())
    })?;
    park(qmp, screen)?;
    say!(
        "  ok: with a window maximized the menu bar is of one colour and the dock out of the way; \
         at the bottom edge it comes and takes a click, not with a button held, and goes with the \
         pointer"
    );
    Ok(())
}

/// Super+F gives the client's window (at `moved`, `grown`) the whole screen,
/// the panels come at its edges, and again, it is back.
pub(super) fn fullscreen(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
    moved: (usize, usize),
    grown: (usize, usize),
) -> Result<()> {
    // Super+F (ADR 0028 §2): the window fills the whole screen, menu bar and
    // dock hidden. The pointer in the middle; at the top edge it shows the
    // menu bar on live glass (its ink dark, as on light glass), which takes
    // on the window's red and green above – base glass would show the
    // background –, at the bottom the dock. Super+F again, and the window
    // is back in its place.
    let middle = (screen.0 / 2, screen.1 / 2);
    let to = |(x, y): (usize, usize)| -> Result<(i32, i32)> {
        Ok((i32::try_from(x)?, i32::try_from(y)?))
    };
    drag(qmp, screen, to(middle)?, to(middle)?, false)?;
    keys(qmp, &["meta_l+f"])?;
    let difference = machine.screens.join("fullscreen-difference.ppm");
    wait_until_screen(machine, "fullscreen", |shown| {
        // The pointer lies over the window there.
        let pointer = |x: usize, y: usize| x.abs_diff(middle.0) < 32 && y.abs_diff(middle.1) < 32;
        compare(
            shown,
            |x, y| {
                if pointer(x, y) {
                    shown.pixel(x, y)
                } else {
                    expected(x, y, screen.0, screen.1)
                }
            },
            "the fullscreen window",
            &difference,
        )
    })?;
    let bar_at = (middle.0 + 100, MENU_BAR / 2);
    // Below the bar's text, a quarter in from either side: the blur there
    // takes in one quadrant only.
    let red_at = (screen.0 / 4, MENU_BAR - 3);
    let green_at = (screen.0 * 3 / 4, MENU_BAR - 3);
    drag(qmp, screen, to(middle)?, to((middle.0, 0))?, false)?;
    wait_until_screen(machine, "fullscreen-menu-bar", |shown| {
        ensure!(
            !same(shown.pixel(bar_at.0, bar_at.1), QUADRANTS[1]),
            "the menu bar did not come at the top edge over the fullscreen window"
        );
        let (red, green) = (
            shown.pixel(red_at.0, red_at.1),
            shown.pixel(green_at.0, green_at.1),
        );
        ensure!(
            leads(red, 0) && leads(green, 1),
            "the menu bar's glass does not show the fullscreen window: {red:?} over its red, \
             {green:?} over its green"
        );
        Ok(())
    })?;
    wait_for_shell_line(shell, |l| l == "menu bar on a Light background")?;
    // Super+R over it: the menu, then the pointer far from the bar: both stay
    // until the menu closes.
    shell_menu(shell, "BeizeMenu open", || keys(qmp, &["meta_l+r"]))?;
    drag(qmp, screen, to((middle.0, 0))?, to(middle)?, false)?;
    pause::nothing_happens(Duration::from_millis(300));
    let stays = self::screen(machine, "fullscreen-menu-stays")?;
    ensure!(
        !same(stays.pixel(bar_at.0, bar_at.1), QUADRANTS[1]),
        "the menu bar went with the pointer while its menu was open over the fullscreen window"
    );
    until_shell_says(shell, "BeizeMenu closed", || keys(qmp, &["meta_l+r"]))?;
    wait_until_screen(machine, "fullscreen-menu-gone", |shown| {
        ensure!(
            same(shown.pixel(bar_at.0, bar_at.1), QUADRANTS[1]),
            "the menu bar stayed after its menu closed, the pointer away"
        );
        Ok(())
    })?;
    drag(qmp, screen, to(middle)?, to((middle.0, 0))?, false)?;
    let tile = tile(shell, screen, "beize-terminal")?;
    let tile = (usize::try_from(tile.0)?, usize::try_from(tile.1)?);
    drag(
        qmp,
        screen,
        to((middle.0, 0))?,
        to((middle.0, screen.1 - 1))?,
        false,
    )?;
    wait_until_screen(machine, "fullscreen-dock", |shown| {
        ensure!(
            !same(
                shown.pixel(tile.0, tile.1),
                expected(tile.0, tile.1, screen.0, screen.1)
            ),
            "the dock did not come at the bottom edge over the fullscreen window"
        );
        ensure!(
            same(shown.pixel(bar_at.0, bar_at.1), QUADRANTS[1]),
            "the menu bar stayed over the fullscreen window with the pointer at the bottom"
        );
        Ok(())
    })?;
    drag(
        qmp,
        screen,
        to((middle.0, screen.1 - 1))?,
        to(middle)?,
        false,
    )?;
    keys(qmp, &["meta_l+f"])?;
    park(qmp, screen)?;
    wait_for_pattern(shell, machine, moved, grown, "back from fullscreen")?;
    say!(
        "  ok: Super+F gave the window the whole screen; the menu bar came at the top edge on \
         live glass showing the window's colours, the dock at the bottom; again, and it was \
         back in its place"
    );

    Ok(())
}

/// A client that asks for the compositor's frame (xdg-decoration, ADR
/// 0028 §2): it is given it, the frame is centred below the menu bar with
/// the bar above the client's pattern, its buttons the same as Beize UI's
/// to the pixel; the bar moves the window by exactly the drag, a double
/// click maximizes it below the bar and back, its close button ends the
/// client.
pub(super) fn framed(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
    ui_buttons: &Image,
) -> Result<()> {
    const UNIT: &str = "beize-testclient-framed";
    let lines = shell.capture(&format!(
        "systemd-run --user --unit={UNIT} -p SyslogIdentifier={UNIT} /run/t/beize-testclient --server-side; \
         for i in $(seq 300); do journalctl --user -t {UNIT} -o cat | grep -q '^configure ' \
         && break; sleep 0.2; [ $i -lt 300 ]; done; journalctl --user -t {UNIT} -o cat"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "decoration server_side"),
        "the client that asked for the compositor's frame was not given it: {lines:?}"
    );
    // The test client's sixth window: the first moved, the second joined
    // Alt+Tab, the third drew frames, the fourth and fifth on fifo and on time.
    let (at, size) = placed(shell, "beize-testclient", 6)?;
    let frame_height = size.1 + TITLE_BAR;
    let centred = (
        (screen.0 - size.0) / 2,
        MENU_BAR + (screen.1 - MENU_BAR - DOCK_ZONE - frame_height) / 2 + TITLE_BAR,
    );
    ensure!(
        at == centred,
        "the framed client's content is at {},{}, not below its bar in a frame centred below \
         the menu bar, at {},{}",
        at.0,
        at.1,
        centred.0,
        centred.1
    );
    wait_for_pattern(shell, machine, at, size, "framed")?;
    let buttons = |(x, y): (usize, usize)| {
        (
            (x + BUTTONS.0, y - TITLE_BAR),
            (BUTTONS.1 - BUTTONS.0, TITLE_BAR),
        )
    };
    wait_for_image(
        machine,
        buttons(at),
        Some(ui_buttons),
        "Beize UI's buttons",
        "framed-buttons",
    )?;
    say!(
        "  ok: a client that asked for the compositor's frame got it, centred below the menu bar, \
         its pattern exactly below the bar, the buttons the same as Beize UI's to the pixel"
    );

    let on_bar = |(x, y): (usize, usize)| -> Result<(i32, i32)> {
        Ok((
            i32::try_from(x + BAR_GRIP_X)?,
            i32::try_from(y - TITLE_BAR / 2)?,
        ))
    };
    let grip = on_bar(at)?;
    let to = (grip.0 + FRAMED_MOVE_BY.0, grip.1 + FRAMED_MOVE_BY.1);
    drag_window(shell, qmp, screen, grip, to)?;
    park(qmp, screen)?;
    let moved = (
        usize::try_from(i32::try_from(at.0)? + FRAMED_MOVE_BY.0)?,
        usize::try_from(i32::try_from(at.1)? + FRAMED_MOVE_BY.1)?,
    );
    wait_for_pattern(shell, machine, moved, size, "framed-moved")?;
    click(qmp, screen, on_bar(moved)?, 2)?;
    park(qmp, screen)?;
    let full = (screen.0, screen.1 - MENU_BAR - TITLE_BAR);
    wait_for_configure(shell, UNIT, full)?;
    let below_bar = (0, MENU_BAR + TITLE_BAR);
    wait_for_pattern(shell, machine, below_bar, full, "framed-maximized")?;
    click(qmp, screen, on_bar(below_bar)?, 2)?;
    park(qmp, screen)?;
    wait_for_pattern(shell, machine, moved, size, "framed-restored")?;
    let moved = frame_on_the_way(shell, machine, qmp, screen, moved, size)?;
    let close = (
        i32::try_from(moved.0 + CLOSE_X)?,
        i32::try_from(moved.1 - TITLE_BAR / 2)?,
    );
    click(qmp, screen, close, 1)?;
    park(qmp, screen)?;
    let lines = shell.capture(&format!(
        "for i in $(seq 300); do systemctl --user -q is-active {UNIT} || break; sleep 0.2; [ $i -lt 300 ]; done; \
         systemctl --user is-active {UNIT} || true; journalctl --user -t {UNIT} -o cat | tail -n 1"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "inactive") && lines.iter().any(|l| l == "done"),
        "the close button of the compositor's frame did not end the client: {lines:?}"
    );
    say!(
        "  ok: the compositor's bar moved the window by exactly the drag, a double click \
         maximized it below the bar and back, its close button closed it"
    );
    Ok(())
}

/// A client that opens larger than the screen, as GTK 3's file dialog did
/// (its buttons lay below the screen): it is asked to fit the window area
/// and then fills it.
pub(super) fn too_large(shell: &Shell, machine: &Machine, screen: (usize, usize)) -> Result<()> {
    const UNIT: &str = "beize-testclient-large";
    shell.capture(&format!(
        "systemd-run --user --unit={UNIT} -p SyslogIdentifier={UNIT} /run/t/beize-testclient --large"
    ))?;
    let area = (screen.0, screen.1 - MENU_BAR - DOCK_ZONE);
    wait_for_configure(shell, UNIT, area)?;
    wait_for_pattern(shell, machine, (0, MENU_BAR), area, "too-large")?;
    shell.capture(&format!("systemctl --user stop {UNIT} || true"))?;
    say!("  ok: a client that opened larger than the screen was asked to fit it, and did");
    Ok(())
}

/// A client that opens maximized, as a browser closed so: taken off that, it
/// goes to the size it chooses in the middle, not into the corner, and is
/// told that size (Chromium's frame was larger than its content without).
/// The size it chooses later is its own too: the next configure, of a change
/// of focus, does not take it back. Dragged off, it follows the pointer.
pub(super) fn opened_maximized(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
) -> Result<()> {
    const UNIT: &str = "beize-testclient-maximized";
    const CHOSEN: (usize, usize) = (640, 480);
    /// os/beize-testclient, `GROWN_SIZE`.
    const GROWN: (usize, usize) = (700, 520);
    let open = format!(
        "systemd-run --user --unit={UNIT} --collect -p SyslogIdentifier={UNIT} /run/t/beize-testclient --maximized"
    );
    shell.capture(&open)?;
    let area = (screen.0, screen.1 - MENU_BAR);
    wait_for_pattern(shell, machine, (0, MENU_BAR), area, "opened-maximized")?;
    keys(qmp, &["meta_l+down"])?;
    let centred = (
        (screen.0 - CHOSEN.0) / 2,
        MENU_BAR + (area.1 - DOCK_ZONE - CHOSEN.1) / 2,
    );
    wait_for_pattern(shell, machine, centred, CHOSEN, "off-maximized")?;
    // How often it was told that size, once it was so `times`.
    let told = |times: usize| {
        let (_, lines) = shell.attempt(&format!(
            "for i in $(seq 100); do \
                 n=$(journalctl --user -t {UNIT} -o cat | grep -c '^named 640x480'); \
                 [ $n -ge {times} ] && break; sleep 0.1; [ $i -lt 100 ]; done; echo told $n"
        ))?;
        let count = lines
            .iter()
            .find_map(|l| l.strip_prefix("told ")?.parse().ok());
        ensure!(
            count.is_some_and(|n: usize| n >= times),
            "the window that opened maximized was not told the size it chose: {lines:?}"
        );
        Ok(count.unwrap_or(times))
    };
    let before = told(1)?;
    keys(qmp, &["g"])?;
    wait_for_pattern(shell, machine, centred, GROWN, "grown")?;
    until_compositor_says(shell, "switcher chose .*", || keys(qmp, &["alt+tab"]))?;
    wait_for_configure(shell, UNIT, GROWN)?;
    shell.capture(&format!("systemctl --user stop {UNIT}"))?;

    shell.capture(&open)?;
    wait_for_pattern(shell, machine, (0, MENU_BAR), area, "maximized-again")?;
    // Far right on its bar: the window is as far to the left of the pointer
    // as its own width says, not the screen's.
    let grip = (
        i32::try_from(screen.0 * 7 / 8)?,
        i32::try_from(MENU_BAR + 8)?,
    );
    let to = by(grip, (-200, 120));
    drag_window(shell, qmp, screen, grip, to)?;
    park(qmp, screen)?;
    let held = (usize::try_from(to.0)? - CHOSEN.0 * 7 / 8, MENU_BAR + 120);
    wait_for_pattern(shell, machine, held, CHOSEN, "dragged-off-maximized")?;
    told(before + 1)?;
    shell.capture(&format!("systemctl --user stop {UNIT}"))?;
    say!(
        "  ok: a client that opened maximized went to its own size in the middle and was told it, \
         kept the one it chose later, and followed the pointer that dragged it off"
    );
    Ok(())
}

/// A client that holds the pointer where it is, as a game in the browser
/// (pointer-constraints), keeps it with a button held too, and loses it with
/// the keyboard.
pub(super) fn held_pointer(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    const UNIT: &str = "beize-testclient-lock";
    let until = |line: &str| -> Result<Vec<String>> {
        let (_, said) = shell.attempt(&format!(
            "for i in $(seq 150); do journalctl --user -t {UNIT} -o cat | grep -q '^{line}' && break; \
             sleep 0.2; [ $i -lt 150 ]; done; journalctl --user -t {UNIT} -o cat"
        ))?;
        ensure!(
            said.iter().any(|l| l.starts_with(line)),
            "the client that holds the pointer never said {line:?}: {said:?}"
        );
        Ok(said)
    };
    shell.capture(&format!(
        "systemd-run --user --unit={UNIT} --collect -p SyslogIdentifier={UNIT} /run/t/beize-testclient --lock-pointer"
    ))?;
    until("configure ")?;
    until("keyboard focus")?;
    let (at, size) = last_placed(shell, "beize-testclient")?;
    let on = point((at.0 + size.0 / 2, at.1 + size.1 / 2), (0, 0))?;
    // The hold comes with a movement on the window.
    drag(qmp, screen, on, by(on, (20, 0)), false)?;
    until("pointer locked")?;
    let away = by(on, (120, 60));
    button(qmp, screen, away, true)?;
    drag(qmp, screen, away, (0, 0), false)?;
    button(qmp, screen, (0, 0), false)?;
    let said = until("button 0x110 released")?;
    let since: Vec<&String> = said
        .iter()
        .skip_while(|l| *l != "pointer locked")
        .skip(1)
        .collect();
    ensure!(
        since == ["button 0x110 pressed", "button 0x110 released"],
        "the pointer did not stay where the client holds it while a button was held: {since:?}"
    );
    until_compositor_says(shell, "switcher chose .*", || keys(qmp, &["alt+tab"]))?;
    until("pointer unlocked")?;
    shell.capture(&format!("systemctl --user stop {UNIT}"))?;
    park(qmp, screen)?;
    say!(
        "  ok: a client held the pointer where it was, a button down or not, until another window \
         had the keyboard"
    );
    Ok(())
}

/// The framed client gives its frame up and asks for it again while its
/// window is open, as Chromium does with its setting: where there is room
/// above it the content stays, right below the menu bar it makes room – the
/// bar once lay under the menu bar. Returns where the content is then.
fn frame_on_the_way(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
    at: (usize, usize),
    size: (usize, usize),
) -> Result<(usize, usize)> {
    let inside = |(x, y): (usize, usize), down: usize| -> Result<(i32, i32)> {
        Ok((i32::try_from(x + BAR_GRIP_X)?, i32::try_from(y + down)?))
    };
    right_click(qmp, screen, inside(at, size.1 / 2)?)?;
    park(qmp, screen)?;
    wait_for_pattern(shell, machine, at, size, "frame-given-up")?;
    // By its own top rows, right below the menu bar.
    let top = (at.0, MENU_BAR);
    drag_window(shell, qmp, screen, inside(at, 8)?, inside(top, 8)?)?;
    park(qmp, screen)?;
    wait_for_pattern(shell, machine, top, size, "without-frame-at-the-top")?;
    right_click(qmp, screen, inside(top, size.1 / 2)?)?;
    park(qmp, screen)?;
    let below_bar = (at.0, MENU_BAR + TITLE_BAR);
    wait_for_pattern(shell, machine, below_bar, size, "framed-at-the-top")?;
    say!(
        "  ok: it gave its frame up and its content stayed; right below the menu bar it asked \
         for the frame again and made room for it"
    );
    Ok(below_bar)
}

/// A client crops and scales its buffer (wp_viewporter): its window has
/// the size it named and shows the part of its pattern it named – the
/// quadrants split at three quarters, not at the halves of the whole
/// buffer – but where scaling blends the seams.
pub(super) fn viewport(shell: &Shell, machine: &Machine) -> Result<()> {
    const UNIT: &str = "beize-testclient-viewport";
    let (status, lines) = shell.attempt(&format!(
        "systemd-run --user --unit={UNIT} -p SyslogIdentifier={UNIT} /run/t/beize-testclient --viewport \
         && for i in $(seq 300); do journalctl --user -t {UNIT} -o cat | grep -q '^configure ' \
         && break; sleep 0.2; [ $i -lt 300 ]; done; journalctl --user -t {UNIT} -o cat"
    ))?;
    ensure!(
        lines.iter().any(|l| l.starts_with("configure ")),
        "the viewport client got no window (exit status {status}): {lines:?}"
    );
    // The test client's seventh window, after the framed one.
    let (at, size) = placed(shell, "beize-testclient", 7)?;
    ensure!(
        size == VIEWPORT_SIZE,
        "the viewport client's window is {}x{}, not the {}x{} it named",
        size.0,
        size.1,
        VIEWPORT_SIZE.0,
        VIEWPORT_SIZE.1
    );
    let difference = machine.screens.join("viewport-difference.ppm");
    let looked = poll_screen(machine, "viewport", |screen| {
        let window = screen.crop(at, size)?;
        compare(
            &window,
            |x, y| viewported(&window, x, y),
            "the part of the pattern the client named",
            &difference,
        )
    })?;
    if let Err((_, e)) = looked {
        let said = last_said(shell, &[UNIT, "beize-compositor"])?;
        return Err(e.context(format!(
            "the viewport client's window, {}x{} at {},{}, on {}; the client and the \
             compositor last said: {said:?}",
            size.0,
            size.1,
            at.0,
            at.1,
            screen_file(machine, "viewport").display()
        )));
    }
    shell.capture(&format!("systemctl --user stop {UNIT} || true"))?;
    say!(
        "  ok: a client's viewport cropped and scaled its buffer: {}x{}, the part it named",
        size.0,
        size.1
    );
    Ok(())
}

/// A client that draws a frame of its own around its window (GTK, Chromium)
/// gets Beize's instead (ADR 0039 §6): nothing of its magenta edge is on the
/// screen, and all four corners are round. Maximized and back it draws, as
/// Chromium, too little for its frame at first, and is whole again.
pub(super) fn own_frame(shell: &Shell, machine: &Machine, qmp: &Path) -> Result<()> {
    const UNIT: &str = "beize-testclient-own-frame";
    let lines = shell.capture(&format!(
        "systemd-run --user --unit={UNIT} -p SyslogIdentifier={UNIT} /run/t/beize-testclient --own-frame --old-insets; \
         for i in $(seq 300); do journalctl --user -t {UNIT} -o cat | grep -q '^configure ' \
         && break; sleep 0.2; [ $i -lt 300 ]; done; journalctl --user -t {UNIT} -o cat"
    ))?;
    ensure!(
        lines.iter().any(|l| l.starts_with("configure ")),
        "the client with a frame of its own got no window: {lines:?}"
    );
    // The test client's eighth window, after the viewport's.
    let (at, size) = placed(shell, "beize-testclient", 8)?;
    wait_for_pattern(shell, machine, at, size, "own-frame")?;
    let looked = poll_screen(machine, "own-frame", |screen| {
        for y in 0..screen.height {
            for x in 0..screen.width {
                let [r, g, b] = screen.pixel(x, y);
                ensure!(
                    !(r > 200 && g < 60 && b > 200),
                    "the client's own edge shows at {x},{y}"
                );
            }
        }
        let (right, bottom) = (size.0 - 1, size.1 - 1);
        for (x, y) in [(0, 0), (right, 0), (0, bottom), (right, bottom)] {
            ensure!(
                !same(
                    screen.pixel(at.0 + x, at.1 + y),
                    expected(x, y, size.0, size.1)
                ),
                "the window's corner at {x},{y} is square"
            );
        }
        Ok(())
    })?;
    if let Err((_, e)) = looked {
        return Err(e.context(format!(
            "the window with a frame of its own, {}x{} at {},{}, on {}",
            size.0,
            size.1,
            at.0,
            at.1,
            screen_file(machine, "own-frame").display()
        )));
    }
    until_compositor_says(shell, "animation: beize-testclient moved", || {
        keys(qmp, &["m"])
    })?;
    until_compositor_says(shell, "beize-testclient drew less than its frame.*", || {
        keys(qmp, &["m"])
    })?;
    wait_for_pattern(shell, machine, at, size, "own-frame-back")?;
    shell.capture(&format!("systemctl --user stop {UNIT} || true"))?;
    say!(
        "  ok: a client's own frame around its window was cut off, its four corners round as \
         every window's; back from maximized it drew too little for its frame, was named its \
         size again and was whole"
    );
    Ok(())
}

/// What the viewport client's `window` should show at `x`, `y`: the
/// quadrants split at `VIEWPORT_SPLIT`; beside a split, what it shows.
pub(super) fn viewported(window: &Image, x: usize, y: usize) -> [u8; 3] {
    let (sx, sy) = VIEWPORT_SPLIT;
    if x.abs_diff(sx) <= VIEWPORT_SEAM || y.abs_diff(sy) <= VIEWPORT_SEAM {
        return window.pixel(x, y);
    }
    QUADRANTS[usize::from(x >= sx) + 2 * usize::from(y >= sy)]
}

/// Apps hand on activation with a token (xdg-activation) while the focus
/// it was made of lasts: a client's second window asks for its first with
/// a token of its own focus and gets it, though it is minimized; a token of that focus once the
/// first has the keyboard, and one without a serial, activate nothing.
pub(super) fn activation(shell: &Shell) -> Result<()> {
    let said = client_summary(
        shell,
        "beize-testclient-activation",
        "--activation",
        "activation no serial: ",
    )?;
    for wanted in [
        "activation active app: granted",
        "activation focus moved: refused",
        "activation no serial: refused",
    ] {
        ensure!(
            said.iter().any(|l| l == wanted),
            "not \"{wanted}\": {said:?}"
        );
    }
    say!(
        "  ok: an app brought its minimized window back with a token of its focus; one of a focus gone, \
         and one without a serial, activated nothing"
    );
    Ok(())
}

/// A window hidden behind another hears "frame done" once a second (Mutter's
/// throttle), also when nothing on the screen changes: a still desktop drew
/// nothing that would wake it, and it waited 3 s and more (0.5.127, VM).
pub(super) fn hidden_window(shell: &Shell, qmp: &Path) -> Result<()> {
    const UNIT: &str = "beize-hidden-window";
    // Its window opens, then Alt+Tab brings back the terminal before it, on the
    // left half as the window tests left it, and Super+Up gives it the screen.
    shell.capture(&format!(
        "systemd-run --user --unit={UNIT} -p SyslogIdentifier={UNIT} /run/t/beize-testclient --frames 100000 --until-hidden; \
         for i in $(seq 300); do journalctl --user -t {UNIT} -o cat | grep -q '^configure ' \
         && break; sleep 0.2; [ $i -lt 300 ]; done"
    ))?;
    // Super+Up goes to the window Alt+Tab chose, once it chose.
    until_compositor_says(shell, "switcher chose beize-terminal", || {
        keys(qmp, &["alt+tab"])
    })?;
    keys(qmp, &["meta_l+up"])?;
    // It ends by itself once it waits as a hidden window does.
    let (_, lines) = shell.attempt(&format!(
        "for i in $(seq 300); do journalctl --user -t {UNIT} -o cat | grep -q '^frames: ' \
         && break; sleep 0.2; [ $i -lt 300 ]; done; journalctl --user -t {UNIT} -o cat | found '^frames: '; \
         systemctl --user stop {UNIT} || true"
    ))?;
    let line = lines
        .iter()
        .find(|l| l.starts_with("frames: "))
        .with_context(|| {
            format!(
                "the window behind the terminal never waited for \"frame done\" as a hidden one \
                 does: it was not hidden, or heard it no more: {lines:?}"
            )
        })?;
    let most: f64 = line
        .rsplit("at most ")
        .next()
        .and_then(|t| t.trim_end_matches(" ms").parse().ok())
        .with_context(|| format!("no longest wait in {line:?}"))?;
    // A second each; 10 s leaves room for a slow VM. Without a
    // timer it waits for the next change on the screen, here none for the run.
    // Shown, it would draw at the screen's pace: then nothing was tested.
    ensure!(
        most >= 500.0,
        "the client drew at the screen's pace (at most {most} ms between frames): it was not \
         hidden behind the terminal, or once hidden it heard \"frame done\" no more: {line}"
    );
    ensure!(
        most < 10_000.0,
        "a hidden window waited {most} ms for \"frame done\", not about a second: {line}"
    );
    // Back to the left half, where the tests after it look for the terminal.
    keys(qmp, &["meta_l+left"])?;
    say!(
        "  ok: a window behind the maximized terminal heard \"frame done\" at least every {most:.0} ms"
    );
    Ok(())
}

/// A new window of another app comes to the front with the keyboard, as
/// Mutter's (ADR 0030): started from outside, by no app, as 1Password's
/// unlock window opens for `op` in the terminal. While Beize holds the
/// keyboard - Alt+Tab held here - it opens behind instead, without it, and
/// the compositor says so when it maps it, before any keyboard could come:
/// the front never shows a window the keys miss.
pub(super) fn new_window(shell: &Shell, qmp: &Path) -> Result<()> {
    const BEHIND: &str = "opens behind: Beize holds the keyboard";
    let count = || -> Result<usize> {
        let lines = shell.capture(&format!(
            "journalctl --user -b -u beize-compositor.service -o cat | grep -c '{BEHIND}' \
             | sed 's/^/BEIZE-COUNT /'"
        ))?;
        lines
            .iter()
            .find_map(|l| l.strip_prefix("BEIZE-COUNT ")?.trim().parse().ok())
            .context("the windows opened behind were not counted")
    };
    // Starts the client as `unit`, waits for `until` (a shell condition) and
    // says what the client heard.
    let run = |unit: &str, until: &str| -> Result<Vec<String>> {
        let lines = shell.capture(&format!(
            "systemd-run --user --unit={unit} -p SyslogIdentifier={unit} /run/t/beize-testclient; \
             for i in $(seq 300); do {until} && break; sleep 0.2; [ $i -lt 300 ]; done; \
             journalctl --user -t {unit} -o cat | found -E '^(configure|keyboard focus)'; \
             systemctl --user stop {unit} || true"
        ))?;
        Ok(lines)
    };

    // Counted from here: Alt+Tab's test opened one behind on purpose.
    let before = count()?;
    let lines = run(
        "new-window",
        "journalctl --user -t new-window -o cat | grep -q '^keyboard focus'",
    )?;
    ensure!(
        lines.iter().any(|l| l.starts_with("keyboard focus")),
        "a new window of another app did not come to the front with the keyboard: {lines:?}"
    );
    ensure!(
        count()? == before,
        "the compositor kept a new window behind with nothing holding the keyboard: {lines:?}"
    );

    hold(qmp, "alt", true)?;
    let lines = keys(qmp, &["tab"]).and_then(|()| {
        run(
            "new-window-held",
            &format!(
                "[ $(journalctl --user -b -u beize-compositor.service -o cat \
                 | grep -c '{BEHIND}') -gt {before} ]"
            ),
        )
    });
    let let_go = keys(qmp, &["esc"]).and(hold(qmp, "alt", false));
    let lines = lines?;
    let_go?;
    ensure!(
        count()? == before + 1,
        "the compositor did not say the window opened behind while Alt+Tab was held: {lines:?}"
    );
    ensure!(
        lines.iter().any(|l| l.starts_with("configure "))
            && !lines.iter().any(|l| l.starts_with("keyboard focus")),
        "a new window took the keyboard from Alt+Tab: {lines:?}"
    );
    say!(
        "  ok: a new window of another app came to the front with the keyboard; while Alt+Tab \
         held it, one opened behind without it"
    );
    Ok(())
}

/// Waits until the compositor said `line` (a basic regular expression for
/// the whole line), in this boot; the last line it took. If it does not,
/// the error has what the compositor and the shell said last.
/// Resizes Beize UI's window by its right edge as fast as a 1000 Hz mouse
/// reports, out by `FAST_RESIZE_BY` and back: it has to take the sizes its
/// frames can show, not draw the hundreds in between one frame after another
/// (0.5.105 on the owner's PC: the window trailed the pointer ever more, until
/// its buffers filled the GPU). Counted, not timed: here the frames are drawn
/// on the VM's CPU; how soon it settles is `hw-test`'s, on the hardware.
pub(super) fn fast_resize(
    shell: &Shell,
    qmp: &Path,
    screen: (usize, usize),
    window: Window,
) -> Result<()> {
    let ((x, y), (w, h)) = window;
    let edge = (i32::try_from(x + w + 2)?, i32::try_from(y + h / 2)?);
    let out = (edge.0 + FAST_RESIZE_BY, edge.1);
    let sizes = || -> Result<usize> {
        let lines = shell.capture(
            "journalctl --user -b -t beize-ui-test -o cat | grep -c '^configure ' \
             | sed 's/^/BEIZE-COUNT /'",
        )?;
        lines
            .iter()
            .find_map(|l| l.strip_prefix("BEIZE-COUNT ")?.trim().parse().ok())
            .context("the sizes Beize UI's test program took were not counted")
    };
    let before = sizes()?;
    fast_drag(shell, qmp, screen, &[edge, out, edge])?;
    park(qmp, screen)?;
    let wanted = format!("resized beize-ui-test to {w}x{h}, ");
    let lines = shell.capture(&format!(
        "for i in $(seq 300); do journalctl --user -b -u beize-compositor.service -o cat \
         | grep -q '^{wanted}' && break; sleep 0.2; [ $i -lt 300 ]; done; \
         journalctl --user -b -u beize-compositor.service -o cat | grep '^resized ' | tail -n 1"
    ))?;
    let said = lines
        .iter()
        .find(|l| l.starts_with("resized "))
        .with_context(|| format!("the compositor ended no resize: {lines:?}"))?;
    let ms: u64 = said
        .strip_prefix(&wanted)
        .and_then(|rest| rest.split_once(" ms"))
        .and_then(|(ms, _)| ms.parse().ok())
        .with_context(|| format!("the window did not settle in {w}x{h}: \"{said}\""))?;
    let took = sizes()?.saturating_sub(before);
    let dragged = 2 * usize::try_from(FAST_RESIZE_BY)?;
    ensure!(
        took < dragged / 4,
        "resized fast, Beize UI's test program took {took} of the {dragged} sizes it was dragged \
         through: it drew them one by one"
    );
    say!(
        "  ok: resized as fast as a 1000 Hz mouse, out by {FAST_RESIZE_BY} px and back, the \
         window took {took} of {dragged} sizes and settled, {ms} ms after the button was released"
    );
    Ok(())
}

/// How many pixels of the arrow's body (`ARROW_BODY`) show with the
/// pointer at `at`: the screen then against the screen with the pointer
/// parked. The pointer is drawn into the frame in the VM. Parks it. If no
/// pointer at all showed there, the frame with it had not come yet: again,
/// for a picture without one says nothing of the arrow.
pub(super) fn arrow_body(
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
    at: (i32, i32),
    name: &str,
) -> Result<usize> {
    let with = machine.screens.join(format!("{name}-screen.ppm"));
    let without = machine.screens.join(format!("{name}-parked.ppm"));
    let (x, y) = (usize::try_from(at.0)?, usize::try_from(at.1)?);
    let deadline = Instant::now() + DEADLINE;
    let (a, b) = loop {
        // A frame for the pointer's last move; it moves again until it shows.
        pause::look_again(Duration::from_millis(300));
        screendump(qmp, &with)?;
        park(qmp, screen)?;
        pause::look_again(Duration::from_millis(300));
        screendump(qmp, &without)?;
        let a = Image::read_ppm(&fs::read(&with)?)?;
        let b = Image::read_ppm(&fs::read(&without)?)?;
        // Every pointer is around its hotspot, whatever it looks like.
        let shows = (y.saturating_sub(POINTER_SIZE)..(y + POINTER_SIZE).min(a.height)).any(|y| {
            (x.saturating_sub(POINTER_SIZE)..(x + POINTER_SIZE).min(a.width))
                .any(|x| a.pixel(x, y) != b.pixel(x, y))
        });
        if shows {
            break (a, b);
        }
        ensure!(
            Instant::now() < deadline,
            "no pointer showed at {at:?} ({name}): the check would prove nothing"
        );
        drag(qmp, screen, at, at, false)?;
    };
    let mut differ = 0;
    for dy in ARROW_BODY.1.clone() {
        for dx in ARROW_BODY.0.clone() {
            if a.pixel(x + dx, y + dy) != b.pixel(x + dx, y + dy) {
                differ += 1;
            }
        }
    }
    if differ < ARROW_SHOWS {
        a.write_png(&machine.screens.join(format!("{name}-screen.png")))?;
    }
    Ok(differ)
}

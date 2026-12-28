//! The frame schedule and the protocols that pace clients, the load test,
//! and what a client may send (menus that grab, protocol errors).

use super::*;

/// The appearance the compositor kept (~/.config/beize/appearance).
pub(super) fn keep_says(shell: &Shell) -> Result<String> {
    let lines = shell.capture("cat ~/.config/beize/appearance | sed 's/^/BEIZE-SAID /'")?;
    Ok(lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SAID "))
        .unwrap_or_default()
        .to_owned())
}

/// The compositor sums up a client's run of frames, alone and in full.
pub(super) fn frames(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    // Frames in a row: a second client draws 120, each on "frame done";
    // once they stop, the compositor sums up how they met their vblanks –
    // the next summary, alone: as many frames as it drew, not more. The
    // drag's frames end their run first; a short run is summed up only for
    // debugging, so there is nothing to wait for but its end.
    pause::on_purpose(RUN_ENDED, "the drag's run of frames has to end");
    let summed = pacing_summaries(shell)?;
    // Summed until they reach the client's 100th frame: a run that a stand
    // split comes in parts, the later one after any guessed pause.
    let (status, lines) = shell.attempt(&format!(
        "systemd-run --user --unit=beize-testclient-frames -p SyslogIdentifier=beize-testclient-frames /run/t/beize-testclient --frames 120 \
         && for i in $(seq 300); do [ \"$({PACING} | tail -n +{first} \
         | awk '{{n += $2}} END {{print n + 0}}')\" -ge 100 ] && break; sleep 0.2; [ $i -lt 300 ]; done; \
         {PACING} | tail -n +{first}",
        first = summed + 1
    ))?;
    let Some(pacing) = lines.iter().find(|l| l.starts_with("pacing: ")) else {
        let said = last_said(shell, &["beize-testclient-frames", "beize-compositor"])?;
        bail!(
            "no pacing summary (exit status {status}): {lines:?}; the client and the compositor \
             last said: {said:?}"
        );
    };
    // First which frames did not show: lost ones are missing in the count too.
    presentation(shell)?;
    // A pause of the VM's ends a run and starts another: all of
    // them since, summed.
    let frames: u32 = lines
        .iter()
        .filter_map(|l| l.strip_prefix("pacing: "))
        .filter_map(|s| s.split_once(' ')?.0.parse::<u32>().ok())
        .sum();
    // A frame or two more for the menu bar (its minute) is no mix.
    ensure!(
        (100..=125).contains(&frames),
        "the compositor counted {frames} frames of the client's 120: {pacing}"
    );
    say!("  ok: the compositor measured the client's frames: {pacing}");
    // Its window would go by itself later, in the middle of another check.
    shell.capture("systemctl --user stop beize-testclient-frames || true")?;
    fifo(shell)?;
    timed(shell)?;
    syncobj(shell)?;
    paced_pointer(shell, qmp, screen)?;
    paced_in_background(shell)
}

/// A pointer image an app draws in the screen's pace (wp_fifo): each frame
/// shows, and the app hears so. Until 19.12. the second never applied.
fn paced_pointer(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    const UNIT: &str = "beize-paced-pointer";
    shell.capture(&format!(
        "systemd-run --user --unit={UNIT} -p SyslogIdentifier={UNIT} /run/t/beize-testclient --paced pointer"
    ))?;
    let ((x, y), (w, h)) = placed(shell, UNIT, 1)?;
    let over = (i32::try_from(x + w / 2)?, i32::try_from(y + h / 2)?);
    drag(qmp, screen, over, over, false)?;
    let said = paced_said(shell, UNIT)?;
    park(qmp, screen)?;
    ensure!(
        said == "paced pointer: 5 of 5 done, 5 shown",
        "a pointer image drawn in the screen's pace stood still: {said}"
    );
    say!("  ok: a pointer image an app draws in the screen's pace: {said}");
    Ok(())
}

/// A window drawing in the screen's pace while another session has the
/// screen goes on, slowly: an app that stood still there heard nothing
/// either, until one switched back (until 19.12.).
fn paced_in_background(shell: &Shell) -> Result<()> {
    const UNIT: &str = "beize-paced-window";
    let active = compositor_count(shell, "session active")?;
    let lines = until_compositor_says(shell, "session paused", || {
        shell.capture(
            "sed 's/^tty/BEIZE-VT /' /sys/class/tty/tty0/active; run0 chvt 12 || echo BEIZE-NO-CHVT",
        )
    })?;
    let vt = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-VT "))
        .with_context(|| format!("no VT of the desktop: {lines:?}"))?;
    shell.capture(&format!(
        "systemd-run --user --unit={UNIT} -p SyslogIdentifier={UNIT} /run/t/beize-testclient --paced window"
    ))?;
    let said = paced_said(shell, UNIT)?;
    let still_away = compositor_count(shell, "session active")? == active;
    until_compositor_says(shell, "session active", || {
        shell.capture(&format!("run0 chvt {vt}"))
    })?;
    ensure!(
        still_away,
        "the desktop came back by itself while its app was to draw in the background"
    );
    ensure!(
        said == "paced window: 5 of 5 done, 0 shown",
        "an app stood still in the background, or showed there: {said}"
    );
    say!("  ok: an app drawing while another session has the screen goes on: {said}");
    Ok(())
}

/// The last line of a `--paced` client.
fn paced_said(shell: &Shell, unit: &str) -> Result<String> {
    let lines = shell.capture(&format!(
        "for i in $(seq 200); do journalctl --user -t {unit} -o cat \
         | grep -q -e '^paced [a-z]*: ' -e '^beize-testclient: ' && break; sleep 0.2; [ $i -lt 200 ]; done; \
         journalctl --user -t {unit} -o cat"
    ))?;
    lines
        .iter()
        .find(|l| l.starts_with("paced pointer: ") || l.starts_with("paced window: "))
        .cloned()
        .with_context(|| format!("no summary of {unit}: {lines:?}"))
}

/// The client of `frames` heard for each frame when it showed
/// (wp_presentation): at its vblank, on CLOCK_MONOTONIC (clock 1), timed
/// by the hardware – flags only a vblank's time gets, not the "changed
/// nothing" path's –, times and sequence rising, each before it arrived.
/// And none was discarded: a client drawing on "frame done" hears it only
/// once its last frame is drawn, so it never replaces one not yet shown
/// (until 0.5.104 one in 120 was, when its commit came after drawing
/// began; three runs of three). And it hears it then, each before its frame
/// showed, as Weston answers at repaint: answered at the vblank (until
/// 0.5.107), a client at 240 Hz had ~1 ms left to draw its next.
pub(super) fn presentation(shell: &Shell) -> Result<()> {
    let lines = shell.capture(
        "for i in $(seq 25); do journalctl --user -t beize-testclient-frames -o cat \
         | grep -q '^presentation: ' && break; sleep 0.2; [ $i -lt 25 ]; done; \
         journalctl --user -t beize-testclient-frames -o cat \
         | found -e '^presentation: ' -e '^frame done: '",
    )?;
    let line = lines
        .iter()
        .find(|l| l.starts_with("presentation: "))
        .context("the client said nothing of when its frames showed")?;
    for part in [
        "presentation: 120 of 120 shown, 0 discarded",
        "clock 1,",
        "on all: vsync hw_clock hw_completion,",
        "rising yes,",
        "before arrival yes",
    ] {
        ensure!(line.contains(part), "not \"{part}\": {line}");
    }
    ensure!(
        !line.contains("refresh 0 ns"),
        "no refresh with the frames: {line}"
    );
    let done = lines
        .iter()
        .find(|l| l.starts_with("frame done: "))
        .context("the client said nothing of when it heard \"frame done\"")?;
    ensure!(
        done == "frame done: 120 of 120 before they showed",
        "\"frame done\" not as soon as each frame was drawn, before it showed: {done}"
    );
    say!("  ok: the client heard when each frame showed: {line}; {done}");
    Ok(())
}

/// A client drawing as Mesa's Vulkan FIFO mode does (wp_fifo): without
/// waiting for "frame done", each commit waits in the compositor until the
/// one before it showed. What wp_fifo promises, without exception: all 120
/// show, none discarded, each at a later vblank than the one before.
///
/// How many show at the very next vblank is how fast the frames are drawn,
/// not the protocol: in the VM lavapipe draws on the guest's CPUs and the
/// compositor waits for it, so under load a frame takes longer than a
/// refresh and shows a vblank later (27.10.: 4 of 4 red runs under host
/// load had 12–35 such frames, the client late for none, drawing up to
/// 123 ms; the barrier lifted at the vblank, the frame drawn at once).
/// Until then a tolerance of two such frames was checked, which no run under
/// load could meet. What is checked of it is what an error of the
/// compositor's would do to all frames – the barrier lifted a vblank late,
/// the redraw after it not scheduled: then none shows at the next vblank.
/// How many do is measured on hardware (`measure/hw-test.sh`).
pub(super) fn fifo(shell: &Shell) -> Result<()> {
    let said = client_summary(shell, "beize-testclient-fifo", "--fifo 120", "fifo: ")?;
    let presented = said.iter().find(|l| l.starts_with("presentation: "));
    let apart = said.iter().find(|l| l.starts_with("fifo: "));
    let (Some(presented), Some(apart)) = (presented, apart) else {
        bail!("no summary of the fifo client: {said:?}");
    };
    ensure!(
        presented.contains("presentation: 120 of 120 shown, 0 discarded"),
        "frames of the fifo client were lost: {presented}"
    );
    ensure!(
        presented.contains("rising yes"),
        "frames of the fifo client showed at the same vblank or out of turn: {presented}"
    );
    let count = apart
        .strip_prefix("fifo: ")
        .and_then(|s| s.split_once(' '))
        .and_then(|(n, _)| n.parse::<u32>().ok())
        .with_context(|| format!("no count in: {apart}"))?;
    ensure!(
        count > 0,
        "no frame of the fifo client showed at the vblank after the last: {apart}"
    );
    let starved = said
        .iter()
        .find(|l| l.ends_with("committed after the frame before showed"))
        .map_or("", String::as_str);
    say!("  ok: a fifo client's frames each showed, in turn: {apart}; {starved}");
    Ok(())
}

/// A client giving each frame a time (wp_commit_timing), 2.5 refreshes after
/// the last one showed: never before its time, though it was ready long
/// before. At the first vblank at or after it, as with `fifo`: what the
/// compositor would get wrong for all (the time let go a vblank late), not
/// how fast the VM draws.
pub(super) fn timed(shell: &Shell) -> Result<()> {
    let timed = none_before_its_time(shell)?;
    let on_time = timed
        .strip_prefix("timed: ")
        .and_then(|s| s.split_once(" of 29 "))
        .and_then(|(n, _)| n.parse::<u32>().ok())
        .with_context(|| format!("no count of 29 in: {timed}"))?;
    ensure!(
        on_time > 0,
        "no frame of the timed client showed at the first vblank at its time: {timed}"
    );
    say!("  ok: a client's frames showed at their time: {timed}");
    Ok(())
}

/// The timed client's summary, no frame of it before its time.
pub(super) fn none_before_its_time(shell: &Shell) -> Result<String> {
    let said = client_summary(shell, "beize-testclient-timed", "--timed 30", "timed: ")?;
    let timed = said
        .iter()
        .find(|l| l.starts_with("timed: "))
        .with_context(|| format!("no summary of the timed client: {said:?}"))?;
    ensure!(
        timed.contains(" 0 before it,"),
        "frames of the timed client showed before their time: {timed}"
    );
    Ok(timed.clone())
}

/// Explicit sync (linux-drm-syncobj): the test client's dmabufs (dumb
/// buffers of virtio-gpu; the VM's lavapipe takes them through udmabuf)
/// with timeline points it signals itself. Its checks are about order,
/// not time: a commit shows only after its acquire point signalled; a
/// buffer's release point signals (the kernel's time) no earlier than the
/// vblank of the frame that showed it, also when the next one replaced it
/// while that frame was on its way – which must have happened, or the
/// check caught nothing; a buffer without points is a protocol error. And an
/// app that hands over buffers without end is ended at its share, 1024.
pub(super) fn syncobj(shell: &Shell) -> Result<()> {
    let said = client_summary(
        shell,
        "beize-testclient-syncobj",
        "--syncobj",
        "syncobj protocol: ",
    )?;
    let line = |name: &str| {
        said.iter()
            .find(|l| l.starts_with(name))
            .with_context(|| format!("no {name} line of the syncobj client: {said:?}"))
    };
    let acquire = line("syncobj acquire: ")?;
    ensure!(
        acquire == "syncobj acquire: held until signalled, shown after",
        "a commit showed before its acquire point signalled: {acquire}"
    );
    let release = line("syncobj release: ")?;
    let counts: Vec<u32> = release
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse().ok())
        .collect();
    let [after, of, replaced] = counts[..] else {
        bail!("no counts in: {release}");
    };
    ensure!(
        release.contains(" after their vblank began,") && after == of && of > 0,
        "a release point signalled while the compositor could still read its buffer: {release}"
    );
    ensure!(
        replaced > 0,
        "no buffer was replaced while its frame was on its way, the release check caught nothing: {release}"
    );
    let protocol = line("syncobj protocol: ")?;
    ensure!(
        protocol == "syncobj protocol: no_acquire_point raised",
        "a buffer without sync points was taken: {protocol}"
    );
    say!("  ok: explicit sync: {acquire}; {release}; {protocol}");
    let hoard = line("syncobj hoard: ")?;
    ensure!(
        hoard == "syncobj hoard: ended with 1056 buffers",
        "an app that hands over buffers without end should be ended at 1024: {hoard}"
    );
    say!("  ok: an app that handed over buffers without end was ended");
    Ok(())
}

/// Runs the test client as `unit` with `args` until it printed a line
/// starting with `last`, then stops it; its summary lines (`name: …`).
pub(super) fn client_summary(
    shell: &Shell,
    unit: &str,
    args: &str,
    last: &str,
) -> Result<Vec<String>> {
    let lines = shell.capture(&format!(
        "systemd-run --user --unit={unit} -p SyslogIdentifier={unit} /run/t/beize-testclient {args}; \
         for i in $(seq 300); do journalctl --user -t {unit} -o cat | grep -q '^{last}' \
         && break; sleep 0.2; [ $i -lt 300 ]; done; journalctl --user -t {unit} -o cat \
         | found -E '^(presentation|fifo|timed|(activation|syncobj) [a-z ]+): '; \
         systemctl --user stop {unit} || true"
    ))?;
    Ok(lines)
}

/// The load test's scene (ADR 0028 §9): its top window, dragged by its bar
/// over the dock, lies half behind it, and the dock's live glass changes
/// with what moves there – base glass, or live glass blurred only once,
/// would stay. Every window draws throughout, the compositor sums the
/// frames up (`pacing:`, said for the record: lavapipe's times say nothing
/// of a GPU's).
pub(super) fn load(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
) -> Result<()> {
    const UNIT: &str = "beize-load-test";
    let (status, lines) = shell.attempt(&format!(
        "systemd-run --user --unit={UNIT} -p SyslogIdentifier={UNIT} /run/t/beize-load-test --windows {LOAD_WINDOWS} \
         --seconds {LOAD_SECONDS}"
    ))?;
    ensure!(
        status == 0,
        "could not start the load test (exit status {status}): {lines:?}"
    );
    let ((x, y), _) = placed(shell, UNIT, LOAD_WINDOWS)?;
    let grip = (
        i32::try_from(x + BAR_GRIP_X)?,
        i32::try_from(y + TITLE_BAR / 2)?,
    );
    let to = (
        i32::try_from(screen.0 / 2)?,
        i32::try_from(screen.1 - DOCK_ZONE - LOAD_ABOVE_DOCK)?,
    );
    drag_window(shell, qmp, screen, grip, to)?;
    park(qmp, screen)?;
    // Then compared with itself a moment later.
    pause::on_purpose(
        Duration::from_secs(1),
        "settled behind the dock; the windows draw all the time, so it is never still",
    );
    let glass_at = (
        screen.0 / 2,
        screen.1 - DOCK_ZONE + DOCK_PADDING + DOCK_TILE + 1,
    );
    let file = machine.screens.join("load-glass-screen.ppm");
    screendump(qmp, &file)?;
    let before = Image::read_ppm(&fs::read(&file)?)?.pixel(glass_at.0, glass_at.1);
    wait_for_live_glass(machine, glass_at, before)?;

    let tries = (LOAD_SECONDS + 15) * 5;
    let lines = shell.capture(&format!(
        "for i in $(seq {tries}); do systemctl --user -q is-active {UNIT} || break; sleep 0.2; \
         [ $i -lt {tries} ]; done; systemctl --user is-active {UNIT} || true; \
         journalctl --user -t {UNIT} -o cat"
    ))?;
    let drawn: Vec<usize> = lines
        .iter()
        .filter_map(|l| {
            l.strip_prefix("window ")?
                .split_once(": ")?
                .1
                .split_once(' ')
        })
        .filter_map(|(frames, _)| frames.parse().ok())
        .collect();
    ensure!(
        lines.iter().any(|l| l.starts_with("load: "))
            && drawn.len() == LOAD_WINDOWS
            && drawn.iter().all(|&f| f >= LOAD_LEAST_FRAMES),
        "the load test's {LOAD_WINDOWS} windows did not each draw {LOAD_LEAST_FRAMES} frames \
         in {LOAD_SECONDS} s: {lines:?}"
    );
    // Drawing all the time, each window waited for its last frame to show
    // before the next (Beize UI's clock): never two on their way. Drawing
    // ahead, they queue behind the compositor's frames – what made resizing
    // trail and keys come late on hardware (0.5.105, Vulkan FIFO with
    // wp_fifo).
    let ahead = lines
        .iter()
        .find_map(|l| {
            l.strip_prefix("load: ")?
                .split_once("at most ")?
                .1
                .split_once(' ')
        })
        .and_then(|(n, _)| n.parse::<u32>().ok())
        .with_context(|| format!("the load test said nothing of frames on their way: {lines:?}"))?;
    ensure!(
        ahead <= 1,
        "a window of the load test had {ahead} frames on their way at once, more than one: it \
         drew ahead of the compositor"
    );
    // The compositor sums a run up a quarter second after its last frame.
    let lines = shell.capture(
        "sleep 1; journalctl --user -b -u beize-compositor.service -o cat \
         | grep '^pacing: ' | tail -n 1",
    )?;
    let pacing = lines
        .iter()
        .find(|l| l.starts_with("pacing: "))
        .context("the compositor summed up no frames")?;
    // The load's run, not an earlier one: as long as the scene, near enough.
    let seconds = pacing
        .split_once(" frames in ")
        .and_then(|(_, rest)| rest.split_once(" s")?.0.parse::<f64>().ok())
        .with_context(|| format!("no length in {pacing:?}"))?;
    // Only said: a stand of the VM splits the run, and its pace counts on
    // hardware (`measure/hw-test.sh`).
    let _ = seconds;
    // lavapipe draws such a frame in 10 ms and more, under load in 100:
    // waited for on the event loop, input and clients stood still that long
    // and the kernel dropped typed keys (17.12.). The median: a stand of
    // the VM's is none of it.
    // Exporting a fence waits in `sync`, reading the frame back in `wait`.
    for part in ["sync", "wait"] {
        let waited = pacing
            .split_once(&format!(", {part} "))
            .and_then(|(_, rest)| rest.split_once('/')?.0.parse::<f64>().ok())
            .with_context(|| format!("no time for {part} in {pacing:?}"))?;
        ensure!(
            waited < 1.0,
            "the compositor's event loop waited {waited} ms for each frame to be drawn \
             ({part}): {pacing}"
        );
    }
    let least = drawn.iter().min().copied().unwrap_or(0);
    say!(
        "  ok: the load test's {LOAD_WINDOWS} windows each drew {least} frames or more in \
         {LOAD_SECONDS} s, at most {ahead} on its way, the dock's live glass followed the one \
         behind it; {pacing}"
    );
    Ok(())
}

/// The errors Beize's own protocols promise (`--protocol-errors`): a second
/// menu or glass, a menu without a window. Glass for a toplevel is one only for
/// an app in a sandbox (`files`): Beize's own dialogs lie on it.
pub(super) fn protocol_errors(shell: &Shell) -> Result<()> {
    let lines = shell.capture(
        "systemd-run --user --wait --unit=protocol-errors -p SyslogIdentifier=protocol-errors /run/t/beize-testclient \
         --protocol-errors; journalctl --user -t protocol-errors -o cat | found '^protocol '",
    )?;
    for case in [
        "second menu: error 0",
        "menu without window: error 1",
        "glass for a toplevel: none",
        "glass before its toplevel: none",
        "second glass: error 0",
    ] {
        ensure!(
            lines.iter().any(|l| *l == format!("protocol {case}")),
            "not \"protocol {case}\": {lines:?}"
        );
    }
    say!("  ok: a second menu or glass and a menu without a window were protocol errors");
    Ok(())
}

/// Menus that grab, and what an app may send (the test client's `--grabs`): no
/// menu with the keys unless it answers input; it ends with its window; and a
/// flood of titles leaves the shell standing.
pub(super) fn grabs(shell: &Shell, qmp: &Path) -> Result<()> {
    const UNIT: &str = "beize-testclient-grabs";
    let restarts = "echo BEIZE-RESTARTS-$(systemctl --user show -P NRestarts beize-shell.service)";
    let count = |lines: &[String]| {
        lines
            .iter()
            .find(|l| l.starts_with("BEIZE-RESTARTS-"))
            .cloned()
    };
    let before = shell.capture(&format!(
        "{restarts}; systemd-run --user --unit={UNIT} -p SyslogIdentifier={UNIT} /run/t/beize-testclient --grabs; \
         for i in $(seq 300); do journalctl --user -t {UNIT} -o cat \
         | grep -q '^grabs without input: ' && break; sleep 0.2; [ $i -lt 300 ]; done"
    ))?;
    keys(qmp, &["a"])?;
    let lines = shell.capture(&format!(
        "for i in $(seq 150); do journalctl --user -t {UNIT} -o cat \
         | grep -q '^grabs flood: ' && break; sleep 0.2; [ $i -lt 150 ]; done; \
         journalctl --user -t {UNIT} -o cat | found '^grabs '; {restarts}; \
         systemctl --user is-active beize-shell.service; systemctl --user stop {UNIT} || true"
    ))?;
    for wanted in [
        "grabs without input: refused",
        "grabs with a key: open",
        "grabs minimized: closed",
        "grabs unmapped: keyboard gone",
        "grabs fullscreen: left",
        "grabs hidden: drawn",
        "grabs flood: sent",
        "active",
    ] {
        ensure!(
            lines.iter().any(|l| l == wanted),
            "not \"{wanted}\": {lines:?}"
        );
    }
    ensure!(
        count(&before).is_some() && count(&before) == count(&lines),
        "the flood of titles restarted the shell: {before:?} before, {lines:?}"
    );
    // Out of fullscreen it has a place below the menu bar.
    let placed = "window beize-testclient-full placed at [0-9-]*,[0-9-]*";
    let line = wait_for_compositor_line(shell, placed)?;
    let y: Option<u32> = line.rsplit(',').next().and_then(|y| y.trim().parse().ok());
    ensure!(
        y.is_some_and(|y| y >= MENU_BAR as u32),
        "a window that opened fullscreen should leave it below the menu bar: {line:?}"
    );
    // 190 MB drawn where nobody sees them, not kept.
    let lines = shell.capture(
        "journalctl --user -b -u beize-compositor.service -o cat | grep '^uploads pile up' \
         | sed 's/^/BEIZE-PILE /'",
    )?;
    ensure!(
        !lines.iter().any(|l| l.starts_with("BEIZE-PILE ")),
        "a hidden window's frames pile up in the compositor's memory: {lines:?}"
    );
    say!(
        "  ok: no menu grabbed without input, one answering a key closed with its window, and a \
         flood of titles left the shell standing"
    );
    Ok(())
}

/// The clipboard outlives the app that copied: the test client copies and
/// ends, another pastes it (the compositor kept it).
pub(super) fn clipboard(shell: &Shell) -> Result<()> {
    let lines = shell.capture(
        "systemd-run --user --wait --pipe --quiet /run/t/beize-testclient --copy 'kept ✓' \
         | sed 's/^/BEIZE-/'; \
         systemd-run --user --wait --pipe --quiet /run/t/beize-testclient --paste \
         | sed 's/^/BEIZE-/'",
    )?;
    let said: Vec<&String> = lines.iter().filter(|l| l.starts_with("BEIZE-")).collect();
    ensure!(
        said == ["BEIZE-copy: read", "BEIZE-paste: kept ✓"],
        "what an app copied should be there to paste once it ended: {lines:?}"
    );
    say!("  ok: what an app copied could be pasted after it ended");
    Ok(())
}

/// How many runs of frames the compositor has summed up in this boot.
pub(super) fn pacing_summaries(shell: &Shell) -> Result<usize> {
    let lines = shell.capture(&format!("echo BEIZE-SUMMED-$({PACING} | wc -l)"))?;
    lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SUMMED-")?.parse().ok())
        .with_context(|| format!("no count of the compositor's summaries: {lines:?}"))
}

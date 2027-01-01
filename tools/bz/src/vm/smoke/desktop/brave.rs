//! The real Brave from its vendor (ADR 0039), only when asked for (`--only
//! brave`): what it loads and draws is another's and changes daily. It is
//! installed, opens with Beize's window buttons – measured in the picture
//! against those of Beize's own terminal –, fills its frame when dragged off
//! its maximized place, and is still whole after signing out.

use super::*;
use crate::vm::console::{middle_click, move_to};

const APP: &str = "brave-origin";
const PREFERENCES: &str =
    "~/.local/share/beize-apps/brave-origin/.config/BraveSoftware/Brave-Origin/Default/Preferences";

/// Close, minimize, maximize (os/beize-draw/src/titlebar.rs).
const CIRCLES: [[u8; 3]; 3] = [[0xff, 0x5f, 0x57], [0xfe, 0xbc, 0x2e], [0x28, 0xc8, 0x40]];
/// Higher no title bar is, a browser's strip of tabs neither.
const TOP: usize = 48;

/// The line below Brave's toolbar, from the window's top.
const TOOLBAR_LINE: usize = 80;
/// A line through the foot of its strip of tabs. What Brave offers when it
/// likes ("Make Brave faster") points into the toolbar, never this high.
const STRIP_LINE: usize = 31;

/// How wide the longest run of grey in `row` is: at `STRIP_LINE`, from one
/// edge of what Brave drew to the other; the background is coloured.
fn grey_run(screen: &Image, row: usize) -> usize {
    let (mut longest, mut run) = (0, 0);
    for x in 0..screen.width {
        run = if neutral(screen.pixel(x, row)) {
            run + 1
        } else {
            0
        };
        longest = longest.max(run);
    }
    longest
}

/// The row under the pointer in the menu of a right click on Brave's tab:
/// Beize's quiet grey, on which its dark symbols show (Adwaita's blue hid
/// them), and as high as the owner wants it (28.12.): its text has 13 px, the
/// 12 Beize names and one more of Chromium's own. At 11 pt, 16 in all, they found
/// it large; smaller than now it is not to get. From Chromium 161 on that one
/// more is gone, and this says so.
fn quiet_menu(
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
    ((x, y), _): Window,
) -> Result<()> {
    /// `fill_chosen` on the menu's ground (os/beize-draw/src/titlebar/gtk.rs).
    const ROW: [u8; 3] = [0xdc; 3];
    const HIGH: usize = 29;
    let tab = (x + 160, y + 20);
    let row = (tab.0 + 90, tab.1 + 60);
    let at = |(x, y): (usize, usize)| -> Result<(i32, i32)> {
        Ok((i32::try_from(x)?, i32::try_from(y)?))
    };
    // Brave offers something the first time it is touched, which takes the
    // menu away: Escape closes that, and the next click has it. Its page
    // twinkles, so there is no rest to wait for.
    let mut height = 0;
    let mut seen = [0; 3];
    for _ in 0..6 {
        right_click(qmp, screen, at(tab)?)?;
        pause::on_purpose(
            Duration::from_secs(1),
            "Brave draws its menu, and says nothing",
        );
        move_to(qmp, screen, at(row)?)?;
        pause::on_purpose(Duration::from_secs(1), "it draws the row, and says nothing");
        let shown = self::screen(machine, "brave-menu")?;
        // The menu opens at the pointer: this is the space before its text.
        let column = tab.0 + 7;
        let is = |y: &usize| shown.pixel(column, *y) == ROW;
        height = (0..=row.1).rev().take_while(is).count()
            + (row.1 + 1..shown.height).take_while(is).count();
        seen = shown.pixel(column, row.1);
        keys(qmp, &["esc"])?;
        if height > 0 {
            break;
        }
    }
    ensure!(
        height == HIGH,
        "the row under the pointer in Brave's menu is {height} high instead of {HIGH}, its colour {seen:x?}"
    );
    park(qmp, screen)?;
    say!("  ok: the row under the pointer in its menu is quiet grey, {height} high");
    Ok(())
}

/// Dragged off its maximized place by its strip of tabs, Brave is as wide as
/// it was before, `wide`, and drew all of that: Chromium drew 18 pixels less
/// than its frame there, and the shadow lay that far off.
fn off_maximized(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
    wide: usize,
) -> Result<()> {
    const DOWN: usize = 120;
    until_compositor_says(shell, &format!("animation: {APP} moved"), || {
        keys(qmp, &["meta_l+up"])
    })?;
    let line = MENU_BAR + STRIP_LINE;
    poll_screen(machine, "brave-maximized", |shown| {
        let run = grey_run(shown, line);
        ensure!(run == screen.0, "maximized, Brave is {run} wide");
        Ok(())
    })?
    .map_err(|(_, e)| e)?;
    // Right of its tab, where the strip is empty.
    let grip = (
        i32::try_from(screen.0 * 3 / 4)?,
        i32::try_from(MENU_BAR + 14)?,
    );
    drag(qmp, screen, grip, by(grip, (0, i32::try_from(DOWN)?)), true)?;
    park(qmp, screen)?;
    poll_screen(machine, "brave-off-maximized", |shown| {
        let run = grey_run(shown, line + DOWN);
        ensure!(
            run == wide,
            "dragged off its maximized place Brave drew {run} pixels across, its frame is {wide}"
        );
        Ok(())
    })?
    .map_err(|(_, e)| e)?;
    say!("  ok: dragged off its maximized place it fills its frame, {wide} wide as before");
    Ok(())
}

/// A grey: Adwaita's own lines are brownish.
fn neutral([r, g, b]: [u8; 3]) -> bool {
    r.max(g).max(b) - r.min(g).min(b) <= 2
}

/// The steps from one of the window's buttons to the next, and how wide
/// each is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Buttons {
    steps: [usize; 2],
    widths: [usize; 3],
}

/// The window's buttons as the screen shows them: none, unless all three
/// colours are there.
fn buttons(screen: &Image, ((x, y), (w, _)): Window) -> Option<Buttons> {
    let mut found = [(0, 0); 3];
    for (found, colour) in found.iter_mut().zip(CIRCLES) {
        let columns = (x..x + w / 2).filter(|&column| {
            (y..y + TOP).any(|row| {
                let near = |(a, b): (u8, u8)| a.abs_diff(b) < 8;
                screen.pixel(column, row).into_iter().zip(colour).all(near)
            })
        });
        let (first, last) = columns.fold((usize::MAX, 0), |(first, last), column| {
            (first.min(column), last.max(column))
        });
        *found = (first <= last).then_some((first, last))?;
    }
    let [close, minimize, maximize] = found;
    Some(Buttons {
        steps: [
            minimize.0.checked_sub(close.0)?,
            maximize.0.checked_sub(minimize.0)?,
        ],
        widths: found.map(|(first, last)| last + 1 - first),
    })
}

/// The window's buttons once two looks in a row show the same: a window
/// opens growing.
pub(super) fn wait_for_buttons(machine: &Machine, window: Window, name: &str) -> Result<Buttons> {
    let before = std::cell::Cell::new(None);
    poll_screen(machine, name, |screen| {
        let now = buttons(screen, window);
        let still = before.replace(now) == now;
        now.filter(|_| still)
            .with_context(|| format!("no window buttons at the top of {name}, {window:?}"))
    })?
    .map_err(|(_, e)| e)
}

/// Installs Brave, opens it and answers its first question; its window.
pub(super) fn opened(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
) -> Result<Window> {
    shell.capture(&format!(
        "systemd-run --user --quiet --wait --pipe beize-app install {APP}"
    ))?;
    shell.capture(&format!(
        "systemd-run --user --quiet --collect -p SyslogIdentifier=brave --unit=brave \
         beize-app run {APP}"
    ))?;
    // Brave Origin first asks whether it is bought or free on Linux: its
    // lower button, white on black, once that is drawn.
    let ((x, y), (w, h)) = placed(shell, APP, 1)?;
    let free = (x + w / 2, y + h - h * 17 / 100);
    poll_screen(machine, "brave-question", |screen| {
        // White on black: a bright window behind is not the button.
        let has = |fits: fn(&u8) -> bool| {
            (free.0 - 60..free.0 + 60)
                .any(|x| (free.1 - 6..free.1 + 6).any(|y| screen.pixel(x, y).iter().all(fits)))
        };
        let written = has(|c| *c > 200) && has(|c| *c < 60);
        ensure!(written, "Brave's first question has no button at {free:?}");
        Ok(())
    })?
    .map_err(|(_, e)| e)?;
    let free = (i32::try_from(free.0)?, i32::try_from(free.1)?);
    drag(qmp, screen, free, free, true)?;
    placed(shell, APP, 2)
        .context("Brave's window did not follow its first question; did that change?")
}

/// Asked to open a file, it shows Beize's dialog (ADR 0039 §4) over its
/// window, not GTK's of its own.
fn file_dialog(shell: &Shell, machine: &Machine, qmp: &Path, over: Window) -> Result<()> {
    let ((x, y), (w, h)) = over;
    until_session_says(shell, "the dialog: Choose a file for Brave.*", || {
        keys(qmp, &["ctrl+o"])
    })?;
    let ((dx, dy), (dw, dh)) = placed(shell, "beize-files", 1)?;
    pause::on_purpose(Duration::from_millis(900), "a picture of the dialog");
    screen(machine, "brave-files")?.write_png(&machine.screens.join("brave-files.png"))?;
    let off = |a: usize, aw: usize, b: usize, bw: usize| (2 * a + aw).abs_diff(2 * b + bw) / 2;
    ensure!(
        off(x, w, dx, dw) <= 1 && off(y, h, dy, dh) <= h / 4,
        "Beize's file dialog {dw}x{dh} at {dx},{dy} is not over Brave's window {w}x{h} at {x},{y}"
    );
    until_session_says(shell, "the dialog: nothing chosen", || keys(qmp, &["esc"]))?;
    say!("  ok: to open a file it shows Beize's dialog, over its window");
    Ok(())
}

/// The page that films ([`films`]).
const FILMS: &str = "http://localhost:8125";

/// A page may tell the person something: Beize shows it, as Brave's and with
/// the page's address, and a click on it reaches the page – which then sends
/// a second (ADR 0040). That the page may is written into Brave's
/// settings, as its own question would.
fn notifies(shell: &Shell, machine: &Machine, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    const PAGE: &str = "http://localhost:8123";
    const FROM: &str = "notification [0-9]* from brave-origin: shown";
    keys(qmp, &["alt+f4"])?;
    shell.capture(
        r#"timeout 30 sh -c 'while systemctl is-active -q "app-brave\\x2dorigin@1000.service"; do sleep 0.2; done'"#,
    )?;
    shell.capture(&format!(
        r#"sed -i 's|"exceptions":{{|&"notifications":{{"{PAGE},*":{{"last_modified":"13400000000000000","setting":1}}}},"media_stream_camera":{{"{FILMS},*":{{"last_modified":"13400000000000000","setting":1}}}},|' {PREFERENCES}; grep -q '{PAGE},.*{FILMS},' {PREFERENCES}"#
    ))?;
    shell.capture(
        r#"echo '<!doctype html><title>Page</title><script>const n = new Notification("Mia", { body: "Are we still on for tonight?" }); n.onclick = () => new Notification("Opened", { body: "The page heard it." });</script>' > ~/page.html"#,
    )?;
    shell.capture(
        r#"printf '#!/bin/sh\nwhile read -r line && [ ${#line} -gt 1 ]; do :; done\nprintf "HTTP/1.1 200 OK\\r\\nContent-Type: text/html\\r\\nConnection: close\\r\\n\\r\\n"\ncat ~/page.html\n' > ~/serve; chmod 755 ~/serve"#,
    )?;
    shell.capture(
        "systemd-run --user -q --unit=page -p SyslogIdentifier=page \
         systemd-socket-activate --accept --inetd -l 127.0.0.1:8123 ~/serve",
    )?;
    until_session_says(shell, FROM, || {
        shell.capture(&format!(
            "systemd-run --user -q --collect -p SyslogIdentifier=beize-app --unit='app-brave\\x2dorigin@7.service' beize-app run {APP} {PAGE}/"
        ))
    })?;
    pause::on_purpose(Duration::from_millis(900), "a picture of it");
    self::screen(machine, "brave-notification")?
        .write_png(&machine.screens.join("brave-notification.png"))?;
    let card = super::notes::places(shell, screen, "notifications in ")?[0];
    until_session_says(shell, FROM, || click(qmp, screen, card, 1))?;
    say!("  ok: a page's notification is shown as Brave's, and the page hears the click");
    Ok(())
}

/// What a page needs of the computer reaches it through the sandbox: sound,
/// the internet, and a page of this computer's own. It says so itself, to the
/// one it came from. WebGL is only told: this VM has no card Brave takes for
/// it (30.12.: none without the sandbox's hiding either), a computer has.
fn page_works(shell: &Shell, machine: &Machine, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    const PAGE: &str = "http://localhost:8124";
    shell.capture(
        r#"echo '<!doctype html><title>Works</title><body style="background:#264;height:9000px"><script>const say = (what, how) => fetch("/say/" + what + "/" + encodeURIComponent(how)); say("page", "open"); onscroll = () => { if (scrollY > 200) { onscroll = null; say("scrolled", 1); } }; onclick = async () => { onclick = null; const gl = document.createElement("canvas").getContext("webgl2"); say("graphics", gl ? gl.getParameter(gl.VERSION) : "none"); const sound = new AudioContext(), tone = sound.createOscillator(); tone.connect(sound.destination); tone.start(); await new Promise(r => setTimeout(r, 1500)); say("sound", sound.state + (sound.currentTime > 0.5 ? "-goes" : "-stands")); say("controllers", navigator.getGamepads().filter(Boolean).length); await fetch("https://example.com/", { mode: "no-cors" }).then(() => say("internet", "yes"), e => say("internet", e)); say("done", 1); }</script>' > ~/works.html"#,
    )?;
    shell.capture(
        r#"printf '#!/bin/sh\nread -r line; echo "$line" >> ~/asked\nwhile read -r line && [ ${#line} -gt 1 ]; do :; done\nprintf "HTTP/1.1 200 OK\\r\\nContent-Type: text/html\\r\\nConnection: close\\r\\n\\r\\n"\ncat ~/works.html\n' > ~/serve-works; chmod 755 ~/serve-works"#,
    )?;
    shell.capture(&format!(
        "systemd-run --user -q --unit=works -p SyslogIdentifier=works \
         systemd-socket-activate --accept --inetd -l 127.0.0.1:8124 ~/serve-works; \
         systemd-run --user -q --collect -p SyslogIdentifier=beize-app \
             --unit='app-brave\\x2dorigin@8.service' beize-app run {APP} {PAGE}/"
    ))?;
    let said = |what: &str| -> Result<Vec<String>> {
        let lines = shell.capture(&format!(
            "timeout 40 sh -c 'until grep -q \" /say/{what}/\" ~/asked; do sleep 0.2; done'; \
             sed -n 's|^GET /say/\\([^ ]*\\) .*|SAID \\1|p' ~/asked"
        ))?;
        Ok(lines
            .iter()
            .filter_map(|l| l.strip_prefix("SAID ").map(str::to_owned))
            .collect())
    };
    said("page")?;
    pause::on_purpose(Duration::from_millis(900), "the page is drawn");
    let middle = (i32::try_from(screen.0 / 2)?, i32::try_from(screen.1 / 2)?);
    click(qmp, screen, middle, 1)?;
    let heard = said("done")?;
    self::screen(machine, "brave-works")?.write_png(&machine.screens.join("brave-works.png"))?;
    let has = |start: &str| heard.iter().any(|l| l.starts_with(start));
    ensure!(
        has("sound/running-goes") && has("internet/yes"),
        "a page does not have what it needs: {heard:?}"
    );
    say!("  ok: a page plays sound and reaches the internet and this computer: {heard:?}");
    // The wheel pressed, the page goes on toward the pointer by itself.
    middle_click(qmp, screen, middle)?;
    drag(qmp, screen, middle, (middle.0, middle.1 + 150), false)?;
    said("scrolled").context("a page does not scroll with the wheel pressed")?;
    self::screen(machine, "brave-scrolls")?
        .write_png(&machine.screens.join("brave-scrolls.png"))?;
    middle_click(qmp, screen, middle)?;
    say!("  ok: the wheel pressed, the page scrolls toward the pointer");
    Ok(())
}

/// What another app copied reaches a page by Ctrl+V, also after Brave's own menu
/// asked for it in vain, of which the person is told (ADR 0039 §4); what Brave
/// copied itself, by its menu too. [`page_works`] serves the page.
fn pastes(shell: &Shell, machine: &Machine, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    const TOLD: &str = "brave-origin is told to paste with the keys";
    shell.capture(
        r#"echo '<!doctype html><title>Pastes</title><textarea style="position:fixed;inset:0;width:100%;height:100%"></textarea><script>const say = (what, how) => fetch("/say/" + what + "/" + encodeURIComponent(how)); onload = () => say("ready", 1); onfocus = () => say("front", 1); document.querySelector("textarea").onpaste = e => say("pasted", "<" + e.clipboardData.getData("text/plain") + ">");</script>' > ~/works.html; : > ~/asked"#,
    )?;
    shell.capture(
        r#"systemd-run --user -q --collect -p SyslogIdentifier=beize-app --unit='app-brave\x2dorigin@9.service' beize-app run brave-origin http://localhost:8124/"#,
    )?;
    let said = |what: &str| -> Result<Vec<String>> {
        shell.capture(&format!(
            "timeout 40 sh -c 'until grep -q \" /say/{what}\" ~/asked; do sleep 0.2; done'; \
             sed -n 's|^GET /say/\\([^ ]*\\) .*|\\1|p' ~/asked; : > ~/asked"
        ))
    };
    said("ready")?;
    until_session_says(shell, "secret: copied", || {
        shell.capture(
            "systemd-run --user --quiet --collect --unit=secret -p SyslogIdentifier=secret \
                 /run/t/beize-testclient --secret a-password",
        )
    })?;
    // Beside the window that copied.
    let at = (
        i32::try_from(screen.0 / 2)?,
        i32::try_from(screen.1 * 3 / 4)?,
    );
    click(qmp, screen, at, 1)?;
    said("front")?;
    until_shell_says(shell, TOLD, || {
        right_click(qmp, screen, at)?;
        pause::on_purpose(Duration::from_secs(1), "the menu is open");
        self::screen(machine, "brave-pastes")?
            .write_png(&machine.screens.join("brave-pastes.png"))?;
        keys(qmp, &["p"])
    })?;
    keys(qmp, &["ctrl+v"])?;
    let heard = said("pasted/%3Ca-password%3E")?;
    ensure!(
        heard
            .iter()
            .filter(|l| *l == "pasted/%3Ca-password%3E")
            .count()
            == 1,
        "what was copied reaches a page not by Ctrl+V alone: {heard:?}"
    );
    shell.capture("systemctl --user stop secret")?;
    say!("  ok: what was copied reaches a page by Ctrl+V, not by Brave's own menu: {heard:?}");
    keys(qmp, &["ctrl+a"])?;
    keys(qmp, &["ctrl+c"])?;
    right_click(qmp, screen, at)?;
    pause::on_purpose(Duration::from_secs(1), "the menu is open");
    self::screen(machine, "brave-selected")?
        .write_png(&machine.screens.join("brave-selected.png"))?;
    keys(qmp, &["esc"])?;
    // With text selected, P is Print's letter as well.
    keys(qmp, &["end"])?;
    right_click(qmp, screen, at)?;
    pause::on_purpose(Duration::from_secs(1), "the menu is open");
    keys(qmp, &["p"])?;
    let heard = said("pasted")?;
    ensure!(
        heard == ["pasted/%3Ca-password%3E"],
        "Brave's menu does not paste what was copied in Brave: {heard:?}"
    );
    say!("  ok: what was copied in Brave its own menu pastes, too");
    Ok(())
}

/// A page wants to film (ADR 0039 §4). Looking whether there is a camera asks
/// nobody; filming does, and there is no image until the person said so. In the
/// dock's menu they take it back, and no more images come (Chromium does not tell
/// the page). That the page may is in Brave's settings since [`notifies`].
fn films(shell: &Shell, machine: &Machine, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    const ASKS: &str = "camera: asking for brave-origin";
    shell.capture("run0 modprobe vivid n_devs=1 node_types=0x1; udevadm settle")?;
    shell.capture(
        r#"echo '<!doctype html><title>Films</title><body style="background:#264"><video id=v autoplay muted></video><script>const say = (what, how) => fetch("/say/" + what + "/" + encodeURIComponent(how)); const media = navigator.mediaDevices; (async () => { for (let looks = 1; ; looks++) { const all = await media.enumerateDevices(); const cameras = all.filter(d => d.kind == "videoinput").length; if (cameras || looks == 40) return say("cameras", cameras + "-looks-" + looks); await new Promise(r => setTimeout(r, 250)); } })(); onclick = async () => { onclick = null; say("wants", 1); try { const stream = await media.getUserMedia({ video: true }); const track = stream.getVideoTracks()[0]; say("stream", track.label); let shown = 0; const count = () => { shown++; v.requestVideoFrameCallback(count); }; v.requestVideoFrameCallback(count); setInterval(() => say("shown", shown), 500); let frames = 0; const look = (_, f) => { frames++; const c = document.createElement("canvas"), d = c.getContext("2d"); c.width = f.width; c.height = f.height; d.drawImage(v, 0, 0); const seen = new Set(d.getImageData(0, 0, c.width, c.height).data); if (seen.size < 9 && frames < 60) return v.requestVideoFrameCallback(look); say("image", f.width + "x" + f.height + "-frame-" + frames + "-" + seen.size); }; v.requestVideoFrameCallback(look); v.srcObject = stream; } catch (e) { say("error", e); } }</script>' > ~/films.html"#,
    )?;
    shell.capture(
        r#"printf '#!/bin/sh\nread -r line; echo "$line" >> ~/filmed\nwhile read -r line && [ ${#line} -gt 1 ]; do :; done\nprintf "HTTP/1.1 200 OK\\r\\nContent-Type: text/html\\r\\nConnection: close\\r\\n\\r\\n"\ncat ~/films.html\n' > ~/serve-films; chmod 755 ~/serve-films"#,
    )?;
    shell.capture(&format!(
        "systemd-run --user -q --unit=films -p SyslogIdentifier=films \
         systemd-socket-activate --accept --inetd -l 127.0.0.1:8125 ~/serve-films; \
         systemd-run --user -q --collect -p SyslogIdentifier=beize-app \
             --unit='app-brave\\x2dorigin@9.service' beize-app run {APP} {FILMS}/"
    ))?;
    let said = |what: &str| -> Result<String> {
        let (_, lines) = shell.attempt(&format!(
            "timeout 25 sh -c 'until grep -q \" /say/{what}/\" ~/filmed; do sleep 0.2; done'; \
             sed -n 's|^GET /say/\\([^ ]*\\) .*|SAID \\1|p' ~/filmed"
        ))?;
        let start = format!("SAID {what}/");
        let found = lines.iter().find_map(|l| l.strip_prefix(&start));
        Ok(found
            .with_context(|| format!("the page did not say {what:?}: {lines:?}"))?
            .to_owned())
    };
    let before = shell_count(shell, ASKS)?;
    let cameras = said("cameras")?;
    if !cameras.starts_with("1-") {
        let (_, lines) = shell.attempt(
            "ls -la /dev/video*; getfacl /dev/video0; run0 sh -c 'cat /sys/class/video4linux/video0/name'; journalctl --user -b -u pipewire -u wireplumber -u xdg-desktop-portal -o cat | tail -20",
        )?;
        say!("  look: {lines:?}");
    }
    ensure!(
        cameras.starts_with("1-"),
        "the page finds {cameras} cameras"
    );
    ensure!(
        shell_count(shell, ASKS)? == before,
        "the person was asked though the page only looked whether there is a camera"
    );
    pause::on_purpose(Duration::from_millis(900), "the page is drawn");
    let middle = (i32::try_from(screen.0 / 2)?, i32::try_from(screen.1 / 2)?);
    until_shell_says(shell, ASKS, || click(qmp, screen, middle, 1))?;
    pause::on_purpose(Duration::from_millis(1500), "an image would be there");
    self::screen(machine, "brave-films")?.write_png(&machine.screens.join("brave-films.png"))?;
    shell.capture("! grep -q ' /say/\\(image\\|error\\)/' ~/filmed")?;
    let at = Instant::now();
    keys(qmp, &["down", "up", "ret"])?;
    let image = said("image")?;
    let took = at.elapsed();
    // Colours: a black one has two values in all, its own and what covers. The
    // browser may show one before the camera's first.
    let colours = image.rsplit_once('-').and_then(|(_, n)| n.parse().ok());
    ensure!(
        colours.is_some_and(|n: usize| n > 8),
        "the page films nothing: {image}"
    );
    self::screen(machine, "brave-filmed")?.write_png(&machine.screens.join("brave-filmed.png"))?;
    let tile = tile(shell, screen, APP)?;
    let menu = shell_menu(shell, "DockMenu open", || right_click(qmp, screen, tile))?;
    until_shell_says(shell, "DockMenu closed", || {
        click(qmp, screen, menu.row("Camera")?, 1)
    })?;
    // Twice a second the page says how many images it has shown.
    let deadline = Instant::now() + DEADLINE;
    loop {
        let lines = shell.capture("grep -o '/say/shown/[0-9]*' ~/filmed | tail -5")?;
        if lines.len() == 5 && lines.iter().all(|l| *l == lines[0]) {
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "images still come though the person took it back: {lines:?}"
        );
        pause::look_again(Duration::from_millis(500));
    }
    say!(
        "  ok: a page finds the camera without a question, films {image} once allowed ({} ms later at most), and sees nothing more when it is taken back",
        took.as_millis()
    );
    Ok(())
}

pub(in crate::vm::smoke) fn brave(paths: &Paths, installed: &Installed) -> Result<()> {
    let machine = desktop_machine(paths, installed, "smoke-brave")?;
    let shell = desktop_boot(&machine)?;
    let mut journal = JournalOnFailure {
        shell: &shell,
        passed: false,
    };
    let qmp = machine.qmp();
    let screen = screen_size(&machine)?;
    sign_in(&shell, &machine, &qmp)?;

    keys(&qmp, &["ctrl+alt+t"])?;
    let own = placed(&shell, "beize-terminal", 1)?;
    let own = wait_for_buttons(&machine, own, "terminal")?;
    keys(&qmp, &["alt+f4"])?;

    let window = opened(&shell, &machine, &qmp, screen)?;
    let its = wait_for_buttons(&machine, window, "brave")?;
    ensure!(
        its == own,
        "Brave's window buttons are not Beize's: {its:?} instead of {own:?}"
    );
    say!("  ok: Brave has Beize's window buttons, as large and as far apart: {its:?}");
    // From the strip of tabs to the line below the toolbar.
    let ((x, y), (w, _)) = window;
    poll_screen(&machine, "brave-toolbar", |screen| {
        let column: Vec<_> = (0..=TOOLBAR_LINE)
            .map(|row| screen.pixel(x + w * 3 / 4, y + row))
            .collect();
        ensure!(
            column.iter().all(|p| neutral(*p)),
            "Brave's toolbar and the line below it are not grey: {column:x?}"
        );
        Ok(())
    })?
    .map_err(|(_, e)| e)?;
    say!("  ok: its strip, its toolbar and the line below are Beize's neutral grey");

    quiet_menu(&machine, &qmp, screen, window)?;
    file_dialog(&shell, &machine, &qmp, window)?;
    off_maximized(&shell, &machine, &qmp, screen, w)?;

    notifies(&shell, &machine, &qmp, screen)?;
    page_works(&shell, &machine, &qmp, screen)?;
    pastes(&shell, &machine, &qmp, screen)?;
    films(&shell, &machine, &qmp, screen)?;

    signed_out(&shell, &qmp, screen)?;
    let ended = shell.capture(&format!(
        "grep -o '\"exit_type\":\"[A-Za-z]*\"' {PREFERENCES}"
    ))?;
    ensure!(
        !ended.iter().any(|l| l.contains("Crashed")),
        "signing out was a crash for Brave: {ended:?}"
    );
    say!("  ok: signed out with Brave open, it ended as asked");
    journal.passed = true;
    drop(journal);
    shell.stop()?;
    remove_screens(&machine.screens)?;
    machine.remove()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window at 10,4 with three circles as squares.
    fn drawn(step: usize) -> Image {
        let (width, height) = (300, 80);
        let mut data = format!("P6\n{width} {height}\n255\n").into_bytes();
        for y in 0..height {
            for x in 0..width {
                let button = (0..3).find(|b| {
                    let left = 20 + b * step;
                    (left..left + 12).contains(&x) && (14..26).contains(&y)
                });
                data.extend(button.map_or([0xe2; 3], |b| CIRCLES[b]));
            }
        }
        Image::read_ppm(&data).unwrap()
    }

    #[test]
    fn adwaitas_line_is_not_neutral() {
        assert!(neutral([0xe0; 3]) && neutral([0xf3, 0xf3, 0xf4]));
        assert!(!neutral([0xcd, 0xc7, 0xc2]));
    }

    #[test]
    fn buttons_are_measured() {
        let window = ((10, 4), (280, 70));
        let steps = |step| buttons(&drawn(step), window).unwrap().steps;
        assert_eq!(steps(23), [23, 23]);
        assert_eq!(steps(38), [38, 38]);
        assert_eq!(buttons(&drawn(23), window).unwrap().widths, [12; 3]);
        // The third beyond the window's half: not a button there.
        assert_eq!(buttons(&drawn(70), window), None);
    }
}

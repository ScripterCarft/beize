//! An app wants to film (ADR 0039 §4): a program in the sandbox of the test's
//! app asks the portal as browsers do and films with the connection it gets,
//! the kernel's own test camera (vivid). It finds the camera without a
//! question, and no image reaches it before the person's answer; taken back in
//! the dock's menu or stopped in the dot's, filming ends. While it films a dot in the
//! screen's corner says so, in the same place over a fullscreen window. The question's
//! pictures go to `build/gallery/camera`.

use super::gallery::set_dark;
use super::vendor::{OLD, SANDBOX, catalog, ended, open, works};
use super::*;
use crate::vm::serve::Server;

const KEPT: &str = "/var/lib/beize/app-answers/1000/test-app";
const ASKS: &str = "camera: asking for test-app";
const IN_USE: &str = "in use: test-app camera";
const NOT_IN_USE: &str = "in use: nothing";
/// The first key goes to "Don't Allow", whichever it is.
const ONCE: [&str; 3] = ["down", "up", "ret"];
const DENY: [&str; 2] = ["down", "ret"];
/// Longer than the question takes no key after it came (Beize UI's `ahead`).
const AHEAD: Duration = Duration::from_millis(900);

/// A run of the app at the camera, and what it said so far.
struct Film<'a> {
    shell: &'a Shell,
    name: &'static str,
}

impl<'a> Film<'a> {
    fn start(shell: &'a Shell, name: &'static str, what: &str) -> Result<Film<'a>> {
        shell.capture(&format!(
            "p=$(systemctl show -P MainPID {SANDBOX}); \
             run0 systemd-run --quiet --collect --unit={name} -p SyslogIdentifier={name} \
                 -p StandardOutput=file:/run/{name} -p StandardError=journal \
                 chroot --userspec=1000:1000 /proc/$p/root \
                 env -i PATH=/usr/bin HOME=/home/smoke XDG_RUNTIME_DIR=/run/user/1000 \
                 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus \
                 timeout 600 /home/smoke/asker /home/smoke/film {what}"
        ))?;
        Ok(Film { shell, name })
    }

    fn said(&self) -> Result<Vec<String>> {
        self.shell.capture(&format!("cat /run/{}", self.name))
    }

    fn until(&self, what: &str) -> Result<Vec<String>> {
        let deadline = Instant::now() + DEADLINE;
        loop {
            let lines = self.said()?;
            if lines.iter().any(|l| l.starts_with(what)) {
                return Ok(lines);
            }
            ensure!(
                Instant::now() < deadline,
                "{} did not say {what:?}: {lines:?}",
                self.name
            );
            pause::look_again(Duration::from_millis(100));
        }
    }

    /// No image came, though there was time for many.
    fn sees_nothing(&self) -> Result<()> {
        pause::on_purpose(AHEAD, "an image would be there");
        let lines = self.said()?;
        ensure!(
            lines.iter().any(|l| l == "FILMS 0")
                && !lines
                    .iter()
                    .any(|l| ["IMAGE", "ENDED", "ERROR"].iter().any(|w| l.starts_with(w))),
            "{} does not wait for the answer: {lines:?}",
            self.name
        );
        Ok(())
    }

    /// It ended without one image.
    fn saw_nothing(&self) -> Result<()> {
        let lines = self.until("ENDED")?;
        ensure!(
            lines.iter().any(|l| l == "ENDED 0") && !lines.iter().any(|l| l.starts_with("IMAGE")),
            "{} filmed without the person's yes: {lines:?}",
            self.name
        );
        Ok(())
    }

    /// Images come, and not black ones.
    fn sees(&self) -> Result<()> {
        let lines = self.until("IMAGE")?;
        let values = lines
            .iter()
            .find_map(|l| l.strip_prefix("IMAGE ")?.split(' ').nth(3)?.parse().ok());
        ensure!(
            values.is_some_and(|n: u32| n > 8),
            "{} films nothing: {lines:?}",
            self.name
        );
        Ok(())
    }
}

const CAPSULE: &str = "in use: a capsule";
const DOT: &str = "in use: a dot";
/// How long Beize lets a page that tries again right after the no go without a word.
const TRIES_AGAIN: Duration = Duration::from_secs(5);

/// What shows in the corner that an app films: from the screen's right edge to its
/// middle, from the top to its middle, its width and height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    middle: (usize, usize),
    size: (usize, usize),
}

/// The dot stands in the middle of the 32 points in the corner; the capsule grows to the
/// left of it.
const AS_DOT: Seen = Seen {
    middle: (16, 16),
    size: (8, 8),
};
const AS_CAPSULE: Seen = Seen {
    middle: (21, 16),
    size: (34, 24),
};

/// The one green thing in the screen's upper right half: more green than red and blue,
/// as nothing else there.
fn seen(machine: &Machine, screen: (usize, usize)) -> Result<Option<Seen>> {
    let shown = self::screen(machine, "camera-capsule")?;
    let green: Vec<(usize, usize)> = (screen.0 / 2..screen.0)
        .flat_map(|x| (0..80).map(move |y| (x, y)))
        .filter(|&(x, y)| {
            let [r, g, b] = shown.pixel(x, y);
            g > 90 && g > r.saturating_add(50) && g > b.saturating_add(40)
        })
        .collect();
    let ends = |of: fn(&(usize, usize)) -> usize| {
        let all = || green.iter().map(of);
        Some((all().min()?, all().max()? + 1))
    };
    Ok(ends(|p| p.0)
        .zip(ends(|p| p.1))
        .map(|((left, right), (top, below))| Seen {
            middle: (
                screen.0 - usize::midpoint(left, right),
                usize::midpoint(top, below),
            ),
            size: (right - left, below - top),
        }))
}

/// Alone in its place, as `wanted`; its edge may take a pixel more or less.
fn is_seen(machine: &Machine, screen: (usize, usize), wanted: Seen, when: &str) -> Result<()> {
    let near = |a: usize, b: usize| a.abs_diff(b) <= 1;
    let deadline = Instant::now() + DEADLINE;
    loop {
        let found = seen(machine, screen)?;
        let fits = found.is_some_and(|f| {
            near(f.middle.0, wanted.middle.0)
                && near(f.middle.1, wanted.middle.1)
                && near(f.size.0, wanted.size.0)
                && near(f.size.1, wanted.size.1)
        });
        if fits {
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "{when}, that an app films shows as {found:?}, not {wanted:?}"
        );
        pause::look_again(Duration::from_millis(100));
    }
}

/// Let again in the dock's menu, it films, and the corner says so: a capsule, then a
/// dot, which neither a fullscreen window nor the bar coming over that moves or doubles.
/// Under the pointer it is the capsule, and its menu stops the app for now: it is asked
/// about when it wants to again.
fn says_who_films(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
    pictures: &Path,
) -> Result<()> {
    let shot = |name: &str| {
        self::screen(machine, "camera-in-use")?.write_png(&pictures.join(format!("{name}.png")))
    };
    let point = |from: usize, y: i32| -> Result<()> {
        let at = (i32::try_from(screen.0 - from)?, y);
        drag(qmp, screen, at, at, false)
    };
    let tile = tile(shell, screen, "test-app")?;
    let menu = shell_menu(shell, "DockMenu open", || right_click(qmp, screen, tile))?;
    until_shell_says(shell, "DockMenu closed", || {
        click(qmp, screen, menu.row("Camera")?, 1)
    })?;
    until_kept(shell, "camera allow")?;
    park(qmp, screen)?;
    let dot = shell_mark(shell, DOT)?;
    let film = until_shell_says(shell, CAPSULE, || {
        let film = Film::start(shell, "films-in-use", "film")?;
        film.sees()?;
        Ok(film)
    })?;
    is_seen(machine, screen, AS_CAPSULE, "as it begins")?;
    shot("in-use")?;
    dot.again()?;
    is_seen(machine, screen, AS_DOT, "a moment later")?;
    shot("in-use-dot")?;

    // Away from the edge that brings the bar.
    point(200, 200)?;
    keys(qmp, &["meta_l+f"])?;
    pause::on_purpose(Duration::from_millis(600), "the window is over the bar");
    is_seen(machine, screen, AS_DOT, "over a fullscreen window")?;
    shot("in-use-fullscreen")?;
    // A click on the dot there is the window's.
    let opened = shell_count(shell, "InUse open")?;
    click(qmp, screen, (i32::try_from(screen.0)? - 16, 16), 1)?;
    point(200, 200)?;
    // With the bar over the window it is the same dot, and gets the pointer.
    until_shell_says(shell, CAPSULE, || point(16, 0))?;
    ensure!(
        shell_count(shell, "InUse open")? == opened,
        "the dot took a click meant for the window below it"
    );
    is_seen(machine, screen, AS_CAPSULE, "under the pointer")?;
    shot("in-use-bar-over-fullscreen")?;
    let at = (i32::try_from(screen.0)? - 16, 16);
    shell_menu(shell, "InUse open", || click(qmp, screen, at, 1))?;
    shot("in-use-menu-fullscreen")?;
    until_shell_says(shell, "InUse closed", || keys(qmp, &["esc"]))?;
    until_shell_says(shell, DOT, || point(200, 200))?;
    keys(qmp, &["meta_l+f"])?;
    pause::on_purpose(
        Duration::from_millis(600),
        "the window is back in its place",
    );
    is_seen(machine, screen, AS_DOT, "out of fullscreen")?;
    nothing_hides_it(shell, machine, screen)?;

    let menu = shell_menu(shell, "InUse open", || click(qmp, screen, at, 1))?;
    shot("in-use-menu")?;
    let asked = shell_count(shell, ASKS)?;
    let closed = shell_mark(shell, "InUse closed")?;
    let gone = shell_mark(shell, "in use: nothing to be seen")?;
    until_shell_says(shell, NOT_IN_USE, || {
        click(qmp, screen, menu.row("Stop test-app")?, 1)?;
        film.until("ENDED")
    })?;
    let stopped = Instant::now();
    shot("in-use-stopped")?;
    // Trying again by itself it gets nothing, and nobody is asked.
    Film::start(shell, "films-by-itself", "film")?.saw_nothing()?;
    ensure!(
        stopped.elapsed() < TRIES_AGAIN && shell_count(shell, ASKS)? == asked,
        "stopped, the app was asked about at once ({} ms later)",
        stopped.elapsed().as_millis()
    );
    closed.again().context("its menu stays with nobody in it")?;
    gone.again()?;
    ensure!(
        seen(machine, screen)?.is_none(),
        "the dot stays though nobody films"
    );
    until_kept(shell, "camera allow")?;
    pause::on_purpose(
        TRIES_AGAIN.saturating_sub(stopped.elapsed()),
        "it is no try by itself any more",
    );
    let film = asks(shell, "films-stopped")?;
    keys(qmp, &DENY)?;
    film.saw_nothing()?;
    until_kept(shell, "camera deny")?;
    say!(
        "  ok: while an app films one dot says so, in one place, over a fullscreen window too; \
         its menu stops the app, which is asked about the next time"
    );
    Ok(())
}

/// Neither a window that says it leaves fullscreen and does not, nor one behind that
/// goes over the screen, hides that an app films. A shell started anew shows it, too.
fn nothing_hides_it(shell: &Shell, machine: &Machine, screen: (usize, usize)) -> Result<()> {
    for how in ["stays", "behind"] {
        shell.capture(&format!(
            "systemd-run --user --quiet --collect --unit=covers-{how} \
                 -p SyslogIdentifier=covers-{how} /run/t/beize-testclient --covers {how}; \
             for i in $(seq 50); do journalctl --user -b -t covers-{how} -o cat | grep -q done \
                 && break; sleep 0.2; [ $i -lt 50 ]; done"
        ))?;
        pause::on_purpose(Duration::from_millis(600), "the shell has heard of it");
        is_seen(
            machine,
            screen,
            AS_DOT,
            &format!("with a window that {how}"),
        )?;
        shell.capture(&format!("systemctl --user stop covers-{how}"))?;
    }
    say!("  ok: no window hides that an app films, by what it says or from behind");
    until_shell_says(shell, DOT, || {
        shell.capture("systemctl --user restart beize-shell")
    })?;
    is_seen(machine, screen, AS_DOT, "after a shell started anew")
}

/// Whether the camera is switched on (its light is): somebody has it open.
fn is_on(shell: &Shell) -> Result<bool> {
    let (_, lines) = shell.attempt(
        "run0 sh -c 'ls -l /proc/[0-9]*/fd 2>/dev/null | grep -c /dev/video0' | sed 's/^/OPEN /'",
    )?;
    let open = lines
        .iter()
        .find_map(|l| l.strip_prefix("OPEN ")?.parse().ok());
    let open: u32 = open.with_context(|| format!("who has the camera open: {lines:?}"))?;
    Ok(open > 0)
}

/// The question comes for a new stream; there is no image meanwhile.
fn asks<'a>(shell: &'a Shell, name: &'static str) -> Result<Film<'a>> {
    let film = until_shell_says(shell, ASKS, || Film::start(shell, name, "film"))
        .with_context(|| format!("the app said: {:?}", Film { shell, name }.said()))?;
    film.sees_nothing()?;
    Ok(film)
}

fn until_kept(shell: &Shell, answer: &str) -> Result<()> {
    shell
        .capture(&format!(
            "timeout {} sh -c 'until grep -qx \"{answer}\" {KEPT}; do sleep 0.1; done'",
            DEADLINE.as_secs()
        ))
        .with_context(|| format!("the answer is not kept as {answer:?}"))?;
    Ok(())
}

pub(in crate::vm::smoke) fn camera(paths: &Paths, installed: &Installed) -> Result<()> {
    let mut phases = Phases(Instant::now());
    let machine = desktop_machine(paths, installed, "smoke-camera")?;
    let place = paths.variant_work.join("smoke-camera-vendor");
    crate::tree::remove(&place)?;
    OLD.publish(&place)?;
    let server = Server::start(&place)?;
    let pictures = paths.root.join("build/gallery/camera");
    crate::tree::remove(&pictures)?;
    fs::create_dir_all(&pictures)?;
    let shell = desktop_boot(&machine)?;
    let mut journal = JournalOnFailure {
        shell: &shell,
        passed: false,
    };
    let qmp = &machine.qmp();
    let screen = screen_size(&machine)?;
    sign_in(&shell, &machine, qmp)?;
    shell.capture("run0 modprobe vivid n_devs=1 node_types=0x1; run0 udevadm settle")?;
    shell.capture(&catalog(server.url().trim_end_matches('/')))?;
    works(&shell, "install test-app", "test-app 1.0 is installed")?;
    shell.capture(
        "d=~/.local/share/beize-apps/test-app; mkdir -p $d; \
         cp /run/t/beize-camera-asker $d/asker; cp /run/t/beize-film $d/film; \
         chmod 755 $d/asker $d/film",
    )?;
    park(qmp, screen)?;
    phases.done("boot, sign-in and the app");

    // An app whose recipe says nothing of a camera does not even reach the
    // portal's part for it.
    open(&shell, "first", "")?;
    placed(&shell, "test-app", 1)?;
    let lines = Film::start(&shell, "films-never", "film")?.until("ASKER")?;
    ensure!(
        !lines.iter().any(|l| l.starts_with("ANSWER")),
        "an app without the right to a camera was answered: {lines:?}"
    );
    shell.capture("systemctl --user stop first.service")?;
    ended(&shell)?;
    shell.capture(
        "run0 sed -i 's/^sound = .*/&\\ncamera = \"The test films\"/' /run/vendor/test-app.toml",
    )?;
    open(&shell, "second", "")?;
    placed(&shell, "test-app", 2)?;
    say!("  ok: an app whose recipe names no camera gets nothing of the portal's");

    // Looking asks nobody, and shows the camera alone.
    let lines = Film::start(&shell, "looks", "")?.until("LOOKED")?;
    let cameras = lines.iter().filter(|l| l.starts_with("CAMERA ")).count();
    // What there is no connection without: PipeWire, itself, and what makes its
    // stream.
    let other = lines
        .iter()
        .filter_map(|l| l.strip_prefix("SEES "))
        .filter(|l| {
            !["Core ", "Client ", "Factory client-node"]
                .iter()
                .any(|n| l.starts_with(n))
        });
    let clients = lines
        .iter()
        .filter(|l| l.starts_with("SEES Client "))
        .count();
    ensure!(
        cameras == 1 && clients <= 1 && other.count() == 0,
        "the app should see the one camera and nothing else: {lines:?}"
    );
    ensure!(
        shell_count(&shell, ASKS)? == 0,
        "the person was asked though the app only looked"
    );
    // It tried to delete all it sees, which would take it from everybody.
    let refused = lines.iter().filter(|l| l.starts_with("ERROR ")).count();
    let look = Film::start(&shell, "looks-again", "")?.until("LOOKED")?;
    ensure!(
        refused >= 3
            && ["CAMERA ", "SEES Factory "]
                .iter()
                .all(|w| look.iter().any(|l| l.starts_with(w))),
        "an app deleted the camera or what makes streams, for everybody: {lines:?}, then {look:?}"
    );
    say!(
        "  ok: an app finds the camera without a question, nothing else, and can delete none of it: {lines:?}"
    );

    // A connection that says it is this app's and does not come from what
    // PipeWire knows as the portal is ended: it would see everything.
    let lines = shell.capture(
        "timeout 10 /run/t/beize-film as io.beize.app.test-app > ~/as; \
         test $? != 124; grep '^ERROR 0' ~/as",
    )?;
    ensure!(!lines.is_empty(), "it was not ended");
    say!("  ok: a connection only said to be an app's is ended: {lines:?}");

    let film = asks(&shell, "films-first")?;
    ensure!(!is_on(&shell)?, "the camera is on before the answer");
    let shot = |name: &str| -> Result<()> {
        self::screen(&machine, "camera")?.write_png(&pictures.join(format!("{name}.png")))
    };
    shot("light")?;
    set_dark(&shell, qmp, screen, true)?;
    pause::on_purpose(AHEAD, "a picture of the question in the dark");
    shot("dark")?;
    set_dark(&shell, qmp, screen, false)?;
    // Return alone says nothing: no button is picked.
    keys(qmp, &["ret"])?;
    film.sees_nothing()?;
    until_shell_says(&shell, "camera: test-app: not now", || keys(qmp, &["esc"]))?;
    film.saw_nothing()?;
    let (_, kept) = shell.attempt(&format!("cat {KEPT}"))?;
    ensure!(
        kept.iter().all(|l| !l.starts_with("camera")),
        "\"not now\" was kept: {kept:?}"
    );
    say!("  ok: an app that films waits without an image; Escape sends it away");

    // Allowed once, what waited films; WirePlumber anew forgets nothing.
    let film = asks(&shell, "films-second")?;
    ensure!(
        shell_count(&shell, IN_USE)? == 0,
        "the bar says that an app films that waits for its answer"
    );
    let at = Instant::now();
    until_shell_says(&shell, IN_USE, || {
        keys(qmp, &ONCE)?;
        film.sees()
    })?;
    let took = at.elapsed();
    ensure!(
        is_on(&shell)?,
        "the app films, and nobody has the camera open"
    );
    let start = shell.capture(&format!("systemctl show -P InvocationID {SANDBOX}"))?;
    until_kept(&shell, &format!("camera once {}", start[0]))?;
    let asked = shell_count(&shell, ASKS)?;
    // The microphone is a question of its own.
    let (_, kept) = shell.attempt(&format!("cat {KEPT}"))?;
    ensure!(
        kept.iter().all(|l| !l.starts_with("microphone")),
        "the yes for the camera is one for the microphone: {kept:?}"
    );
    say!(
        "  ok: \"Allow Once\", and what waited films ({} ms later at most)",
        took.as_millis()
    );

    // Taken back while it films.
    let tile = tile(&shell, screen, "test-app")?;
    let menu = shell_menu(&shell, "DockMenu open", || right_click(qmp, screen, tile))?;
    let at = Instant::now();
    until_shell_says(&shell, NOT_IN_USE, || {
        until_shell_says(&shell, "DockMenu closed", || {
            click(qmp, screen, menu.row("Camera")?, 1)
        })?;
        film.until("ENDED")
    })?;
    until_kept(&shell, "camera deny")?;
    let deadline = Instant::now() + DEADLINE;
    while is_on(&shell)? {
        ensure!(
            Instant::now() < deadline,
            "the camera stays on after the no"
        );
        pause::look_again(Duration::from_millis(200));
    }
    say!(
        "  time: the camera is off {} ms after the no",
        at.elapsed().as_millis()
    );
    let film = Film::start(&shell, "films-third", "film")?;
    film.saw_nothing()?;
    ensure!(
        shell_count(&shell, ASKS)? == asked,
        "allowed once or told no, the app was asked about again"
    );
    say!("  ok: taken back in the dock's menu, filming ends, and the app is not asked about again");
    says_who_films(&shell, &machine, qmp, screen, &pictures)?;
    park(qmp, screen)?;

    // Answered no in the question itself, after the app was removed and came
    // anew: its answers went with it.
    shell.capture("systemctl --user stop second.service")?;
    ended(&shell)?;
    works(&shell, "remove test-app", "test-app is removed")?;
    works(&shell, "install test-app", "test-app 1.0 is installed")?;
    open(&shell, "third", "")?;
    placed(&shell, "test-app", 3)?;
    let film = asks(&shell, "films-fourth")?;
    // WirePlumber starts anew: what it knew is gone, and no image comes.
    shell.capture("systemctl --user restart wireplumber")?;
    film.saw_nothing()?;
    // It looks for the cameras first, 0.8 s and more: an app that films
    // before it has found one has nothing to ask for.
    shell.capture(
        "for i in $(seq 300); do /run/t/pw-cli ls Node | grep -q Video/Source && break; \
         sleep 0.1; [ $i -lt 300 ]; done",
    )?;
    // It looks for the cameras first, 0.8 s and more: an app that films
    // before it has found one has nothing to ask for.
    shell.capture(
        "for i in $(seq 300); do /run/t/pw-cli ls Node | grep -q Video/Source && break; \
         sleep 0.1; [ $i -lt 300 ]; done",
    )?;
    let film = asks(&shell, "films-fifth")?;
    keys(qmp, &DENY)?;
    film.saw_nothing()?;
    until_kept(&shell, "camera deny")?;
    say!("  ok: installed anew it asks again, and \"Don't Allow\" ends it without an image");
    no_warnings(&shell)?;
    phases.done("the camera");
    journal.passed = true;
    drop(journal);
    shell.stop()?;
    remove_screens(&machine.screens)?;
    machine.remove()
}

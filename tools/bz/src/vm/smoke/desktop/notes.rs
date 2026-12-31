//! Notifications (ADR 0040): a program in the sandbox of the test's app sends
//! them, under the name of another app. The shell shows them under its own,
//! for a moment and longer under the pointer; a button and a click reach that
//! app and no other; the clock lists what was not looked at, several of one
//! behind a cover. Do Not Disturb shows nothing, and says so in the list. The pictures go to `build/gallery/notifications`, light and
//! dark, for the design.

use super::gallery::set_dark;
use super::vendor::{OLD, SANDBOX, catalog, works};
use super::*;
use crate::vm::serve::Server;

const LOG: &str = "/run/beize-notifier.log";
/// A moment for the picture: it has come, or its buttons are open.
const SETTLE: Duration = Duration::from_millis(700);
/// One goes after 5 s (`notes::STAYS`); longer than that.
const LONGER: Duration = Duration::from_secs(7);
const GONE: &str = "no notification on the screen";

/// Unlocking, no frame blurs much: the lock screen's glass goes in parts, each
/// blurred on its own, and all glass takes turns. Until 0.5.166 a frame
/// blurred up to 0.81 MP of this screen's 1.02, now 0.32, and on the owner's PC
/// every sixth frame of an unlock was late. The most, not the median: that
/// goes with how many frames the VM draws.
fn unlocking_blurs_little(shell: &Shell, screen: (usize, usize)) -> Result<()> {
    let since = "journalctl --user -b -u beize-compositor.service -o cat | tac \
                 | sed '/^animation: cover goes$/q' | tac";
    let lines = shell.capture(&format!(
        "for i in $(seq 100); do {since} | grep -q '^pacing: ' && break; sleep 0.2; \
         [ $i -lt 100 ]; done; {since} | grep '^pacing: ' | head -n 1"
    ))?;
    let pacing = lines
        .iter()
        .find(|l| l.starts_with("pacing: "))
        .context("the unlocking was not summed up")?;
    let blurred: f64 = pacing
        .split_once("; blurred median ")
        .and_then(|(_, rest)| {
            rest.split_once(" MP, max ")?
                .1
                .split(';')
                .next()?
                .parse()
                .ok()
        })
        .with_context(|| format!("no blurred area in {pacing:?}"))?;
    let all = (screen.0 * screen.1) as f64 / 1e6;
    ensure!(
        blurred < all * 0.42,
        "unlocking blurred up to {blurred} MP a frame of the screen's {all}: {pacing}"
    );
    say!("  ok: unlocking blurs up to {blurred} MP a frame of the screen's {all}");
    Ok(())
}

/// Has the app send one, and stay to hear of it, as the unit `name`.
fn sends(shell: &Shell, name: &str, what: &str) -> Result<()> {
    shell.capture(&format!(
        "p=$(systemctl show -P MainPID {SANDBOX}); \
         run0 sh -c 'systemd-run --quiet --collect --unit=beize-notifier-{name} -p SyslogIdentifier=beize-notifier \
             -p StandardOutput=append:{LOG} -p StandardError=append:{LOG} \
             chroot --userspec=1000:1000 /proc/'$p'/root \
             env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus \
             /home/smoke/notifier send {what}'"
    ))?;
    Ok(())
}

/// Sends one and waits until the shell has it, `how`: shown, or listed.
fn comes(shell: &Shell, id: u32, what: &str, how: &str) -> Result<()> {
    let line = format!("notification {id} from test-app: {how}");
    until_shell_says(shell, &line, || sends(shell, &format!("n{id}"), what)).map_err(|e| {
        anyhow!(
            "{e}; the app heard {:?}",
            shell.capture(&format!("cat {LOG}"))
        )
    })
}

/// The `id`th there is, of the program `app`, without a sandbox: a click on
/// it means nothing to it.
fn of_app(shell: &Shell, app: &str, id: u32) -> Result<()> {
    let line = format!("notification {id} from {app}: shown");
    until_shell_says(shell, &line, || {
        shell.capture(&format!(
            "systemd-run --user --quiet --unit='app-{app}@{id}.service' -p SyslogIdentifier=ends-at-once \
             busctl --user -- call org.freedesktop.Notifications /org/freedesktop/Notifications \
             org.freedesktop.Notifications Notify susssasa{{sv}}i {app} 0 '' 'New' 'More' 0 0 -1"
        ))
    })?;
    Ok(())
}

/// Presses the card of `app` on the lock screen, up since `since`.
fn presses_card(
    shell: &Shell,
    qmp: &Path,
    screen: (usize, usize),
    since: &str,
    app: &str,
) -> Result<()> {
    let said = shell.capture(&format!(
        "timeout {} sh -c 'until journalctl --user -b -t beize-login-ui -o cat --after-cursor=\"{since}\" \
         | grep \"^lock: what came lies at .*{app} \" | tail -n 1 | grep .; do sleep 0.1; done'",
        SCREEN_TIMEOUT.as_secs()
    ))?;
    pause::on_purpose(SETTLE, "its card has come");
    let at = said.iter().flat_map(|line| {
        let words = line.trim_start_matches("lock: what came lies at ");
        words.split(" | ").filter_map(|one| one.split_once(' '))
    });
    let at = at.clone().find(|(of, _)| *of == app);
    let (x, y) = at
        .and_then(|(_, at)| at.split_once(','))
        .with_context(|| format!("the lock screen has no card of {app}: {said:?}"))?;
    click(qmp, screen, (x.parse()?, y.parse()?), 1)?;
    let line = format!("lock: what came from {app} opens once unlocked");
    shell.capture(&format!(
        "timeout {} sh -c 'until journalctl --user -b -t beize-login-ui -o cat --after-cursor=\"{since}\" \
         | grep -qx \"{line}\"; do sleep 0.1; done'",
        SCREEN_TIMEOUT.as_secs()
    ))?;
    Ok(())
}

/// The app heard `line`.
fn hears(shell: &Shell, line: &str) -> Result<()> {
    let (status, lines) = shell.attempt(&format!(
        "timeout {} sh -c 'until grep -qx \"{line}\" {LOG}; do sleep 0.1; done'; r=$?; cat {LOG}; (exit $r)",
        SCREEN_TIMEOUT.as_secs()
    ))?;
    ensure!(
        status == 0,
        "the app did not hear {line:?} but only {lines:?}"
    );
    Ok(())
}

/// Where on the screen the shell last said something lies in a window of its
/// own at the top right, `lines` having begun with `what`: every place after
/// that, in the order it was said.
pub(super) fn places(shell: &Shell, screen: (usize, usize), what: &str) -> Result<Vec<(i32, i32)>> {
    let line = shell
        .capture(&format!(
            "journalctl --user -b -u beize-shell -o cat | grep -F '{what}' | tail -n 1"
        ))?
        .pop()
        .with_context(|| format!("the shell never said {what:?}"))?;
    let said = line
        .split_once(what)
        .and_then(|(_, rest)| rest.split_once(':'))
        .with_context(|| format!("no places: {line}"))?;
    let width: i32 = said.0.trim().parse()?;
    /// The space at the bar's end (`bar::MARGIN`), and the bar.
    const MARGIN: i32 = 20;
    const BAR: i32 = 32;
    let left = i32::try_from(screen.0)? - MARGIN - width;
    let places = said
        .1
        .split(|c: char| c.is_whitespace() || matches!(c, '[' | ']' | '|'))
        .filter_map(|word| {
            let (x, y) = word.split_once(',')?;
            Some((left + x.parse::<i32>().ok()?, BAR + y.parse::<i32>().ok()?))
        });
    Ok(places.collect())
}

/// Waits until the shell says its list is as `said` (extended regular
/// expression), at rest.
fn lists(shell: &Shell, said: &str) -> Result<Vec<String>> {
    let last =
        "journalctl --user -b -u beize-shell -o cat | grep -F 'notification list in ' | tail -n 1";
    let (status, line) = shell.attempt(&format!(
        "timeout {} sh -c \"until {last} | grep -qE '{said}'; do sleep 0.1; done\"; r=$?; {last}; (exit $r)",
        SCREEN_TIMEOUT.as_secs()
    ))?;
    ensure!(status == 0, "the list is not {said:?} but {line:?}");
    Ok(line)
}

pub(super) fn clock(shell: &Shell) -> Result<(i32, i32)> {
    let line = shell
        .capture(
            "journalctl --user -b -u beize-shell -o cat | grep -F 'menu bar clock: ' | tail -n 1",
        )?
        .pop()
        .context("the shell never said where its clock is")?;
    let (x, y) = line
        .rsplit_once(' ')
        .and_then(|(_, at)| at.split_once(','))
        .with_context(|| format!("no place: {line}"))?;
    Ok((x.parse()?, y.parse()?))
}

pub(in crate::vm::smoke) fn notifications(paths: &Paths, installed: &Installed) -> Result<()> {
    let mut phases = Phases(Instant::now());
    let machine = desktop_machine(paths, installed, "smoke-notifications")?;
    let place = paths.variant_work.join("smoke-notifications-vendor");
    crate::tree::remove(&place)?;
    OLD.publish(&place)?;
    let server = Server::start(&place)?;
    let pictures = paths.root.join("build/gallery/notifications");
    crate::tree::remove(&pictures)?;
    fs::create_dir_all(&pictures)?;
    let shell = desktop_boot(&machine)?;
    let mut journal = JournalOnFailure {
        shell: &shell,
        passed: false,
    };
    let qmp = machine.qmp();
    let screen = screen_size(&machine)?;
    sign_in(&shell, &machine, &qmp)?;
    shell.capture(&catalog(server.url().trim_end_matches('/')))?;
    works(&shell, "install test-app", "test-app 1.0 is installed")?;
    // As the dock starts it: what its starter says is the app's too.
    shell.capture(
        "systemd-run --user --quiet --collect -p SyslogIdentifier=first \
         --unit='app-test\\x2dapp@1.service' beize-app run test-app",
    )?;
    placed(&shell, "test-app", 1)?;
    shell.capture(
        "cp /run/t/beize-notifier ~/.local/share/beize-apps/test-app/notifier; \
         chmod 755 ~/.local/share/beize-apps/test-app/notifier; \
         systemd-run --user --quiet --unit=listener -p SyslogIdentifier=listener /run/t/beize-notifier listen",
    )?;
    park(&qmp, screen)?;
    phases.done("boot, sign-in and the app");
    let shot = |name: &str| -> Result<()> {
        pause::on_purpose(SETTLE, "a picture of it");
        self::screen(&machine, "notifications")?.write_png(&pictures.join(format!("{name}.png")))
    };

    // It comes under the app's own name, whatever it claims, and goes though
    // it asked to stay.
    let mia = "Mia \"Are we still on for tonight? I booked a table for eight.\" web.example Reply \"Mark as Read\"";
    until_shell_says(&shell, GONE, || {
        comes(&shell, 1, mia, "shown")?;
        shot("comes-light")
    })?;
    say!("  ok: a notification comes under the app's own name and goes by itself");

    // Under the pointer it stays, and its button reaches the app.
    comes(&shell, 2, mia, "shown")?;
    pause::on_purpose(SETTLE, "it has come");
    let [card, cross, reply, _] = places(&shell, screen, "notifications in ")?[..] else {
        bail!("not one card with a cross and two buttons");
    };
    let gone = shell_count(&shell, GONE)?;
    click(&qmp, screen, card, 0)?;
    shot("buttons-light")?;
    pause::on_purpose(LONGER, "longer than one stays by itself");
    ensure!(
        shell_count(&shell, GONE)? == gone,
        "it went from under the pointer"
    );
    // An answer is typed right there, the pointer elsewhere meanwhile, and
    // another of the app's does not take its place; Escape lets it be.
    until_shell_says(&shell, "notification: an answer begins", || {
        click(&qmp, screen, reply, 1)
    })?;
    park(&qmp, screen)?;
    keys(&qmp, &["o", "h", "esc"])?;
    // Its window has the keyboard again, though the card is still there.
    pause::on_purpose(SETTLE, "the keyboard goes back");
    for part in [
        &["t", "o", "u", "c", "h"][..],
        &["spc", "b", "a", "c", "k", "ret"],
    ] {
        keys(&qmp, part)?;
        pause::on_purpose(Duration::from_millis(300), "a hand is no faster");
    }
    let (status, _) = shell.attempt(&format!(
        "timeout {} sh -c 'until find ~ -name back | grep -q .; do sleep 0.1; done'",
        SCREEN_TIMEOUT.as_secs()
    ))?;
    ensure!(
        status == 0,
        "after an answer let be, the window has no keyboard"
    );
    click(&qmp, screen, card, 0)?;
    pause::on_purpose(SETTLE, "its cross shows");
    until_shell_says(&shell, GONE, || click(&qmp, screen, cross, 1))?;
    hears(&shell, "NotificationClosed 2 2")?;
    park(&qmp, screen)?;
    comes(&shell, 3, mia, "shown")?;
    pause::on_purpose(SETTLE, "it has come");
    click(&qmp, screen, card, 0)?;
    pause::on_purpose(SETTLE, "its buttons are open");
    until_shell_says(&shell, "notification: an answer begins", || {
        click(&qmp, screen, reply, 1)
    })?;
    park(&qmp, screen)?;
    shot("reply-empty-light")?;
    keys(&qmp, &["o", "k"])?;
    shot("reply-light")?;
    pause::on_purpose(LONGER, "longer than one stays by itself");
    until_shell_says(&shell, "notification 3: answered", || keys(&qmp, &["ret"]))?;
    hears(&shell, "NotificationReplied 3 ok")?;
    hears(&shell, "NotificationClosed 3 2")?;
    say!("  ok: it stays under the pointer, and an answer typed into it reaches the app");
    // The other button.
    comes(&shell, 4, mia, "shown")?;
    pause::on_purpose(SETTLE, "it has come");
    click(&qmp, screen, card, 0)?;
    pause::on_purpose(SETTLE, "its buttons are open");
    let read = places(&shell, screen, "notifications in ")?[3];
    click(&qmp, screen, read, 1)?;
    hears(&shell, "ActionInvoked 4 1")?;
    hears(&shell, "NotificationClosed 4 2")?;
    hears(&shell, "ActivationToken 4 (long)")?;
    say!("  ok: a button pressed reaches the app");
    park(&qmp, screen)?;

    // Another program can neither close it nor hear of it.
    comes(&shell, 5, "First \"\" \"\"", "shown")?;
    let closed = shell.capture("/run/t/beize-notifier close 5")?;
    ensure!(closed == ["CLOSED"], "closing another's: {closed:?}");
    pause::on_purpose(SETTLE, "it would go");
    let [card, cross] = places(&shell, screen, "notifications in ")?[..] else {
        bail!("another program closed it, or it is not one card with a cross");
    };
    click(&qmp, screen, card, 0)?;
    pause::on_purpose(SETTLE, "its cross shows");
    click(&qmp, screen, cross, 1)?;
    hears(&shell, "NotificationClosed 5 2")?;
    let lines = shell.capture("journalctl --user -b -t listener -o cat")?;
    ensure!(
        lines.iter().any(|l| l == "LISTENS")
            && !lines
                .iter()
                .any(|l| l.contains("Notification") || l.contains("Action")),
        "another program hears what became of the app's: {lines:?}"
    );
    say!("  ok: another program neither closes it nor hears of it");
    park(&qmp, screen)?;
    phases.done("on the screen");

    // The list: the first, which nobody looked at, with those that follow.
    let page =
        |n: u32| format!("\"Review {n}\" \"Update the fonts to their new versions\" code.example");
    for id in 6..9 {
        comes(&shell, id, &page(id), "shown")?;
    }
    let clock = clock(&shell)?;
    until_shell_says(&shell, "Notifications open", || {
        click(&qmp, screen, clock, 1)
    })?;
    park(&qmp, screen)?;
    lists(&shell, ": test-app of 3 [0-9,]+ \\| test-app [0-9,]+$")?;
    shot("list-light")?;
    let [stack, single] = places(&shell, screen, "notification list in ")?[..] else {
        bail!("not a stack and a single one");
    };
    // Under the pointer the app's buttons, here too.
    click(&qmp, screen, single, 0)?;
    lists(&shell, "\\| test-app [0-9,]+ \\[[0-9,]+ [0-9,]+\\]$")?;
    shot("list-pointer-light")?;
    click(&qmp, screen, stack, 0)?;
    shot("list-cover-light")?;
    // The cover goes, and its three come out; closed, it is there again.
    let three = ": head [0-9, ]+ \\| (test-app opened [0-9,]+ \\| ){3}test-app [0-9,]+$";
    click(&qmp, screen, stack, 1)?;
    pause::on_purpose(Duration::from_millis(60), "they are on their way");
    self::screen(&machine, "notifications")?.write_png(&pictures.join("list-opening-light.png"))?;
    lists(&shell, three)?;
    shot("list-opened-light")?;
    // Its head: the cross says what it does, and "Show Less" brings the cover.
    let head = places(&shell, screen, "notification list in ")?;
    click(&qmp, screen, head[1], 0)?;
    shot("list-head-light")?;
    click(&qmp, screen, head[0], 1)?;
    lists(&shell, ": test-app of 3 [0-9,]+ \\| test-app [0-9,]+$")?;
    until_shell_says(&shell, "Notifications closed", || keys(&qmp, &["esc"]))?;
    until_shell_says(&shell, "Notifications open", || {
        click(&qmp, screen, clock, 1)
    })?;
    lists(&shell, ": test-app of 3 ")?;
    click(&qmp, screen, stack, 1)?;
    lists(&shell, three)?;
    let opened = places(&shell, screen, "notification list in ")?;
    // A click on one is the app's, and closes the list.
    until_shell_says(&shell, "Notifications closed", || {
        click(&qmp, screen, opened[2], 1)
    })?;
    hears(&shell, "ActionInvoked 8 default")?;
    say!("  ok: the clock lists what came, an app's or page's behind a cover that opens");
    // A button there reaches the app, and the list stays.
    until_shell_says(&shell, "Notifications open", || {
        click(&qmp, screen, clock, 1)
    })?;
    lists(&shell, ": test-app of 2 ")?;
    let single = places(&shell, screen, "notification list in ")?[1];
    click(&qmp, screen, single, 0)?;
    lists(&shell, "\\]$")?;
    let read = places(&shell, screen, "notification list in ")?[3];
    click(&qmp, screen, read, 1)?;
    hears(&shell, "ActionInvoked 1 1")?;
    lists(&shell, ": test-app of 2 [0-9,]+$")?;
    // An answer there: the first Escape is its own, not the list's.
    let answers = || -> Result<()> {
        click(
            &qmp,
            screen,
            places(&shell, screen, "notification list in ")?[0],
            0,
        )?;
        lists(&shell, ": test-app [0-9,]+ \\[")?;
        let reply = places(&shell, screen, "notification list in ")?[1];
        until_shell_says(&shell, "notification: an answer begins", || {
            click(&qmp, screen, reply, 1)
        })
    };
    comes(&shell, 9, mia, "listed, in its place something is open")?;
    lists(
        &shell,
        ": test-app [0-9,]+( \\[.*\\])? \\| test-app of 2 [0-9,]+$",
    )?;
    answers()?;
    keys(&qmp, &["n", "o", "esc"])?;
    lists(&shell, ": test-app [0-9,]+ \\| test-app of 2 [0-9,]+$")?;
    park(&qmp, screen)?;
    answers()?;
    park(&qmp, screen)?;
    keys(&qmp, &["h", "i"])?;
    shot("list-reply-light")?;
    keys(&qmp, &["ret"])?;
    hears(&shell, "NotificationReplied 9 hi")?;
    lists(&shell, ": test-app of 2 [0-9,]+$")?;
    // The cross of a cover takes all behind it.
    let cover = places(&shell, screen, "notification list in ")?[0];
    click(&qmp, screen, cover, 0)?;
    /// From a card's middle to its cross.
    const CROSS: (i32, i32) = (-170, -29);
    click(&qmp, screen, (cover.0 + CROSS.0, cover.1 + CROSS.1), 1)?;
    hears(&shell, "NotificationClosed 6 2")?;
    hears(&shell, "NotificationClosed 7 2")?;
    until_shell_says(&shell, "Notifications closed", || keys(&qmp, &["esc"]))?;
    park(&qmp, screen)?;
    comes(&shell, 10, mia, "shown")?;
    say!("  ok: in the list too a button reaches the app, and a cover goes with all behind it");
    // A white window behind it: its heading still reads.
    shell.capture(
        "systemd-run --user --quiet --unit=white -p SyslogIdentifier=white \
         /run/t/beize-testclient --maximized; \
         timeout 30 sh -c 'until journalctl --user -t white -o cat | grep -q \"^configure \"; \
         do sleep 0.1; done'",
    )?;
    pause::on_purpose(SETTLE, "it fills the desktop");
    // All of them away.
    until_shell_says(&shell, "Notifications open", || {
        click(&qmp, screen, clock, 1)
    })?;
    shot("list-over-window-light")?;
    /// The cross in the list's head, from the screen's right edge.
    const CLEAR: (i32, i32) = (20 + 14, 32 + 12 + 14);
    until_shell_says(&shell, "notifications cleared", || {
        click(
            &qmp,
            screen,
            (i32::try_from(screen.0)? - CLEAR.0, CLEAR.1),
            1,
        )
    })?;
    park(&qmp, screen)?;
    shot("list-empty-light")?;
    hears(&shell, "NotificationClosed 10 2")?;
    until_shell_says(&shell, "Notifications closed", || keys(&qmp, &["esc"]))?;
    phases.done("the list");

    // Do Not Disturb: listed, not shown; as long as it is on, below a cover
    // that says so.
    open_control_center(&shell, &qmp, screen)?;
    let quiet = control(&shell, screen, "quiet")?;
    until_shell_says(&shell, "do not disturb true", || {
        click(&qmp, screen, quiet, 1)
    })?;
    shot("quiet-light")?;
    close_control_center(&shell, &qmp)?;
    for id in 11..13 {
        comes(&shell, id, mia, "listed, do not disturb")?;
    }
    until_shell_says(&shell, "Notifications open", || {
        click(&qmp, screen, clock, 1)
    })?;
    park(&qmp, screen)?;
    lists(&shell, ": quiet of 2 [0-9,]+$")?;
    shot("list-quiet-light")?;
    until_shell_says(&shell, "Notifications closed", || keys(&qmp, &["esc"]))?;
    // The clock switches it with Alt; off, what came lies with its app's.
    for on in [false, true, false] {
        until_shell_says(&shell, &format!("do not disturb {on}"), || {
            crate::vm::console::hold(&qmp, "alt", true)?;
            click(&qmp, screen, clock, 1)?;
            crate::vm::console::hold(&qmp, "alt", false)
        })?;
    }
    until_shell_says(&shell, "Notifications open", || {
        click(&qmp, screen, clock, 1)
    })?;
    lists(&shell, ": test-app of 2 [0-9,]+$")?;
    until_shell_says(&shell, "Notifications closed", || keys(&qmp, &["esc"]))?;
    park(&qmp, screen)?;
    say!("  ok: with Do Not Disturb it is listed and not shown, below a cover until it is off");

    // A program without a sandbox has the name of its app's unit.
    let from = "notification 13 from beize-terminal: shown";
    until_shell_says(&shell, from, || {
        shell.capture(
            "systemd-run --user --quiet --unit='app-beize\\x2dterminal@9.service' -p SyslogIdentifier=ends-at-once \
             busctl --user -- call org.freedesktop.Notifications /org/freedesktop/Notifications \
             org.freedesktop.Notifications Notify susssasa{sv}i \
             Beize 0 '' 'Build finished' 'It took 6 minutes.' 0 0 -1",
        )
    })?;
    say!("  ok: one of a program that ends at once has its app's name too");

    set_dark(&shell, &qmp, screen, true)?;
    comes(&shell, 14, mia, "shown")?;
    pause::on_purpose(SETTLE, "it has come");
    let card = places(&shell, screen, "notifications in ")?[0];
    click(&qmp, screen, card, 0)?;
    shot("buttons-dark")?;
    park(&qmp, screen)?;
    until_shell_says(&shell, "Notifications open", || {
        click(&qmp, screen, clock, 1)
    })?;
    park(&qmp, screen)?;
    shot("list-dark")?;
    until_shell_says(&shell, "Notifications closed", || keys(&qmp, &["esc"]))?;
    phases.done("quiet and dark");

    // Locked, none shows, and its time does not run: it is seen after.
    let since = shell.capture(JOURNAL_HERE)?.pop().context("no time")?;
    keys(&qmp, &["meta_l+l"])?;
    lock_screen_shows(&shell, &since, 1)?;
    let gone = shell_count(&shell, GONE)?;
    comes(&shell, 15, mia, "shown")?;
    shell.capture(&format!(
        "timeout {} sh -c 'until journalctl --user -b -t beize-login-ui -o cat \
         | grep -qx \"lock: shows from which apps something came\"; do sleep 0.1; done'",
        SCREEN_TIMEOUT.as_secs()
    ))?;
    shot("locked-dark")?;
    shell.capture(
        "systemd-run --user --quiet --unit='app-beize\\x2dterminal@10.service' -p SyslogIdentifier=ends-at-once \
         busctl --user -- call org.freedesktop.Notifications /org/freedesktop/Notifications \
         org.freedesktop.Notifications Notify susssasa{sv}i \
         Beize 0 '' 'Build finished' 'It took 6 minutes.' 0 0 -1",
    )?;
    pause::on_purpose(SETTLE, "its card shows too");
    shot("locked-two-dark")?;
    // More than there is room for: they wait below, and the wheel brings them.
    for (n, app) in (17..).zip(["mail", "chat", "music"]) {
        of_app(&shell, app, n)?;
    }
    pause::on_purpose(SETTLE, "their cards show too");
    shot("locked-many-dark")?;
    for (notches, to) in [(1, 1), (5, 2), (-5, 0)] {
        let middle = (i32::try_from(screen.0 / 2)?, i32::try_from(screen.1 / 2)?);
        crate::vm::console::wheel(&qmp, screen, middle, notches)?;
        shell.capture(&format!(
            "timeout {} sh -c 'until journalctl --user -b -t beize-login-ui -o cat \
             | tail -n 1 | grep -qx \"lock: what came is scrolled to {to}\"; do sleep 0.1; done'",
            SCREEN_TIMEOUT.as_secs()
        ))?;
        shot(&format!("locked-scrolled-{to}-dark"))?;
    }
    say!("  ok: locked, the wheel scrolls through the cards of what came, no further");
    pause::on_purpose(LONGER, "longer than one stays by itself");
    ensure!(
        shell_count(&shell, GONE)? == gone,
        "a notification went while the screen was locked, seen by nobody"
    );
    until_shell_says(&shell, GONE, || {
        unlock(&shell, &qmp, &since, 1)?;
        shot("unlocked-dark")
    })?;
    unlocking_blurs_little(&shell, screen)?;
    say!("  ok: one that comes while the screen is locked shows only after");

    let led = "journalctl --user -b -u beize-shell -o cat | found -c '^unlocked for '";
    ensure!(
        shell.capture(led)? == ["0"],
        "nothing was pressed, and the password led somewhere"
    );

    // A press on its card there: the password leads to it.
    let locks = |sends: &dyn Fn() -> Result<()>| -> Result<String> {
        let since = shell.capture(JOURNAL_HERE)?.pop().context("no time")?;
        keys(&qmp, &["meta_l+l"])?;
        lock_screen_shows(&shell, &since, 1)?;
        sends()?;
        Ok(since)
    };
    let since = locks(&|| comes(&shell, 20, mia, "shown"))?;
    presses_card(&shell, &qmp, screen, &since, "test-app")?;
    shot("locked-pressed-dark")?;
    until_shell_says(&shell, "unlocked for 1 from test-app", || {
        unlock(&shell, &qmp, &since, 1)
    })?;
    hears(&shell, "ActionInvoked 20 default")?;
    // One that means nothing to its app would go unread: the list shows it.
    let since = locks(&|| of_app(&shell, "chat", 21))?;
    presses_card(&shell, &qmp, screen, &since, "chat")?;
    // It is part of the desktop that lands, not there before the bar.
    until_compositor_says(
        &shell,
        "animation: control center lands with the desktop",
        || {
            until_shell_says(&shell, "Notifications open", || {
                unlock(&shell, &qmp, &since, 1)
            })
        },
    )?;
    shot("list-unread-dark")?;
    until_shell_says(&shell, "Notifications closed", || keys(&qmp, &["esc"]))?;
    // Of several, their stack is open in the list, more than it has room for.
    let since = locks(&|| {
        for id in 22..32 {
            of_app(&shell, "mail", id)?;
        }
        Ok(())
    })?;
    presses_card(&shell, &qmp, screen, &since, "mail")?;
    until_shell_says(&shell, "unlocked for 10 from mail", || {
        unlock(&shell, &qmp, &since, 1)
    })?;
    shot("list-long-dark")?;
    let listed = |shell: &Shell| -> Result<String> {
        let line = shell.capture(
            "journalctl --user -b -u beize-shell -o cat | grep -F 'notification list in ' | tail -n 1",
        )?;
        line.into_iter()
            .next()
            .context("the shell never said its list")
    };
    let long = listed(&shell)?;
    let waits = long
        .rsplit_once("| ")
        .and_then(|(_, last)| last.strip_suffix(" wait"));
    let waits: usize = waits
        .with_context(|| format!("none waits: {long:?}"))?
        .parse()?;
    let whole = long.matches(" | ").count();
    // The eleven of mail, and behind covers or alone those of four others.
    ensure!(
        long.contains(": head ") && long.contains("| mail opened ") && whole + waits == 16,
        "not the stack it was unlocked for first: {long:?}"
    );
    say!("  ok: a press on a card of the lock screen leads there with the password");

    // More than there is room for: the wheel brings them, and no further.
    let on_list = (i32::try_from(screen.0)? - 200, 300);
    for (notches, name, said) in [
        (1, "1", format!("\\| {} wait", waits - 1)),
        (14, "end", ": .*,[0-9]+".to_owned()),
        (-14, "0", format!("\\| {waits} wait")),
    ] {
        crate::vm::console::wheel(&qmp, screen, on_list, notches)?;
        shell.capture(&format!(
            "timeout {} sh -c 'until journalctl --user -b -u beize-shell -o cat \
             | grep -F \"notification list in \" | tail -n 1 | grep -qE \"{said}$\"; do sleep 0.1; done'",
            SCREEN_TIMEOUT.as_secs()
        ))?;
        shot(&format!("list-scrolled-{name}-dark"))?;
    }
    ensure!(listed(&shell)? == long, "not back where it began");
    until_shell_says(&shell, "Notifications closed", || keys(&qmp, &["esc"]))?;
    park(&qmp, screen)?;
    say!("  ok: the wheel scrolls through a long list, no further");

    // A link nothing opens: Beize says so, not which.
    until_shell_says(&shell, "notification 32 from test-app: shown", || {
        shell.capture(&format!(
            "p=$(systemctl show -P MainPID {SANDBOX}); \
             run0 chroot --userspec=1000:1000 /proc/$p/root env \
                 BEIZE_LINKS=/run/user/1000/beize-links xdg-open mailto:tonight@web.example || true"
        ))
    })?;
    shot("link-dark")?;
    say!("  ok: a link that no app opens is said on the screen");

    // The memory is full: the kernel takes the one process, the app goes on.
    // Ended by that, it does not vanish without a word.
    const CLOSED: &str = "notification 33 from test-app: shown";
    let runs = shell.capture(&format!(
        "p=$(systemctl show -P MainPID {SANDBOX}); \
         run0 sh -c 'echo $$ | tee /sys/fs/cgroup/user.slice/user-1000.slice/*/app-test*@1000.service/cgroup.procs; \
             echo 200 > /proc/self/oom_score_adj; exec tail /dev/zero' > /dev/null 2>&1 || true; \
         journalctl -b -k -o cat | found -cE 'task_memcg=.*/app-test.*,task=tail'; \
         systemctl show -P MainPID {SANDBOX} | found -cx $p"
    ))?;
    ensure!(
        runs.ends_with(&["1".to_owned(), "1".to_owned()]) && shell_count(&shell, CLOSED)? == 0,
        "of an app that takes all memory the kernel should end one process: {runs:?}"
    );
    until_shell_says(&shell, CLOSED, || {
        shell.capture(&format!("run0 systemctl kill -s KILL {SANDBOX}"))
    })?;
    shot("memory-dark")?;
    say!("  ok: out of memory an app loses one process; ended by it, it is said");
    phases.done("locked, a link, full memory");

    // What they say is nowhere in the journal. (The commands that sent them
    // are, by run0 and systemd: of the shell and the buses alone.)
    let lines = shell.capture(
        "journalctl -b -o cat _COMM=beize-shell _COMM=xdg-dbus-proxy _COMM=dbus-broker \
         | { grep -cE 'Mia|tonight|web.example|Review' || true; }",
    );
    ensure!(
        lines.as_deref().is_ok_and(|l| l == ["0"]),
        "the journal says what a notification said: {lines:?}"
    );
    say!("  ok: the journal has no title, text or address of one");
    no_warnings(&shell)?;
    journal.passed = true;
    drop(journal);
    shell.stop()?;
    remove_screens(&machine.screens)?;
    machine.remove()
}

//! Beize updates itself (ADR 0020): it finds the next version, the person
//! restarts into it from the Beize menu, and root goes back.

use super::super::updates::{UPDATER_SAID, fetched, next_version};
use super::*;
use crate::vm::serve::Server;

/// The program a person's app is to polkit: in their session's service
/// manager, not on the serial console, which is no seat.
const AT_THE_COMPUTER: &str = "systemd-run --user --quiet --wait --pipe beize-update";
/// The firmware starts another entry first – a copy of Beize's, as a computer
/// with Windows first –, and which it started now.
const ANOTHER_FIRST: &str = "run0 sh -c 'cd /sys/firmware/efi/efivars; \
     g=8be4df61-93ca-11d2-aa0d-00e098032b8c; \
     c=$(od -An -tx2 -j4 BootCurrent-$g | tr -d \" \" | tr a-f A-F); \
     cat Boot$c-$g > Boot0F0F-$g; \
     { printf \"\\007\\000\\000\\000\\017\\017\"; tail -c +5 BootOrder-$g; } > /run/order; \
     cat /run/order > BootOrder-$g; echo BEIZE-ENTRY $c'";
const ENTRY: &str = "echo BEIZE-ENTRY $(od -An -tx2 -j4 \
     /sys/firmware/efi/efivars/BootCurrent-8be4df61-93ca-11d2-aa0d-00e098032b8c \
     | tr -d ' ' | tr a-f A-F) $(grep ^IMAGE_VERSION= /usr/lib/os-release)";

/// A boot with a root shell: the entry the firmware started and the version.
fn started(machine: &Machine) -> Result<(Shell, String, String)> {
    let shell = Shell::boot(
        machine,
        &Answers::none(),
        &crate::vm::run::DEBUG_CONSOLE_CREDENTIALS,
        false,
    )?;
    let lines = shell.capture(ENTRY)?;
    let (entry, version) = lines
        .iter()
        .find_map(|l| {
            l.strip_prefix("BEIZE-ENTRY ")?
                .split_once(" IMAGE_VERSION=")
        })
        .with_context(|| format!("no entry or version: {lines:?}"))?;
    let (entry, version) = (entry.to_owned(), version.trim_matches('"').to_owned());
    Ok((shell, entry, version))
}

/// What the updater does by itself gets the processors only when nobody else
/// wants them; and at sign-in it said how things are, before the timer.
const IN_THE_BACKGROUND: &str = "for i in $(seq 50); do \
         [ -s /run/beize-update/status ] && break; sleep 0.2; [ $i -lt 50 ]; done; \
     systemctl show -P Slice beize-update@0.service beize-update-fetch@0.service; \
     run0 systemctl start background.slice; \
     echo IDLE $(cat /sys/fs/cgroup/background.slice/cpu.idle)";
/// As if a day had passed, the owner had gone back from another version than
/// the one offered, and that were no longer on the disk.
const A_DAY_LATER: &str = "run0 sh -c '\
     sed -i -E \"s/(\\\"checked\\\":)[0-9]+/\\15/; s/(\\\"left\\\":)\\\"[^\\\"]*\\\"/\\1\\\"0.5\\\"/\" \
         /var/lib/beize-update/kept; \
     cat /var/lib/beize-update/kept; rm /boot/EFI/Linux/*_VERSION*.efi; \
     systemctl start beize-update-check.service; cat /run/beize-update/status; echo'";

/// The first sign-in only keeps the version. With an older one kept, as after
/// an update, the shell says so once, and a click opens About Beize.
fn says_it_was_updated(shell: &Shell, machine: &Machine, qmp: &Path) -> Result<()> {
    const KEPT: &str = "$HOME/.local/state/beize-shell/version";
    const SAID: &str = "notification Updated from Beize: shown";
    let screen = screen_size(machine)?;
    let version = crate::layout::OS_VERSION;
    let kept = || -> Result<()> {
        let lines = shell.capture(&format!("echo \"KEPT $(cat {KEPT})\""))?;
        ensure!(
            lines.contains(&format!("KEPT {version}")),
            "the shell should have kept {version}: {lines:?}"
        );
        Ok(())
    };
    kept()?;
    ensure!(
        shell_count(shell, SAID)? == 0,
        "the first sign-in is no update"
    );
    until_shell_says(shell, SAID, || {
        shell
            .capture(&format!(
                "printf 0.0.1 > {KEPT}; systemctl --user restart beize-shell.service"
            ))
            .map(drop)
    })?;
    pause::on_purpose(Duration::from_millis(700), "it has come");
    let card = super::notes::places(shell, screen, "notifications in ")?[0];
    click(qmp, screen, card, 0)?;
    pause::until_still(machine)?;
    screendump(qmp, &machine.screens.join("updated.png"))?;
    until_session_says(shell, "about Beize: .*", || click(qmp, screen, card, 1))?;
    until_shell_says(shell, "about Beize closed", || keys(qmp, &["esc"]))?;
    park(qmp, screen)?;
    kept()?;
    say!("  ok: after an update the shell says so, once, and a click opens About Beize");
    Ok(())
}

/// What the fetcher says of a connection it makes again (`AGAIN` there): on 2027-01-01 one of
/// a gate was refused at once, and 18000 made for it since were not.
const ONCE_MORE: &str = "run0 journalctl -b -q -o cat -t beize-update-fetch | found '^once more: '";

/// The timer's check finds nothing, and says so nowhere. Then a version is
/// there: About Beize finds and installs it, fetching only what is new; the
/// mark has its dot, the menu says "Update and Restart…", and that starts it,
/// though the firmware has another entry first. Who is not at the computer
/// may none of it. Root goes back, and the next check does not undo that.
pub(in crate::vm::smoke) fn update_by_itself(
    paths: &Paths,
    installed: &Installed,
    good: &Path,
) -> Result<()> {
    let mut phases = Phases(Instant::now());
    let mut machine = desktop_machine(paths, installed, "smoke-update-by-itself")?;
    let version = next_version();
    let place = paths.variant_work.join("smoke-update-place");
    crate::tree::remove(&place)?;
    fs::create_dir_all(&place)?;
    let server = Server::start(&place)?;
    machine.update_source = server.url();
    let shell = desktop_boot(&machine)?;
    let mut journal = JournalOnFailure {
        shell: &shell,
        passed: false,
    };
    let qmp = machine.qmp();
    sign_in(&shell, &machine, &qmp)?;
    let screen = screen_size(&machine)?;
    phases.done("boot and sign-in");
    says_it_was_updated(&shell, &machine, &qmp)?;
    phases.done("Beize was updated");

    let lines = shell.capture(IN_THE_BACKGROUND)?;
    ensure!(
        lines.iter().any(|l| l == "IDLE 1")
            && lines.iter().filter(|l| *l == "background.slice").count() == 2,
        "the updater should run in the background: {lines:?}"
    );
    let lines = shell.capture(
        "systemctl is-active beize-update-check.timer; \
         run0 systemctl start beize-update-check.service; \
         systemctl show -P Result beize-update-check.service; cat /run/beize-update/status; echo",
    )?;
    ensure!(
        lines.iter().any(|l| l == "active")
            && lines.iter().any(|l| l == "success")
            && lines.iter().any(|l| l.contains("\"checked\":")
                && !l.contains("\"ready\"")
                && !l.contains("\"failure\"")),
        "a place without a release is no failure: {lines:?}"
    );
    for asked in ["check", "install http://127.0.0.1:1/", "rollback"] {
        let (status, lines) = shell.attempt(&format!("beize-update {asked}"))?;
        ensure!(
            status != 0 && lines.iter().any(|l| l.contains("Only an administrator")),
            "beize-update {asked} from no seat was not refused (exit status {status}): {lines:?}"
        );
    }
    for asked in ["install http://127.0.0.1:1/", "rollback"] {
        let (status, lines) = shell.attempt(&format!("{AT_THE_COMPUTER} {asked}"))?;
        ensure!(
            status != 0 && lines.iter().any(|l| l.contains("Only an administrator")),
            "beize-update {asked} is root's (exit status {status}): {lines:?}"
        );
    }
    let (status, lines) = shell.attempt(&format!("{AT_THE_COMPUTER} check"))?;
    ensure!(
        status == 0 && lines.iter().any(|l| l == "Beize is up to date."),
        "the person at the computer may look for a version (exit status {status}): {lines:?}"
    );
    say!(
        "  ok: nothing newer is no failure; only the person at the computer may look, only root choose"
    );

    // One that did not start, as the updater would say it.
    let (beize, _) = bar_buttons(&shell)?;
    let dot = (usize::try_from(beize.0)? + DOT.0, DOT.1);
    pause::until_still(&machine)?;
    let without = self::screen(&machine, "update-none")?;
    until_session_says(&shell, "updates: .*fellBack.*", || {
        shell
            .capture(
                "run0 sh -c 'cd /run/beize-update && \
                 echo \"{\\\"doing\\\":\\\"nothing\\\",\\\"fellBack\\\":\\\"9.9\\\"}\" > .test && \
                 mv .test status'",
            )
            .map(drop)
    })?;
    dot_shows(&machine, &without, dot, "update-fell-back")?;
    let about = |says: &str| -> Result<()> {
        until_compositor_says(&shell, "animation: dialog appeared", || {
            let menu = shell_menu(&shell, "BeizeMenu open", || click(&qmp, screen, beize, 1))?;
            pause::until_still(&machine)?;
            screendump(&qmp, &machine.screens.join("update-menu.png"))?;
            let row = menu.row("About Beize")?;
            until_session_says(&shell, says, || click(&qmp, screen, row, 1))
        })
    };
    about("about Beize: Beize 9.9 did not start.*")?;
    pause::until_still(&machine)?;
    screendump(&qmp, &machine.screens.join("update-about-fell-back.png"))?;
    // Read: the updater takes it back.
    until_session_says(&shell, "updates: .*checked.*", || keys(&qmp, &["esc"]))?;
    say!("  ok: a version that did not start shows its dot until About Beize was read");

    for entry in fs::read_dir(good)? {
        let from = entry?.path();
        fs::copy(&from, place.join(from.file_name().context("file name")?))?;
    }
    about("about Beize: Beize is up to date.*")?;
    let clicked = Instant::now();
    until_session_says(&shell, &format!("updates: .*.ready.:.{version}..*"), || {
        keys(&qmp, &["ret"])
    })?;
    let took = clicked.elapsed();
    let (part, all) = fetched(&shell.capture(&format!("run0 {UPDATER_SAID}"))?)?;
    // Not a fault of the updater's, but of this test's network, and its cause unknown.
    for again in shell.capture(ONCE_MORE)? {
        if let Some(why) = again.strip_prefix("once more: ") {
            say!("  note: a connection of the download failed and was made again: {why}");
        }
    }
    ensure!(
        part * 10 < all,
        "the update should have fetched little: {part} of {all} KiB"
    );
    pause::until_still(&machine)?;
    screendump(&qmp, &machine.screens.join("update-about-ready.png"))?;
    until_shell_says(&shell, "about Beize closed", || keys(&qmp, &["esc"]))?;
    dot_shows(&machine, &without, dot, "update-ready")?;
    say!(
        "  ok: Check Now installed {version} in {:.1} s, fetched {part} of {all} KiB; the mark has \
         its dot",
        took.as_secs_f64()
    );
    phases.done("About Beize and the update");

    let lines = shell.capture(ANOTHER_FIRST)?;
    let entry = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-ENTRY "))
        .with_context(|| format!("no entry of the firmware's: {lines:?}"))?
        .to_owned();
    until_compositor_says(&shell, "animation: dialog appeared", || {
        let menu = shell_menu(&shell, "BeizeMenu open", || click(&qmp, screen, beize, 1))?;
        ensure!(
            !menu.has("Restart…"),
            "with a version that waits the menu still has Restart…: {:?}",
            menu.names()
        );
        let restart = menu.row("Update and Restart…")?;
        until_shell_says(&shell, "asking: Power(Restart)", || {
            click(&qmp, screen, restart, 1)
        })
    })?;
    pause::until_still(&machine)?;
    screendump(&qmp, &machine.screens.join("update-restart.png"))?;
    journal.passed = true;
    drop(journal);
    let (off, _) = shell.off_after(|| keys(&qmp, &["ret"]), POWER_OFF_TIMEOUT)?;
    ensure!(off, "Update and Restart did not restart the computer");
    let (shell, by, runs) = started(&machine)?;
    ensure!(
        runs == version && by == entry,
        "Update and Restart should start {version} by the firmware's entry {entry}: \
         {runs} runs, by {by}"
    );
    say!(
        "  ok: Update and Restart… started {version}, though the firmware has another entry first"
    );
    phases.done("restart into the update");

    // Once this start is good.
    let (status, lines) = shell.attempt(
        "systemctl is-system-running --wait; beize-update rollback && \
         varlinkctl call /run/beize-update/io.beize.Update io.beize.Update.Restart '{}'",
    )?;
    let old = crate::layout::OS_VERSION;
    ensure!(
        status == 0
            && lines
                .iter()
                .any(|l| l.contains(&format!("Beize {old} starts"))),
        "beize-update rollback failed (exit status {status}): {lines:?}"
    );
    shell.power_off()?;
    let shell = desktop_boot(&machine)?;
    let lines = shell.capture(ENTRY)?;
    ensure!(
        lines
            .iter()
            .any(|l| l.contains(&format!("IMAGE_VERSION=\"{old}\"")) || l.ends_with(old)),
        "after the rollback another version than {old} runs: {lines:?}"
    );
    let (status, lines) = shell
        .attempt("systemctl is-system-running --wait; run0 beize-update check; beize-update")?;
    ensure!(
        status == 0
            && lines.iter().any(|l| l == "Beize is up to date.")
            && !lines.iter().any(|l| l.contains("is installed")),
        "after the rollback a check should not bring {version} back (exit status {status}): \
         {lines:?}"
    );
    say!("  ok: beize-update rollback started {old} again, and a check leaves it so");
    phases.done("rollback");
    let lines = shell.capture(&A_DAY_LATER.replace("VERSION", &version))?;
    ensure!(
        lines
            .iter()
            .any(|l| l.contains(&format!("\"ready\":\"{version}\""))),
        "a day later the timer's check should have installed {version}: {lines:?}"
    );
    greeter_restarts(shell, &machine)?;
    let (shell, by, runs) = started(&machine)?;
    ensure!(
        by == entry && runs == version,
        "Update and Restart at the greeter should start {version} by the firmware's entry \
         {entry}: {runs} runs, by {by}"
    );
    say!(
        "  ok: a day later the timer's check installed {version}, and the greeter restarted into it"
    );
    phases.done("restart from the greeter");
    shell.stop()?;
    drop(server);
    fs::remove_dir_all(&place)?;
    remove_screens(&machine.screens)?;
    machine.remove()
}

/// With a version that waits the greeter's power button offers Update and
/// Restart, nobody signed in.
fn greeter_restarts(shell: Shell, machine: &Machine) -> Result<()> {
    wait_for_login_status(&shell, "the greeter shows")?;
    let (w, h) = screen_size(machine)?;
    let (right, bottom) = (i32::try_from(w)?, i32::try_from(h)?);
    let qmp = machine.qmp();
    pause::until_still(machine)?;
    click(&qmp, (w, h), (right - 40, bottom - 40), 1)?;
    let lines = shell.capture(
        "said() { run0 journalctl --no-pager -b -q -o cat _UID=$(id -u beize-greeter) \
         | grep -o 'menu rows: .*'; }; \
         for i in $(seq 50); do said > /dev/null && break; sleep 0.2; [ $i -lt 50 ]; done; \
         said | tail -n 1",
    )?;
    // "menu rows: Update and Restart 90,21 | Shut Down 90,51": the first is as
    // far below the menu's top as the second above its lower edge, the
    // button's upper one.
    let above: i32 = lines
        .iter()
        .find_map(|l| {
            let (restart, shut_down) = l.strip_prefix("menu rows: ")?.split_once(" | ")?;
            restart.starts_with("Update and Restart ").then_some(())?;
            shut_down.rsplit_once(',')?.1.trim().parse().ok()
        })
        .with_context(|| format!("the greeter does not offer Update and Restart: {lines:?}"))?;
    pause::until_still(machine)?;
    screendump(&qmp, &machine.screens.join("update-greeter.png"))?;
    let at = (right - 60, bottom - 60 - above);
    let off = shell.leaves_then(|| click(&qmp, (w, h), at, 1), POWER_OFF_TIMEOUT)?;
    ensure!(off, "the greeter's Update and Restart restarted nothing");
    Ok(())
}

/// The dot's middle (os/beize-shell, `bar`): right of the mark's button's
/// middle, and from the top.
const DOT: (usize, usize) = (11, 9);

/// Waits until the bar shows the dot, which was not in `without`.
fn dot_shows(machine: &Machine, without: &Image, (x, y): (usize, usize), name: &str) -> Result<()> {
    wait_until_screen(machine, name, |shown| {
        let (before, now) = (without.pixel(x, y), shown.pixel(x, y));
        let off = before
            .iter()
            .zip(now)
            .map(|(a, b)| a.abs_diff(b))
            .max()
            .unwrap_or(0);
        ensure!(
            off >= INK_FROM,
            "no dot at the mark ({x}, {y}): {now:?}, {before:?} before"
        );
        Ok(())
    })?;
    screendump(&machine.qmp(), &machine.screens.join(format!("{name}.png")))
}

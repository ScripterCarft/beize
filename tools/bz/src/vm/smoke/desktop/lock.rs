//! The session locked and unlocked (ADR 0036 §1.5): Super+L locks at once;
//! nothing of the desktop shows, its keys do nothing; a wrong password and
//! a lock screen that crashes leave it locked, the right one brings the
//! desktop back.

use super::*;

/// What is typed wrongly at the lock screen.
const WRONG: &str = "wrong-pw2";

/// Waits for the lock screen, the `count`th since `since`: from its first
/// picture on it has the keyboard.
pub(super) fn lock_screen_shows(shell: &Shell, since: &str, count: usize) -> Result<()> {
    said_since(shell, since, "panel shown lock .*", count, SCREEN_TIMEOUT)?;
    Ok(())
}

/// Types the owner's password at the lock screen, unlocking for the
/// `count`th time since `since`.
pub(super) fn unlock(shell: &Shell, qmp: &Path, since: &str, count: usize) -> Result<()> {
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    said_since(shell, since, "unlocked", count, SCREEN_TIMEOUT)?;
    Ok(())
}

/// The pixels that differ between two pictures of the lock screen, in the
/// band between its clock and its account: nothing there ever changes.
fn changed_between(a: &Image, b: &Image) -> usize {
    let band = a.height * 3 / 10 * a.width..a.height * 6 / 10 * a.width;
    band.filter(|i| {
        let (x, y) = (i % a.width, i / a.width);
        !same(a.pixel(x, y), b.pixel(x, y))
    })
    .count()
}

pub(super) fn locks(shell: &Shell, machine: &Machine, qmp: &Path) -> Result<()> {
    let lines = shell.capture(&format!("echo BEIZE-SINCE-$({JOURNAL_HERE})"))?;
    let since = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SINCE-"))
        .with_context(|| format!("no time to look from: {lines:?}"))?
        .to_owned();
    let said = |line: &str, count: usize| said_since(shell, &since, line, count, SCREEN_TIMEOUT);
    // A window to hide.
    shell.capture(
        "systemd-run --user --unit=beize-testclient-lock -p SyslogIdentifier=beize-testclient-lock \
         /run/t/beize-testclient; \
         for i in $(seq 300); do journalctl --user -t beize-testclient-lock -o cat \
         | grep -q '^configure ' && break; sleep 0.2; [ $i -lt 300 ]; done",
    )?;
    keys(qmp, &["meta_l+l"])?;
    said("locked", 1)?;
    lock_screen_shows(shell, &since, 1)?;
    said("animation: cover came", 1)?;
    let with_window = screen(machine, "locked")?;
    shell.capture("systemctl --user stop beize-testclient-lock || true")?;
    // Long enough for one that shows to fade away: it lies over terminals.
    pause::nothing_happens(Duration::from_secs(1));
    let without = screen(machine, "locked-without-window")?;
    let changed = changed_between(&with_window, &without);
    ensure!(
        changed == 0,
        "a window shows through the lock screen: {changed} pixels changed as it closed"
    );

    // The desktop's keys, then a wrong password: PAM's word for it.
    keys(qmp, &["ctrl+alt+t", "esc"])?;
    keys(qmp, &german_presses(WRONG)?)?;
    let lines = shell.capture(
        "for i in $(seq 150); do n=$(journalctl --user -b -q -o cat -t beize-login-ui \
         | grep -cx 'lock: wrong password' || true); [ \"$n\" -ge 1 ] && break; sleep 0.2; \
         [ $i -lt 150 ]; done; echo BEIZE-WRONG $n",
    )?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-WRONG 1"),
        "the lock screen did not refuse a wrong password once: {lines:?}"
    );
    let opened = said("started app-.*", 0)?;
    ensure!(opened == 0, "locked, Ctrl+Alt+T started an app ({opened})");

    // Killed, it comes back; the session stays locked meanwhile.
    shell.capture("pkill -KILL -u $(id -u) -xf '/usr/lib/beize/beize-login-ui lock'")?;
    said("the lock screen went without unlocking", 1)?;
    lock_screen_shows(shell, &since, 2)?;
    ensure!(
        said("unlocked", 0)? == 0,
        "a wrong password or a crash of the lock screen unlocked the session"
    );
    unlock(shell, qmp, &since, 1)?;
    said("animation: desktop arrived", 1)?;
    wait_for_panels(machine)?;
    // Its process ends once the cover has gone.
    let lines = shell.capture(
        "for i in $(seq 150); do s=$(systemctl --user is-active beize-lock.service || true); \
         [ $s = inactive ] && break; sleep 0.2; [ $i -lt 150 ]; done; echo BEIZE-LOCK $s",
    )?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-LOCK inactive"),
        "unlocked, the lock screen should have ended: {lines:?}"
    );
    say!(
        "  ok: Super+L locked at once, no window and no key of the desktop came through; a wrong \
         password and a crash left it locked, the right password brought the desktop back"
    );

    // logind's word.
    shell.capture("loginctl lock-session $(loginctl show-user $(id -u) -P Display)")?;
    said("locked", 2)?;
    lock_screen_shows(shell, &since, 3)?;
    unlock(shell, qmp, &since, 2)?;
    said("animation: desktop arrived", 2)?;
    // Before sleep, which the kernel only plays here (pm_test): it freezes
    // every process and thaws them 5 s later.
    shell.capture("run0 sh -c 'echo freezer > /sys/power/pm_test && systemctl suspend'")?;
    said("locked before sleep", 1)?;
    let lines = shell.capture(
        "for i in $(seq 150); do s=$(journalctl -k -b -q -o short-monotonic \
         | grep -m 1 'PM: suspend entry' || true); [ -n \"$s\" ] && break; sleep 0.2; \
         [ $i -lt 150 ]; done; echo \"BEIZE-SLEPT $s\"; \
         echo \"BEIZE-LOCKED $(journalctl --user -b -q -o short-monotonic -u beize-compositor.service \
         | grep 'locked before sleep' | tail -n 1)\"",
    )?;
    let at = |what: &str| -> Option<f64> {
        let line = lines.iter().find_map(|l| l.strip_prefix(what))?;
        line.trim()
            .strip_prefix('[')?
            .split(']')
            .next()?
            .trim()
            .parse()
            .ok()
    };
    let (Some(locked), Some(slept)) = (at("BEIZE-LOCKED"), at("BEIZE-SLEPT")) else {
        bail!("no time of the lock or of the sleep: {lines:?}");
    };
    ensure!(
        locked <= slept,
        "the computer slept at {slept} s, before the lock showed at {locked} s"
    );
    lock_screen_shows(shell, &since, 4)?;
    unlock(shell, qmp, &since, 3)?;
    said("animation: desktop arrived", 3)?;
    wait_for_panels(machine)?;
    // The Beize menu's entry.
    let (beize, _) = bar_buttons(shell)?;
    let menu = shell_menu(shell, "BeizeMenu open", || {
        click(qmp, screen_size(machine)?, beize, 1)
    })?;
    click(qmp, screen_size(machine)?, menu.row("Lock Screen")?, 1)?;
    said("locked", 4)?;
    lock_screen_shows(shell, &since, 5)?;
    unlock(shell, qmp, &since, 4)?;
    said("animation: desktop arrived", 4)?;
    wait_for_panels(machine)?;
    say!(
        "  ok: loginctl lock-session and the Beize menu locked, and before sleep the lock showed {:.0} ms ahead",
        (slept - locked) * 1000.0
    );
    Ok(())
}

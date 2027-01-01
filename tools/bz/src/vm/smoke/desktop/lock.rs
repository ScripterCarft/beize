//! The session locked and unlocked (ADR 0036 §1.5): Super+L locks at once;
//! nothing of the desktop shows, its keys do nothing; a wrong password and
//! a lock screen that crashes leave it locked, the right one brings the
//! desktop back.

use super::*;
use crate::vm::console;

/// What is typed wrongly at the lock screen.
const WRONG: &str = "wrong-pw2";

/// After its last picture the compositor sums up a run of them: it waits a
/// quarter of a second whether another follows.
const RUN_ENDS: Duration = Duration::from_millis(500);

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

/// Where a drop-in for the lock screen's conversation with PAM lies.
const SLOW_CHECK: &str = "/run/systemd/system/beize-unlock@.service.d";

/// Where a drop-in for the kernel's sleep lies, what it runs, and what that
/// waits for.
const LATE_WORD: &str = "/run/systemd/system/systemd-suspend.service.d";
const LATE_WORD_WAITS: &str = "/run/beize-smoke-wait";
const LATE_WORD_COMES: &str = "/run/beize-smoke-slept";

/// Whoever wakes the computer types at once, and that counts, not only from
/// logind's word on that the sleep is over. The word comes after all of
/// logind's own work, here only once the password was typed. Until 27.12.
/// what was typed before was lost if the desktop was locked as the computer
/// went to sleep, and else it unlocked and locked again. `core` plays the
/// sleep up to where the clocks stand still, by which the compositor knows.
/// The VM's screen does not survive that: only what is said is looked at, and
/// a new session follows.
pub(super) fn typed_on_waking(shell: &Shell, qmp: &Path) -> Result<()> {
    shell.capture(&format!(
        "run0 sh -c 'echo 1 > /sys/module/suspend/parameters/pm_test_delay \
         && echo core > /sys/power/pm_test && mkdir -p {LATE_WORD} \
         && printf \"until [ -e {LATE_WORD_COMES} ]; do sleep 0.1; done\\n\" > {LATE_WORD_WAITS} \
         && printf \"[Service]\\nExecStartPost=/usr/bin/bash {LATE_WORD_WAITS}\\n\" > {LATE_WORD}/smoke.conf \
         && systemctl daemon-reload'"
    ))?;
    for locked in [true, false] {
        let lines = shell.capture(&format!("echo BEIZE-SINCE-$({JOURNAL_HERE})"))?;
        let since = lines
            .iter()
            .find_map(|l| l.strip_prefix("BEIZE-SINCE-"))
            .with_context(|| format!("no time to look from: {lines:?}"))?;
        if locked {
            shell.capture("loginctl lock-session $(loginctl show-user $(id -u) -P Display)")?;
            lock_screen_shows(shell, since, 1)?;
        }
        console::power_button(qmp)?;
        shell.capture(&format!(
            "for i in $(seq 300); do journalctl -q -o cat --after-cursor='{since}' \
             | grep -q \"Successfully thawed unit 'user.slice'\" && break; sleep 0.1; [ $i -lt 300 ]; done"
        ))?;
        let typed = unlock(shell, qmp, since, 1);
        let lines = shell.capture(&format!(
            "journalctl --user -q -o cat -u beize-compositor.service --after-cursor='{since}' \
             | grep -E '^(input: awake|the sleep is over|unlocked|the computer sleeps)' \
             | sed 's/^/BEIZE-SAID /'; \
             run0 touch {LATE_WORD_COMES}; \
             for i in $(seq 300); do journalctl -q -o cat -u systemd-logind --after-cursor='{since}' \
             | grep -q \"Operation 'suspend' finished\" && break; sleep 0.1; [ $i -lt 300 ]; done; \
             run0 rm {LATE_WORD_COMES}"
        ))?;
        let said: Vec<&str> = lines
            .iter()
            .filter_map(|l| l.strip_prefix("BEIZE-SAID "))
            .collect();
        ensure!(
            typed.is_ok() && said == ["input: awake, before logind says so", "unlocked"],
            "a password typed on waking did not unlock ({}locked before): {said:?}, {typed:?}",
            if locked { "" } else { "not " }
        );
    }
    shell.capture(&format!(
        "run0 sh -c 'echo none > /sys/power/pm_test && rm -r {LATE_WORD} {LATE_WORD_WAITS} \
         && systemctl daemon-reload'"
    ))?;
    say!(
        "  ok: a password typed on waking, before logind said that the sleep was over, unlocked: \
         locked before the sleep and by it"
    );
    Ok(())
}

/// Waits until the computer goes to sleep: black, not the lock screen, which
/// looked as if the button locked (24.12.).
fn asleep(machine: &Machine) -> Result<()> {
    wait_until_screen(machine, "asleep", |shown| {
        let lit = (0..shown.width * shown.height)
            .filter(|i| shown.pixel(i % shown.width, i / shown.width) != [0; 3])
            .count();
        ensure!(lit == 0, "asleep, {lit} pixels of the screen are not black");
        Ok(())
    })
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

/// Not locked, the lock screen's process ends: once its cover has gone.
fn lock_screen_ended(shell: &Shell) -> Result<()> {
    let lines = shell.capture(
        "for i in $(seq 150); do s=$(systemctl --user is-active beize-lock.service || true); \
         [ $s = inactive ] && break; sleep 0.2; [ $i -lt 150 ]; done; echo BEIZE-LOCK $s",
    )?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-LOCK inactive"),
        "unlocked, the lock screen should have ended: {lines:?}"
    );
    Ok(())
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
    // The lock screen says each frame (`spared`, below).
    shell.capture("systemctl --user set-environment BEIZE_LOGIN_UI_LOG=debug")?;
    keys(qmp, &["meta_l+l"])?;
    said("locked", 1)?;
    lock_screen_shows(shell, &since, 1)?;
    said("animation: cover came", 1)?;
    // Said as the last frame leaves for the screen, not as it shows.
    pause::until_still(machine)?;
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
    // Locked and still, nothing wakes but the watchdogs (and the clock, each
    // minute).
    still(shell, "lock screen", &LOCKED)?;

    // In the lock screen's cgroup, as itself: for one's own account alone.
    let lines = shell.capture(
        "systemd-run --user --quiet --wait --pipe --expand-environment=no -p SyslogIdentifier=beize-test-unlock sh -c \
         'c=/sys/fs/cgroup$(systemctl --user show -P ControlGroup beize-lock.service); \
         echo $$ > $c/cgroup.procs || exit 1; \
         varlinkctl --no-pager call unix:/run/beize-login/unlock io.beize.Login.Begin \
         \"{\\\"name\\\":\\\"root\\\"}\" 2>&1' | sed 's/^/BEIZE-NAMED /'",
    )?;
    ensure!(
        lines
            .iter()
            .any(|l| l.starts_with("BEIZE-NAMED ") && l.contains("\"reason\":\"name\"")),
        "to unlock, another's account should not be asked for: {lines:?}"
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
    // A letter changes the field, not the screen (Beize UI's `damage`): the
    // compositor drew all of it for one dot, 2 ms on the owner's GPU.
    // It sums up only frames that went on for a second: a letter typed and
    // taken back until it did, once the run with the wrong password's dots and
    // shake has ended, a quarter of a second after its last frame.
    pause::until_still(machine)?;
    pause::on_purpose(RUN_ENDS, "a run of frames ends by time alone");
    let summed = compositor_mark(shell, "pacing: .*")?;
    let mut rounds = 0;
    while !summed.heard()? {
        ensure!(
            rounds < 10,
            "the compositor summed up no frames of letters typed at the lock screen"
        );
        rounds += 1;
        for _ in 0..12 {
            keys(qmp, &["a", "backspace"])?;
            pause::look_again(Duration::from_millis(50));
        }
        pause::look_again(RUN_ENDS);
    }
    let line = shell
        .capture(
            "journalctl --user -b -q -o cat -u beize-compositor.service | grep '^pacing: ' \
             | tail -n 1",
        )?
        .into_iter()
        .find(|l| l.starts_with("pacing: "))
        .context("the compositor said no pacing")?;
    let (w, h) = screen_size(machine)?;
    let all = (w * h) as f64 / 1e6;
    let most: f64 = line
        .split_once("; changed median ")
        .and_then(|(_, rest)| {
            rest.split_once(" MP, max ")?
                .1
                .split(';')
                .next()?
                .parse()
                .ok()
        })
        .with_context(|| format!("no changed area in {line:?}"))?;
    ensure!(
        most < all / 20.0,
        "letters at the lock screen changed {most} MP of the screen's {all}: {line}"
    );
    let opened = said("started app-.*", 0)?;
    ensure!(opened == 0, "locked, Ctrl+Alt+T started an app ({opened})");

    // Killed, it comes back; the session stays locked meanwhile.
    shell.capture("pkill -KILL -u $(id -u) -xf '/usr/lib/beize/beize-login-ui lock'")?;
    said("the lock screen went without unlocking", 1)?;
    lock_screen_shows(shell, &since, 2)?;
    // SIGTERM is no crash to systemd.
    shell.capture("pkill -TERM -u $(id -u) -xf '/usr/lib/beize/beize-login-ui lock'")?;
    said("the lock screen went without unlocking", 2)?;
    lock_screen_shows(shell, &since, 3)?;
    ensure!(
        said("unlocked", 0)? == 0,
        "a wrong password or a crash of the lock screen unlocked the session"
    );
    unlock(shell, qmp, &since, 1)?;
    said("animation: desktop arrived", 1)?;
    wait_for_panels(machine)?;
    lock_screen_ended(shell)?;
    // Its points stand still between two steps while PAM thinks: such a
    // frame is not drawn, but the next one is still asked for.
    let count = |what: &str| -> Result<u32> {
        let lines = shell.capture(&format!(
            "journalctl --user -b -q -o cat -t beize-login-ui | grep -c '{what}' || true"
        ))?;
        lines
            .iter()
            .rev()
            .find_map(|l| l.trim().parse().ok())
            .with_context(|| format!("no count of {what:?}: {lines:?}"))
    };
    let (spared, idle) = (count("not drawn$")?, count(" 0.000000 MP of ")?);
    shell.capture("systemctl --user unset-environment BEIZE_LOGIN_UI_LOG")?;
    ensure!(
        spared > 0 && idle == 0,
        "the lock screen drew {idle} frames that changed nothing and spared {spared}"
    );
    say!(
        "  ok: Super+L locked at once, no window and no key of the desktop came through; a wrong \
         password and a crash left it locked, the right password brought the desktop back; a \
         letter there changed {most:.3} MP of the screen's {all:.3}, {spared} frames that changed \
         nothing were not drawn"
    );

    // logind's word.
    shell.capture("loginctl lock-session $(loginctl show-user $(id -u) -P Display)")?;
    said("locked", 2)?;
    lock_screen_shows(shell, &since, 4)?;
    unlock(shell, qmp, &since, 2)?;
    said("animation: desktop arrived", 2)?;
    // Before sleep, which the kernel only plays here (pm_test): it freezes
    // every process and thaws them later than WatchdogSec= (`WATCHDOG`), as
    // a USB device does that no longer answers. systemd once ended the
    // desktop then, before it could say that it runs.
    let ran = "p() { systemctl --user show -P $1 beize-compositor.service; }; \
               echo BEIZE-RAN $(p MainPID) $(p WatchdogUSec)";
    let before = shell.capture(ran)?;
    ensure!(
        before
            .iter()
            .any(|l| l.ends_with(&format!(" {}s", WATCHDOG.as_secs()))),
        "the desktop's watchdog has another time, the sleep would prove nothing: {before:?}"
    );
    let survived = || -> Result<()> {
        let after = shell.capture(&format!(
            "{ran}; journalctl --user -b -q -o cat | grep 'Watchdog timeout' | sed 's/^/BEIZE-DOG /'"
        ))?;
        ensure!(
            before == after,
            "the desktop did not survive a sleep longer than its watchdog: {before:?}, then {after:?}"
        );
        Ok(())
    };
    let frozen = WATCHDOG.as_secs() + 3;
    shell.capture(&format!(
        "run0 sh -c 'echo {frozen} > /sys/module/suspend/parameters/pm_test_delay && \
         echo freezer > /sys/power/pm_test'"
    ))?;
    // The power button's short press sleeps (beize-login.logind.conf); logind
    // would switch the computer off.
    console::power_button(qmp)?;
    asleep(machine)?;
    said("locked before sleep", 1)?;
    let lines = shell.capture(&format!(
        "for i in $(seq 150); do s=$(journalctl -k -b -q -o short-monotonic \
         | grep -m 1 'PM: suspend entry' || true); [ -n \"$s\" ] && break; sleep 0.2; \
         [ $i -lt 150 ]; done; echo \"BEIZE-SLEPT $s\"; \
         echo \"BEIZE-LOCKED $(journalctl --user -b -q -o short-monotonic -u beize-compositor.service \
         | grep 'locked before sleep' | tail -n 1)\"; \
         for i in $(seq 25); do s=$(journalctl --user -q -o short-monotonic -u beize-compositor.service \
         --after-cursor='{since}' | grep 'panel shown lock' | sed -n 5p); [ -n \"$s\" ] && break; \
         sleep 0.2; [ $i -lt 25 ] || echo BEIZE-IN-VAIN; done; echo \"BEIZE-SCREEN $s\"",
    ))?;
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
    let (Some(locked), Some(shown), Some(slept)) =
        (at("BEIZE-LOCKED"), at("BEIZE-SCREEN"), at("BEIZE-SLEPT"))
    else {
        bail!("no time of the lock or of the sleep: {lines:?}");
    };
    // The lock screen itself, the fifth, behind the black: what was typed on
    // waking was lost until its program had started (24.12.).
    ensure!(
        shown <= locked && locked <= slept,
        "the computer slept at {slept} s, the lock screen was there at {shown} s and let it at {locked} s"
    );
    // systemd ends it in the moment it wakes: said here, or what follows is
    // red for a reason that is none.
    shell.capture(
        "for i in $(seq 150); do journalctl -b -q -o cat -u systemd-logind \
         | grep -q \"Operation 'suspend' finished\" && break; sleep 0.2; [ $i -lt 150 ]; done",
    )?;
    survived()?;
    // The password typed and the button pressed before it was checked: it
    // unlocks nothing for whoever wakes the computer, though the answer comes
    // after that.
    shell.capture(&format!(
        "run0 sh -c 'echo 1 > /sys/module/suspend/parameters/pm_test_delay && mkdir -p {SLOW_CHECK} \
         && printf \"[Service]\\nExecStartPre=/usr/bin/sleep 3\\n\" > {SLOW_CHECK}/smoke.conf \
         && systemctl daemon-reload'"
    ))?;
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    console::power_button(qmp)?;
    asleep(machine)?;
    shell.capture(
        "for i in $(seq 150); do [ $(journalctl -b -q -o cat -u systemd-logind \
         | grep -c \"Operation 'suspend' finished\") -ge 2 ] && break; sleep 0.2; \
         [ $i -lt 150 ]; done",
    )?;
    // Typed once the keyboard is back; `typed_on_waking` types before.
    said("the sleep is over", 2)?;
    // Its answer is dealt with once the next try's has come.
    keys(qmp, &german_presses(WRONG)?)?;
    let lines = shell.capture(&format!(
        "u() {{ journalctl --user -q -o cat -u beize-compositor.service --after-cursor='{since}' \
         | grep -cx unlocked; }}; for i in $(seq 150); do n=$(journalctl --user -b -q -o cat \
         -t beize-login-ui | grep -cx 'lock: wrong password' || true); \
         [ $n -ge 2 ] || [ $(u) -gt 2 ] && break; sleep 0.2; [ $i -lt 150 ]; done; \
         echo BEIZE-UNLOCKED $(u); \
         run0 sh -c 'rm -r {SLOW_CHECK} && systemctl daemon-reload'"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-UNLOCKED 2"),
        "a password typed before sleep unlocked after it: {lines:?}"
    );
    unlock(shell, qmp, &since, 3)?;
    said("animation: desktop arrived", 3)?;
    // Its watchdog's last step is over by now, had it counted the sleep.
    survived()?;
    wait_for_panels(machine)?;
    // The Beize menu's entry.
    let (beize, _) = bar_buttons(shell)?;
    let menu = shell_menu(shell, "BeizeMenu open", || {
        click(qmp, screen_size(machine)?, beize, 1)
    })?;
    click(qmp, screen_size(machine)?, menu.row("Lock Screen")?, 1)?;
    said("locked", 4)?;
    lock_screen_shows(shell, &since, 6)?;
    unlock(shell, qmp, &since, 4)?;
    said("animation: desktop arrived", 4)?;
    wait_for_panels(machine)?;
    say!(
        "  ok: loginctl lock-session and the Beize menu locked; the power button slept, all black, \
         the lock screen there {:.0} ms before; a password typed just before unlocked nothing",
        (slept - shown) * 1000.0
    );

    // One that starts while not locked, as after a crash on its way out,
    // is stopped as it connects, before it shows.
    lock_screen_ended(shell)?;
    shell.capture("systemctl --user start beize-lock.service || true")?;
    said("a lock screen came while not locked: stopped", 1)?;
    lock_screen_ended(shell)?;

    // An app that took the keyboard and does not let go: a menu asked for
    // with an old key while a button is held, never closed.
    let held = |line: &str| -> Result<usize> {
        let lines = shell.capture(&format!(
            "echo BEIZE-HELD $(journalctl --user -q -o cat -t beize-testclient-held | found -cx 'held menu: {line}')"
        ))?;
        lines
            .iter()
            .find_map(|l| l.strip_prefix("BEIZE-HELD ")?.trim().parse().ok())
            .with_context(|| format!("could not count: {lines:?}"))
    };
    let held_says = |line: &str| {
        shell.capture(&format!(
            "for i in $(seq 150); do journalctl --user -q -o cat -t beize-testclient-held \
             | grep -qx 'held menu: {line}' && break; sleep 0.2; [ $i -lt 150 ]; done"
        ))
    };
    shell.capture(
        "systemd-run --user --unit=beize-testclient-held -p SyslogIdentifier=beize-testclient-held \
         /run/t/beize-testclient --held-menu",
    )?;
    held_says("window")?;
    keys(qmp, &["a"])?;
    let size = screen_size(machine)?;
    let middle = (size.0 as i32 / 2, size.1 as i32 / 2);
    button(qmp, size, middle, true)?;
    held_says("asked")?;
    keys(qmp, &["meta_l+l"])?;
    said("locked", 5)?;
    lock_screen_shows(shell, &since, 7)?;
    button(qmp, size, middle, false)?;
    let before = held("key")?;
    keys(qmp, &["b", "esc"])?;
    pause::nothing_happens(Duration::from_secs(1));
    let got = held("key")? - before;
    ensure!(
        got == 0,
        "locked, an app that held the keyboard got {got} keys"
    );
    unlock(shell, qmp, &since, 5)?;
    said("animation: desktop arrived", 5)?;
    shell.capture("systemctl --user stop beize-testclient-held || true")?;
    wait_for_panels(machine)?;
    // The lock screen sent away above was none of the shell's panels: said
    // to have failed, the shell's lay twice for ten seconds.
    let failed = shell.capture(&format!(
        "journalctl --user -q -o cat -u beize-compositor.service --after-cursor='{since}' \
         | found '^the shell failed' | sed 's/^/BEIZE-FAILED /'"
    ))?;
    let failed: Vec<&String> = failed
        .iter()
        .filter(|l| l.starts_with("BEIZE-FAILED "))
        .collect();
    ensure!(
        failed.is_empty(),
        "the shell ran, the compositor took a lock screen's end for its: {failed:?}"
    );
    say!("  ok: an app that held the keyboard with a menu lost it to the lock screen");
    Ok(())
}

/// A lock screen that fails again and again: after five failures in a row
/// the greeter comes to the front (ADR 0036 §1.5, "Rückweg"); the account's
/// password there unlocks the session and brings its desktop back. Not
/// before: the session stays locked until then.
pub(super) fn lock_breaks(shell: &Shell, qmp: &Path) -> Result<()> {
    let lines = shell.capture(&format!("echo BEIZE-SINCE-$({JOURNAL_HERE})"))?;
    let since = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SINCE-"))
        .with_context(|| format!("no time to look from: {lines:?}"))?
        .to_owned();
    let said = |line: &str, count: usize| said_since(shell, &since, line, count, SCREEN_TIMEOUT);
    keys(qmp, &["meta_l+l"])?;
    said("locked", 1)?;
    for failure in 1..=5 {
        lock_screen_shows(shell, &since, failure)?;
        // The first hangs, which its watchdog ends (WatchdogSec=); the
        // others crash.
        let signal = if failure == 1 { "STOP" } else { "KILL" };
        shell.capture(&format!(
            "pkill -{signal} -u $(id -u) -xf '/usr/lib/beize/beize-login-ui lock'"
        ))?;
        said("the lock screen went without unlocking", failure)?;
    }
    said(
        "the lock screen failed 5 times in a row: the greeter unlocks",
        1,
    )?;
    wait_for_login_status(shell, "the greeter shows")?;
    ensure!(
        said("unlocked", 0)? == 0,
        "the session unlocked before the password was given at the greeter"
    );
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    said("unlocked by the greeter", 1)?;
    wait_for_login_status(shell, &format!("{SMOKE_USER}'s desktop shows"))?;
    lock_screen_ended(shell)?;
    let lines = shell.capture(
        "for i in $(seq 300); do g=$(systemctl is-active beize-greeter.service || true); \
         [ \"$g\" = inactive ] && break; sleep 0.2; [ $i -lt 300 ]; done; echo BEIZE-GREETER-$g",
    )?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-GREETER-inactive"),
        "the greeter still runs behind the unlocked desktop: {lines:?}"
    );
    say!(
        "  ok: a lock screen that hung, ended by its watchdog, and then crashed, five times in a \
         row, brought the greeter, whose password unlocked the session and brought its desktop back"
    );
    Ok(())
}

/// The end that logind announced does not come, as when systemd refuses it:
/// what was drawn last was left on the screen for good, and the desktop has to
/// go on drawing all the same – more pictures than it has buffers.
fn stays_up(shell: &Shell, said: &dyn Fn(&str, usize) -> Result<usize>) -> Result<()> {
    let refuse = "/run/systemd/system/poweroff.target.d";
    shell.capture(&format!(
        "run0 sh -c 'mkdir -p {refuse} && printf \"[Unit]\\nRefuseManualStart=yes\\n\" \
         > {refuse}/beize-smoke.conf && systemctl daemon-reload && \
         busctl call org.freedesktop.login1 /org/freedesktop/login1 \
         org.freedesktop.login1.Manager PowerOff b false'"
    ))?;
    said("the mark shows: the computer may go down", 1)?;
    said("the computer stays up", 1)?;
    // The last picture's program, come while the card is still someone's, waits
    // for it; it once gave up (24.12.).
    let waits = "the card is still taken, the mark waits for it";
    shell.capture(&format!(
        "run0 sh -c 'rm -r {refuse} && systemctl daemon-reload && \
         systemctl start beize-splash-down.service && for i in $(seq 50); do \
         journalctl -b -q -o cat -u beize-splash-down.service | grep -q \"{waits}\" && break; \
         sleep 0.1; [ $i -lt 50 ]; done && systemctl is-active beize-splash-down.service && \
         systemctl stop beize-splash-down.service'"
    ))?;
    Ok(())
}

/// Locked, the power button's Shut Down… asks first: Escape keeps the
/// session locked and the machine on, and the password typed right after it,
/// without a click, unlocks (until 22.12. the compositor took the dialog for
/// the lock screen: gone with it, no key reached anything). Locked and asked
/// again, Return powers it off. Both keys come as soon as the dialog is asked
/// for, before its first picture.
/// The button lies 40 from the right and the bottom (`look::power`), its
/// menu above it, which says where its rows are – as at the greeter.
pub(super) fn lock_shuts_down(shell: Shell, machine: &Machine, qmp: &Path) -> Result<()> {
    let lines = shell.capture(&format!("echo BEIZE-SINCE-$({JOURNAL_HERE})"))?;
    let since = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SINCE-"))
        .with_context(|| format!("no time to look from: {lines:?}"))?
        .to_owned();
    let said = |line: &str, count: usize| said_since(&shell, &since, line, count, SCREEN_TIMEOUT);
    // What the lock screen said since then, `count` times.
    let lock_said = |line: &str, count: usize| -> Result<()> {
        let lines = shell.capture(&format!(
            "for i in $(seq 150); do n=$(journalctl --user -q -o cat -t beize-login-ui \
             --after-cursor='{since}' | grep -cx '{line}' || true); [ \"$n\" -ge {count} ] \
             && break; sleep 0.2; [ $i -lt 150 ]; done; echo BEIZE-SAID $n"
        ))?;
        ensure!(
            lines.iter().any(|l| l == &format!("BEIZE-SAID {count}")),
            "the lock screen did not say \"{line}\" {count} times: {lines:?}"
        );
        Ok(())
    };
    let (w, h) = screen_size(machine)?;
    let (right, bottom) = (i32::try_from(w)?, i32::try_from(h)?);
    keys(qmp, &["meta_l+l"])?;
    said("locked", 1)?;
    lock_screen_shows(&shell, &since, 1)?;
    // The menu's place, the `count`th time it opens.
    let shut_down = |count: usize| -> Result<(i32, i32)> {
        click(qmp, (w, h), (right - 40, bottom - 40), 1)?;
        let lines = shell.capture(&format!(
            "said() {{ journalctl --user -q -o cat -t beize-login-ui --after-cursor='{since}' \
             | grep -o 'menu rows: Restart… .*'; }}; \
             for i in $(seq 150); do [ $(said | wc -l) -ge {count} ] && break; sleep 0.2; \
             [ $i -lt 150 ]; done; said | tail -n 1"
        ))?;
        // "menu rows: Restart… 50,21 | Shut Down… 50,51": the second row as
        // far above the button as the first lies below the menu's top.
        let inset: i32 = lines
            .iter()
            .find_map(|l| {
                l.split_once("Restart… ")?
                    .1
                    .split_once(" | ")?
                    .0
                    .split_once(',')
            })
            .and_then(|(_, y)| y.parse().ok())
            .with_context(|| format!("locked, the power button opened no menu: {lines:?}"))?;
        Ok((right - 60, bottom - 60 - inset))
    };
    stays_up(&shell, &said)?;
    let at = shut_down(1)?;
    click(qmp, (w, h), at, 1)?;
    lock_said("lock: asks: ShutDown", 1)?;
    keys(qmp, &["esc"])?;
    lock_said("lock: asked: ShutDown, no", 1)?;
    ensure!(
        said("unlocked", 0)? == 0,
        "cancelling Shut Down… unlocked the session"
    );
    ensure!(
        said("the lock screen went without unlocking", 0)? == 0,
        "the lock screen's dialog closed, and the compositor took it for the lock screen"
    );
    unlock(&shell, qmp, &since, 1)?;
    lock_screen_ended(&shell)?;
    // Drawn since the end that did not come: a dialog, menus, two animations.
    ensure!(
        said("a frame failed.*", 0)? == 0,
        "a frame failed after a shutdown that did not come"
    );
    keys(qmp, &["meta_l+l"])?;
    said("locked", 2)?;
    lock_screen_shows(&shell, &since, 2)?;
    let at = shut_down(2)?;
    click(qmp, (w, h), at, 1)?;
    lock_said("lock: asks: ShutDown", 2)?;
    // Something that takes its time to stop: what shows meanwhile stays long
    // enough to be seen.
    shell.capture(
        "run0 systemd-run --quiet --unit=beize-smoke-late -p RemainAfterExit=yes \
         -p ExecStop='/usr/bin/sleep 3' /usr/bin/true",
    )?;
    // The desktop goes to the mark on black, and from its first picture on
    // nothing else shows, while the compositor ends and after.
    let (off, journal) = shell.off_after(
        || {
            keys(qmp, &["ret"])?;
            poll_screen(machine, "goes-down", start::only_the_mark)?.map_err(|(_, e)| e)?;
            // Until the machine is gone. At its very end the kernel takes the
            // screen from the card, and nothing brings the mark back: gone for a
            // moment only, it flickered.
            let file = machine.screens.join("goes-down.ppm");
            let until = Instant::now() + POWER_OFF_TIMEOUT;
            let mut other: Option<(Instant, anyhow::Error)> = None;
            while Instant::now() < until && screendump(qmp, &file).is_ok() {
                let shown = Image::read_ppm(&fs::read(&file)?)?;
                match (start::only_the_mark(&shown), &other) {
                    (Err(e), None) => {
                        shown.write_png(&machine.screens.join("goes-down-other.png"))?;
                        other = Some((Instant::now(), e));
                    }
                    (Ok(_), Some((_, e))) => {
                        bail!("while the computer goes down, for a moment: {e:#}")
                    }
                    (Err(_), Some((since, e))) if since.elapsed() > Duration::from_secs(1) => {
                        bail!("while the computer goes down: {e:#}")
                    }
                    _ => {}
                }
                pause::look_again(Duration::from_millis(5));
            }
            Ok(())
        },
        POWER_OFF_TIMEOUT,
    )?;
    ensure!(
        off,
        "locked, Shut Down… confirmed should have powered the machine off within {}s",
        POWER_OFF_TIMEOUT.as_secs()
    );
    // The picture is nobody's then: the light holds it when all else has ended.
    for line in [
        "the mark shows: the computer may go down",
        "beize-splash: the mark stays until the computer is off",
    ] {
        ensure!(
            journal.lines().any(|l| l.ends_with(line)),
            "the journal should say \"{line}\""
        );
    }
    say!(
        "  ok: locked, Shut Down… asked first: Escape kept the session locked, the password \
         after it unlocked without a click, and locked again, Return powered the machine off, \
         the mark alone on the screen"
    );
    Ok(())
}

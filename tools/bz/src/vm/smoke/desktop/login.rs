//! Beize's login before and after the desktop (ADR 0036 §1): only the
//! greeter may ask PAM, only a compositor say it shows and only the
//! desktop's shell log out; a wrong password keeps the greeter, five lock
//! the account, the right one included, and the greeter says so; the
//! recovery key, and only that, sets a new password and ends the lock; a desktop
//! that does not start, one that crashes and one that hangs lead back to
//! the greeter, in front on VT 1; systemd reloading or re-executing does
//! not. A greeter that cannot start gives VT 1 to the console's login for
//! good. No password reaches a journal.

use super::*;

/// What the owner types wrongly at the greeter.
const WRONG: &str = "wrong-pw1";
/// pam_faillock's `deny=` in the login's stack (os/beize-login/pam).
const TRIES: usize = 5;
/// The passwords to look for in the journals, one per line.
const SECRETS: &str = "/tmp/beize-secrets";
/// The drop-in that keeps the owner's compositor from starting.
const BROKEN: &str = "~/.config/systemd/user/beize-compositor.service.d/broken.conf";

/// The greeter is in front: beize-login says so, and VT 1 is the active
/// one – not a VT left behind.
pub(super) fn greeter_in_front(shell: &Shell) -> Result<()> {
    wait_for_login_status(shell, "the greeter shows")?;
    let lines = shell.capture("cat /sys/class/tty/tty0/active")?;
    ensure!(
        lines.iter().any(|l| l == "tty1"),
        "the greeter shows, but VT 1 is not in front: {lines:?}"
    );
    Ok(())
}

/// How often beize-login-auth refused the owner so far.
fn refusals(shell: &Shell, at_least: usize) -> Result<usize> {
    let lines = shell.capture(&format!(
        "for i in $(seq 150); do n=$(journalctl -b -q -o cat SYSLOG_IDENTIFIER=beize-login-auth \
         | grep -c '^beize-login-auth: {SMOKE_USER} not allowed: Wrong$' || true); \
         [ \"$n\" -ge {at_least} ] && break; sleep 0.2; [ $i -lt 150 ]; done; echo BEIZE-REFUSED $n"
    ))?;
    lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-REFUSED "))
        .and_then(|n| n.trim().parse().ok())
        .with_context(|| format!("no count of refusals: {lines:?}"))
}

/// How often beize-login said `line`, waiting until at least `at_least`.
fn login_said(shell: &Shell, line: &str, at_least: usize) -> Result<usize> {
    let lines = shell.capture(&format!(
        "for i in $(seq 300); do n=$(journalctl -b -q -o cat -u beize-login.service \
         | grep -cxF \"beize-login: {line}\" || true); [ \"$n\" -ge {at_least} ] && break; sleep 0.2; [ $i -lt 300 ]; done; echo BEIZE-SAID $n"
    ))?;
    lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SAID "))
        .and_then(|n| n.trim().parse().ok())
        .with_context(|| format!("no count of \"{line}\": {lines:?}"))
}

/// Before the owner signs in: the socket, wrong passwords, the lock, and a
/// desktop that does not start. One run0, for what only root reads and
/// does: the greeter's journal, the lock's reset.
pub(super) fn greeter_refuses(shell: &Shell, qmp: &Path, recovery_key: &str) -> Result<()> {
    wait_for_login_status(shell, "the greeter shows")?;

    // Only the greeter's user talks to PAM (the socket's group); the
    // greeter's own sign-in below is the counter-check.
    let (status, lines) =
        shell.attempt("varlinkctl introspect unix:/run/beize-login/greeter 2>&1")?;
    ensure!(
        status != 0 && lines.iter().any(|l| l.contains("Permission denied")),
        "the owner could talk to PAM on the greeter's socket: {lines:?}"
    );
    // Only a compositor says it shows, only the desktop's shell logs out:
    // the serial console's shell is the owner's too, but neither. The
    // desktop's own Ready and Logout below are the counter-checks.
    let ignored = "Ready from uid 1000, not its compositor: ignored";
    let before = login_said(shell, ignored, 0)?;
    let lines = shell.capture(
        "varlinkctl call unix:/run/beize-login/session io.beize.Session.Ready '{}' 2>&1; \
         varlinkctl call unix:/run/beize-login/session io.beize.Session.Logout '{}' 2>&1 \
         | sed 's/^/BEIZE-LOGOUT /'",
    )?;
    let after = login_said(shell, ignored, before + 1)?;
    ensure!(
        after == before + 1
            && lines
                .iter()
                .any(|l| l.starts_with("BEIZE-LOGOUT") && l.contains("NotAllowed")),
        "a process not the compositor said it shows ({before} → {after}), or one not the \
         shell could log out: {lines:?}"
    );
    greeter_in_front(shell)?;

    // Wrong, again and again: the greeter stays. Then the right one,
    // refused too: the account is locked.
    for tried in 1..=TRIES {
        keys(qmp, &german_presses(WRONG)?)?;
        let refused = refusals(shell, tried)?;
        ensure!(
            refused == tried,
            "after {tried} wrong passwords beize-login-auth refused {refused} times"
        );
    }
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    let refused = refusals(shell, TRIES + 1)?;
    ensure!(
        refused == TRIES + 1,
        "after {TRIES} wrong passwords the right one was not refused ({refused} refusals)"
    );
    let status = shell.capture("systemctl show -P StatusText beize-login.service")?;
    ensure!(
        status.iter().any(|l| l == "the greeter shows"),
        "after wrong passwords the greeter should still show: {status:?}"
    );
    // The greeter said why, and no journal holds a password – the count of
    // refusals in the same journal shows that grep reads it. The passwords
    // are looked for from a file: run0 logs its command line, which would
    // hold them.
    let lines = shell.capture(&format!(
        "printf '%s\\n' {SMOKE_PASSWORD} {WRONG} > {SECRETS}; \
         run0 sh -c 'journalctl -b -q -o cat _UID=$(id -u beize-greeter) \
         | grep \"^greeter: wrong password\" | sed \"s/^/BEIZE-GREETER /\"; \
         echo BEIZE-SECRETS $(journalctl -q -o cat | grep -cFf {SECRETS}); \
         echo BEIZE-CONTROL $(journalctl -b -q -o cat \
         | grep -cxF \"beize-login-auth: {SMOKE_USER} not allowed: Wrong\")'; rm -f {SECRETS}"
    ))?;
    let greeter: Vec<&str> = lines
        .iter()
        .filter_map(|l| l.strip_prefix("BEIZE-GREETER "))
        .collect();
    ensure!(
        greeter.len() == TRIES + 1
            && greeter
                .last()
                .is_some_and(|l| l.contains("The account is locked due to 5 failed logins.")),
        "the greeter did not say the account is locked: {greeter:?}"
    );
    ensure!(
        lines.iter().any(|l| l == "BEIZE-SECRETS 0")
            && lines
                .iter()
                .any(|l| l == &format!("BEIZE-CONTROL {}", TRIES + 1)),
        "a journal holds a password, or could not be read: {lines:?}"
    );
    say!(
        "  ok: only the greeter talks to PAM, only a compositor says it shows, only the shell \
         logs out; {TRIES} wrong passwords kept the greeter and locked the account, the right \
         one too, and the greeter said so; no journal holds a password"
    );

    // To unlock, a person's own programs may not ask, only their lock screen
    // (`lock`): one of them could keep it from the one conversation there is.
    let lines = shell.capture(
        "varlinkctl --no-pager call unix:/run/beize-login/unlock io.beize.Login.Begin {} 2>&1 \
         | tr -d ' \\n' | sed 's/^/BEIZE-OWN /'; echo; \
         run0 sh -c 'journalctl -b -q -o cat SYSLOG_IDENTIFIER=beize-login-auth \
         | grep -c \"^beize-login-auth: uid 1000 may not ask here\" | sed \"s/^/BEIZE-REFUSED /\"'",
    )?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-REFUSED 1") && !lines.iter().any(|l| l.contains("ask\"")),
        "a program that is not the lock screen could ask to unlock: {lines:?}"
    );
    say!("  ok: to unlock, no program of the person's may ask but the lock screen");

    // A desktop that does not start: back at the greeter, which says so.
    let (status, lines) = shell.attempt(&format!(
        "mkdir -p $(dirname {BROKEN}) && printf '[Service]\\nExecStartPre=/usr/bin/false\\n' \
         > {BROKEN} && systemctl --user daemon-reload"
    ))?;
    ensure!(
        status == 0,
        "could not keep the compositor from starting: {lines:?}"
    );
    let before = login_said(
        shell,
        &format!("{SMOKE_USER}'s session ended before it showed"),
        0,
    )?;
    // Escape puts the password field away, Space only brings it back. The
    // password is "forgotten": the account is still locked, and only a new
    // one with the recovery key opens a session.
    keys(qmp, &["esc", "spc", "tab"])?;
    new_password(shell, qmp, recovery_key)?;
    let after = login_said(
        shell,
        &format!("{SMOKE_USER}'s session ended before it showed"),
        before + 1,
    )?;
    ensure!(
        after == before + 1,
        "a desktop that cannot start did not end the session ({before} → {after})"
    );
    greeter_in_front(shell)?;
    let (status, lines) =
        shell.attempt(&format!("rm {BROKEN} && systemctl --user daemon-reload"))?;
    ensure!(
        status == 0,
        "could not undo the broken compositor: {lines:?}"
    );
    say!(
        "  ok: the recovery key, and only that, set a new password and ended the lock; a \
         desktop that did not start led back to the greeter"
    );
    Ok(())
}

/// The greeter's way to a new password: a wrong key, then the right one, then
/// the password (the same as before, for what follows; its hash is another).
/// No journal holds the key.
fn new_password(shell: &Shell, qmp: &Path, recovery_key: &str) -> Result<()> {
    let hash = "run0 sha256sum /etc/userdb/*.user-privileged | sed 's/^/BEIZE-HASH /'";
    let before = shell.capture(hash)?;
    asked_for(shell, "Recovery key", 1)?;
    let first = if recovery_key.starts_with('c') {
        "d"
    } else {
        "c"
    };
    type_at_greeter(shell, qmp, &format!("{first}{}", &recovery_key[1..]))?;
    asked_for(shell, "Recovery key", 2)?;
    type_at_greeter(shell, qmp, recovery_key)?;
    asked_for(shell, "New password", 1)?;
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    asked_for(shell, "New password again", 1)?;
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    let lines = shell.capture(&format!(
        "for i in $(seq 100); do journalctl -b -q -o cat SYSLOG_IDENTIFIER=beize-login-auth \
         | grep -xF 'beize-login-auth: {SMOKE_USER} set a new password with the recovery key' \
         && break; sleep 0.1; [ $i -lt 100 ] || echo BEIZE-IN-VAIN; done; \
         echo BEIZE-KEYS $(journalctl -b -q -o cat | grep -ciF {})",
        // Enough of it to find it, and not the key itself in run0's words.
        &recovery_key[..17]
    ))?;
    let after = shell.capture(hash)?;
    let hashes = |lines: &[String]| -> Vec<String> {
        let hashes = lines.iter().filter(|l| l.starts_with("BEIZE-HASH "));
        hashes.cloned().collect()
    };
    ensure!(
        !hashes(&before).is_empty() && hashes(&before) != hashes(&after),
        "the recovery key set no new password: {before:?}, {after:?}, {lines:?}"
    );
    ensure!(
        lines.iter().any(|l| l == "BEIZE-KEYS 0"),
        "a journal holds the recovery key: {lines:?}"
    );
    Ok(())
}

/// Waits until beize-login-auth asked the owner for `what` `count` times, and
/// the greeter took the question: until then it drops what is typed.
fn asked_for(shell: &Shell, what: &str, count: usize) -> Result<()> {
    let lines = shell.capture(&format!(
        "for i in $(seq 150); do n=$(journalctl -b -q -o cat SYSLOG_IDENTIFIER=beize-login-auth \
         | grep -cxF 'beize-login-auth: {SMOKE_USER} is asked for: {what}' || true); \
         took=$(journalctl -b -q -o cat | grep -cF 'greeter: is asked for: {what}' || true); \
         [ \"$n\" -ge {count} ] && [ \"$took\" -ge {count} ] && break; sleep 0.1; [ $i -lt 150 ] || echo BEIZE-IN-VAIN; done; \
         echo BEIZE-ASKED $n"
    ))?;
    ensure!(
        lines.iter().any(|l| l == &format!("BEIZE-ASKED {count}")),
        "the greeter should have been asked for \"{what}\" {count} times: {lines:?}"
    );
    Ok(())
}

/// systemd reloads (an update, a new unit) and re-executes (an update of
/// itself): it forgets every unit for a moment and says so (UnitRemoved),
/// the desktop's too, which goes on – and the desktop stays in front,
/// known to beize-login as it was. beize-login itself stopped and started
/// again finds it as it was too (its marks outlive it). Before 16.12. the
/// greeter came, taking the sound card with it.
pub(super) fn reload_keeps_desktop(shell: &Shell) -> Result<()> {
    let shows = format!("{SMOKE_USER}'s desktop shows");
    // beize-login says when it kept a session systemd forgot: waited for,
    // not a fixed time.
    // beize-login says when it kept a session systemd forgot: waited for,
    // not a fixed time. run0 itself loses systemd when it re-executes, so
    // stopping and starting beize-login is a run0 of its own.
    let (status, lines) = shell.attempt(
        "kept() { journalctl -b -q -o cat -u beize-login.service | grep -c 'for a moment; it runs on'; }; \
         before=$(kept); \
         run0 sh -c 'systemctl daemon-reload && systemctl daemon-reexec'; \
         for i in $(seq 100); do [ $(kept) -gt $before ] && break; sleep 0.2; [ $i -lt 100 ]; done; \
         [ $(kept) -gt $before ] && echo BEIZE-KEPT; \
         sockets() { systemctl show -P InvocationID beize-login-session.socket \
         beize-login-control.socket beize-login-auth.socket | tr '\\n' ' '; }; \
         echo \"BEIZE-SOCKETS $(sockets)\"; \
         run0 sh -c 'systemctl stop beize-login.service && systemctl start beize-login.service' \
         && echo BEIZE-RESTARTED; \
         echo \"BEIZE-SOCKETS $(sockets)\"; \
         systemctl show -P StatusText beize-login.service | sed 's/^/BEIZE-STATUS /'; \
         journalctl -b -q -o cat -u beize-login.service | tail -n 4 | sed 's/^/BEIZE-SAID /'; \
         sed 's/^/BEIZE-VT /' /sys/class/tty/tty0/active",
    )?;
    // The sockets stay while it restarts: what connects meanwhile waits.
    let sockets: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("BEIZE-SOCKETS"))
        .collect();
    ensure!(
        sockets.len() == 2
            && sockets[0] == sockets[1]
            && sockets[0].len() > "BEIZE-SOCKETS ".len() + 40,
        "beize-login's sockets should outlive its restart (their invocations): {sockets:?}"
    );
    ensure!(
        status == 0
            && lines.iter().any(|l| l == "BEIZE-KEPT")
            && lines.iter().any(|l| l == "BEIZE-RESTARTED")
            && lines.iter().any(|l| l == &format!("BEIZE-STATUS {shows}"))
            && lines.iter().any(|l| l.starts_with("BEIZE-SAID")
                && l.contains("session is there")
                && l.contains("Shown"))
            && !lines
                .iter()
                .any(|l| l.starts_with("BEIZE-SAID") && l.contains("session ended"))
            && !lines.iter().any(|l| l == "BEIZE-VT tty1"),
        "after systemd reloaded and re-executed and beize-login stopped and started, the \
         desktop should still show: {lines:?}"
    );
    say!(
        "  ok: systemd reloaded and re-executed, beize-login stopped and started, and the \
         desktop stayed in front"
    );
    Ok(())
}

/// The desktop crashes (`kill -9` of the compositor): the greeter comes,
/// as the one thing to show. Before, the desktop showed: news.
pub(super) fn crash_shows_greeter(shell: &Shell) -> Result<()> {
    let before = shell.capture("systemctl show -P StatusText beize-login.service")?;
    ensure!(
        before
            .iter()
            .any(|l| l == &format!("{SMOKE_USER}'s desktop shows")),
        "before the crash the desktop should show: {before:?}"
    );
    let (status, lines) = shell.attempt("pkill -KILL -u $(id -u) -x beize-composito")?;
    ensure!(status == 0, "no compositor to kill: {lines:?}");
    greeter_in_front(shell)?;
    // The session ended with it: the environment goes last, and with it
    // `screen_goes_off`'s short times.
    let lines = shell.capture(
        "for i in $(seq 300); do systemctl --user show-environment | grep -q '^XDG_SESSION_ID=' \
         || break; sleep 0.2; [ $i -lt 300 ]; done; \
         systemctl --user unset-environment BEIZE_SCREEN_OFF_AFTER BEIZE_SCREEN_FADE; \
         systemctl --user show-environment | grep -c '^XDG_SESSION_ID=' | sed 's/^/BEIZE-LEFT /'",
    )?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-LEFT 0"),
        "the crashed desktop's session did not end: {lines:?}"
    );
    say!("  ok: the desktop crashed, the greeter came, and the session ended");
    Ok(())
}

/// How long the desktop and the lock screen may be silent in the scenarios
/// that wait for their watchdog; they say that they run every half of it.
/// The longest a machine stood still beside the others is 2.2 s
/// (`NESTED_MEMORY_MIB`), so none is ended for that.
pub(super) const WATCHDOG: Duration = Duration::from_secs(10);

/// Gives the desktop and the lock screen `WATCHDOG` instead of the 20 s that
/// Beize has, which it checks first. For what starts from here on: before
/// signing in.
pub(super) fn shorter_watchdogs(shell: &Shell) -> Result<()> {
    // From the files: systemd names the time of a unit only once it runs.
    const WATCHED: &str = "systemctl --user cat beize-compositor.service beize-lock.service \
                           | found '^WatchdogSec='";
    let shipped = shell.capture(WATCHED)?;
    ensure!(
        shipped == ["WatchdogSec=20", "WatchdogSec=20"],
        "the desktop and the lock screen should have a watchdog of 20 s each: {shipped:?}"
    );
    let seconds = WATCHDOG.as_secs();
    shell.capture(&format!(
        "run0 sh -c 'for u in beize-compositor beize-lock; do d=/run/systemd/user/$u.service.d; \
         mkdir -p $d && printf \"[Service]\\nWatchdogSec={seconds}\\n\" > $d/shorter.conf || exit; done' \
         && systemctl --user daemon-reload"
    ))?;
    let shorter = &*format!("WatchdogSec={seconds}");
    let now = shell.capture(WATCHED)?;
    ensure!(
        now == ["WatchdogSec=20", shorter, "WatchdogSec=20", shorter],
        "the shorter watchdogs did not take: {now:?}"
    );
    Ok(())
}

/// The desktop hangs (its compositor stopped, `kill -STOP`): systemd's
/// watchdog ends it (`WATCHDOG`, then SIGKILL 5 s after SIGABRT, which a stopped
/// process does not take), and the greeter comes. Before, the desktop of a
/// new login showed: news.
pub(super) fn hang_shows_greeter(shell: &Shell, qmp: &Path) -> Result<()> {
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    wait_for_login_status(shell, &format!("{SMOKE_USER}'s desktop shows"))?;
    let (status, lines) = shell.attempt(
        "systemctl --user show -P WatchdogUSec beize-compositor.service; \
         pkill -STOP -u $(id -u) -x beize-composito",
    )?;
    ensure!(
        status == 0 && lines.first() == Some(&format!("{}s", WATCHDOG.as_secs())),
        "no compositor to stop, or none watched (WatchdogUSec): {lines:?}"
    );
    greeter_in_front(shell)?;
    let lines = shell.capture(
        "journalctl --user -b -q -o cat -u beize-compositor.service \
         | grep -E 'Watchdog timeout|State .stop-watchdog. timed out' | sed 's/^/BEIZE-DOG /'",
    )?;
    ensure!(
        lines.iter().any(|l| l.contains("Watchdog timeout")),
        "the greeter came, but not by the watchdog: {lines:?}"
    );
    say!("  ok: the desktop hung, the watchdog ended it, and the greeter came");
    Ok(())
}

/// The greeter holds: its screen crashing comes back in the same session
/// (the compositor stays, RestartMode=direct), and greeters that each
/// showed – signing out often – never add up to "cannot start" (its start
/// limit is reset once it shows). Without either, the console's login
/// would have VT 1.
pub(super) fn greeter_holds(shell: &Shell) -> Result<()> {
    let lines = shell.capture(
        "run0 sh -c 'p() { pgrep -u beize-greeter -xf /usr/lib/beize/$1; }; \
         shown() { journalctl -b -q -o cat -u beize-login.service | grep -cx \"beize-login: the greeter shows\"; }; \
         c=$(p beize-compositor); u=$(p beize-login-ui); kill -SEGV $u; \
         for i in $(seq 100); do n=$(p beize-login-ui); [ -n \"$n\" ] && [ \"$n\" != \"$u\" ] && break; sleep 0.2; \
         [ $i -lt 100 ] || echo BEIZE-IN-VAIN; done; \
         echo BEIZE-UI $u ${n:-none}; echo BEIZE-COMPOSITOR $c $(p beize-compositor); \
         for try in 1 2 3 4 5 6; do b=$(shown); systemctl restart beize-greeter.service; \
         for i in $(seq 150); do [ $(shown) -gt $b ] && break; sleep 0.2; \
         [ $i -lt 150 ] || echo BEIZE-IN-VAIN; done; \
         [ $(shown) -gt $b ] && echo BEIZE-SHOWN; done; \
         systemctl is-active getty@tty1.service beize-login.service | sed \"s/^/BEIZE-STATE /\"'",
    )?;
    let ui = lines.iter().find_map(|l| l.strip_prefix("BEIZE-UI "));
    let compositor = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-COMPOSITOR "));
    let restarted = ui.is_some_and(|ui| {
        let pids: Vec<&str> = ui.split(' ').collect();
        pids.len() == 2 && pids[1] != "none" && pids[0] != pids[1]
    });
    let same = compositor.is_some_and(|c| {
        let pids: Vec<&str> = c.split(' ').collect();
        pids.len() == 2 && !pids[0].is_empty() && pids[0] == pids[1]
    });
    ensure!(
        restarted && same,
        "the greeter's screen crashed: it should come back, its compositor stay: {lines:?}"
    );
    let shown = lines.iter().filter(|l| *l == "BEIZE-SHOWN").count();
    let states: Vec<&str> = lines
        .iter()
        .filter_map(|l| l.strip_prefix("BEIZE-STATE "))
        .collect();
    ensure!(
        shown == 6 && states == ["inactive", "active"],
        "six greeters in a row, each shown ({shown}), must leave VT 1 to the greeter \
         (getty, beize-login): {states:?}; {lines:?}"
    );
    greeter_in_front(shell)?;
    say!(
        "  ok: the greeter's screen crashed and came back in the same session; six greeters in \
         a row, each shown, did not count as one that cannot start"
    );
    Ok(())
}

/// The greeter cannot start, again and again: systemd gives up on it, and
/// the console's login takes VT 1 – never a black screen without a way in.
/// It ends beize-login (Conflicts=); beize-login's sockets go with it, so
/// no one starts it again over the console's login. Last: the scenario
/// ends with it.
pub(super) fn console_takes_over(shell: &Shell) -> Result<()> {
    let (status, lines) = shell.attempt(
        "run0 sh -c 'mkdir -p /run/systemd/system/beize-greeter.service.d \
         && printf \"[Service]\\nExecStart=\\nExecStart=/usr/bin/false\\n\" \
         > /run/systemd/system/beize-greeter.service.d/broken.conf \
         && systemctl daemon-reload && systemctl restart beize-greeter.service'; \
         for i in $(seq 300); do systemctl -q is-active getty@tty1.service && break; sleep 0.2; [ $i -lt 300 ]; done; systemctl is-active getty@tty1.service beize-login.service \
         beize-login-session.socket beize-login-control.socket | sed 's/^/BEIZE-STATE /'; \
         varlinkctl call unix:/run/beize-login/session io.beize.Session.Ready '{}' > /dev/null \
         2>&1 && echo BEIZE-ANSWERED; \
         systemctl is-active getty@tty1.service | sed 's/^/BEIZE-AFTER /'; \
         sed 's/^/BEIZE-VT /' /sys/class/tty/tty0/active",
    )?;
    let states: Vec<&str> = lines
        .iter()
        .filter_map(|l| l.strip_prefix("BEIZE-STATE "))
        .collect();
    ensure!(
        states == ["active", "inactive", "inactive", "inactive"],
        "the console's login should have VT 1 and beize-login with its sockets be gone \
         (getty, beize-login, its sockets): {states:?} ({status}); {lines:?}"
    );
    ensure!(
        !lines.iter().any(|l| l == "BEIZE-ANSWERED")
            && lines.iter().any(|l| l == "BEIZE-AFTER active")
            && lines.iter().any(|l| l == "BEIZE-VT tty1"),
        "a connection to beize-login's socket started it over the console's login, or VT 1 is \
         not in front: {lines:?}"
    );
    say!(
        "  ok: a greeter that could not start gave VT 1 to the console's login, for good: \
         beize-login and its sockets went"
    );
    Ok(())
}

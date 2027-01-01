//! The authentication dialog (ADR 0031): the shell is polkit's agent for the
//! user's display session, the desktop's on its own VT (a Wayland session
//! from the start, ADR 0036, which logind elects). `run0 true` in the desktop's
//! terminal asks in the dialog: a wrong password keeps it open and says so,
//! the right one lets run0 run, Escape lets it fail. A window opening while
//! it asks opens behind, without the keyboard. No password lands in any
//! journal. Counter-checks: the serial console's run0 still asks there (its
//! session is not the agent's, `layout_follows` answers it); the right
//! password with a cookie polkitd never gave out gets the helper's FAILURE;
//! no one but polkitd may call the agent.

use super::*;

/// What the shell says when the dialog opens for the terminal's run0: the
/// app, and in people's words what systemd calls starting a transient unit
/// (VISION 4; no unit name).
const ASKS: (&str, &str) = (
    "authentication: Terminal | Terminal wants to run a command as administrator.",
    " | Enter your password to allow this.",
);

/// A menu of the shell's keeps the keyboard, whatever an app does with its windows: it
/// would close it, and hear what is typed next.
fn menu_keeps_keyboard(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    const FOCUS: &str = "keyboard focus";
    let start = |unit: &str| {
        until_session_says(shell, FOCUS, || {
            shell.capture(&format!(
                "systemd-run --user --quiet --collect --unit={unit} -p SyslogIdentifier={unit} \
                     /run/t/beize-testclient"
            ))
        })
    };
    start("menu-next")?;
    start("menu-front")?;
    let (beize, _) = super::menus::bar_buttons(shell)?;
    until_shell_says(shell, "BeizeMenu open", || click(qmp, screen, beize, 1))?;
    let closed = shell_mark(shell, "BeizeMenu closed")?;
    let focus = session_mark(shell, FOCUS)?;
    until_compositor_says(shell, "destroyed beize-testclient", || {
        shell.capture("systemctl --user stop menu-front")
    })?;
    pause::nothing_happens(Duration::from_millis(500));
    ensure!(
        !focus.heard()? && !closed.heard()?,
        "a window that went closed Beize's menu, or the next took the keyboard from it"
    );
    keys(qmp, &["esc"])?;
    closed.again()?;
    focus
        .again()
        .context("the next window did not get the keyboard after the menu")?;
    shell.capture("systemctl --user stop menu-next")?;
    say!("  ok: Beize's menu keeps the keyboard when the window in front goes");
    Ok(())
}

/// How often the shell said it asks for the terminal's run0.
fn asked(shell: &Shell) -> Result<usize> {
    let lines = shell.capture(SHELL_SAID)?;
    Ok(lines
        .iter()
        .filter(|l| l.starts_with(ASKS.0) && l.ends_with(ASKS.1))
        .count())
}
/// The script the terminal runs: run0, its exit status appended to a file.
const SCRIPT: &str = "auth-test";
/// sd-bus' default method call timeout, which both run0's call and PID 1's
/// question to polkitd had: the dialog stays open beyond it before the
/// wrong password, as a user may, and run0 still runs – while polkit asks
/// the user, neither call times out (recipes/patches/systemd, as libpolkit's
/// own calls). 0.5.130 on hardware: after 25 s polkitd cancelled the dialog
/// under the owner and run0 failed. Only the real wait tests both: PID 1
/// does not read run0's `SYSTEMD_BUS_TIMEOUT`.
const BUS_TIMEOUT: Duration = Duration::from_secs(25);
const WRONG: &str = "wrong-pw1";
/// The compositor's line for a window that opened behind (ADR 0030).
const BEHIND: &str = "opens behind: Beize holds the keyboard";

pub(super) fn authentication(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
) -> Result<()> {
    menu_keeps_keyboard(shell, qmp, screen)?;
    // The agent is the display session's: the desktop's, on a VT of its
    // own (ADR 0036), not the greeter's VT 1.
    let agent = wait_for_shell_line(shell, |l| l.starts_with("polkit agent for session "))?;
    let said = shell.capture(
        "d=$(loginctl show-user $(id -u) -p Display --value); echo \"BEIZE-SAID $d \
         $(loginctl show-session $d -p TTY --value)\"",
    )?;
    let display = said
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-SAID "))
        .unwrap_or_default()
        .to_owned();
    let (session, tty) = display.split_once(' ').unwrap_or_default();
    ensure!(
        tty.starts_with("tty")
            && tty != "tty1"
            && agent == format!("polkit agent for session {session}"),
        "the shell's polkit agent is not the desktop session's: {agent:?}, display {display:?}"
    );

    let (status, lines) = shell.attempt(&format!(
        "printf 'run0 true; echo run0 $? >> %s/{SCRIPT}.out\\n' \"$HOME\" > ~/{SCRIPT} \
         && rm -f ~/{SCRIPT}.out"
    ))?;
    ensure!(status == 0, "could not write the script: {lines:?}");
    let outcomes = || -> Result<Vec<String>> {
        let lines = shell.capture(&format!(
            "[ ! -e ~/{SCRIPT}.out ] || sed 's/^/BEIZE-SAID /' ~/{SCRIPT}.out"
        ))?;
        Ok(lines
            .iter()
            .filter_map(|l| l.strip_prefix("BEIZE-SAID "))
            .map(str::to_owned)
            .collect())
    };
    let types = |command: &str| -> Result<()> {
        // Into the terminal, near its top left, away from the dialog.
        let ((x, y), _) = last_placed(shell, "beize-terminal")?;
        click(
            qmp,
            screen,
            (i32::try_from(x + 40)?, i32::try_from(y + TITLE_BAR + 40)?),
            1,
        )?;
        // The click's focus comes before the keys: the compositor takes
        // input in order.
        type_text(shell, qmp, command)
    };
    let asks = |n: usize| -> Result<()> {
        wait_for(|| Ok(asked(shell)? >= n))
            .with_context(|| format!("the dialog did not ask for run0 the {n}. time"))
    };

    types(&format!("bash {SCRIPT}"))?;
    asks(1)?;
    let asking = Instant::now();
    // The lock carries the terminal's own icon, as the dock draws it.
    wait_for_shell_line(shell, |l| l == "authentication badge: terminal-bold")?;
    pause::until_still(machine)?;
    self::screen(machine, "auth")?.write_png(&machine.screens.join("auth.png"))?;
    pause::on_purpose(
        (BUS_TIMEOUT + Duration::from_secs(1)).saturating_sub(asking.elapsed()),
        "beyond the bus timeout before anything is typed",
    );
    // A wrong password: the dialog stays and says so, the field empty – the
    // right one alone then has to pass.
    until_shell_says(shell, "authentication: failed", || {
        keys(qmp, &german_presses(WRONG)?)
    })?;
    // With the verdict it shook, and the shake ended (ADR 0032).
    wait_for_compositor_line(shell, "animation: dialog shakes")?;
    wait_for_compositor_line(shell, "animation: dialog shook")?;
    // Open as it is, it draws nothing: the same picture, drawn anew at every
    // refresh, looks still and keeps the GPU busy.
    super::animations::frames_stop_after(shell, "animation: dialog shook")?;
    pause::until_still(machine)?;
    self::screen(machine, "auth-failed")?.write_png(&machine.screens.join("auth-failed.png"))?;
    ensure!(
        shell_count(shell, "authentication: allowed")? == 0 && outcomes()?.is_empty(),
        "a wrong password let run0 run"
    );
    ensure!(
        asking.elapsed() > BUS_TIMEOUT,
        "the dialog asked only {:?}, not beyond the bus timeout {BUS_TIMEOUT:?}",
        asking.elapsed()
    );
    until_shell_says(shell, "authentication: allowed", || {
        keys(qmp, &german_presses(SMOKE_PASSWORD)?)
    })?;
    let open = asking.elapsed();
    let ran = wait_for(|| Ok(outcomes()?.len() == 1))
        .and_then(|()| outcomes())
        .context("run0 did not end after the dialog allowed it")?;
    ensure!(
        ran == ["run0 0"],
        "run0 did not run with the password from the dialog: {ran:?}"
    );
    // It appeared and went as a dialog, as the shell marked it.
    wait_for_compositor_line(shell, "animation: dialog appeared")?;
    wait_for_compositor_line(shell, "animation: dialog closed")?;
    say!(
        "  ok: run0 in the terminal asked in the dialog (\"{}…{}\"); a wrong password kept \
         it open and shook it, the right one alone let run0 run, {:.1} s after it asked, \
         beyond the bus timeout of {} s; it appeared and went animated",
        ASKS.0,
        ASKS.1,
        open.as_secs_f64(),
        BUS_TIMEOUT.as_secs()
    );

    // Asking again; a window opening meanwhile opens behind, without the
    // keyboard; Escape then lets run0 fail.
    // polkit anew before that, as an update of it would: it forgot the agent,
    // and the shell signs up again.
    let signed_up = shell_count(shell, &agent)?;
    shell.capture("run0 systemctl restart polkit.service")?;
    wait_for(|| Ok(shell_count(shell, &agent)? > signed_up))
        .context("the shell did not sign up with a polkit that started anew")?;
    // An app with a menu open that takes every key and never closes: the
    // password is not for it. The dialog comes by itself, as a click or a key for the
    // terminal would end the menu.
    shell.capture(&format!(
        "rm -f ~/{SCRIPT}.go; printf 'until [ -e ~/{SCRIPT}.go ]; do sleep 0.1; done; \
         . ~/{SCRIPT}\\n' > ~/{SCRIPT}-later"
    ))?;
    types(&format!("bash {SCRIPT}-later"))?;
    let held = |line: &str| session_mark(shell, &format!("held menu: {line}"));
    let window = held("window")?;
    // Below it another, which is next when it goes.
    until_session_says(shell, "keyboard focus", || {
        shell.capture(
            "systemd-run --user --quiet --collect --unit=auth-next -p SyslogIdentifier=auth-next \
                 /run/t/beize-testclient",
        )
    })?;
    shell.capture(
        "systemd-run --user --quiet --collect --unit=auth-held -p SyslogIdentifier=auth-held \
             /run/t/beize-testclient --open-menu",
    )?;
    window.again()?;
    let asked = held("asked")?;
    keys(qmp, &["a"])?;
    asked.again()?;
    let key = held("key")?;
    keys(qmp, &["c"])?;
    key.again()
        .context("the menu did not have the keyboard before the dialog came")?;
    shell.capture(&format!("touch ~/{SCRIPT}.go"))?;
    asks(2)?;
    let key = held("key")?;
    keys(qmp, &["b"])?;
    pause::nothing_happens(Duration::from_secs(1));
    ensure!(
        !key.heard()?,
        "a key typed into the dialog went to an app's open menu"
    );
    // Not for a moment either: with the keyboard it would hear which keys are down.
    until_compositor_says(shell, "destroyed beize-testclient", || {
        shell.capture("systemctl --user stop auth-held")
    })?;
    pause::nothing_happens(Duration::from_millis(500));
    let lines = shell.capture(
        "echo FOCUS $(journalctl --user -b -t auth-next -o cat | grep -cx 'keyboard focus'); \
         systemctl --user stop auth-next",
    )?;
    ensure!(
        lines.iter().any(|l| l == "FOCUS 1"),
        "the window below the one that went had the keyboard during the dialog: {lines:?}"
    );
    let behind = |shell: &Shell| -> Result<usize> {
        let lines = shell.capture(&format!(
            "journalctl --user -b -u beize-compositor.service -o cat | grep -c '{BEHIND}' \
             | sed 's/^/BEIZE-COUNT /'"
        ))?;
        lines
            .iter()
            .find_map(|l| l.strip_prefix("BEIZE-COUNT ")?.trim().parse().ok())
            .context("the windows opened behind were not counted")
    };
    let before = behind(shell)?;
    let lines = shell.capture(&format!(
        "systemd-run --user --unit=auth-behind -p SyslogIdentifier=auth-behind /run/t/beize-testclient; \
         for i in $(seq 300); do [ $(journalctl --user -b -u beize-compositor.service -o cat \
         | grep -c '{BEHIND}') -gt {before} ] && break; sleep 0.2; [ $i -lt 300 ]; done; \
         journalctl --user -t auth-behind -o cat | found -E '^(configure|keyboard focus)'; \
         systemctl --user stop auth-behind || true"
    ))?;
    ensure!(
        behind(shell)? == before + 1
            && lines.iter().any(|l| l.starts_with("configure "))
            && !lines.iter().any(|l| l.starts_with("keyboard focus")),
        "a window opening during the dialog did not open behind without the keyboard: {lines:?}"
    );
    // Its keys went nowhere else: the dialog is still open.
    ensure!(
        shell_count(shell, "authentication: cancelled")? == 0,
        "the dialog closed when a window opened"
    );
    until_shell_says(shell, "authentication: cancelled", || keys(qmp, &["esc"]))?;
    let ran = wait_for(|| Ok(outcomes()?.len() == 2))
        .and_then(|()| outcomes())
        .context("run0 did not end after Escape")?;
    ensure!(
        ran.get(1).is_some_and(|l| l != "run0 0"),
        "run0 ran although the dialog was cancelled: {ran:?}"
    );
    say!(
        "  ok: polkit started anew asks in the dialog too; a window opening during it opened \
         behind without the keyboard; Escape let run0 fail"
    );

    // No password in any journal of this boot – the system's too, which the
    // owner reads as a member of wheel (polkit's helper writes there).
    let lines = shell.capture(&format!(
        "echo BEIZE-HELPER $(journalctl -b -o cat -u 'polkit-agent-helper@*' | wc -l); \
         echo BEIZE-FOUND $(journalctl -b -o cat | grep -c -e '{SMOKE_PASSWORD}' -e '{WRONG}')"
    ))?;
    let number = |prefix: &str| {
        lines
            .iter()
            .find_map(|l| l.strip_prefix(prefix)?.trim().parse::<usize>().ok())
    };
    ensure!(
        number("BEIZE-HELPER ").is_some_and(|n| n > 0),
        "the system journal with polkit's helper is not readable here: {lines:?}"
    );
    ensure!(
        number("BEIZE-FOUND ") == Some(0),
        "a password is in this boot's journal: {lines:?}"
    );
    say!("  ok: neither password is in any journal of this boot");

    // Counter-checks. The right password with a cookie polkitd never gave
    // out: the helper says FAILURE – the password alone allows nothing.
    let lines = shell.capture(&format!(
        "printf '%s\\n' '{SMOKE_PASSWORD}' | /run/t/beize-testclient --polkit-helper \
         beize-no-such-cookie"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "helper: FAILURE"),
        "polkit's helper did not refuse a cookie polkitd never gave out: {lines:?}"
    );
    // Only polkitd may call the agent (polkit's bus policy): the owner may not.
    let lines = shell.capture(
        "n=$(busctl --system --no-legend list | awk '$3 == \"beize-shell\" { print $1; exit }'); \
         echo BEIZE-NAME $n; busctl --system call \"$n\" \
         /org/freedesktop/PolicyKit1/AuthenticationAgent \
         org.freedesktop.PolicyKit1.AuthenticationAgent CancelAuthentication s x 2>&1 || true",
    )?;
    ensure!(
        lines
            .iter()
            .any(|l| l.starts_with("BEIZE-NAME :") && l.len() > "BEIZE-NAME :".len())
            && lines.iter().any(|l| l.contains("Access denied")),
        "the owner could call the shell's polkit agent: {lines:?}"
    );
    say!(
        "  ok: counter-checks – the right password with a made-up cookie gets the helper's \
         FAILURE; the owner may not call the agent, only polkitd"
    );
    Ok(())
}

/// Waits until `done`, as long as a screen may take.
fn wait_for(mut done: impl FnMut() -> Result<bool>) -> Result<()> {
    let deadline = Instant::now() + SCREEN_TIMEOUT;
    while !done()? {
        ensure!(Instant::now() < deadline, "not in time");
        pause::look_again(Duration::from_millis(200));
    }
    Ok(())
}

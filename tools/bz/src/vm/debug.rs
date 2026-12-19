//! `bz debug`: boots a VM headless, runs commands on its root shell and
//! prints what they output – for looking inside the guest (journal, PCRs,
//! ...) without typing at `bz run`.

use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};

use super::console::{self, Answers, ConsoleEvent, REPORT_TIMEOUT, Session, strip_ansi};
use super::machine::{Machine, clear_boot_logs};
use super::run::{self, DEBUG_CONSOLE_CREDENTIALS};
use crate::paths::Paths;
use crate::say;
use crate::util;

/// systemd's last line of a boot; the root shell (serial getty) starts after
/// the first-boot setup, which runs before this target.
const BOOTED: &str = "Reached target Graphical Interface";
/// agetty logs the user in on the serial console. From then on systemd
/// prints no status there (`manager_get_show_status`: a service has the
/// console), so `BOOTED` never shows if the start still goes on – agetty
/// waits for it, but 5 s at most (Type=idle).
const LOGGED_IN: &str = "(automatic login)";
/// Waits for the rest of the start; the status is 0 once it is done.
const REST_OF_THE_START: &str = "for i in $(seq 600); do \
    systemctl -q is-active graphical.target && break; sleep 0.2; done; \
    systemctl -q is-active graphical.target";
/// How long the root shell may take to answer after the boot.
const SHELL_TIMEOUT: Duration = Duration::from_secs(30);
/// How long one command may run.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(120);
pub(super) const POWER_OFF_TIMEOUT: Duration = Duration::from_secs(60);

/// The shell prints this plus a tag after each command. It is typed as
/// `printf 'BZ-DEBUG-%s\n' TAG`, so the echo of the typed line never matches.
const MARKER: &str = "BZ-DEBUG-";

/// Boots `machine` (`run`, or a machine `bz smoke` left in build/work),
/// optionally with another TPM state directory, types `recovery_key` if the
/// boot asks for it and runs `commands` on the root shell (`@wait N` pauses
/// N seconds, `@screendump FILE` saves the screen as PNG, `@keys K…`
/// presses keys by QEMU name, `ctrl+alt+f2` together, `@mouse DX DY
/// [click]` moves the mouse, `@click X Y` clicks exactly there through the
/// tablet, as the desktop smoke does), then powers off.
/// Beize's test programs come along on the test medium
/// (`/dev/disk/by-id/virtio-beize-test`, EROFS).
pub fn debug(
    paths: &Paths,
    machine: &str,
    recovery_key: Option<&str>,
    tpm: Option<&str>,
    screen: Option<(u32, u32)>,
    commands: &[String],
) -> Result<()> {
    let mut machine = if machine == "run" {
        run::machine(paths)?
    } else {
        let found = Machine::named(paths, machine);
        ensure!(
            found.disk.exists() && found.vars.exists(),
            "no machine \"{machine}\" in {}: use `run` or a disk left there by `bz smoke`",
            paths.work.display()
        );
        clear_boot_logs(paths)?;
        say!("  {machine}: as its test left it, not the current code");
        found
    };
    if let Some(tpm) = tpm {
        machine.tpm = paths.variant_work.join(tpm);
        ensure!(
            machine.tpm.is_dir(),
            "no TPM state in {}",
            machine.tpm.display()
        );
    }
    machine.test_medium = super::machine::test_medium(paths)?;
    machine.screen = screen;
    // `@click` lands on the pixel through it.
    machine.tablet = true;
    let (w, h) = screen.unwrap_or((1280, 800));
    let screen_size = (w as usize, h as usize);
    // By hand the desktop runs too.
    machine.drawing = true;
    let answers = recovery_key.map_or_else(Answers::none, Answers::recovery_key);

    util::step(&format!("Booting {}", machine.name()));
    let shell = Shell::boot(
        &machine,
        &answers,
        &DEBUG_CONSOLE_CREDENTIALS,
        recovery_key.is_some(),
    )?;

    util::step("Running the commands");
    for (number, command) in commands.iter().enumerate() {
        if let Some(seconds) = command.strip_prefix("@wait ") {
            let seconds: f64 = seconds.trim().parse()?;
            shell.wait_for(Duration::from_secs_f64(seconds), true, |_| false)?;
            continue;
        }
        if let Some(file) = command.strip_prefix("@screendump ") {
            let file = paths.root.join(file.trim());
            console::screendump(&machine.qmp(), &file)?;
            say!("  screen -> {}", file.display());
            continue;
        }
        if let Some(keys) = command.strip_prefix("@keys ") {
            let keys: Vec<&str> = keys.split_whitespace().collect();
            console::keys(&machine.qmp(), &keys)?;
            continue;
        }
        if let Some(at) = command.strip_prefix("@click ") {
            let (x, y) = at
                .trim()
                .split_once(' ')
                .and_then(|(x, y)| Some((x.parse().ok()?, y.trim().parse().ok()?)))
                .context("@click X Y")?;
            console::click(&machine.qmp(), screen_size, (x, y), 1)?;
            continue;
        }
        if let Some(motion) = command.strip_prefix("@mouse ") {
            let (click, motion) = match motion.trim().strip_suffix(" click") {
                Some(motion) => (true, motion),
                None => (false, motion),
            };
            let (dx, dy) = motion
                .trim()
                .split_once(' ')
                .and_then(|(x, y)| Some((x.parse().ok()?, y.trim().parse().ok()?)))
                .context("@mouse DX DY [click]")?;
            console::mouse(&machine.qmp(), dx, dy, click)?;
            continue;
        }
        let tag = number.to_string();
        shell
            .session
            .type_line(&format!("{command}; {}", marker_command(&tag)));
        let done = format!("{MARKER}{tag}");
        if !shell.wait_for(COMMAND_TIMEOUT, true, |line| line == done)? {
            say!(
                "  warning: `{command}` did not finish within {}s",
                COMMAND_TIMEOUT.as_secs()
            );
        }
    }

    // `exec`: no interactive shell is left on the console while systemd
    // stops its getty (it ignores SIGTERM). Once a power-off hung there for
    // over a minute; not reproduced, the cause is unproven.
    shell.session.type_line("exec systemctl poweroff");
    if !shell.session.power_off_within(POWER_OFF_TIMEOUT)? {
        say!("  warning: the machine did not power off, it was stopped");
    }
    Ok(())
}

/// The command that makes the shell print the marker with `tag`.
fn marker_command(tag: &str) -> String {
    format!("printf '{MARKER}%s\\n' {tag}")
}

/// The shell on the serial console of a booting machine: root's for `bz
/// debug`, the owner's in the smoke test (by the credentials it boots with).
pub(super) struct Shell {
    session: Session,
    key_given: bool,
}

impl Shell {
    /// Boots `machine` with `credentials` that log a user in on the serial
    /// console, and waits until the shell answers.
    pub(super) fn boot(
        machine: &Machine,
        answers: &Answers,
        credentials: &[&str],
        key_given: bool,
    ) -> Result<Self> {
        let shell = Self {
            session: Session::start(machine, answers, credentials)?,
            key_given,
        };
        let booted = shell.wait_for(REPORT_TIMEOUT, false, |line| {
            line.contains(BOOTED) || line.contains(LOGGED_IN)
        })?;
        if !booted {
            shell.still_there("while it booted")?;
            bail!(
                "the system did not finish booting within {}s",
                REPORT_TIMEOUT.as_secs()
            );
        }
        shell.wait_until_ready()?;
        let (status, _) = shell.capture(REST_OF_THE_START)?;
        ensure!(
            status == 0,
            "the system did not finish booting: graphical.target is not reached"
        );
        // The console is a terminal, so journalctl, systemctl and others
        // would wait in less for a key; bz reads their output instead.
        let (status, lines) = shell.capture("export SYSTEMD_PAGER=cat PAGER=cat")?;
        ensure!(
            status == 0,
            "could not turn off the pager (exit status {status}): {lines:?}"
        );
        Ok(shell)
    }

    /// Runs `command` and returns its exit status and the console lines it
    /// printed (without the echo of the command line itself).
    pub(super) fn capture(&self, command: &str) -> Result<(i32, Vec<String>)> {
        self.session
            .type_line(&format!("{command}; {}", marker_command("rc$?")));
        let done = format!("{MARKER}rc");
        let echo = format!("; printf '{MARKER}");
        let deadline = Instant::now() + COMMAND_TIMEOUT;
        let mut lines = Vec::new();
        while let Some(event) = self.session.next(deadline) {
            let ConsoleEvent::Line(line) = event else {
                continue;
            };
            let Some(line) = output_line(&line, &echo) else {
                continue;
            };
            // Glued to the output if that ends without a line break.
            if let Some((output, status)) = line.split_once(&done) {
                if !output.is_empty() {
                    lines.push(output.to_owned());
                }
                return Ok((status.parse()?, lines));
            }
            lines.push(line);
        }
        self.still_there(&format!("during `{command}`"))?;
        bail!(
            "`{command}` did not finish within {}s",
            COMMAND_TIMEOUT.as_secs()
        )
    }

    /// Stops the machine (the test needs no clean power-off).
    pub(super) fn stop(self) -> Result<()> {
        self.session.power_off_within(Duration::ZERO)?;
        Ok(())
    }

    /// Types `command`, which ends the machine by itself; returns whether
    /// it did within `grace`.
    pub(super) fn ends(self, command: &str, grace: Duration) -> Result<bool> {
        self.session.type_line(command);
        self.session.power_off_within(grace)
    }

    /// Types `command` without waiting for it.
    pub(super) fn begin(&self, command: &str) {
        self.session.type_line(command);
    }

    /// As `ends`, with every line the console showed.
    pub(super) fn ends_saying(self, command: &str, grace: Duration) -> Result<(bool, Vec<String>)> {
        self.session.type_line(command);
        self.session.last_words(grace)
    }

    /// Ends the console's login for good and waits until logind has let the
    /// user go, then does `then`, which ends the machine from outside it (a
    /// click); returns whether it did within `grace`. Only logged out, the
    /// console would sign the user in again by itself. The login may end in
    /// the middle of an escape sequence, which would swallow what follows on
    /// its line: hence the empty line first.
    pub(super) fn leaves_then(
        self,
        then: impl FnOnce() -> Result<()>,
        grace: Duration,
    ) -> Result<bool> {
        const LEFT: &str = "BEIZE-LEFT";
        self.session.type_line(&format!(
            "exec run0 systemd-run --quiet --no-block sh -c 'systemctl stop \
             serial-getty@ttyS0.service; while loginctl show-user smoke -P State \
             2>/dev/null | grep -qE \"active|online\"; do sleep 0.1; done; \
             {{ echo; echo {LEFT}; }} > /dev/ttyS0'"
        ));
        ensure!(
            self.wait_for(COMMAND_TIMEOUT, false, |line| line.trim() == LEFT)?,
            "the user did not leave with the console's login"
        );
        then()?;
        self.session.power_off_within(grace)
    }

    /// Powers the machine off cleanly, so everything written reaches the disk.
    pub(super) fn power_off(self) -> Result<()> {
        // `exec`: see `debug`.
        self.session.type_line("exec systemctl poweroff");
        ensure!(
            self.session.power_off_within(POWER_OFF_TIMEOUT)?,
            "the machine did not power off within {}s",
            POWER_OFF_TIMEOUT.as_secs()
        );
        Ok(())
    }
}

impl Shell {
    /// Reads console lines until one matches `wanted` (true) or `timeout`
    /// passes (false), printing them to stdout if `print`.
    fn wait_for(
        &self,
        timeout: Duration,
        print: bool,
        wanted: impl Fn(&str) -> bool,
    ) -> Result<bool> {
        let deadline = Instant::now() + timeout;
        while let Some(event) = self.session.next(deadline) {
            match event {
                ConsoleEvent::Line(line) => {
                    // The shell redraws its prompt after a carriage return:
                    // keep what a terminal would show.
                    let line = strip_ansi(line.rsplit('\r').next().unwrap_or_default());
                    if wanted(&line) {
                        return Ok(true);
                    }
                    if print && !line.starts_with(MARKER) {
                        // The echo of a typed command, without the marker.
                        let shown = line
                            .find(&format!("; printf '{MARKER}"))
                            .map_or(line.as_str(), |end| &line[..end]);
                        println!("{shown}");
                    }
                }
                ConsoleEvent::Prompted if !self.key_given => {
                    bail!("the boot asks for the recovery key; pass --recovery-key")
                }
                ConsoleEvent::Prompted => {}
            }
        }
        Ok(false)
    }

    /// Fails with QEMU's own words if it is gone, at once and not after the
    /// timeout of whatever was waited for.
    fn still_there(&self, when: &str) -> Result<()> {
        match self.session.ended() {
            Some(why) => bail!("{when}: {why}"),
            None => Ok(()),
        }
    }

    /// Types the marker until the shell answers: getty starts a moment after
    /// the boot, and what is typed before is lost.
    fn wait_until_ready(&self) -> Result<()> {
        let deadline = Instant::now() + SHELL_TIMEOUT;
        let ready = format!("{MARKER}ready");
        // Without quotes: `login` throws away what was typed before it, and
        // half of a line with quotes would leave one open – the shell then
        // takes every line after it as part of that text.
        let command = format!(r"printf %s%s\\n {MARKER} ready");
        while Instant::now() < deadline {
            self.session.type_line(&command);
            if self.wait_for(Duration::from_secs(2), false, |line| line == ready)? {
                return Ok(());
            }
        }
        bail!(
            "the root shell on the serial console did not answer within {}s",
            SHELL_TIMEOUT.as_secs()
        )
    }
}

/// What a console line says, if it is output: not the echo of the command
/// typed, which is known by the whole line – the shell redraws a long one
/// where it wraps (`\r`, cursor up and right, its last characters), and
/// what follows the last `\r` may be only "?". Otherwise what a terminal
/// shows: the part after the last `\r`, without escape sequences.
fn output_line(line: &str, echo: &str) -> Option<String> {
    if strip_ansi(line).contains(echo) {
        return None;
    }
    Some(strip_ansi(line.rsplit('\r').next().unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_redrawn_echo_is_no_output() {
        let echo = format!("; printf '{MARKER}");
        // As the console sent it (smoke desktop, 17.12.): the echo, then the
        // shell's redraw of its wrapped end.
        let redrawn = format!(
            "journalctl -p warning -o cat; printf '{MARKER}%s\\n' rc$? \r\x1b[A{}\x1b[K?",
            "\x1b[C".repeat(80)
        );
        assert_eq!(output_line(&redrawn, &echo), None);
        assert_eq!(
            output_line("warning one", &echo).as_deref(),
            Some("warning one")
        );
        assert_eq!(
            output_line("half\rwhole", &echo).as_deref(),
            Some("whole"),
            "a line redrawn after a carriage return shows its last part"
        );
    }
}

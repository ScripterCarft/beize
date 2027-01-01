//! `bz debug`: boots a VM headless, runs commands on its root shell and
//! prints what they output – for looking inside the guest (journal, PCRs,
//! ...) without typing at `bz run`.

use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};

use super::console::{
    self, Answers, ConsoleEvent, PASSWORD_PROMPT, REPORT_TIMEOUT, RUN0, Session, strip_ansi,
};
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
    systemctl -q is-active graphical.target && break; sleep 0.2; [ $i -lt 600 ]; done";
/// How long the root shell may take to answer after the boot.
const SHELL_TIMEOUT: Duration = Duration::from_secs(30);
/// How long one command may run.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(120);
pub(super) const POWER_OFF_TIMEOUT: Duration = Duration::from_secs(60);

/// The shell prints this plus a tag after each command. It is typed as
/// `printf 'BZ-DEBUG-%s\n' TAG`, so the echo of the typed line never matches.
const MARKER: &str = "BZ-DEBUG-";
/// In front of each step of a command that failed, see [`Shell::capture`].
const FAILED_STEP: &str = "BZ-FAILED-";
/// What a loop inside `sh -c` says when its time is up: the ERR trap does not
/// reach in there.
const IN_VAIN: &str = "BEIZE-IN-VAIN";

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
    /// console, and waits until the shell answers and the start is over.
    pub(super) fn boot(
        machine: &Machine,
        answers: &Answers,
        credentials: &[&str],
        key_given: bool,
    ) -> Result<Self> {
        let shell = Self::boot_so_far(machine, answers, credentials, key_given)?;
        shell.rest_of_the_start()?;
        Ok(shell)
    }

    /// `boot` while the start still goes on (the greeter waits for a GPU):
    /// until the shell answers. `rest_of_the_start` waits for the rest.
    pub(super) fn boot_so_far(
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
                "the system did not finish booting within {}s; its CPUs: {}",
                REPORT_TIMEOUT.as_secs(),
                super::console::what_cpus_do(machine)
            );
        }
        shell.wait_until_ready()?;
        // The console is a terminal, so journalctl, systemctl and others
        // would wait in less for a key; bz reads their output instead.
        // `found`: what grep finds, nothing as well (its status 1), while a
        // grep that cannot look fails. So a test asks before the first line
        // is there and says itself what it misses (`smoke/sources.rs`).
        shell.capture(&format!(
            "export SYSTEMD_PAGER=cat PAGER=cat; found() {{ grep \"$@\" || [ $? = 1 ]; }}; {RUN0}"
        ))?;
        Ok(shell)
    }

    pub(super) fn rest_of_the_start(&self) -> Result<()> {
        self.capture(REST_OF_THE_START)
            .context("the system did not finish booting: graphical.target is not reached")?;
        Ok(())
    }

    /// Runs `command` and returns the console lines it printed. Every step of
    /// it has to succeed, also one in the middle (bash's ERR trap): a step
    /// that may fail says so itself (`|| true`). Not seen is a step in front
    /// of `&&`, which bash takes for a condition, and one in front of a pipe.
    pub(super) fn capture(&self, command: &str) -> Result<Vec<String>> {
        let (status, lines) = self.attempt(&format!(
            "trap 'echo \"{FAILED_STEP}\"\"$? $BASH_COMMAND\"' ERR; {command}; \
             bz_status=$?; trap - ERR; (exit $bz_status)"
        ))?;
        let (failed, lines) = failed_steps(lines);
        ensure!(
            status == 0 && failed.is_empty(),
            "{} (exit status {status}) in `{command}`, which printed {lines:?}",
            if failed.is_empty() {
                "a step failed".to_owned()
            } else {
                failed.join(", ")
            }
        );
        Ok(lines)
    }

    /// Runs `command`, which may fail, and returns its exit status and the
    /// console lines it printed (without the echo of the command line itself).
    pub(super) fn attempt(&self, command: &str) -> Result<(i32, Vec<String>)> {
        ensure!(
            !command.contains('\n'),
            "a command is one line, the console runs each on its own: {command}"
        );
        ensure!(
            !loses_last_words(command),
            "the journal may not know whose a program's last words are; start it with \
             `-p SyslogIdentifier=NAME` and read it with `-t NAME`: {command}"
        );
        ensure!(
            !leaves_a_job(command),
            "bash tells of a job's end in the middle of whatever comes next; start it as \
             `p=$(PROGRAM > /dev/null & echo $!)`: {command}"
        );
        ensure!(
            !waits_in_vain_unsaid(command),
            "a loop that waits goes on as if nothing were wrong when its time is up; end it \
             with `sleep 0.2; [ $i -lt N ]; done` (in `sh -c`: `|| echo {IN_VAIN}`): {command}"
        );
        self.session
            .type_line(&format!("{command}; {}", marker_command("rc$?")));
        let done = format!("{MARKER}rc");
        let echo = format!("; printf '{MARKER}");
        let deadline = Instant::now() + COMMAND_TIMEOUT;
        let mut lines = Vec::new();
        let mut typing = false;
        while let Some(event) = self.session.next(deadline) {
            let ConsoleEvent::Line(line) = event else {
                continue;
            };
            let Some(line) = output_line(&line, &echo, &mut typing) else {
                continue;
            };
            // Glued to the output if that ends without a line break.
            if let Some((output, status)) = line.split_once(&done) {
                if !output.is_empty() {
                    lines.push(output.to_owned());
                }
                ensure!(
                    !lines.iter().any(|l| l == IN_VAIN),
                    "waited in vain in `{command}`, which printed {lines:?}"
                );
                ensure!(
                    !asked_unsaid(command, &lines),
                    "`{command}` asked for a password, and no `run0` in it says that it \
                     may: {lines:?}"
                );
                return Ok((exit_status(status)?, lines));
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

    /// Types `command` without waiting for it.
    pub(super) fn begin(&self, command: &str) {
        self.session.type_line(command);
    }

    /// Types `command`, which ends the machine by itself; returns whether it
    /// did within `grace`, and every line the console showed.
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
             2>/dev/null | grep -qE \"active|online\"; do sleep 0.1; [ $i -lt 600 ]; done; \
             {{ echo; echo {LEFT}; }} > /dev/ttyS0'"
        ));
        ensure!(
            self.wait_for(COMMAND_TIMEOUT, false, |line| line.trim() == LEFT)?,
            "the user did not leave with the console's login"
        );
        then()?;
        self.session.power_off_within(grace)
    }

    /// Does `then`, which ends the machine from outside it (a click, a key)
    /// while the user stays signed in – the lock screen's Shut Down…, which
    /// is the user's own; returns whether it did within `grace`, and the
    /// machine's journal.
    pub(super) fn off_after(
        self,
        then: impl FnOnce() -> Result<()>,
        grace: Duration,
    ) -> Result<(bool, String)> {
        then()?;
        self.session.off_with_journal(grace)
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

/// Whether a loop of `command` waits without failing once its time is up: one
/// that counts its looks with `i`. Another, over tries or files, judges itself.
fn waits_in_vain_unsaid(command: &str) -> bool {
    command.split("for i in ").skip(1).any(|rest| {
        let body = rest.split("done").next().unwrap_or_default();
        body.contains("sleep ") && !body.contains("[ $i -lt ")
    })
}

/// Whether `command` asked for the password though it has no `run0`: the
/// console gives the owner's each time, so a right somebody lost would pass
/// unseen.
fn asked_unsaid(command: &str, lines: &[String]) -> bool {
    !command.contains("run0")
        && lines
            .iter()
            .any(|l| l.trim_start().starts_with(PASSWORD_PROMPT))
}

/// Whether `command` starts or reads a program of the test in a way that can
/// lose what it says as it ends: journald looks up the unit when the first
/// line comes, and a program that is gone by then has none (20.12.: one line
/// of 3886, 40 s waited for it). The name given at the start is always there.
/// Beize's own services speak early, and their unit's other lines count too.
fn loses_last_words(command: &str) -> bool {
    const OWN: [&str; 5] = [
        "beize-compositor",
        "beize-shell",
        "beize-login-ui",
        "pipewire",
        "wireplumber",
    ];
    let unnamed = command.split("systemd-run ").skip(1).any(|run| {
        let options = run.split([';', '|']).next().unwrap_or_default();
        options.contains("--user")
            && options.contains("--unit=")
            && !options.contains("SyslogIdentifier=")
    });
    let by_unit = command.split("journalctl --user ").skip(1).any(|query| {
        let query = query.split([';', '|', ')']).next().unwrap_or_default();
        query
            .split("-u ")
            .skip(1)
            .any(|unit| !OWN.iter().any(|own| unit.starts_with(own)))
    });
    unnamed || by_unit
}

/// Whether `command` makes a program a job of the console's shell: bash says
/// "[1]+  Done ..." once it ends, also into the echo of the next command,
/// which then passes for output (20.12., 1 of 10 gates). Started in a
/// command substitution, it is no job of that shell.
fn leaves_a_job(command: &str) -> bool {
    command.contains("=$!")
}

/// The exit status from what follows its marker on the line. The kernel writes
/// to the same console and does not wait for the line's end: "0[   91.993708]
/// [drm:virtio_gpu…" (29.12., 1 of 3 gates, as `invalid digit found in string`).
fn exit_status(said: &str) -> Result<i32> {
    let digits = said.split(|c: char| !c.is_ascii_digit()).next();
    digits
        .unwrap_or_default()
        .parse()
        .with_context(|| format!("no exit status in {said:?}"))
}

/// Takes the steps that failed out of the lines a command printed, as words
/// for the report.
fn failed_steps(lines: Vec<String>) -> (Vec<String>, Vec<String>) {
    let (mut failed, mut printed) = (Vec::new(), Vec::new());
    for line in lines {
        let Some((before, step)) = line.split_once(FAILED_STEP) else {
            printed.push(line);
            continue;
        };
        // Glued to the output if that ends without a line break.
        if !before.is_empty() {
            printed.push(before.to_owned());
        }
        let (status, step) = step.split_once(' ').unwrap_or((step, ""));
        failed.push(if step.starts_with("[ $i -lt ") {
            "waited in vain".to_owned()
        } else {
            format!("`{step}` failed with {status}")
        });
    }
    (failed, printed)
}

/// What bash says before its prompt and before a command's output (OSC 133).
const PROMPT: &str = "\x1b]133;A";
const OUTPUT: &str = "\x1b]133;C";

/// What a console line says, if it is output: not the echo of the command
/// typed. That is known by its end (`echo`), or by where it stands, between
/// prompt and output (`typing`): the shell redraws a long one where it
/// wraps, mostly in the same line (`\r`, cursor up and right, its last
/// characters; what follows the last `\r` may be only "?"), now and then
/// with a line break (23.12.2026: its first half counted as a failed step).
/// Otherwise what a terminal shows: the part after the last `\r`, without
/// escape sequences.
fn output_line(line: &str, echo: &str, typing: &mut bool) -> Option<String> {
    if strip_ansi(line).contains(echo) {
        *typing = false;
        return None;
    }
    if line.contains(OUTPUT) {
        *typing = false;
    } else if *typing || line.contains(PROMPT) {
        *typing = true;
        return None;
    }
    Some(strip_ansi(line.rsplit('\r').next().unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the console printed it on 23.12.2026, shortened: the shell broke
    /// the echo at a multiple of its 80 columns.
    #[test]
    fn a_command_broken_in_two_is_no_output() {
        let read = |lines: &[&str]| -> Vec<String> {
            let mut typing = false;
            lines
                .iter()
                .filter_map(|l| output_line(l, "; printf 'BZ-DEBUG-", &mut typing))
                .collect()
        };
        let prompt = "\x1b[?2004h\x1b]0;\x07\x1b]133;A\x07\x1b[1mbeize\x1b[0m ~ $ ";
        let output = "\x1b[?2004l\r\x1b]133;C\x07menu rows: 1";
        let whole =
            format!("{prompt}trap 'echo \"BZ-FAILED-\"' ERR; said; printf 'BZ-DEBUG-%s' rc$?");
        let half = format!("{prompt}trap 'echo \"BZ-FAILED-\"' ERR; [ $(s");
        let rest = "\raid) ]; printf 'BZ-DEBUG-%s' rc$?";
        let expected = ["menu rows: 1", "BZ-DEBUG-rc0"];
        assert_eq!(read(&[&whole, output, "BZ-DEBUG-rc0"]), expected);
        assert_eq!(read(&[&half, rest, output, "BZ-DEBUG-rc0"]), expected);
        // Broken in its own end.
        let end = ["\raid; printf 'BZ-DE", "\rBUG-%s' rc$?"];
        assert_eq!(
            read(&[&half, end[0], end[1], output, "BZ-DEBUG-rc0"]),
            expected
        );
        // A shell that marks nothing.
        assert_eq!(
            read(&[
                "# said; printf 'BZ-DEBUG-%s' rc$?",
                "menu rows: 1",
                "BZ-DEBUG-rc0"
            ]),
            expected
        );
    }

    #[test]
    fn the_kernel_may_write_behind_the_exit_status() -> Result<()> {
        assert_eq!(exit_status("0")?, 0);
        assert_eq!(exit_status("0[   91.993708] [drm:virtio_gpu_dequ")?, 0);
        assert_eq!(exit_status("127[   91.993708] beize")?, 127);
        assert!(exit_status("[   91.993708] beize").is_err());
        Ok(())
    }

    #[test]
    fn a_question_for_the_password_is_expected() {
        let asked = ["Authentication is required.", "Password: "].map(str::to_owned);
        assert!(asked_unsaid("systemctl start x.service", &asked));
        assert!(!asked_unsaid("run0 systemctl start x.service", &asked));
        let other = ["New password set for guest.".to_owned()];
        assert!(!asked_unsaid("beize-account reset guest", &other));
    }

    #[test]
    fn a_failed_step_is_named() {
        let lines = [
            "one",
            "twoBZ-FAILED-3 systemctl is-active x",
            "BZ-FAILED-1 [ $i -lt 300 ]",
        ];
        let (failed, printed) = failed_steps(lines.map(str::to_owned).to_vec());
        assert_eq!(
            failed,
            ["`systemctl is-active x` failed with 3", "waited in vain"]
        );
        assert_eq!(printed, ["one", "two"]);
    }

    #[test]
    fn a_programs_last_words_are_found_by_its_name() {
        assert!(loses_last_words(
            "systemd-run --user --unit=x /run/t/y; true"
        ));
        assert!(!loses_last_words(
            "systemd-run --user --unit=x -p SyslogIdentifier=x /run/t/y"
        ));
        assert!(loses_last_words(
            "journalctl --user -u x -o cat | tail -n 1"
        ));
        assert!(!loses_last_words("journalctl --user -t x -o cat"));
        assert!(!loses_last_words(
            "journalctl --user -b -u beize-shell.service -o cat | grep -c y"
        ));
        assert!(!loses_last_words("journalctl -b -u beize-smoke-ap -o cat"));
    }

    #[test]
    fn a_background_program_is_no_job_of_the_console() {
        assert!(leaves_a_job("sleep 9 & p=$!; kill $p"));
        assert!(!leaves_a_job("p=$(sleep 9 > /dev/null & echo $!); kill $p"));
    }

    #[test]
    fn a_loop_says_when_its_time_is_up() {
        let good = "for i in $(seq 9); do x && break; sleep 0.2; [ $i -lt 9 ]; done";
        assert!(!waits_in_vain_unsaid(good));
        assert!(waits_in_vain_unsaid(&format!(
            "{good}; for i in $(seq 9); do y && break; sleep 0.2; done"
        )));
        assert!(!waits_in_vain_unsaid("for i in $(seq 40); do echo; done"));
        assert!(!waits_in_vain_unsaid(
            "for try in 1 2; do while x; do sleep 0.5; done; y && break; done"
        ));
        assert!(!waits_in_vain_unsaid(REST_OF_THE_START));
    }

    #[test]
    fn a_redrawn_echo_is_no_output() {
        let echo = format!("; printf '{MARKER}");
        // As the console sent it (smoke desktop, 17.12.): the echo, then the
        // shell's redraw of its wrapped end.
        let redrawn = format!(
            "journalctl -p warning -o cat; printf '{MARKER}%s\\n' rc$? \r\x1b[A{}\x1b[K?",
            "\x1b[C".repeat(80)
        );
        assert_eq!(output_line(&redrawn, &echo, &mut false), None);
        assert_eq!(
            output_line("warning one", &echo, &mut false).as_deref(),
            Some("warning one")
        );
        assert_eq!(
            output_line("half\rwhole", &echo, &mut false).as_deref(),
            Some("whole"),
            "a line redrawn after a carriage return shows its last part"
        );
    }
}

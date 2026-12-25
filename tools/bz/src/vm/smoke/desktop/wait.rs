//! Waiting on what the desktop says: its journal lines, windows placed,
//! terminals, the dock.

use super::*;

/// `text` as one word for the guest's shell.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// journalctl's option for `unit`; none for the whole session.
fn of(unit: &str) -> String {
    if unit == SESSION {
        String::new()
    } else {
        format!("-u {unit}")
    }
}

/// How often the service `unit` of the user said a line that `grep` (its
/// options and pattern) takes, this boot. Counted in the guest: its whole
/// journal over the serial console, a VM exit a byte, was 1.6 MB a run.
fn said(shell: &Shell, unit: &str, grep: &str) -> Result<usize> {
    let of = of(unit);
    let lines = shell.capture(&format!(
        "echo BEIZE-COUNT-$(journalctl --user -b {of} -o cat | grep -c {grep})"
    ))?;
    lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-COUNT-")?.trim().parse().ok())
        .with_context(|| format!("could not count {grep} of {unit}: {lines:?}"))
}

/// Waits until `unit` said such a line `count` times (`said`): the guest
/// follows the journal once and answers at the line, where it was asked anew
/// every 200 ms – work for its CPUs in the middle of what is tested.
fn wait_until_said(shell: &Shell, unit: &str, grep: &str, count: usize) -> Result<bool> {
    if count == 0 {
        return Ok(true);
    }
    // Not a pipe: the shell would wait for journalctl, which ends only with
    // the next line it writes.
    let lines = shell.capture(&format!(
        "timeout {} grep -q -m {count} {grep} \
         < <(exec journalctl --user -b {of} -o cat --lines=all --follow) \
         && echo BEIZE-HEARD || echo BEIZE-NOT-HEARD",
        SCREEN_TIMEOUT.as_secs(),
        of = of(unit)
    ))?;
    Ok(lines.iter().any(|l| l == "BEIZE-HEARD"))
}

/// What `unit` said last, for the message of a wait in vain: without it
/// the reader has to find the moment in the journal.
fn last_words(shell: &Shell, unit: &str) -> Result<String> {
    let lines = shell.capture(&format!("journalctl --user -b {} -o cat -n 6", of(unit)))?;
    Ok(lines.join(" | "))
}

const SHELL: &str = "beize-shell.service";
const COMPOSITOR: &str = "beize-compositor.service";
/// Every program of the user's session.
const SESSION: &str = "";

// Act and wait, as one: a scenario that counts by hand what was said before
// it acts forgets it once, counts another unit than it waits for, or knows by
// heart how often something happened before it. So nothing out here takes a
// number of times since the boot: what waits is private, and a scenario that
// wants to count by hand does not build.

/// What was said so far, to wait for it once more: for what comes between
/// acting and waiting. If nothing does, `until_shell_says` and its like.
#[must_use = "a mark waits for nothing by itself: `again`"]
pub(in crate::vm::smoke) struct Mark<'a> {
    shell: &'a Shell,
    unit: &'static str,
    line: String,
    grep: String,
    before: usize,
}

impl<'a> Mark<'a> {
    fn set(shell: &'a Shell, unit: &'static str, line: &str, options: &str) -> Result<Self> {
        let grep = format!("{options} -- {}", quoted(line));
        Ok(Self {
            shell,
            unit,
            line: line.to_owned(),
            before: said(shell, unit, &grep)?,
            grep,
        })
    }

    /// Whether it was said since the mark was set, without waiting: for what
    /// a scenario does until it is said.
    pub(in crate::vm::smoke) fn heard(&self) -> Result<bool> {
        Ok(said(self.shell, self.unit, &self.grep)? > self.before)
    }

    /// Waits until it was said once more than when the mark was set.
    pub(in crate::vm::smoke) fn again(&self) -> Result<()> {
        self.times(1)
    }

    /// Waits until it was said `more` times more than when the mark was set.
    pub(in crate::vm::smoke) fn times(&self, more: usize) -> Result<()> {
        if wait_until_said(self.shell, self.unit, &self.grep, self.before + more)? {
            return Ok(());
        }
        let who = match self.unit {
            SHELL => "the shell",
            COMPOSITOR => "the compositor",
            _ => "the session",
        };
        bail!(
            "{who} should have said {:?} {more} times from here on and said it {}; last it said: {}",
            self.line,
            said(self.shell, self.unit, &self.grep)?.saturating_sub(self.before),
            last_words(self.shell, self.unit)?
        )
    }
}

/// A mark for a line of the shell.
pub(in crate::vm::smoke) fn shell_mark<'a>(shell: &'a Shell, line: &str) -> Result<Mark<'a>> {
    Mark::set(shell, SHELL, line, "-Fx")
}

/// A mark for a line (a pattern) of the compositor.
pub(in crate::vm::smoke) fn compositor_mark<'a>(shell: &'a Shell, line: &str) -> Result<Mark<'a>> {
    Mark::set(shell, COMPOSITOR, line, "-x")
}

/// A mark for a line (a pattern) of any program of the session, such as an
/// app.
pub(in crate::vm::smoke) fn session_mark<'a>(shell: &'a Shell, line: &str) -> Result<Mark<'a>> {
    Mark::set(shell, SESSION, line, "-x")
}

/// Does `act` and waits until the shell says `line` once more than before.
pub(in crate::vm::smoke) fn until_shell_says<T>(
    shell: &Shell,
    line: &str,
    act: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let mark = shell_mark(shell, line)?;
    let done = act()?;
    mark.again()?;
    Ok(done)
}

/// As `until_shell_says`, for a line (a pattern) of the compositor.
pub(in crate::vm::smoke) fn until_compositor_says<T>(
    shell: &Shell,
    line: &str,
    act: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let mark = compositor_mark(shell, line)?;
    let done = act()?;
    mark.again()?;
    Ok(done)
}

/// As `until_shell_says`, for a line (a pattern) of any program of the
/// session, such as an app.
pub(in crate::vm::smoke) fn until_session_says<T>(
    shell: &Shell,
    line: &str,
    act: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let mark = session_mark(shell, line)?;
    let done = act()?;
    mark.again()?;
    Ok(done)
}

/// How often the shell said `line`.
pub(in crate::vm::smoke) fn shell_count(shell: &Shell, line: &str) -> Result<usize> {
    said(shell, SHELL, &format!("-Fx -- {}", quoted(line)))
}

/// Drags a window by its title bar from `from` to `to` and lets go once it
/// follows, as a hand does that watches it: an app with its own title bar
/// asks for the move itself, and one that was let go before is asked for in
/// vain, here as elsewhere.
pub(super) fn drag_window(
    shell: &Shell,
    qmp: &Path,
    screen: (usize, usize),
    from: (i32, i32),
    to: (i32, i32),
) -> Result<()> {
    const DRAGS: &str = "drag: .*";
    until_compositor_says(shell, DRAGS, || {
        button(qmp, screen, from, true)?;
        drag(qmp, screen, from, to, false)
    })?;
    button(qmp, screen, to, false)
}

/// How often the compositor said `line` (a pattern, as grep's) this boot.
pub(in crate::vm::smoke) fn compositor_count(shell: &Shell, line: &str) -> Result<usize> {
    said(shell, COMPOSITOR, &format!("-x -- {}", quoted(line)))
}

/// Prints the bytes the guest took from its PS/2 keyboard so far: the
/// interrupts of IRQ 1 (i8042), one per byte, summed over the CPUs.
const KEYBOARD_BYTES: &str = r#"awk '$1 == "1:" { s = 0; for (i = 2; i <= NF && $i ~ /^[0-9]+$/; i++) s += $i; print s }' /proc/interrupts"#;

/// Types `text` and Enter on the German keyboard into the user's desktop,
/// however long: in portions the kernel keeps (`console::portions`), and the
/// next one once the compositor read the one before.
pub(super) fn type_text(shell: &Shell, qmp: &Path, text: &str) -> Result<()> {
    type_and_wait(shell, qmp, text, DESKTOP_READS)
}

/// As `type_text`, at the greeter.
pub(super) fn type_at_greeter(shell: &Shell, qmp: &Path, text: &str) -> Result<()> {
    type_and_wait(shell, qmp, text, GREETER_READS)
}

fn type_and_wait(shell: &Shell, qmp: &Path, text: &str, reads: &str) -> Result<()> {
    let presses = german_presses(text)?;
    let lines = shell.capture(&format!("echo BEIZE-KEYBOARD-BYTES $({KEYBOARD_BYTES})"))?;
    let mut bytes: usize = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-KEYBOARD-BYTES ")?.trim().parse().ok())
        .with_context(|| format!("no keyboard interrupts in /proc/interrupts: {lines:?}"))?;
    for portion in portions(&presses) {
        keys(qmp, portion)?;
        // A byte for each key down and each up (scan code set 1, none of
        // these keys an extended one).
        bytes += portion
            .iter()
            .map(|p| 2 * p.split('+').count())
            .sum::<usize>();
        typed_is_read(shell, bytes, reads).with_context(|| {
            format!("typing {text:?}: the guest or its compositor did not read {portion:?}")
        })?;
    }
    Ok(())
}

/// Drags with the left button along `path` as fast as a 1000 Hz mouse
/// reports. A desktop busy for 30 ms then misses moves, as under a real one,
/// and loses nothing by it: each says where the pointer is. So the journal
/// says from when to when (`lost_input` excuses moves in between, nothing
/// else), and the button goes down and up only once all before it was read.
pub(super) fn fast_drag(
    shell: &Shell,
    qmp: &Path,
    screen: (usize, usize),
    path: &[(i32, i32)],
) -> Result<()> {
    let (Some(&start), Some(&end)) = (path.first(), path.last()) else {
        bail!("a drag without a path");
    };
    button(qmp, screen, start, true)?;
    input_is_read(shell)?;
    fast_mouse(shell, "begins")?;
    swipe(qmp, screen, path, Duration::from_millis(1))?;
    input_is_read(shell)?;
    fast_mouse(shell, "ends")?;
    button(qmp, screen, end, false)
}

/// Has the journal say that the fast mouse `begins` or `ends`, and waits until
/// it does: what the compositor said before stands before it. The words are
/// put together in the guest, so that the command itself, which the log has,
/// is none of them.
fn fast_mouse(shell: &Shell, what: &str) -> Result<()> {
    shell.capture(&format!(
        "m=$(printf '%s-FAST-MOUSE {what} %s' BEIZE $(date +%s%N)); \
         echo \"$m\" | systemd-cat -t beize-smoke; \
         for i in $(seq 300); do journalctl --user -b -t beize-smoke -o cat | grep -qxF \"$m\" \
         && break; sleep 0.2; [ $i -lt 300 ]; done"
    ))?;
    Ok(())
}

/// Waits until the compositor read what came: its main thread, which reads
/// all input, waits for something to happen.
fn input_is_read(shell: &Shell) -> Result<()> {
    typed_is_read(shell, 0, DESKTOP_READS)
}

/// The desktop's compositor read all input: its main thread, which reads it,
/// waits for something to happen. With input unread it would not wait.
const DESKTOP_READS: &str = "[ \"$(cat /proc/$(systemctl --user show -P MainPID \
                             beize-compositor.service)/wchan)\" = do_epoll_wait ]";
/// The greeter's did: another user's, of which only that it sleeps is told.
/// Its is the only one while nobody is signed in.
const GREETER_READS: &str =
    "[ \"$(awk '{ print $3 }' /proc/$(pgrep -x beize-composito)/stat)\" = S ]";

/// Waits until the guest took `bytes` from its keyboard and the compositor
/// `reads` them.
fn typed_is_read(shell: &Shell, bytes: usize, reads: &str) -> Result<()> {
    shell.capture(&format!(
        "for i in $(seq 300); do [ \"$({KEYBOARD_BYTES})\" -ge {bytes} ] \
         && {reads} && break; sleep 0.2; [ $i -lt 300 ]; done"
    ))?;
    Ok(())
}

/// The terminals in the owner's service manager, units of the template
/// `app-beize\x2dterminal@.service`, with the number of processes in each
/// (the terminal, and its shell once it has a window).
pub(super) fn terminals(shell: &Shell) -> Result<Vec<(String, usize)>> {
    let lines = shell.capture(
        "systemctl --user list-units 'app-beize\\x2dterminal@*' --state=active --plain \
         --no-legend | while read -r u _; do \
         echo \"BEIZE-TERMINAL $u $(grep -c . /sys/fs/cgroup$(systemctl --user show -P \
         ControlGroup \"$u\")/cgroup.procs)\"; done",
    )?;
    Ok(lines
        .iter()
        .filter_map(|l| {
            let (unit, count) = l.strip_prefix("BEIZE-TERMINAL ")?.split_once(' ')?;
            Some((unit.to_owned(), count.parse().ok()?))
        })
        .collect())
}

/// `(x, y)` moved by `(dx, dy)`: where the pointer goes.
pub(super) fn point((x, y): (usize, usize), (dx, dy): (i32, i32)) -> Result<(i32, i32)> {
    Ok((i32::try_from(x)? + dx, i32::try_from(y)? + dy))
}

/// The pointer's position `at` moved by `(dx, dy)`.
pub(super) fn by((x, y): (i32, i32), (dx, dy): (i32, i32)) -> (i32, i32) {
    (x + dx, y + dy)
}

/// Waits until `count` terminals run, each with its shell; their units.
pub(super) fn wait_for_terminals(shell: &Shell, count: usize) -> Result<Vec<String>> {
    let mut found = Vec::new();
    let deadline = Instant::now() + DEADLINE;
    while Instant::now() < deadline {
        found = terminals(shell)?;
        if found.len() == count && found.iter().all(|(_, processes)| *processes >= 2) {
            return Ok(found.into_iter().map(|(unit, _)| unit).collect());
        }
        pause::look_again(Duration::from_millis(200));
    }
    bail!("not {count} terminals with a shell each: {found:?}")
}

/// Waits until the shell in the terminal `unit` reads a line: readline
/// takes the terminal out of canonical mode for that. Keys pressed before
/// it would be echoed by the terminal driver ahead of the prompt.
pub(super) fn wait_for_prompt(shell: &Shell, unit: &str) -> Result<()> {
    let lines = shell.capture(&format!(
        "d=/sys/fs/cgroup$(systemctl --user show -P ControlGroup '{unit}'); r=; \
         for i in $(seq 300); do for p in $(cat \"$d/cgroup.procs\"); do \
         [ \"$(cat /proc/$p/comm)\" != beize-terminal ] && stty -F /proc/$p/fd/0 -a 2>/dev/null \
         | grep -qw -- -icanon && r=1; done; [ -n \"$r\" ] && break; sleep 0.2; [ $i -lt 300 ]; done; \
         echo BEIZE-PROMPT-${{r:-none}}"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-PROMPT-1"),
        "the shell in {unit} never waited for a line: {lines:?}"
    );
    Ok(())
}

/// Where the compositor placed the `count`th window of `app` and its size,
/// waiting for it.
pub(super) fn placed(shell: &Shell, app: &str, count: usize) -> Result<Window> {
    let mut found = Vec::new();
    let deadline = Instant::now() + DEADLINE;
    while Instant::now() < deadline {
        let lines = shell.capture(PLACED)?;
        found = lines
            .iter()
            .filter_map(|l| placement(l, app))
            .collect::<Vec<_>>();
        if found.len() >= count {
            return Ok(found[count - 1]);
        }
        pause::look_again(Duration::from_millis(200));
    }
    bail!(
        "the compositor placed {} windows of {app}, not {count}",
        found.len()
    )
}

/// Where the compositor last placed a window of `app`.
pub(super) fn last_placed(shell: &Shell, app: &str) -> Result<Window> {
    let lines = shell.capture(PLACED)?;
    lines
        .iter()
        .filter_map(|l| placement(l, app))
        .next_back()
        .with_context(|| format!("the compositor placed no window of {app}"))
}

/// A window: its top left corner on the screen and its size.
pub(super) type Window = ((usize, usize), (usize, usize));

/// The window of `app` that `line` (`window <app> <w>x<h> at <x>,<y>`)
/// names.
pub(super) fn placement(line: &str, app: &str) -> Option<Window> {
    let rest = line.strip_prefix("window ")?.strip_prefix(app)?;
    let (size, at) = rest.trim_start().split_once(" at ")?;
    let (w, h) = size.split_once('x')?;
    let (x, y) = at.split_once(',')?;
    Some((
        (x.parse().ok()?, y.parse().ok()?),
        (w.parse().ok()?, h.parse().ok()?),
    ))
}

/// What `units` (as the journal names them) last said but the pointer's moves, for a failure: the VM's
/// journal is gone with the VM.
pub(super) fn last_said(shell: &Shell, units: &[&str]) -> Result<Vec<String>> {
    let units: String = units.iter().map(|u| format!(" -t {u}")).collect();
    let said = shell.capture(&format!(
        "journalctl --user -b -o cat{units} | grep -v '^pointer at' | tail -n 30"
    ))?;
    Ok(said)
}

/// Waits until `app` (a program printing `configure WxH` for each
/// configure, as Beize UI's test program does) was last configured to
/// `size`.
pub(super) fn wait_for_configure(shell: &Shell, app: &str, size: (usize, usize)) -> Result<()> {
    let wanted = format!("configure {}x{}", size.0, size.1);
    let mut last = None;
    let deadline = Instant::now() + DEADLINE;
    while Instant::now() < deadline {
        let lines = shell.capture(&format!(
            "journalctl --user -t {app} -o cat | grep '^configure ' | tail -n 1"
        ))?;
        last = lines.into_iter().find(|l| l.starts_with("configure "));
        if last.as_deref() == Some(wanted.as_str()) {
            return Ok(());
        }
        pause::look_again(Duration::from_millis(200));
    }
    bail!("{app} was not configured to {wanted}, last: {last:?}")
}

/// Puts the pointer back on the screen's top left corner, on the menu bar.
pub(super) fn park(qmp: &Path, screen: (usize, usize)) -> Result<()> {
    drag(qmp, screen, (0, 0), (0, 0), false)
}

/// Waits until the shell said a line `wanted` takes, in this boot.
pub(in crate::vm::smoke) fn wait_for_shell_line(
    shell: &Shell,
    wanted: impl Fn(&str) -> bool,
) -> Result<String> {
    // Each look prints only what came since the last (`--cursor-file`).
    const SEEN: &str = "/tmp/beize-shell-seen";
    shell.capture(&format!("rm -f {SEEN}"))?;
    let mut lines = Vec::new();
    let deadline = Instant::now() + SCREEN_TIMEOUT;
    loop {
        let new = shell.capture(&format!("{SHELL_SAID} -q --cursor-file={SEEN}"))?;
        if let Some(line) = new.iter().find(|l| wanted(l)) {
            return Ok(line.clone());
        }
        lines.extend(new);
        ensure!(
            Instant::now() < deadline,
            "the shell did not say what was waited for; it said: {lines:?}"
        );
        pause::look_again(Duration::from_millis(200));
    }
}

/// The apps of the shell's last `dock:` line.
pub(super) fn last_dock(shell: &Shell) -> Result<Vec<String>> {
    let lines = shell.capture(&format!("{SHELL_SAID} | grep '^dock: ' | tail -n 1"))?;
    let line = lines
        .iter()
        .rev()
        .find_map(|l| l.strip_prefix("dock: "))
        .with_context(|| format!("the shell named no apps in its dock: {lines:?}"))?;
    Ok(line.split(", ").map(str::to_owned).collect())
}

/// Waits until the shell's last `dock:` line has apps that `wanted` takes.
pub(super) fn wait_for_dock(
    shell: &Shell,
    wanted: impl Fn(&[String]) -> bool,
) -> Result<Vec<String>> {
    let deadline = Instant::now() + SCREEN_TIMEOUT;
    loop {
        let apps = last_dock(shell)?;
        if wanted(&apps) {
            return Ok(apps);
        }
        ensure!(
            Instant::now() < deadline,
            "the dock did not become what was waited for: {apps:?}"
        );
        pause::look_again(Duration::from_millis(200));
    }
}

pub(in crate::vm::smoke) fn wait_for_compositor_line(shell: &Shell, line: &str) -> Result<String> {
    wait_until_said(shell, COMPOSITOR, &format!("-x -- {}", quoted(line)), 1)?;
    let lines = shell.capture(&format!(
        "journalctl --user -b -u beize-compositor.service -o cat | grep -x '{line}' \
         | sed 's/^/BEIZE-SAID /' | tail -n 1"
    ))?;
    if let Some(said) = lines.iter().find_map(|l| l.strip_prefix("BEIZE-SAID ")) {
        return Ok(said.to_owned());
    }
    let last = shell.capture(
        "journalctl --user -b -u beize-compositor.service -u beize-shell.service \
         -o short-monotonic | grep -v ': pointer at ' | tail -n 30",
    )?;
    bail!(
        "the compositor did not say \"{line}\"; last said:\n{}",
        last.join("\n")
    )
}

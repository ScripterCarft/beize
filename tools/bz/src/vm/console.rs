//! Headless boots: watching the serial console and answering its questions
//! as the owner would.

use std::cell::{Cell, RefCell};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::mem;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};

use super::machine::{Machine, Seat, Swtpm, qemu};
use crate::say;
use crate::util;

pub(super) const REPORT_TIMEOUT: Duration = Duration::from_secs(120);

/// The firmware refuses a bad image within seconds; this only bounds a hang.
pub(super) const TAMPER_TIMEOUT: Duration = Duration::from_secs(45);

/// systemd credentials passed via SMBIOS (honoured in VMs, also under Secure
/// Boot): boot-report powers off when beize.smoke is present; getty.auto=no
/// keeps systemd from starting a getty on the serial console, which belongs
/// to the test – a getty resets the console when it starts and discards what
/// the report wrote.
pub(super) const SMOKE_CREDENTIALS: [&str; 2] = [
    "type=11,value=io.systemd.credential:beize.smoke=1",
    "type=11,value=io.systemd.credential:getty.auto=no",
];

/// The disk the boot report writes the journal of the boot to: empty (sparse)
/// at power-on, the guest finds it by its serial number
/// (/dev/disk/by-id/virtio-beize-journal). A disk, not a serial port: a
/// serial port costs a VM exit per byte, on the nested CI runner more than
/// the power-off allows for half a megabyte.
const JOURNAL_DISK_SIZE: u64 = 16 << 20;

/// The same disk of a boot with a shell, which the test ends without a
/// report: the guest writes its whole journal there as it goes
/// ([`JOURNAL_UNIT`]), so a red run has it up to the last two seconds.
const LIVE_JOURNAL_SIZE: u64 = 128 << 20;

/// Follows the journal onto the journal disk. Passed as a credential
/// (systemd.exec(5), `systemd.extra-unit.`), never in the image.
const JOURNAL_UNIT: &str = r#"[Unit]
Description=The journal for bz
DefaultDependencies=no
After=systemd-journald.service
ConditionPathExists=/dev/disk/by-id/virtio-beize-journal
[Service]
ExecStart=/usr/bin/sh -c 'd=/dev/disk/by-id/virtio-beize-journal; while sleep 2; do sync $d; done & exec journalctl -b -f -n all -q -o short-monotonic --no-hostname > $d'
"#;
/// Starts it with the first target that has the disk.
const JOURNAL_WANTED: &str = "[Unit]\nWants=beize-smoke-journal.service\n";

/// What the guest wrote to the journal disk: everything before the first
/// zero byte, as the disk started out zeroed.
fn written(disk: &[u8]) -> &[u8] {
    let end = disk.iter().position(|&b| b == 0).unwrap_or(disk.len());
    &disk[..end]
}

/// QEMU's events to record in each boot's `.qemu.log` (`bz smoke --trace`).
static TRACE: OnceLock<Vec<String>> = OnceLock::new();

/// Records QEMU's `events` from now on.
pub fn trace(events: Vec<String>) {
    let _ = TRACE.set(events);
}

/// Numbers the boot logs in the order of the boots.
static BOOTS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// The console log of this thread's latest boot: shown when a check fails.
    pub(super) static LAST_CONSOLE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// What this thread's machines took of the host's CPUs so far: what a
    /// scenario costs beside its time, also while it only waits.
    pub(super) static CPU_TIME: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// The CPU time in `stat`, as `/proc/PID/stat` has it: of the process
/// itself, fields 14 and 15 in ticks of 10 ms (a KVM guest's is in it), and
/// of those it started and waited for, the next two.
fn cpu_time(stat: &str) -> Option<(Duration, Duration)> {
    // The name before them may hold anything, a `)` as well.
    let fields = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
    let ticks: Vec<u64> = fields.take(4).map_while(|f| f.parse().ok()).collect();
    let [user, system, waited_user, waited_system] = ticks[..] else {
        return None;
    };
    let time = |ticks| Duration::from_millis(ticks * 10);
    Some((time(user + system), time(waited_user + waited_system)))
}

/// What everything bz started and waited for took of the CPUs so far: the
/// machines, and what runs beside them.
pub(super) fn cpu_of_all() -> Duration {
    let stat = fs::read_to_string("/proc/self/stat").unwrap_or_default();
    cpu_time(&stat).map_or(Duration::ZERO, |(_, waited)| waited)
}

/// How long a boot that was refused is watched on: it need not power off,
/// and all of it is waited for then. One that should gets
/// `POWER_OFF_TIMEOUT`: 10 s were too short on a busy computer (27.12.).
pub(super) const REFUSED: Duration = Duration::from_secs(10);

/// Outcome of a headless boot.
pub(super) struct BootRun<T> {
    /// First answer of the verdict function and the time it took to get there.
    pub(super) answer: Option<(T, Duration)>,
    /// Whether the guest shut down by itself (instead of being stopped).
    pub(super) powered_off: bool,
    /// Console lines reporting failed units, from the initrd and the system.
    pub(super) failures: Vec<String>,
    /// Whether the boot asked for a passphrase (the TPM did not unlock).
    pub(super) prompted: bool,
    /// How often it asked.
    pub(super) prompts: u32,
    /// Every console line, without terminal control sequences.
    pub(super) console: Vec<String>,
    /// The journal of the boot as `journalctl --output=json`, if it wrote one.
    pub(super) journal: Option<PathBuf>,
    /// What the CPUs did when the time was up without an answer ([`cpus`]).
    pub(super) cpus: Option<String>,
}

/// How many of systemd's prompts for a disk passphrase or recovery key
/// ("Please enter recovery key for disk root: ...") `text` holds. They do not
/// end with a newline, so they are looked for in incomplete lines, too.
fn passphrase_prompts(text: &str) -> usize {
    text.split("Please enter")
        .skip(1)
        .filter(|rest| rest.contains(" for disk "))
        .count()
}

/// beize-tpm's question whether to adopt a different TPM (beize-tpm/src/main.rs).
const ADOPT_TPM_PROMPT: &str = "Type yes to bind the data to it";

/// The first boot waits for the owner to confirm the recovery key is saved
/// (system/initrd/usr/lib/beize/recovery-key); the tests answer "stored".
pub(super) const RECOVERY_KEY_SAVED_PROMPT: &str =
    "Type stored once the recovery key is written down";

/// The owner's account the tests create on first boot (beize-setup).
pub(super) const SMOKE_USER: &str = "smoke";
pub(super) const SMOKE_PASSWORD: &str = "smoke-pw1";

/// Credentials that log the owner in on the serial console without a
/// password (as [`super::run::DEBUG_CONSOLE_CREDENTIALS`] do for root):
/// the tests act as the owner would at a terminal.
pub(super) const OWNER_CONSOLE_CREDENTIALS: [&str; 2] = [
    "type=11,value=io.systemd.credential:tty.serial.ttyS0.agetty.autologin=smoke",
    "type=11,value=io.systemd.credential:tty.serial.ttyS0.login.noauth=yes",
];

/// The password question of PAM, here asked by polkit's agent (run0).
pub(super) const PASSWORD_PROMPT: &str = "Password:";
/// How long the owner takes to start typing a password, where nothing says
/// that the question listens already (`HIDDEN`).
const PASSWORD_PAUSE: Duration = Duration::from_millis(500);
/// Until `HIDDEN` has to come, once `WATCHED` said it will: an emergency
/// brake, no measure.
const HIDDEN_TIMEOUT: Duration = Duration::from_secs(20);

/// What the console's `run0` ([`RUN0`]) says before it asks: it watches the
/// terminal. An OSC, which `strip_ansi` takes out of what the tests read.
const WATCHED: &[u8] = b"\x1b]beize;watched\x07";
/// Then, once: the terminal hides what is typed. pkttyagent prints its
/// question first and hides the input after it (TCSAFLUSH), and the kernel
/// throws away what was typed before it changes the terminal
/// (`set_termios`): typed after this, nothing is lost, however slow the
/// machine is.
const HIDDEN: &[u8] = b"\x1b]beize;hidden\x07";

/// run0 on the console's shell, with a look beside it for the moment its
/// question listens. Hidden but in whole lines is that question alone: bash's
/// own line editor and run0's forwarding read single keys (`-icanon`). The
/// look ends with its word, with run0 or after ten seconds. Started in a
/// command substitution, it is no job of the shell (`leaves_a_job`).
pub(super) const RUN0: &str = concat!(
    "run0() { local look status; printf '\\033]beize;watched\\007' > /dev/tty; look=$({ n=0; ",
    "while [ $((n += 1)) -lt 1000 ]; do case \" $(stty -F /dev/tty -a) \" in ",
    "*' -icanon '*) ;; ",
    "*' -echo '*) printf '\\033]beize;hidden\\007' > /dev/tty; break;; ",
    "esac; sleep 0.01; done; } > /dev/null 2>&1 & echo $!); ",
    "command run0 \"$@\"; status=$?; kill \"$look\" 2> /dev/null; return $status; }",
);

/// Typed as an answer: Ctrl+C alone, without Enter.
pub(super) const CTRL_C: &str = "\u{3}";

/// beize-setup's questions and the tests' answers, in the order typed ("Password:"
/// is not part of "Password again:", each matches only its own question). The
/// first password question gets Ctrl+C: the setup must start over instead of
/// ending, so the keyboard and the owner's name are asked twice – the
/// keyboard by name first, then by code. The time zone: a country with
/// several zones, so the setup asks back.
pub(super) const SETUP_ANSWERS: [(&str, &[&str]); 7] = [
    ("Your keyboard layout", &["German", "de(nodeadkeys)"]),
    ("Your login name", &[SMOKE_USER, SMOKE_USER]),
    ("Your full name", &["Smoke Test", "Smoke Test"]),
    ("Password again:", &[SMOKE_PASSWORD]),
    (PASSWORD_PROMPT, &[CTRL_C, SMOKE_PASSWORD]),
    ("Your time zone", &["Brazil"]),
    ("Which one?", &["Sao Paulo"]),
];

/// What beize-setup says after Ctrl+C.
pub(super) const SETUP_STARTS_OVER: &str = "Starting over.";

/// The zone the answers above must lead to.
pub(super) const SMOKE_TIME_ZONE: &str = "America/Sao_Paulo";
/// The console keymap the keyboard answers must lead to (systemd's
/// kbd-model-map: de(nodeadkeys)).
pub(super) const SMOKE_KEYMAP: &str = "de-latin1-nodeadkeys";

/// The emergency gate (os/beize-tpm/src/emergency.rs): its headline, its
/// menu, its question for the recovery key, what it says to a wrong key and
/// before the shell starts.
pub(super) const EMERGENCY_HEADLINE: &str = "Beize could not start.";
/// The same gate's headline in the recovery start (ADR 0018).
pub(super) const RECOVERY_HEADLINE: &str = "Beize recovery.";
const EMERGENCY_CHOICE: &str = "Choose:";
const EMERGENCY_KEY_PROMPT: &str = "Recovery key of this computer:";
pub(super) const EMERGENCY_WRONG_KEY: &str = "That is not the recovery key of this computer.";
pub(super) const EMERGENCY_SHELL_STARTS: &str = "Leaving the shell restarts the computer.";
/// A well-formed recovery key that opens nothing.
const NOT_THE_RECOVERY_KEY: &str =
    "cbdefghi-jklnrtuv-cbdefghi-jklnrtuv-cbdefghi-jklnrtuv-cbdefghi-jklnrtuv";

/// What to type at the console during a boot, as the owner would.
#[derive(Clone, Default)]
pub(super) struct Answers {
    /// Typed when the boot asks for the recovery key; without one, that
    /// question ends the boot.
    recovery_key: Option<String>,
    /// The recovery key typed on the machine's keyboard, as a German keyboard
    /// sends it (see [`Answers::recovery_key_on_german_keyboard`]).
    german_keyboard_key: Option<String>,
    /// Typed when beize-tpm asks whether to adopt a new TPM ("no" if unset).
    adopt_tpm: Option<&'static str>,
    /// The recovery key for the emergency gate, typed after a wrong key and
    /// Ctrl+C were refused; unset: the gate's questions stay unanswered.
    emergency_key: Option<String>,
    /// Typed, one after the other, when polkit asks for a password; set, the
    /// first-boot setup is over and its questions stay unanswered.
    passwords: Vec<&'static str>,
    /// The owner's password each time polkit asks, however often (see
    /// [`Answers::owner`]); the first-boot setup is over, as above.
    owner: bool,
    /// The recovery start: the gate's menu gets "s" once; its own question
    /// for the key stays unanswered (it must take the initrd's).
    recovery: bool,
    /// Further questions and what is typed at them, one after the other
    /// (see [`Answers::answering`]).
    more: Vec<(&'static str, Vec<String>)>,
    /// The recovery key stays on screen, unconfirmed.
    key_unconfirmed: bool,
}

impl Answers {
    /// Also types `typed`, one after the other, where the console asks
    /// `prompt` – a question no other answer matches.
    pub(super) fn answering(mut self, prompt: &'static str, typed: &[&str]) -> Self {
        self.more
            .push((prompt, typed.iter().map(|t| (*t).to_owned()).collect()));
        self
    }

    pub(super) fn none() -> Self {
        Self::default()
    }

    /// The first boot's question whether the recovery key is saved stays
    /// unanswered.
    pub(super) fn key_unconfirmed() -> Self {
        Self {
            key_unconfirmed: true,
            ..Self::default()
        }
    }

    pub(super) fn recovery_key(key: &str) -> Self {
        Self {
            recovery_key: Some(key.to_owned()),
            ..Self::default()
        }
    }

    /// The recovery key typed on the keyboard, not the serial console – key
    /// by key, as scan codes, so the console keymap decides what arrives
    /// (ADR 0017). The machine's keymap is German: first the key goes in with
    /// the dash where a US keyboard has it, which gives "ß" and must be
    /// refused; then with the dash key of a German keyboard.
    pub(super) fn recovery_key_on_german_keyboard(key: &str) -> Self {
        Self {
            recovery_key: Some(key.to_owned()),
            german_keyboard_key: Some(key.to_owned()),
            ..Self::default()
        }
    }

    /// At the emergency gate: a wrong key, then Ctrl+C at the menu, then
    /// the recovery key.
    pub(super) fn emergency_gate(key: &str) -> Self {
        Self {
            emergency_key: Some(key.to_owned()),
            ..Self::default()
        }
    }

    /// The recovery start (ADR 0018): the recovery key where the initrd asks
    /// for it, then the shell at the gate's menu.
    pub(super) fn recovery(key: &str) -> Self {
        Self {
            recovery_key: Some(key.to_owned()),
            recovery: true,
            ..Self::default()
        }
    }

    /// The owner at the console: their password whenever polkit asks. Nobody
    /// counts the questions – a test that asked once more than the list was
    /// long stood still. A question no `run0` is there for fails the command
    /// (`debug.rs`, `asked_unsaid`).
    pub(super) fn owner() -> Self {
        Self {
            owner: true,
            ..Self::default()
        }
    }

    /// Other passwords for polkit's questions (run0), in order: wrong ones,
    /// a changed one. Where each is the owner's, [`Answers::owner`].
    pub(super) fn passwords(passwords: &[&'static str]) -> Self {
        Self {
            passwords: passwords.to_vec(),
            ..Self::default()
        }
    }

    pub(super) fn adopt_tpm(self, answer: &'static str) -> Self {
        Self {
            adopt_tpm: Some(answer),
            ..self
        }
    }

    /// The questions answered besides the recovery key, as (prompt, what is
    /// typed the first time it is asked, the second time, …); asked more
    /// often, it stays unanswered.
    fn replies(&self) -> Vec<(&'static str, Vec<String>)> {
        let owned = |typed: &[&str]| typed.iter().map(|t| (*t).to_owned()).collect();
        let saved: &[&str] = if self.key_unconfirmed {
            &[]
        } else {
            &["stored"]
        };
        let mut replies = vec![
            (ADOPT_TPM_PROMPT, owned(&[self.adopt_tpm.unwrap_or("no")])),
            (RECOVERY_KEY_SAVED_PROMPT, owned(saved)),
        ];
        if self.owner {
            // Answered by `read_console`, each time.
        } else if self.passwords.is_empty() {
            replies.extend(
                SETUP_ANSWERS
                    .iter()
                    .map(|(prompt, typed)| (*prompt, owned(typed))),
            );
        } else {
            replies.push((PASSWORD_PROMPT, owned(&self.passwords)));
        }
        if let Some(key) = &self.emergency_key {
            replies.push((EMERGENCY_CHOICE, owned(&["s", CTRL_C, "s"])));
            replies.push((
                EMERGENCY_KEY_PROMPT,
                vec![NOT_THE_RECOVERY_KEY.to_owned(), key.clone()],
            ));
        }
        if self.recovery {
            replies.push((EMERGENCY_CHOICE, owned(&["s"])));
        }
        replies.extend(self.more.iter().cloned());
        replies
    }
}

/// Saves what the screen of a running machine shows to `file`: QEMU's
/// `screendump`, the image its display device scans out. PPM for a file
/// ending in `.ppm` (what the smoke test compares), else PNG.
pub(super) fn screendump(socket: &Path, file: &Path) -> Result<()> {
    let filename = serde_json::to_string(&file.display().to_string())?;
    let format = if file.extension().is_some_and(|e| e == "ppm") {
        "ppm"
    } else {
        "png"
    };
    Keyboard::connect(socket)?.execute(&format!(
        r#"{{"execute": "screendump", "arguments": {{"filename": {filename}, "format": "{format}"}}}}"#
    ))
}

/// What the machine's CPUs do, looked at twice, a second apart: for one that
/// says nothing. The firmware says its last word before it loads the kernel,
/// the kernel none before the initrd: a machine that stood still between the
/// two for 120 s left nothing to tell where (27.12.). A CPU that halts at the
/// same place twice waits for an interrupt; one elsewhere runs; and where
/// tells the firmware (low addresses) from the kernel (ffffffff…).
fn cpus(socket: &Path) -> Result<String> {
    let mut control = Keyboard::connect(socket)?;
    let mut looks = Vec::new();
    for look in 0..2 {
        if look > 0 {
            thread::sleep(Duration::from_secs(1));
        }
        let said = control.ask(
            r#"{"execute": "human-monitor-command", "arguments": {"command-line": "info registers -a"}}"#,
        )?;
        looks.push(places(&said));
    }
    Ok(looks.join("; a second later "))
}

/// [`cpus`] for a message that is an error already.
pub(super) fn what_cpus_do(machine: &Machine) -> String {
    cpus(&machine.qmp()).unwrap_or_else(|e| format!("QEMU does not say ({e:#})"))
}

/// Of QEMU's `info registers -a`, as QMP returns it: each CPU's place, its
/// flags (interrupts off or on) and whether it halts.
fn places(said: &str) -> String {
    let said: serde_json::Value = serde_json::from_str(said).unwrap_or_default();
    let mut places = Vec::new();
    let mut cpu = "CPU?";
    for line in said["return"].as_str().unwrap_or_default().lines() {
        let line = line.trim();
        if line.starts_with("CPU#") {
            cpu = line;
        } else if line.starts_with("RIP=") || line.starts_with("EIP=") {
            let part = |name: &str| line.split(' ').find(|word| word.starts_with(name));
            let shown = ["RIP=", "EIP=", "RFL=", "EFL=", "SMM=", "HLT="]
                .into_iter()
                .filter_map(part)
                .collect::<Vec<_>>()
                .join(" ");
            places.push(format!("{cpu} {shown}"));
        }
    }
    places.join(", ")
}

/// Presses the machine's power button (ACPI), shortly.
pub(super) fn power_button(socket: &Path) -> Result<()> {
    Keyboard::connect(socket)?.execute(r#"{"execute": "system_powerdown"}"#)
}

/// How many events of a device the kernel keeps for a program that does not
/// read just now (evdev's EVDEV_MIN_BUFFER_SIZE, less the one it keeps
/// free). Beyond them it drops all: a compositor drawing for 0.8 s on the
/// host's CPU lost most of a line typed meanwhile (20.12.).
const KERNEL_KEEPS: usize = 63;

/// The events of a press: each key down and up is three (its scan code, the
/// key, the end of the report).
fn events(press: &str) -> usize {
    press.split('+').count() * 6
}

/// `keys` in portions the kernel keeps even if nobody reads meanwhile.
pub(super) fn portions<'a>(keys: &'a [&'a str]) -> Vec<&'a [&'a str]> {
    let (mut portions, mut begin, mut sum) = (Vec::new(), 0, 0);
    for (n, key) in keys.iter().enumerate() {
        if sum + events(key) > KERNEL_KEEPS {
            portions.push(&keys[begin..n]);
            (begin, sum) = (n, 0);
        }
        sum += events(key);
    }
    portions.push(&keys[begin..]);
    portions
}

/// Presses `keys` on a running machine (QEMU key names, `+` for together):
/// no more than the kernel keeps, so none is lost however busy the desktop
/// is. A longer text is for `type_text`.
pub(super) fn keys(socket: &Path, keys: &[&str]) -> Result<()> {
    ensure!(
        portions(keys).len() == 1,
        "{} keys at once are more than the kernel keeps for a busy desktop: `type_text` types \
         them in portions and waits until each was read",
        keys.len()
    );
    Keyboard::connect(socket)?.press(keys)
}

/// Puts `key` down (QEMU key name), or lets it go: held across other
/// input, as a hand that clicks before it lets go of a key.
pub(super) fn hold(socket: &Path, key: &str, down: bool) -> Result<()> {
    Keyboard::connect(socket)?.execute(&format!(
        r#"{{"execute": "input-send-event", "arguments": {{"events": [{{"type": "key", "data": {{"down": {down}, "key": {{"type": "qcode", "data": "{key}"}}}}}}]}}}}"#
    ))
}

/// Moves the machine's mouse by `dx`, `dy` and, if `click`, clicks its left
/// button there.
pub(super) fn mouse(socket: &Path, dx: i32, dy: i32, click: bool) -> Result<()> {
    let mut qmp = Keyboard::connect(socket)?;
    let send = |events: String| {
        format!(r#"{{"execute": "input-send-event", "arguments": {{"events": [{events}]}}}}"#)
    };
    qmp.execute(&send(format!(
        r#"{{"type": "rel", "data": {{"axis": "x", "value": {dx}}}}}, {{"type": "rel", "data": {{"axis": "y", "value": {dy}}}}}"#
    )))?;
    if click {
        for down in [true, false] {
            thread::sleep(Duration::from_millis(40));
            qmp.execute(&send(format!(
                r#"{{"type": "btn", "data": {{"down": {down}, "button": "left"}}}}"#
            )))?;
        }
    }
    Ok(())
}

/// Drags with the left button of the machine's tablet (`Machine::tablet`)
/// from `from` to `to`, pixels of a screen of `screen`, in steps as a hand
/// would; without the button, only moves the pointer there.
pub(super) fn drag(
    socket: &Path,
    screen: (usize, usize),
    from: (i32, i32),
    to: (i32, i32),
    button: bool,
) -> Result<()> {
    const STEPS: i32 = 10;
    let mut tablet = Tablet::connect(socket, screen)?;
    tablet.to(from)?;
    if button {
        thread::sleep(Duration::from_millis(40));
        tablet.button(true)?;
    }
    for step in 1..=STEPS {
        thread::sleep(Duration::from_millis(20));
        let between = |a: i32, b: i32| a + (b - a) * step / STEPS;
        tablet.to((between(from.0, to.0), between(from.1, to.1)))?;
    }
    if button {
        thread::sleep(Duration::from_millis(40));
        tablet.button(false)?;
    }
    Ok(())
}

/// Moves the pointer along `path`, a pixel each `every`, as a fast mouse
/// reports (1 ms: 1000 Hz, a gaming mouse's rate) – far more often than the
/// screen shows frames, and than the kernel keeps for a desktop that is busy
/// for 30 ms: for `fast_drag`, which says so.
pub(super) fn swipe(
    socket: &Path,
    screen: (usize, usize),
    path: &[(i32, i32)],
    every: Duration,
) -> Result<()> {
    let Some(&start) = path.first() else {
        return Ok(());
    };
    let mut tablet = Tablet::connect(socket, screen)?;
    tablet.to(start)?;
    for pair in path.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs()).max(1);
        for step in 1..=steps {
            thread::sleep(every);
            let between = |a: i32, b: i32| a + (b - a) * step / steps;
            tablet.to((between(from.0, to.0), between(from.1, to.1)))?;
        }
    }
    Ok(())
}

/// Clicks the tablet's left button `times` at `at`, 60 ms down and up each:
/// two are a double click (400 ms at most from press to press, GNOME's).
pub(super) fn click(
    socket: &Path,
    screen: (usize, usize),
    at: (i32, i32),
    times: u32,
) -> Result<()> {
    let mut tablet = Tablet::connect(socket, screen)?;
    tablet.to(at)?;
    for _ in 0..times {
        thread::sleep(Duration::from_millis(60));
        tablet.button(true)?;
        thread::sleep(Duration::from_millis(60));
        tablet.button(false)?;
    }
    Ok(())
}

/// Moves the pointer to `at`, no button pressed: it rests there.
pub(super) fn move_to(socket: &Path, screen: (usize, usize), at: (i32, i32)) -> Result<()> {
    Tablet::connect(socket, screen)?.to(at)
}

/// Puts the tablet's left button down at `at`, or lets it go there: held
/// while the pointer moves (`drag` without its button), as a hand pauses in
/// a drag.
pub(super) fn button(
    socket: &Path,
    screen: (usize, usize),
    at: (i32, i32),
    down: bool,
) -> Result<()> {
    let mut tablet = Tablet::connect(socket, screen)?;
    tablet.to(at)?;
    thread::sleep(Duration::from_millis(40));
    tablet.button(down)
}

/// Clicks the tablet's right button once at `at`.
pub(super) fn right_click(socket: &Path, screen: (usize, usize), at: (i32, i32)) -> Result<()> {
    let mut tablet = Tablet::connect(socket, screen)?;
    tablet.to(at)?;
    for down in [true, false] {
        thread::sleep(Duration::from_millis(60));
        tablet.send(&format!(
            r#"{{"type": "btn", "data": {{"down": {down}, "button": "right"}}}}"#
        ))?;
    }
    Ok(())
}

/// Presses the tablet's wheel once at `at`.
pub(super) fn middle_click(socket: &Path, screen: (usize, usize), at: (i32, i32)) -> Result<()> {
    let mut tablet = Tablet::connect(socket, screen)?;
    tablet.to(at)?;
    for down in [true, false] {
        thread::sleep(Duration::from_millis(60));
        tablet.send(&format!(
            r#"{{"type": "btn", "data": {{"down": {down}, "button": "middle"}}}}"#
        ))?;
    }
    Ok(())
}

/// Turns the tablet's wheel `notches` on at `at`, back if negative.
pub(super) fn wheel(
    socket: &Path,
    screen: (usize, usize),
    at: (i32, i32),
    notches: i32,
) -> Result<()> {
    let mut tablet = Tablet::connect(socket, screen)?;
    tablet.to(at)?;
    let which = if notches > 0 {
        "wheel-down"
    } else {
        "wheel-up"
    };
    for _ in 0..notches.unsigned_abs() {
        for down in [true, false] {
            tablet.send(&format!(
                r#"{{"type": "btn", "data": {{"down": {down}, "button": "{which}"}}}}"#
            ))?;
        }
        thread::sleep(Duration::from_millis(60));
    }
    Ok(())
}

/// The machine's tablet, through QEMU's control socket. It reports
/// 0..=0x7fff across the screen, which libinput scales by `screen /
/// 0x8000`: rounded up, a pixel lands in it, at most 1/40 px past its
/// edge (rounded to the nearest, 799 of 800 landed at 798.999 – on the
/// pixel before).
struct Tablet {
    qmp: Keyboard,
    screen: (usize, usize),
}

impl Tablet {
    fn connect(socket: &Path, screen: (usize, usize)) -> Result<Self> {
        Ok(Self {
            qmp: Keyboard::connect(socket)?,
            screen,
        })
    }

    fn send(&mut self, events: &str) -> Result<()> {
        self.qmp.execute(&format!(
            r#"{{"execute": "input-send-event", "arguments": {{"events": [{events}]}}}}"#
        ))
    }

    /// The pointer onto the pixel `(x, y)`.
    fn to(&mut self, (x, y): (i32, i32)) -> Result<()> {
        let scale = |n: i32, size: usize| (f64::from(n) * 32768.0 / size as f64).ceil() as i64;
        let events = format!(
            r#"{{"type": "abs", "data": {{"axis": "x", "value": {}}}}}, {{"type": "abs", "data": {{"axis": "y", "value": {}}}}}"#,
            scale(x, self.screen.0),
            scale(y, self.screen.1)
        );
        self.send(&events)
    }

    fn button(&mut self, down: bool) -> Result<()> {
        self.send(&format!(
            r#"{{"type": "btn", "data": {{"down": {down}, "button": "left"}}}}"#
        ))?;
        // After a stall of the compositor libinput holds the release back
        // for 25 ms (button debouncing). Away from the button before that,
        // the pointer would let it go elsewhere: no click (10.12.2026).
        if !down {
            thread::sleep(Duration::from_millis(30));
        }
        Ok(())
    }
}

/// From now on `Machine::stuck_disk` never finishes a flush: QEMU holds it.
pub(super) fn stick_disk(socket: &Path) -> Result<StuckMachine> {
    let mut control = Keyboard::connect(socket)?;
    control.execute(
        r#"{"execute": "human-monitor-command", "arguments": {"command-line": "qemu-io stuck \"break flush_to_os held\""}}"#,
    )?;
    Ok(StuckMachine(control))
}

/// A machine whose disk no longer answers.
pub(super) struct StuckMachine(Keyboard);

impl StuckMachine {
    /// Whether the machine's watchdog restarts it within `grace`, as QEMU
    /// says. QEMU itself cannot end then (`-no-reboot`): it waits for the
    /// disk, too.
    pub(super) fn watchdog_fires(self, grace: Duration) -> Result<bool> {
        self.says(r#""WATCHDOG""#, grace)
    }

    /// Whether the machine restarts by itself within `grace`, as QEMU says.
    pub(super) fn restarts(self, grace: Duration) -> Result<bool> {
        self.says(r#""guest-reset""#, grace)
    }

    fn says(mut self, what: &str, grace: Duration) -> Result<bool> {
        let deadline = Instant::now() + grace;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            self.0.commands.set_read_timeout(Some(left))?;
            match self.0.reply() {
                Ok(event) if event.contains(what) => return Ok(true),
                Ok(_) => {}
                // Nothing said until the deadline, or QEMU ended.
                Err(_) => return Ok(false),
            }
        }
    }
}

/// The keyboard (and mouse) of a running machine, through QEMU's control
/// socket (QMP).
struct Keyboard {
    commands: UnixStream,
    replies: BufReader<UnixStream>,
}

impl Keyboard {
    fn connect(socket: &Path) -> Result<Self> {
        let commands = UnixStream::connect(socket)
            .with_context(|| format!("connecting to {}", socket.display()))?;
        commands.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut keyboard = Self {
            replies: BufReader::new(commands.try_clone()?),
            commands,
        };
        keyboard.reply()?; // QEMU's greeting
        keyboard.execute(r#"{"execute": "qmp_capabilities"}"#)?;
        Ok(keyboard)
    }

    /// Presses the keys one after the other, by QEMU key name ("c", "minus");
    /// keys joined by `+` together ("ctrl+alt+f2").
    fn press(&mut self, keys: &[&str]) -> Result<()> {
        for key in keys {
            let together: Vec<String> = key
                .split('+')
                .map(|k| format!(r#"{{"type": "qcode", "data": "{k}"}}"#))
                .collect();
            self.execute(&format!(
                r#"{{"execute": "send-key", "arguments": {{"keys": [{}], "hold-time": 20}}}}"#,
                together.join(", ")
            ))?;
            // Released before the next one is pressed.
            thread::sleep(Duration::from_millis(40));
        }
        Ok(())
    }

    fn execute(&mut self, command: &str) -> Result<()> {
        self.ask(command).map(drop)
    }

    /// What QEMU returns for `command`.
    fn ask(&mut self, command: &str) -> Result<String> {
        writeln!(self.commands, "{command}")?;
        loop {
            let reply = self.reply()?;
            if reply.contains(r#""return""#) {
                return Ok(reply);
            }
            if reply.contains(r#""error""#) {
                bail!("QEMU refused {command}: {}", reply.trim());
            }
            // Anything else is an event; the reply follows.
        }
    }

    fn reply(&mut self) -> Result<String> {
        let mut reply = String::new();
        if self.replies.read_line(&mut reply)? == 0 {
            bail!("QEMU closed its control socket");
        }
        Ok(reply)
    }
}

/// The keys for a recovery key (modhex letters and dashes), then Enter;
/// `dash` is the key that gives "-". The modhex letters are where a US
/// keyboard has them on German and French keyboards, too.
fn recovery_key_presses(key: &str, dash: &'static str) -> Vec<&'static str> {
    key.chars()
        .filter_map(|c| match c {
            '-' => Some(dash),
            'a'..='z' => Some(LETTERS[c as usize - 'a' as usize]),
            _ => None,
        })
        .chain(["ret"])
        .collect()
}

/// QEMU's names of the digit keys, the same on a German keyboard.
const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

/// QEMU's names of the letter keys, where a US keyboard has them.
const LETTERS: [&str; 26] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s",
    "t", "u", "v", "w", "x", "y", "z",
];

/// The keys that type `text` (lowercase letters, digits, spaces, "-" and
/// "/"), then Enter,
/// on the German keyboard the smoke test's owner chose (`SETUP_ANSWERS`):
/// Y and Z swapped, the dash on the key a US keyboard has the slash on,
/// the slash on Shift+7.
pub(super) fn german_presses(text: &str) -> Result<Vec<&'static str>> {
    text.chars()
        .map(|c| match c {
            '-' => Ok("slash"),
            '/' => Ok("shift+7"),
            ' ' => Ok("spc"),
            '0'..='9' => Ok(DIGITS[c as usize - '0' as usize]),
            'y' => Ok("z"),
            'z' => Ok("y"),
            'a'..='z' => Ok(LETTERS[c as usize - 'a' as usize]),
            _ => Err(anyhow!("{c:?} has no key here")),
        })
        .chain([Ok("ret")])
        .collect()
}

/// Types a line at the console.
fn type_line(stdin: &mut ChildStdin, text: &str) {
    let _ = write!(stdin, "{text}\r");
    let _ = stdin.flush();
}

/// What the reader thread passes on.
pub(super) enum ConsoleEvent {
    /// A complete console line (with terminal control sequences).
    Line(String),
    /// The boot asked for the recovery key (and got it, if one was given).
    Prompted,
}

/// What a boot's console showed, collected by the reader thread.
#[derive(Default)]
struct Seen {
    failures: Vec<String>,
    console: Vec<String>,
    prompted: bool,
    prompts: u32,
    /// Set by [`Session::finish`].
    journal: Option<PathBuf>,
}

/// A headless boot in progress: QEMU with the serial console on a pipe. A
/// reader thread logs every line, answers the console's questions as the
/// owner would and passes the lines on. Dropping it stops QEMU.
pub(super) struct Session {
    child: Mutex<Child>,
    stdin: Arc<Mutex<ChildStdin>>,
    events: mpsc::Receiver<ConsoleEvent>,
    reader: Option<thread::JoinHandle<Seen>>,
    started: Instant,
    /// What of QEMU's CPU time is in [`CPU_TIME`] already.
    counted: Cell<Duration>,
    /// The journal disk (see [`JOURNAL_DISK_SIZE`]), later the journal.
    journal: PathBuf,
    /// What QEMU itself said (stderr), its traces too.
    qemu_log: PathBuf,
    /// Kept until QEMU is stopped.
    _tpm: Swtpm,
    _seat: Option<Seat>,
}

impl Session {
    /// Powers the machine on, passing `credential` via SMBIOS.
    pub(super) fn start(
        machine: &Machine,
        answers: &Answers,
        credentials: &[&str],
    ) -> Result<Self> {
        let tpm = Swtpm::start(&machine.tpm)?;
        fs::create_dir_all(&machine.logs)?;
        fs::create_dir_all(&machine.screens)?;
        let log_path = machine.logs.join(format!(
            "{:02}-{}.log",
            BOOTS.fetch_add(1, Ordering::Relaxed) + 1,
            machine.name()
        ));
        let log = File::create(&log_path)?;
        // A shell on the console: no boot report, the journal as it goes,
        // as text.
        let live = !credentials.contains(&SMOKE_CREDENTIALS[0]);
        let journal = log_path.with_extension(if live { "journal.txt" } else { "journal.json" });
        File::create(&journal)?.set_len(if live {
            LIVE_JOURNAL_SIZE
        } else {
            JOURNAL_DISK_SIZE
        })?;
        let qemu_log = log_path.with_extension("qemu.log");
        LAST_CONSOLE.set(Some(log_path));
        // Left by a QEMU that was killed; QEMU would refuse to start.
        let _ = fs::remove_file(machine.qmp());
        let started = Instant::now();
        let seat = Seat::take(machine);
        let mut qemu = qemu(machine, &tpm)?;
        for credential in credentials {
            qemu.args(["-smbios", credential]);
        }
        for events in TRACE.get().into_iter().flatten() {
            qemu.args(["-trace", events]);
        }
        if live {
            for (name, text) in [
                (
                    "systemd.extra-unit.beize-smoke-journal.service",
                    JOURNAL_UNIT,
                ),
                ("systemd.unit-dropin.multi-user.target", JOURNAL_WANTED),
            ] {
                let text = util::base64(text.as_bytes());
                // QEMU reads a comma in an option doubled; base64 has none.
                qemu.arg("-smbios").arg(format!(
                    "type=11,value=io.systemd.credential.binary:{name}={text}"
                ));
            }
        }
        let mut child = qemu
            .args(["-display", "none", "-serial", "stdio", "-monitor", "none"])
            // On a slot of its own, like the stick: in the first free one it
            // came before the system's disk, and the firmware tried to boot
            // from it first on every start ("Boot0002 … Not Found").
            .arg("-drive")
            .arg(format!(
                "if=none,id=journal,format=raw,file={}",
                journal.display()
            ))
            .args([
                "-device",
                "virtio-blk-pci,drive=journal,serial=beize-journal,addr=0x13",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(File::create(&qemu_log)?)
            .spawn()
            .context("starting qemu")?;
        if let Some(seat) = &seat {
            seat.seat(child.id());
        }
        let stdout = child.stdout.take().context("qemu stdout")?;
        let stdin = Arc::new(Mutex::new(child.stdin.take().context("qemu stdin")?));
        let (tx, events) = mpsc::channel();
        let reader = {
            let stdin = Arc::clone(&stdin);
            let answers = answers.clone();
            let qmp = machine.qmp();
            thread::spawn(move || read_console(stdout, log, &stdin, &answers, &qmp, &tx))
        };
        Ok(Self {
            child: Mutex::new(child),
            stdin,
            events,
            reader: Some(reader),
            started,
            counted: Cell::new(Duration::ZERO),
            journal,
            qemu_log,
            _tpm: tpm,
            _seat: seat,
        })
    }

    /// The next console event; `None` once `deadline` passed or QEMU ended.
    pub(super) fn next(&self, deadline: Instant) -> Option<ConsoleEvent> {
        self.events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()
    }

    /// Why no more comes from the console, if QEMU itself ended: its status
    /// and last words. None while it runs.
    pub(super) fn ended(&self) -> Option<String> {
        // The console closes a moment before the process is gone.
        for _ in 0..20 {
            if let Some(status) = self.status().ok().flatten() {
                let said = fs::read_to_string(&self.qemu_log).unwrap_or_default();
                let last: Vec<&str> = said.lines().rev().take(8).collect();
                let last: Vec<&str> = last.into_iter().rev().collect();
                return Some(format!(
                    "QEMU ended by itself ({status}); it said: {}",
                    if last.is_empty() {
                        "nothing".to_owned()
                    } else {
                        last.join(" | ")
                    }
                ));
            }
            if self.events_open() {
                return None;
            }
            thread::sleep(Duration::from_millis(50));
        }
        None
    }

    /// Whether QEMU ended with an error, not because the guest did.
    fn qemu_failed(&self) -> bool {
        matches!(self.status(), Ok(Some(status)) if !status.success())
    }

    /// Whether the reader still follows the console.
    fn events_open(&self) -> bool {
        self.reader.as_ref().is_some_and(|r| !r.is_finished())
    }

    fn lock(&self) -> MutexGuard<'_, Child> {
        self.child.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Types a line at the console.
    pub(super) fn type_line(&self, text: &str) {
        if let Ok(mut stdin) = self.stdin.lock() {
            type_line(&mut stdin, text);
        }
    }

    /// Gives the guest `grace` to power off by itself, then stops QEMU.
    /// Returns whether the guest powered off and what its console showed.
    fn finish(mut self, grace: Duration) -> Result<(bool, Seen)> {
        let deadline = Instant::now() + grace;
        while self.status()?.is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(100));
        }
        let powered_off = self.status()?.is_some();
        self.stop();
        let mut seen = self
            .reader
            .take()
            .and_then(|reader| reader.join().ok())
            .unwrap_or_default();
        if keep_written(&self.journal)? {
            seen.journal = Some(self.journal.clone());
        }
        Ok((powered_off, seen))
    }

    /// Gives the guest `grace` to power off, then stops QEMU; returns
    /// whether the guest powered off by itself.
    pub(super) fn power_off_within(self, grace: Duration) -> Result<bool> {
        Ok(self.finish(grace)?.0)
    }

    /// As `power_off_within`, with every line its console showed.
    pub(super) fn last_words(self, grace: Duration) -> Result<(bool, Vec<String>)> {
        let (ended, seen) = self.finish(grace)?;
        Ok((ended, seen.console))
    }

    /// As `power_off_within`, with the journal the machine wrote.
    pub(super) fn off_with_journal(self, grace: Duration) -> Result<(bool, String)> {
        let (off, seen) = self.finish(grace)?;
        let journal = match seen.journal {
            Some(path) => String::from_utf8_lossy(&fs::read(path)?).into_owned(),
            None => String::new(),
        };
        Ok((off, journal))
    }

    /// How QEMU ended; none while it runs. What it computed until now is
    /// counted first: once it was waited for, nothing says it any more.
    fn status(&self) -> io::Result<Option<ExitStatus>> {
        let mut child = self.lock();
        let stat = fs::read_to_string(format!("/proc/{}/stat", child.id()));
        if let Some((now, _)) = stat.ok().and_then(|stat| cpu_time(&stat)) {
            let counted = self.counted.get();
            CPU_TIME.set(CPU_TIME.get() + now.saturating_sub(counted));
            self.counted.set(counted.max(now));
        }
        let status = child.try_wait()?;
        if status.is_some() {
            // Its number may be another process's now.
            self.counted.set(Duration::MAX);
        }
        Ok(status)
    }

    fn stop(&mut self) {
        let runs = matches!(self.status(), Ok(None));
        let mut child = self.lock();
        if runs {
            let _ = child.kill();
        }
        let _ = child.wait();
        self.counted.set(Duration::MAX);
    }
}

/// Cuts the journal disk to what the guest wrote; a disk it left empty goes
/// (false).
fn keep_written(journal: &Path) -> Result<bool> {
    let disk = fs::read(journal).unwrap_or_default();
    let text = written(&disk);
    if text.is_empty() {
        let _ = fs::remove_file(journal);
        return Ok(false);
    }
    File::options()
        .write(true)
        .open(journal)?
        .set_len(text.len() as u64)?;
    Ok(true)
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
        // A test that failed drops its session: its journal is the evidence.
        let _ = keep_written(&self.journal);
    }
}

/// Writes a console line to the boot's log (and, with `--verbose`, here).
fn echo(log: &mut File, line: &str) {
    let _ = writeln!(log, "{line}");
    if util::verbose() {
        say!("  | {line}");
    }
}

/// What `stdout` gives, piece by piece, so that its reader can also wait for
/// a time; ends with it.
fn chunks_of(mut stdout: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (send, chunks) = mpsc::channel();
    thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        while let Ok(n @ 1..) = stdout.read(&mut chunk) {
            if send.send(chunk[..n].to_vec()).is_err() {
                return;
            }
        }
    });
    chunks
}

fn holds(text: &[u8], sign: &[u8]) -> bool {
    text.windows(sign.len()).any(|at| at == sign)
}

/// Until the password question at the end of `pending` takes what is typed:
/// until it says so (`HIDDEN`) if the guest watches it, which it does once
/// for each run0; else for the time a person takes to begin. What the
/// console says meanwhile is added to `pending`. Returns which it was, for the log.
fn until_it_listens(
    chunks: &mpsc::Receiver<Vec<u8>>,
    pending: &mut Vec<u8>,
    watched: &mut bool,
) -> &'static str {
    let told = mem::take(watched) || holds(pending, WATCHED);
    if !told {
        thread::sleep(PASSWORD_PAUSE);
        return "after a pause";
    }
    let deadline = Instant::now() + HIDDEN_TIMEOUT;
    while !holds(pending, HIDDEN) {
        match chunks.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(chunk) => pending.extend(chunk),
            Err(_) => return "though it never said it listens",
        }
    }
    "it listens"
}

/// The reader thread: logs every console line, answers the console's
/// questions and passes the lines on until QEMU closes the console.
fn read_console(
    stdout: ChildStdout,
    mut log: File,
    stdin: &Mutex<ChildStdin>,
    answers: &Answers,
    qmp: &Path,
    events: &mpsc::Sender<ConsoleEvent>,
) -> Seen {
    let answer = |text: &str| {
        if let Ok(mut stdin) = stdin.lock() {
            type_line(&mut stdin, text);
        }
    };
    let mut seen = Seen::default();
    let replies = answers.replies();
    // How often each question was answered, and whether the unfinished line
    // (a question waiting for its answer) has been answered already.
    let mut replied = vec![0; replies.len()];
    let mut line_answered = false;
    // Passphrase prompts in the unfinished line: a prompt answered on the
    // keyboard ends without a newline on the serial console.
    let mut prompts_in_line = 0;
    let mut pending = Vec::new();
    // Whether the guest will say when its question listens.
    let mut watched = false;
    let chunks = chunks_of(stdout);
    while let Ok(chunk) = chunks.recv() {
        pending.extend(chunk);
        while let Some(end) = pending.iter().position(|&b| b == b'\n') {
            line_answered = false;
            prompts_in_line = 0;
            let raw: Vec<u8> = pending.drain(..=end).collect();
            watched |= holds(&raw, WATCHED);
            let line = String::from_utf8_lossy(&raw);
            let line = line.trim_end_matches(['\r', '\n']);
            echo(&mut log, line);
            if is_unit_failure(line) {
                seen.failures.push(strip_ansi(line));
            }
            seen.console.push(strip_ansi(line));
            let _ = events.send(ConsoleEvent::Line(line.to_owned()));
        }
        let shown = strip_ansi(&String::from_utf8_lossy(&pending));
        let prompts = passphrase_prompts(&shown);
        if prompts > prompts_in_line {
            prompts_in_line = prompts;
            seen.prompts += 1;
            if let Some(key) = &answers.german_keyboard_key {
                let (dash, how) = match seen.prompts {
                    1 => ("minus", "with the dash of a US keyboard"),
                    2 => ("slash", "with the dash key of a German keyboard"),
                    _ => ("", ""),
                };
                if !dash.is_empty() {
                    // The prompt reaches the serial console before the
                    // agent on tty1 reads the keyboard; keys pressed at once
                    // could get lost (2026-10-12: the German dash attempt was
                    // refused once in ten runs). A person reads it first too.
                    thread::sleep(PASSWORD_PAUSE);
                    echo(
                        &mut log,
                        &format!("(typing the recovery key on the keyboard, {how})"),
                    );
                    let typed = Keyboard::connect(qmp)
                        .and_then(|mut keyboard| keyboard.press(&recovery_key_presses(key, dash)));
                    if let Err(error) = typed {
                        echo(
                            &mut log,
                            &format!("(typing on the keyboard failed: {error:#})"),
                        );
                    }
                }
            } else if seen.prompts == 1
                && let Some(key) = &answers.recovery_key
            {
                echo(&mut log, "(typing the recovery key)");
                answer(key);
            }
            if !seen.prompted {
                seen.prompted = true;
                let _ = events.send(ConsoleEvent::Prompted);
            }
        }
        if answers.owner && !line_answered && shown.contains(PASSWORD_PROMPT) {
            line_answered = true;
            let how = until_it_listens(&chunks, &mut pending, &mut watched);
            echo(&mut log, &format!("(typing the owner's password, {how})"));
            answer(SMOKE_PASSWORD);
        }
        for ((prompt, typed), replied) in replies.iter().zip(&mut replied) {
            if line_answered || !shown.contains(prompt) {
                continue;
            }
            let Some(reply) = typed.get(*replied) else {
                continue;
            };
            *replied += 1;
            line_answered = true;
            if reply == CTRL_C {
                echo(&mut log, &format!("(pressing Ctrl+C at \"{prompt}\")"));
                if let Ok(mut stdin) = stdin.lock() {
                    let _ = stdin.write_all(CTRL_C.as_bytes());
                    let _ = stdin.flush();
                }
            } else if *prompt == PASSWORD_PROMPT && !answers.passwords.is_empty() {
                let how = until_it_listens(&chunks, &mut pending, &mut watched);
                echo(
                    &mut log,
                    &format!("(typing a password at \"{prompt}\", {how})"),
                );
                answer(reply);
            } else if *prompt == EMERGENCY_KEY_PROMPT {
                echo(&mut log, &format!("(typing a key at \"{prompt}\")"));
                answer(reply);
            } else if answers.more.iter().any(|(more, _)| more == prompt) {
                // Mostly passwords: hidden input begins only once the
                // question is shown, and a person reads it first.
                thread::sleep(PASSWORD_PAUSE);
                echo(&mut log, &format!("(typing at \"{prompt}\")"));
                answer(reply);
            } else {
                echo(&mut log, &format!("(answering \"{prompt}\": {reply})"));
                answer(reply);
            }
        }
    }
    seen
}

/// Boots headless and feeds every console line to `verdict` until it
/// answers or `timeout` passes, typing `answers` at the console's questions.
/// Without a recovery key, being asked for one ends the boot. QEMU is always
/// stopped before returning.
pub(super) fn watch_boot<T>(
    machine: &Machine,
    timeout: Duration,
    power_off: Duration,
    answers: &Answers,
    verdict: impl Fn(&str) -> Option<T>,
) -> Result<BootRun<T>> {
    let session = Session::start(machine, answers, &SMOKE_CREDENTIALS)?;
    let deadline = session.started + timeout;
    let mut answer = None;
    while let Some(event) = session.next(deadline) {
        match event {
            ConsoleEvent::Line(line) => {
                if let Some(found) = verdict(&line) {
                    answer = Some((found, session.started.elapsed()));
                    break;
                }
            }
            ConsoleEvent::Prompted if answers.recovery_key.is_none() => break,
            ConsoleEvent::Prompted => {}
        }
    }
    if answer.is_none()
        && let Some(why) = session.ended()
        && session.qemu_failed()
    {
        bail!("{why}");
    }
    let cpus = (answer.is_none() && Instant::now() >= deadline).then(|| what_cpus_do(machine));
    // A healthy guest powers off right after reporting; give it time.
    let grace = if answer.is_some() {
        power_off
    } else {
        Duration::ZERO
    };
    let (powered_off, seen) = session.finish(grace)?;
    Ok(BootRun {
        answer,
        powered_off,
        failures: seen.failures,
        prompted: seen.prompted,
        prompts: seen.prompts,
        console: seen.console,
        journal: seen.journal,
        cpus,
    })
}

/// A systemd recovery key: 64 characters from the modhex alphabet in eight
/// groups separated by dashes.
pub(super) fn find_recovery_key(console: &[String]) -> Option<String> {
    const MODHEX: &str = "cbdefghijklnrtuv";
    console
        .iter()
        .flat_map(|line| line.split_whitespace())
        .find(|word| {
            let groups: Vec<&str> = word.split('-').collect();
            groups.len() == 8
                && groups
                    .iter()
                    .all(|g| g.len() == 8 && g.chars().all(|c| MODHEX.contains(c)))
        })
        .map(str::to_owned)
}

/// systemd's console status lines for failed units and failed dependencies.
fn is_unit_failure(line: &str) -> bool {
    let line = strip_ansi(line);
    line.contains("[FAILED]") || line.contains("[DEPEND]")
}

/// The line without terminal control sequences: CSI (`ESC [` ... letter) and
/// OSC (`ESC ]` ... `ESC \` or BEL, e.g. run0's window title and context marks).
pub(super) fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else if c == '\u{1b}' && matches!(chars.peek(), Some(']' | 'P' | '_' | '^' | 'X')) {
            // OSC, and the strings of DCS, APC, PM and SOS: up to ST (or
            // BEL). systemd asks the terminal its name with a DCS
            // (XTGETTCAP, `ESC P + q …`) after a daemon-reexec, in front of
            // whatever the shell prints next.
            chars.next();
            while let Some(c) = chars.next() {
                if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    /// The sign in two pieces, and after a while longer than the pause: a
    /// password typed before it would be lost.
    #[test]
    fn types_only_once_the_question_listens() {
        let (send, chunks) = mpsc::channel();
        let guest = thread::spawn(move || {
            thread::sleep(PASSWORD_PAUSE * 2);
            send.send(HIDDEN[..5].to_vec()).unwrap();
            send.send(HIDDEN[5..].to_vec()).unwrap();
            send
        });
        let started = Instant::now();
        let mut pending = b"Password: ".to_vec();
        let mut watched = true;
        let how = until_it_listens(&chunks, &mut pending, &mut watched);
        assert_eq!(how, "it listens");
        assert!(started.elapsed() >= PASSWORD_PAUSE * 2);
        assert_eq!(strip_ansi(&String::from_utf8_lossy(&pending)), "Password:");
        // It said so for this question, not for the next.
        assert!(!watched);
        let mut pending = b"Password: ".to_vec();
        let how = until_it_listens(&chunks, &mut pending, &mut watched);
        assert_eq!(how, "after a pause");
        drop(guest);
    }

    #[test]
    fn reads_what_a_machine_computed() {
        let stat = "4711 (qemu (x) 1) S 1 2 3 4 5 6 7 8 9 10 1234 66 150 50 20 0 9 0 100";
        let (own, waited) = (Duration::from_secs(13), Duration::from_secs(2));
        assert_eq!(cpu_time(stat), Some((own, waited)));
        assert_eq!(cpu_time("4711 (qemu) Z"), None);
        let own = fs::read_to_string("/proc/self/stat").unwrap();
        assert!(cpu_time(&own).is_some());
    }

    /// `RUN0` in a real terminal, with a run0 that takes its time to hide the
    /// input: the sign comes after that, and what run0 gives is passed on.
    /// In a VM that gap is too short to lose a password but once in a while.
    #[test]
    fn a_question_listens_once_its_input_is_hidden() {
        let dir = std::env::temp_dir().join(format!("bz-run0-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let run0 = dir.join("run0");
        fs::write(
            &run0,
            "#!/bin/sh\nprintf 'Password: '; sleep 0.5; printf HIDES; stty -echo; \
             sleep 0.5; stty echo; echo \"GOT $*\"; exit 7\n",
        )
        .unwrap();
        fs::set_permissions(&run0, fs::Permissions::from_mode(0o755)).unwrap();
        let said = std::process::Command::new("python3")
            .args([
                "-c",
                "import pty, sys; pty.spawn(sys.argv[1:])",
                "bash",
                "-c",
            ])
            .arg(format!(
                "{RUN0}; run0 a 'b c' > /dev/tty; echo \"STATUS $?\""
            ))
            .env(
                "PATH",
                format!("{}:{}", dir.display(), std::env::var("PATH").unwrap()),
            )
            .stdin(Stdio::null())
            .output()
            .unwrap();
        fs::remove_dir_all(&dir).unwrap();
        let said = String::from_utf8_lossy(&said.stdout).replace('\r', "");
        assert_eq!(
            said,
            "\u{1b}]beize;watched\u{7}Password: HIDES\u{1b}]beize;hidden\u{7}GOT a b c\nSTATUS 7\n"
        );
    }

    #[test]
    fn a_silent_machines_cpus_say_where_they_are() {
        let said = r#"{"return": "\r\nCPU#0\r\nRAX=00 RBX=01\r\nRIP=000000007e1c2f41 RFL=00000246 [---Z-P-] CPL=0 II=0 A20=1 SMM=0 HLT=1\r\nES =0010\r\n\r\nCPU#1\r\nEIP=0000fff0 EFL=00000002 [-------] CPL=0 II=0 A20=1 SMM=0 HLT=0\r\n"}"#;
        assert_eq!(
            super::places(said),
            "CPU#0 RIP=000000007e1c2f41 RFL=00000246 SMM=0 HLT=1, \
             CPU#1 EIP=0000fff0 EFL=00000002 SMM=0 HLT=0"
        );
    }

    #[test]
    fn types_no_more_than_the_kernel_keeps() {
        // A password and Return always fit, whatever the desktop does.
        for password in [SMOKE_PASSWORD, "wrong-pw1"] {
            assert_eq!(portions(&german_presses(password).unwrap()).len(), 1);
        }
        let ten = ["a"; 10];
        assert_eq!(portions(&ten), [&ten[..]]);
        let long = ["a", "shift+7"].repeat(10);
        let parts = portions(&long);
        assert_eq!(parts.concat(), long);
        for part in parts {
            assert!(part.iter().map(|k| events(k)).sum::<usize>() <= KERNEL_KEEPS);
        }
        let refused = keys(Path::new("/nowhere"), &["a"; 11]).unwrap_err();
        assert!(refused.to_string().contains("type_text"), "{refused}");
    }

    #[test]
    fn types_on_a_german_keyboard() {
        assert_eq!(
            german_presses("beize-yz").unwrap(),
            ["b", "e", "i", "y", "e", "slash", "z", "y", "ret"]
        );
        assert_eq!(german_presses("/t").unwrap(), ["shift+7", "t", "ret"]);
        assert_eq!(
            german_presses("run0 x").unwrap(),
            ["r", "u", "n", "0", "spc", "x", "ret"]
        );
        assert!(german_presses("A").is_err());
    }

    #[test]
    fn journal_ends_where_the_empty_disk_begins() {
        assert_eq!(
            written(b"{\"MESSAGE\":\"a\"}\n\0\0\0"),
            b"{\"MESSAGE\":\"a\"}\n"
        );
        // A boot that did not report left the disk empty.
        assert_eq!(written(b"\0\0\0"), b"");
        assert_eq!(written(b""), b"");
    }

    #[test]
    fn strip_ansi_removes_csi_and_osc() {
        let line =
            "\u{1b}]3008;end=ab\u{1b}\\BZ-DEBUG-rc0 \u{1b}[1;31mred\u{1b}[0m \u{1b}]2;title\u{7}x";
        assert_eq!(strip_ansi(line), "BZ-DEBUG-rc0 red x");
        // systemd's question for the terminal's name, before a marker.
        assert_eq!(
            strip_ansi("\u{1b}P+q6E616D65\u{1b}\\BZ-DEBUG-59"),
            "BZ-DEBUG-59"
        );
    }

    #[test]
    fn recognises_failed_units_on_the_console() {
        assert!(is_unit_failure(
            "[0;1;31mFAILED[0m] Failed to listen on Journal Log Access Socket."
                .replace("[0;1;31mFAILED", "[[0;1;31mFAILED")
                .as_str()
        ));
        assert!(is_unit_failure(
            "[DEPEND] Dependency failed for Kernel Core Pattern."
        ));
        assert!(!is_unit_failure("[  OK  ] Reached target Basic System."));
        assert_eq!(strip_ansi("[[0;32m  OK  [0m] x"), "[  OK  ] x");
        let prompt = "Please enter recovery key for disk root: (press TAB for no echo) ";
        assert_eq!(passphrase_prompts(prompt), 1);
        assert_eq!(
            passphrase_prompts("Please enter passphrase for disk root (root): "),
            1
        );
        // A prompt answered on the keyboard ends without a newline here.
        assert_eq!(passphrase_prompts(&format!("{prompt}{prompt}")), 2);
        assert_eq!(
            passphrase_prompts("Starting Cryptography Setup for root..."),
            0
        );
    }

    #[test]
    fn types_a_recovery_key_with_the_given_dash_key() {
        assert_eq!(
            recovery_key_presses("cb-du", "slash"),
            ["c", "b", "slash", "d", "u", "ret"]
        );
    }

    #[test]
    fn finds_the_recovery_key_on_the_console() {
        let key = "fjbdkvhn-nrttdbuj-ecjdhtnc-glklnkjl-crtfgehi-hdgjlbbr-ghlgucnk-lccdfuhb";
        let console = [
            "Recovery key for the data on this computer".to_owned(),
            format!("     {key}"),
        ];
        assert_eq!(find_recovery_key(&console).as_deref(), Some(key));
        // Other dash-separated words are not mistaken for a key.
        let noise = ["uuid 5024fb5b-d220-4ff2-9c32-385e3a1238fe".to_owned()];
        assert_eq!(find_recovery_key(&noise), None);
        assert_eq!(find_recovery_key(&[key.replace('f', "a")]), None);
    }
}

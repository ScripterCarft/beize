//! `bz smoke`: the end-to-end test of the image.
//!
//! The image is installed like on a PC whose Secure Boot keys were cleared
//! (firmware in setup mode, factory-new TPM) and booted twice. Each scenario
//! that changes something – firmware variables, the TPM, the boot – then
//! starts from its own copy of that installation, so they are independent
//! and run side by side, as many as the machine has room for, together with
//! the scenarios that install an image of their own. The installation runs
//! alone, as its second boot is measured. `--quick` stops after the two
//! boots.
//!
//! Each boot's console goes to `build/work/logs/boot/`. A scenario's output
//! is shown in one piece when it is done; when it fails, with the end of its
//! last console. A failed scenario leaves its machine in `build/work` for
//! `bz debug --machine <name>`, until the next `bz smoke`.
//!
//! Here: the order of the scenarios and the installation they start from.
//! The scenarios themselves, by theme: `trust` (Secure Boot and the TPM),
//! `access` (emergency gate, recovery, privileges), `updates`, `integrity`
//! (a damaged /usr, starts that fail), `desktop` (the login that starts it).

use std::collections::VecDeque;
use std::fs;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, ensure};

use super::checks::{
    boot_healthy, check_blessed, check_boot_budget, check_partitions, check_root_binding,
    check_units, show_slowest_units,
};
use super::console::{
    Answers, CPU_TIME, LAST_CONSOLE, RECOVERY_KEY_SAVED_PROMPT, SETUP_ANSWERS, SETUP_STARTS_OVER,
    SMOKE_USER, cpu_of_all, find_recovery_key,
};
use super::machine::{Machine, Room, clear_boot_logs, clear_machines, preemption_warning};
use crate::paths::Paths;
use crate::say;
use crate::stamp::{self, Fingerprint, Stamp};
use crate::{image, layout, secureboot, util};

mod access;
mod controls;
mod desktop;
mod hangs;
mod integrity;
mod pause;
mod radio;
mod sound;
#[cfg(test)]
mod sources;
mod trust;
mod updates;
mod usual;

/// A part of the smoke test, run on its own machine beside the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Scenario {
    InterruptedUpdate,
    HangingRestart,
    HangingSleep,
    KeyNotConfirmed,
    Install,
    ChangedBoot,
    SecureBootUpdate,
    ForeignDb,
    OtherTpm,
    SecureBootOff,
    UnsignedUki,
    CorruptedUsr,
    OwnerKeys,
    EmergencyGate,
    Privileges,
    Recovery,
    WithoutAdditions,
    Update,
    BrokenUpdate,
    UpdateByItself,
    AppFromVendor,
    Files,
    Camera,
    Notifications,
    Brave,
    OnePassword,
    OnePasswordPair,
    Desktop,
    DesktopSession,
    DesktopLock,
    DesktopCrash,
    DesktopMenus,
    GreeterStart,
    GreeterWaits,
    GreeterBroken,
    Animations,
    Sound,
    Wifi,
    Bluetooth,
    Gallery,
    ControlCenter,
}

pub use usual::{Slow, slower, slower_whole};

use Scenario::*;

/// What runs once [`Install`] is done – it runs alone, as its second boot
/// is the one held to the time budget, and work beside it (building an
/// image takes every CPU) would measure the host. Then the longest first,
/// so they finish together: here as measured on 24.12.2026, for the shares of
/// the CI and a first run; later runs go by the last one's times
/// ([`longest_first`]). Those that start from a copy of the installation only
/// if it passed, and only those that [`Scenario::applies`] to the variant.
const AFTER_INSTALL: [Scenario; 35] = [
    DesktopSession,
    Desktop,
    DesktopMenus,
    DesktopLock,
    Animations,
    UpdateByItself,
    AppFromVendor,
    Files,
    Camera,
    Notifications,
    Update,
    BrokenUpdate,
    GreeterBroken,
    DesktopCrash,
    HangingRestart,
    OwnerKeys,
    Bluetooth,
    InterruptedUpdate,
    GreeterWaits,
    Wifi,
    GreeterStart,
    Sound,
    OtherTpm,
    HangingSleep,
    KeyNotConfirmed,
    ForeignDb,
    Privileges,
    SecureBootUpdate,
    SecureBootOff,
    WithoutAdditions,
    UnsignedUki,
    CorruptedUsr,
    Recovery,
    ChangedBoot,
    EmergencyGate,
];

/// What runs only when named (`--only`): a tool, or a test of what is another's
/// and comes from the internet.
const ON_REQUEST: [Scenario; 5] = [Gallery, ControlCenter, Brave, OnePassword, OnePasswordPair];

impl Scenario {
    fn title(self) -> &'static str {
        match self {
            Install => "Install, first boot (setup, recovery key) and second boot",
            HangingRestart => {
                "A restart that hangs ends by itself: the kernel panics and leaves its log, or the watchdog ends it"
            }
            HangingSleep => {
                "A device that hangs going to sleep ends in a restart, and the log says which one"
            }
            InterruptedUpdate => "An update cut short by a power failure installs when tried again",
            KeyNotConfirmed => {
                "A first start cut short at the recovery key shows a new one, and only that opens"
            }
            ChangedBoot => {
                "A boot with something added must stop before asking for the recovery key"
            }
            SecureBootUpdate => {
                "A Secure Boot update needs the recovery key once, then the TPM unlocks again"
            }
            ForeignDb => {
                "A foreign certificate in db must not be approved, even with the recovery key"
            }
            OtherTpm => "Another TPM (new mainboard) is adopted only when the owner confirms it",
            SecureBootOff => "The root partition must stay locked with Secure Boot disabled",
            UnsignedUki => "Secure Boot must refuse an unsigned kernel image",
            CorruptedUsr => {
                "dm-verity must detect a modified /usr; with no other version the start waits"
            }
            OwnerKeys => "The owner's signing workflow must yield an image that boots",
            EmergencyGate => {
                "A failed start gives a shell only for the recovery key, and the TPM is locked then"
            }
            Recovery => {
                "The recovery in the boot menu opens a root shell with the recovery key only"
            }
            WithoutAdditions => {
                "The start without the desktop runs exactly the base, with the recovery key"
            }
            Privileges => {
                "The owner gets root with run0 and their password only; no file grants privileges"
            }
            Update => {
                "An update signed with the update key starts with the next boot; others are refused"
            }
            BrokenUpdate => {
                "An update that does not start falls back to the previous version after its last try"
            }
            UpdateByItself => {
                "Beize finds the next version by itself, and Update and Restart… starts it"
            }
            Brave => "The real Brave has Beize's window buttons and ends whole when signing out",
            OnePassword => {
                "The real 1Password unlocks and locks with Beize and leaves nothing behind"
            }
            OnePasswordPair => "The real 1Password and Brave reach each other, and nothing else",
            AppFromVendor => {
                "An app from its vendor is installed, runs in its sandbox, is updated and removed"
            }
            Camera => "An app films only once the person said so, and no longer than they want",
            Files => "An app asks for files and has what the person chose, until it closes",
            Notifications => {
                "An app's notifications come, go, are answered and listed, under its own name alone"
            }
            Desktop => {
                "The desktop's windows move, snap, switch and draw as they should, and it rests when nothing happens"
            }
            DesktopSession => {
                "The greeter refuses wrong passwords and locks after five; its login starts the desktop, signing out brings it back"
            }
            DesktopLock => {
                "Locked, only the password opens the desktop, and Shut Down asks first; the screen goes off without input"
            }
            DesktopCrash => {
                "A desktop, greeter or lock screen that crashes or hangs leads back to the greeter, or to the console's login"
            }
            DesktopMenus => {
                "The shell's menus and dialogs open, act and close as on macOS, polkit's too"
            }
            GreeterStart => {
                "The greeter waits for a GPU whose driver comes late; the console takes VT 1 only when the login cannot start"
            }
            GreeterWaits => {
                "The greeter waits for a screen; a compositor stuck before its first frame ends"
            }
            GreeterBroken => {
                "A greeter without a password field gives VT 1 to the console, and the boot is no good one"
            }
            Sound => {
                "Sound reaches the card, rtkit gives real time; the shell follows volume, player and brightness"
            }
            Wifi => "Wi-Fi comes with its hardware; networks join, and again with a new password",
            Bluetooth => {
                "Bluetooth comes with its hardware and pairs; switched off, the radios stay off after a restart"
            }
            Gallery => "The gallery: every state of the desktop, light and dark, as pictures",
            ControlCenter => "The control center, light and dark, as pictures",
            Animations => {
                "Windows open and close as animations that hold up neither keys nor frames"
            }
        }
    }

    /// Whether the scenario tests something the variant has.
    fn applies(self, paths: &Paths) -> bool {
        match self {
            WithoutAdditions => paths.variant.extended().is_some(),
            Sound | Wifi | Bluetooth => paths.variant.packages().iter().any(|p| p == "pipewire"),
            _ if self.has_desktop() => paths
                .variant
                .packages()
                .iter()
                .any(|p| p == "beize-session"),
            _ => true,
        }
    }

    /// Whether it is about the desktop or the greeter's screens.
    fn has_desktop(self) -> bool {
        matches!(
            self,
            Desktop
                | UpdateByItself
                | AppFromVendor
                | Files
                | Camera
                | Notifications
                | Brave
                | OnePassword
                | OnePasswordPair
                | DesktopSession
                | DesktopLock
                | DesktopCrash
                | DesktopMenus
                | GreeterStart
                | GreeterWaits
                | GreeterBroken
                | Animations
                | Sound
                | Wifi
                | Bluetooth
                | Gallery
                | ControlCenter
        )
    }

    /// Whether its machine is a large one (`Machine::drawing`).
    fn draws(self) -> bool {
        matches!(self, Desktop | Animations | Gallery | ControlCenter)
    }

    /// What its machine takes of the host.
    fn room(self) -> Room {
        Room::of_vm(self.draws())
    }

    /// Whether it starts from a copy of the installation; the others
    /// install an image of their own.
    fn needs_installation(self) -> bool {
        !matches!(self, OwnerKeys | CorruptedUsr | KeyNotConfirmed)
    }

    fn run(self, smoke: &Smoke) -> Result<()> {
        let paths = smoke.paths;
        match self {
            Install => {
                // A single try starts from the installation of the run
                // before, if nothing it came from changed; the whole test
                // always installs.
                let kept = Kept::of(paths)?;
                let installed = match kept.installed(paths).filter(|_| !smoke.only.is_empty()) {
                    Some(installed) => {
                        say!("  the installation of an earlier run: the same image and steps");
                        installed
                    }
                    None => {
                        kept.0.clear()?;
                        let installed = install(paths, smoke.only.is_empty())?;
                        kept.keep(paths, &installed)?;
                        installed
                    }
                };
                let _ = smoke.installed.set(installed);
                Ok(())
            }
            ChangedBoot => trust::changed_boot(paths, smoke.installed()?),
            SecureBootUpdate => trust::secure_boot_update(paths, smoke.installed()?),
            ForeignDb => trust::foreign_db(paths, smoke.installed()?),
            OtherTpm => trust::other_tpm(paths, smoke.installed()?),
            SecureBootOff => trust::secure_boot_off(paths, smoke.installed()?),
            UnsignedUki => trust::unsigned_uki(paths, smoke.installed()?),
            CorruptedUsr => integrity::corrupted_usr(paths),
            KeyNotConfirmed => integrity::key_not_confirmed(paths),
            OwnerKeys => trust::owner_workflow(paths),
            EmergencyGate => access::emergency_gate(paths, smoke.installed()?),
            Privileges => access::privileges(paths, smoke.installed()?),
            Recovery => access::recovery(paths, smoke.installed()?),
            WithoutAdditions => access::without_additions(paths, smoke.installed()?),
            Update => updates::update(
                paths,
                &smoke.test_keys,
                smoke.installed()?,
                smoke.next_release()?,
            ),
            UpdateByItself => {
                desktop::update_by_itself(paths, smoke.installed()?, smoke.next_release()?)
            }
            Brave => desktop::brave(paths, smoke.installed()?),
            OnePassword => desktop::one_password(paths, smoke.installed()?),
            OnePasswordPair => desktop::one_password_pair(paths, smoke.installed()?),
            AppFromVendor => desktop::app_from_vendor(paths, smoke.installed()?),
            Files => desktop::files(paths, smoke.installed()?),
            Camera => desktop::camera(paths, smoke.installed()?),
            Notifications => desktop::notifications(paths, smoke.installed()?),
            Desktop => desktop::desktop(paths, smoke.installed()?, smoke.part),
            DesktopSession => desktop::desktop_session(paths, smoke.installed()?),
            DesktopLock => desktop::desktop_lock(paths, smoke.installed()?),
            DesktopCrash => desktop::desktop_crash(paths, smoke.installed()?),
            DesktopMenus => desktop::desktop_menus(paths, smoke.installed()?),
            GreeterStart => desktop::greeter_start(paths, smoke.installed()?),
            GreeterWaits => desktop::greeter_waits(paths, smoke.installed()?),
            GreeterBroken => desktop::greeter_broken(paths, smoke.installed()?),
            Gallery => desktop::gallery(paths, smoke.installed()?),
            ControlCenter => desktop::control_center_pictures(paths, smoke.installed()?),
            Animations => desktop::animations(paths, smoke.installed()?),
            Sound => sound::sound(paths, smoke.installed()?),
            Wifi => sound::wifi(paths, smoke.installed()?),
            Bluetooth => sound::bluetooth(paths, smoke.installed()?, smoke.repeat),
            HangingRestart => hangs::hanging_restart(paths, smoke.installed()?),
            HangingSleep => hangs::hanging_sleep(paths, smoke.installed()?),
            InterruptedUpdate => {
                updates::interrupted_update(paths, smoke.installed()?, smoke.next_release()?)
            }
            BrokenUpdate => updates::broken_update(
                paths,
                &smoke.test_keys,
                smoke.installed()?,
                smoke.next_release()?,
            ),
        }
    }
}

/// Runs the smoke test (`quick`: only [`Install`]).
/// The whole test; with `only`, the installation and just those scenarios
/// (their names as `bz smoke --only` lists them), for a quick look at one
/// change. A push needs the whole (`bz gate`). Returns
/// what each scenario took, a name, its seconds and its seconds
/// of CPU time per line.
pub fn smoke(
    paths: &Paths,
    quick: bool,
    only: &[String],
    repeat: usize,
    part: Option<DesktopPart>,
) -> Result<String> {
    let only = chosen(only)?;
    ensure!(
        part.is_none() || only == [Desktop],
        "--part is one of --only desktop"
    );
    clear_boot_logs(paths)?;
    clear_machines(&paths.variant_work)?;
    updates::forget_old_releases(paths)?;
    let (started, cpu) = (Instant::now(), cpu_of_all());
    let made = updates::releases_made();
    let waiting = VecDeque::from([Install]);
    let smoke = Smoke {
        paths,
        quick,
        only,
        repeat,
        part,
        installed: OnceLock::new(),
        next_release: OnceLock::new(),
        test_keys: secureboot::Keys::test(paths, secureboot::Profile::WithWindows)?,
        host: Room::of_host(),
        state: Mutex::new(State {
            waiting,
            running: Vec::new(),
            done: Vec::new(),
        }),
        changed: Condvar::new(),
    };
    if let Some(warning) = preemption_warning() {
        say!("  {warning}");
    }
    thread::scope(|scope| {
        // One for each scenario; how many run is for `next` to say.
        for _ in AFTER_INSTALL {
            scope.spawn(|| smoke.work());
        }
    });
    let beside = cpu_of_all()
        .saturating_sub(cpu)
        .saturating_sub(smoke.cpu_of_machines());
    let red = smoke.summary(started.elapsed(), beside);
    // What was changed decides whether a release is made anew.
    let made = usual::of_releases(updates::releases_made() - made);
    let times = smoke.times(beside.saturating_sub(Duration::from_secs(made)));
    if !red.is_empty() {
        return Err(RedScenarios(red).into());
    }
    if !quick && smoke.only.is_empty() {
        fs::write(times_file(paths), &times)?;
    }
    Ok(times)
}

/// The error of a smoke test whose scenarios ran and were red.
#[derive(Debug)]
pub struct RedScenarios(pub Vec<Red>);

/// A red scenario: its name for `--only`, why, and its console, kept.
#[derive(Debug)]
pub struct Red {
    pub scenario: String,
    pub title: &'static str,
    pub why: String,
    pub log: Option<PathBuf>,
}

impl std::error::Error for RedScenarios {}

impl std::fmt::Display for RedScenarios {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let titles: Vec<&str> = self.0.iter().map(|red| red.title).collect();
        write!(f, "the smoke test failed: {}", titles.join("; "))
    }
}

/// A scenario's name for `--only`: its own, in lowercase with dashes.
fn name(scenario: Scenario) -> String {
    let mut name = String::new();
    for (i, c) in format!("{scenario:?}").chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            name.push('-');
        }
        name.push(c.to_ascii_lowercase());
    }
    name
}

/// The scenarios `names` asks for; an unknown name fails with the list.
fn chosen(names: &[String]) -> Result<Vec<Scenario>> {
    names
        .iter()
        .map(|wanted| {
            AFTER_INSTALL
                .into_iter()
                .chain(ON_REQUEST)
                .find(|s| name(*s) == *wanted)
                .with_context(|| {
                    let all: Vec<String> = AFTER_INSTALL
                        .into_iter()
                        .chain(ON_REQUEST)
                        .map(name)
                        .collect();
                    format!("no scenario {wanted:?}; there are: {}", all.join(", "))
                })
        })
        .collect()
}

/// A part of [`Desktop`] that stands on its own (`--part`).
#[derive(Clone, Copy, Debug, PartialEq, clap::ValueEnum)]
pub enum DesktopPart {
    /// When frames show, and what clients hear of it
    Frames,
}

/// A part of the whole test for one of several computers, as `bz smoke
/// --share 2/4` names it: each installs and runs its part, all of them
/// together every scenario once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Share {
    number: usize,
    of: usize,
}

impl std::str::FromStr for Share {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        text.split_once('/')
            .and_then(|(number, of)| {
                let (number, of): (usize, usize) = (number.parse().ok()?, of.parse().ok()?);
                ((1..=of).contains(&number) && of <= AFTER_INSTALL.len())
                    .then_some(Self { number, of })
            })
            .ok_or_else(|| format!("{text:?} is no share; 2/4 is the second of four"))
    }
}

impl Share {
    /// Its scenarios, by name. Dealt out from the longest on, to and fro:
    /// the shares take about as long as each other.
    pub fn scenarios(self) -> Vec<String> {
        AFTER_INSTALL
            .chunks(self.of)
            .enumerate()
            .filter_map(|(round, dealt)| {
                let at = if round % 2 == 0 {
                    self.number - 1
                } else {
                    self.of - self.number
                };
                dealt.get(at).copied().map(name)
            })
            .collect()
    }
}

/// How long each scenario took in the last whole run that passed, a name and
/// its seconds per line.
fn times_file(paths: &Paths) -> PathBuf {
    paths.variant_work.join("smoke-times")
}

/// Orders `scenarios` by what `times` ([`times_file`]) says, the longest
/// first; one it does not know before all others, as it may be long. An order
/// kept by hand went stale: on 24.12.2026 the lock screen's scenario, 139 s,
/// stood among the short ones and ran the last minute alone.
fn longest_first(scenarios: &mut [Scenario], times: &str) {
    let took = |scenario: Scenario| {
        let name = name(scenario);
        times
            .lines()
            .map(|line| line.split(' '))
            .find_map(|mut words| (words.next() == Some(&name)).then(|| words.next())?)
            .and_then(|seconds| seconds.parse::<u64>().ok())
            .unwrap_or(u64::MAX)
    };
    scenarios.sort_by_key(|s| std::cmp::Reverse(took(*s)));
}

/// Which of `waiting` starts beside `running`: the first that fits into what
/// they leave of `host`; alone, any does. A second large machine only if no
/// small one fits: two of them take the room of three, and under WSL five ran
/// instead of six for as long as both did.
fn pick(waiting: &VecDeque<Scenario>, running: &[Scenario], host: Room) -> Option<usize> {
    if running.is_empty() {
        return (!waiting.is_empty()).then_some(0);
    }
    let left = running
        .iter()
        .try_fold(host, |left, s| left.without(s.room()))?;
    let fits = |s: &Scenario| left.without(s.room()).is_some();
    let drawn = running.iter().any(|s| s.draws());
    waiting
        .iter()
        .position(|s| fits(s) && !(drawn && s.draws()))
        .or_else(|| waiting.iter().position(fits))
}

/// Does `work`, building something, and what it starts with only the CPU time
/// no test machine wants (SCHED_IDLE). Packing /usr takes every CPU for ten
/// seconds, three times in a run; side by side with ten machines it left
/// them a quarter of the host, all at once, and a frame took up to 16 s
/// (measured 27.12.): whichever scenario waited for something then was red,
/// each time another. `Room` counts the machines alone.
fn behind_the_machines<T: Send>(work: impl FnOnce() -> T + Send) -> Result<T> {
    let done = thread::scope(|scope| {
        scope
            .spawn(|| -> Result<T> {
                // "<process>/task/<thread>": the thread's own policy, which
                // its threads and programs inherit.
                let thread = std::fs::read_link("/proc/thread-self")?;
                let thread = thread.file_name().context("this thread's number")?;
                util::output(
                    Command::new("chrt")
                        .args(["--idle", "--pid", "0"])
                        .arg(thread),
                )?;
                Ok(work())
            })
            .join()
    });
    done.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// The installation after its first two boots: what the scenarios that
/// change something start from, each on its own copy.
struct Installed {
    machine: Machine,
    recovery_key: String,
}

/// The installation kept for the next single try. The scenarios work on
/// copies of it, so it stays as the second boot left it.
struct Kept(Stamp);

impl Kept {
    /// Its stamp: the image, and the code that installs it, types the
    /// answers of the first boots and checks them.
    fn of(paths: &Paths) -> Result<Self> {
        let machine = Machine::named(paths, INSTALLED);
        let fingerprint = Fingerprint::new()?
            .file(&stamp::file(paths, &image::stamp_name(paths)))?
            .text(include_str!("mod.rs"))
            .text(include_str!("../checks.rs"))
            .text(include_str!("../machine.rs"))
            .text(include_str!("../console.rs"));
        let outputs = [
            machine.disk.as_path(),
            &machine.vars,
            &machine.tpm,
            &Self::key_file(paths),
        ];
        Ok(Self(Stamp::new(
            paths,
            "smoke-installed",
            fingerprint,
            &outputs,
        )))
    }

    /// The test machine's recovery key, beside its disk.
    fn key_file(paths: &Paths) -> PathBuf {
        paths.variant_work.join("smoke-recovery-key")
    }

    fn installed(&self, paths: &Paths) -> Option<Installed> {
        if !self.0.is_current() {
            return None;
        }
        Some(Installed {
            machine: Machine::named(paths, INSTALLED),
            recovery_key: std::fs::read_to_string(Self::key_file(paths)).ok()?,
        })
    }

    fn keep(&self, paths: &Paths, installed: &Installed) -> Result<()> {
        std::fs::write(Self::key_file(paths), &installed.recovery_key)?;
        self.0.write()
    }
}

/// The name of the machine the installation is made on.
const INSTALLED: &str = "smoke";

/// The shared state of a smoke test run.
struct Smoke<'a> {
    paths: &'a Paths,
    quick: bool,
    /// Only these after the installation (`--only`); all when empty.
    only: Vec<Scenario>,
    /// How often the parts that race with chance run (`--repeat`).
    repeat: usize,
    /// Only this part of [`Desktop`] (`--part`).
    part: Option<DesktopPart>,
    installed: OnceLock<Installed>,
    /// The release of the next version, signed with the test keys, which
    /// the updates install: built once, by the first scenario that needs it
    /// (the other waits for it), as building one is most of their time.
    next_release: OnceLock<Result<PathBuf, String>>,
    /// The test keys, loaded once: loading them may sign their enrollment
    /// files, which scenarios building releases read meanwhile.
    test_keys: secureboot::Keys,
    /// What the machines side by side may take.
    host: Room,
    state: Mutex<State>,
    /// Signalled whenever a scenario ends (new ones may be waiting).
    changed: Condvar,
}

struct State {
    waiting: VecDeque<Scenario>,
    running: Vec<Scenario>,
    done: Vec<Done>,
}

/// A scenario that ran.
struct Done {
    scenario: Scenario,
    took: Duration,
    /// What its machines took of the host's CPUs.
    cpu: Duration,
    failed: Option<Failed>,
    /// What it printed.
    said: Vec<String>,
}

/// Why a scenario is red, and its console, kept.
struct Failed {
    why: String,
    log: Option<PathBuf>,
}

/// A line for each scenario that is `done`, and one for what ran `beside`.
fn kept_times(done: &[Done], beside: Duration) -> String {
    let line = |name: &str, took: Duration, cpu: Duration| {
        format!("{name} {} {}\n", took.as_secs(), cpu.as_secs())
    };
    done.iter()
        .map(|d| line(&name(d.scenario), d.took, d.cpu))
        .chain([line(usual::BESIDE, Duration::ZERO, beside)])
        .collect()
}

impl Smoke<'_> {
    fn installed(&self) -> Result<&Installed> {
        self.installed
            .get()
            .context("the installation the scenario starts from is missing")
    }

    /// The release of the next version, which only reading scenarios use
    /// as it is; one that changes it changes a copy.
    fn next_release(&self) -> Result<&Path> {
        self.next_release
            .get_or_init(|| {
                updates::test_release(self.paths, &self.test_keys, &updates::next_version())
                    .map_err(|error| format!("{error:#}"))
            })
            .as_deref()
            .map_err(|error| anyhow!("the release of the next version: {error}"))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A worker: runs scenarios until none is waiting and none is running
    /// that could add more.
    fn work(&self) {
        while let Some(scenario) = self.next() {
            let started = Instant::now();
            LAST_CONSOLE.set(None);
            CPU_TIME.set(Duration::ZERO);
            let (mut why, mut kept) = (None, None);
            let (_, said) = util::capture(|| {
                let result = panic::catch_unwind(AssertUnwindSafe(|| scenario.run(self)))
                    .unwrap_or_else(|_| Err(anyhow!("the test itself panicked")));
                if let Err(error) = &result {
                    if let Some(log) = LAST_CONSOLE.with_borrow(Clone::clone) {
                        util::print_tail(&log);
                        kept = keep_failed(&log, &format!("{error:#}"));
                    }
                    why = Some(format!("{error:#}"));
                    say!("  FAILED: {error:#}");
                }
            });
            let failed = why.map(|why| Failed { why, log: kept });
            self.done(Done {
                scenario,
                took: started.elapsed(),
                cpu: CPU_TIME.get(),
                failed,
                said,
            });
        }
    }

    fn next(&self) -> Option<Scenario> {
        let mut state = self.lock();
        loop {
            let next = pick(&state.waiting, &state.running, self.host);
            if let Some(scenario) = next.and_then(|i| state.waiting.remove(i)) {
                state.running.push(scenario);
                return Some(scenario);
            }
            if state.running.is_empty() {
                return None;
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn done(&self, done: Done) {
        let (scenario, passed) = (done.scenario, done.failed.is_none());
        let mut state = self.lock();
        // In one piece: other workers print only while holding the lock, too.
        util::step(scenario.title());
        for line in &done.said {
            eprintln!("{line}");
        }
        if scenario == Install && !self.quick {
            let next = AFTER_INSTALL.into_iter().chain(ON_REQUEST).filter(|s| {
                s.applies(self.paths)
                    && (passed || !s.needs_installation())
                    && if ON_REQUEST.contains(s) {
                        self.only.contains(s)
                    } else {
                        self.only.is_empty() || self.only.contains(s)
                    }
            });
            let mut next: Vec<Scenario> = next.collect();
            let times = fs::read_to_string(times_file(self.paths)).unwrap_or_default();
            longest_first(&mut next, &times);
            state.waiting.extend(next);
        }
        state.running.retain(|s| *s != scenario);
        state.done.push(done);
        self.changed.notify_all();
    }

    /// What [`times_file`] keeps of this run; `beside` is the CPU
    /// time of what ran beside the machines, but for releases made anew.
    fn times(&self, beside: Duration) -> String {
        kept_times(&self.lock().done, beside)
    }

    fn cpu_of_machines(&self) -> Duration {
        self.lock().done.iter().map(|d| d.cpu).sum()
    }

    /// Lists every scenario with its duration and CPU time; returns the failed ones.
    fn summary(&self, took: Duration, beside: Duration) -> Vec<Red> {
        let mut state = self.lock();
        state.done.sort_by_key(|d| d.scenario);
        util::step("Summary");
        let mut failed = Vec::new();
        for done in &state.done {
            let title = done.scenario.title();
            say!(
                "  {:<6} {:>4.0}s {:>5.0}s CPU  {title}",
                if done.failed.is_some() {
                    "FAILED"
                } else {
                    "ok"
                },
                done.took.as_secs_f64(),
                done.cpu.as_secs_f64(),
            );
            if let Some(red) = &done.failed {
                failed.push(Red {
                    scenario: name(done.scenario),
                    title,
                    why: red.why.clone(),
                    log: red.log.clone(),
                });
            }
        }
        if !self.quick && self.installed.get().is_none() {
            for scenario in AFTER_INSTALL
                .into_iter()
                .filter(|s| s.applies(self.paths) && s.needs_installation())
            {
                say!("  {:<6}                  {}", "-", scenario.title());
            }
        }
        let machines: Duration = state.done.iter().map(|d| d.cpu).sum();
        say!(
            "  {} after {:.0}s; CPU time: the machines {:.0}s, what ran beside them {:.0}s",
            if failed.is_empty() {
                "passed"
            } else {
                "FAILED"
            },
            took.as_secs_f64(),
            machines.as_secs_f64(),
            beside.as_secs_f64()
        );
        // What a person needs first, last on the screen: what is red, why,
        // in which state, and where its log is.
        if !failed.is_empty() {
            util::step(&format!("Red, tested at {}", tested()));
            for red in &failed {
                say!("  {}: {}", red.scenario, short(&red.why));
                if let Some(log) = &red.log {
                    say!("    log: {}", log.display());
                    if fs::read(log)
                        .is_ok_and(|l| !lost_input(String::from_utf8_lossy(&l).lines()).is_empty())
                    {
                        say!(
                            "    first look here: keys or moves were lost, the desktop read its \
                             input too late (SYN_DROPPED in the log); what follows may come from that"
                        );
                    }
                }
            }
        }
        failed
    }
}

/// The state under test, as it was before its build.
static TESTED: OnceLock<String> = OnceLock::new();

/// What is tested: the commit, and whether the tree had changes. Asked for
/// before the build: by the time a test is red, work may have gone on.
pub fn tested() -> &'static str {
    TESTED.get_or_init(state_of_the_tree)
}

fn state_of_the_tree() -> String {
    util::output(Command::new("git").args([
        "describe",
        "--always",
        "--dirty=, with changes not committed",
    ]))
    .map_or_else(|e| format!("unknown state: {e:#}"), |s| s.trim().to_owned())
}

/// The lines of a journal or a red run's log in which libinput says that the
/// kernel dropped input – a red scenario may have failed of it before it came
/// to ask. Not the pointer's moves while the fast mouse runs
/// (`desktop::wait::fast_drag`): the next move says where it is.
fn lost_input<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut fast = false;
    lines
        .filter(|line| {
            if line.contains("BEIZE-FAST-MOUSE ") {
                fast = line.contains("BEIZE-FAST-MOUSE begins");
            }
            line.contains(": SYN_DROPPED event") && !(fast && line.contains(" Tablet: "))
        })
        .collect()
}

/// The begin and the end of a long reason: some carry the whole journal.
pub fn short(why: &str) -> String {
    const BEGIN: usize = 240;
    const END: usize = 120;
    let chars: Vec<char> = why.replace('\n', " ").chars().collect();
    if chars.len() <= BEGIN + END {
        return chars.into_iter().collect();
    }
    let begin: String = chars[..BEGIN].iter().collect();
    let end: String = chars[chars.len() - END..].iter().collect();
    format!("{begin} […] {end}")
}

/// Installs the image, boots it twice and checks everything a first and a
/// later start must do.
fn install(paths: &Paths, timed: bool) -> Result<Installed> {
    let machine = Machine::install(paths, INSTALLED)?;

    let first = boot_healthy(&machine, 1, &Answers::none())?;
    check_partitions(&machine.disk)?;
    check_blessed(&machine.disk, layout::OS_VERSION)?;
    check_root_binding(&machine.disk, &paths.work)?;
    let recovery_key = find_recovery_key(&first.console)
        .context("first boot did not show a recovery key for the root partition")?;
    // On real hardware the login prompt clears the screen: the boot must wait
    // until the owner confirms the key is saved.
    ensure!(
        first
            .console
            .iter()
            .any(|line| line.contains(RECOVERY_KEY_SAVED_PROMPT)),
        "first boot did not wait for the recovery key to be confirmed as saved"
    );
    say!("  ok: first boot showed a recovery key and waited until it was saved");
    ensure!(
        crate::vm::checks::root_recovery_keys(&machine.disk, &paths.work)? == (1, false),
        "after a first boot the root partition should have one confirmed recovery key"
    );
    let created = format!("Account \"{SMOKE_USER}\" created");
    ensure!(
        first.console.iter().any(|line| line.contains(&created)),
        "first boot did not create the owner's account"
    );
    say!("  ok: first boot created the owner's account \"{SMOKE_USER}\"");
    // The answers press Ctrl+C at the first password: the setup must start
    // over, not end – it did, as the account exists.
    ensure!(
        first
            .console
            .iter()
            .any(|line| line.contains(SETUP_STARTS_OVER)),
        "the setup did not start over after Ctrl+C"
    );
    say!("  ok: Ctrl+C in the account setup started it over");
    // The setup mutes the console: no boot messages in the middle of its
    // questions (found on the owner's PC, where they garbled the prompts).
    let setup: Vec<&String> = first
        .console
        .iter()
        .skip_while(|line| !line.contains("Welcome to Beize. Create your account"))
        .take_while(|line| !line.contains(&created))
        .collect();
    let noise: Vec<&&String> = setup
        .iter()
        .filter(|line| {
            line.contains("[  OK  ]")
                || (line.contains("Starting ") && !line.contains(SETUP_STARTS_OVER))
                || line.contains("Finished ")
        })
        .collect();
    ensure!(
        !setup.is_empty() && noise.is_empty(),
        "boot messages appeared in the middle of the account setup:\n  {}",
        noise
            .iter()
            .map(|l| l.as_str())
            .collect::<Vec<_>>()
            .join("\n  ")
    );
    say!("  ok: the account setup had the console to itself");

    let second = boot_healthy(&machine, 2, &Answers::none())?;
    // The first boot creates partitions and asks questions: the second is
    // the one every later boot is like.
    show_slowest_units(&second)?;
    // Scenarios asked for by name may run beside others (a counter-check
    // boots two VMs at once): their start would measure the host.
    if timed && let Err(over) = check_boot_budget(&second.report) {
        // Slow once may be the host: a start that is slow is so again.
        say!("  {over:#}; measured once more");
        let again = machine.copy_as(paths, "smoke-budget")?;
        let third = boot_healthy(&again, 3, &Answers::none())?;
        show_slowest_units(&third)?;
        check_boot_budget(&third.report)?;
        again.remove()?;
    }
    check_units(&second.console, &paths.variant.running_units()?)?;
    ensure!(
        second.report.machine_id == first.report.machine_id,
        "machine ID changed between boots ({} -> {}): the root partition did not persist",
        first.report.machine_id,
        second.report.machine_id
    );
    say!(
        "  ok: same installation after reboot (machine ID {})",
        second.report.machine_id
    );
    ensure!(
        find_recovery_key(&second.console).is_none(),
        "the recovery key was shown again on the second boot"
    );
    say!("  ok: the recovery key was shown only once");
    ensure!(
        !second
            .console
            .iter()
            .any(|line| line.contains(SETUP_ANSWERS[0].0)),
        "the second boot asked for the owner's account again"
    );
    say!("  ok: the owner's account was set up only once");
    Ok(Installed {
        machine,
        recovery_key,
    })
}

/// Keeps the whole console of a failed scenario, with its journals, in
/// `logs/failed/` next to the boot logs: the next `bz smoke` empties
/// those, and a rare failure is worth all of it (16.12.: a tail of 40
/// lines hid the cause). On top, why it failed and what was tested: without
/// them 50 kept logs could not be told apart, a check proven red on purpose
/// from a real failure.
/// Beside it what the guest's journal and QEMU said. Returns where it is.
fn keep_failed(log: &std::path::Path, error: &str) -> Option<PathBuf> {
    let logs = log.parent().and_then(std::path::Path::parent)?;
    let kept = logs.join("failed");
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let name = log
        .file_name()
        .map_or_else(Default::default, |n| n.to_string_lossy().into_owned());
    let to = kept.join(format!("{since}-{name}"));
    let state = tested();
    let whole = std::fs::read(log).map(|console| {
        let mut whole = format!("FAILED: {error}\ntested: {state}\n\n").into_bytes();
        whole.extend(console);
        whole
    });
    match std::fs::create_dir_all(&kept)
        .and(whole)
        .and_then(|whole| std::fs::write(&to, whole))
    {
        Ok(()) => say!("  kept: {}", to.display()),
        Err(e) => {
            say!("  keeping {}: {e}", log.display());
            return None;
        }
    }
    for extension in ["journal.json", "journal.txt", "qemu.log"] {
        let beside = log.with_extension(extension);
        if std::fs::metadata(&beside).is_ok_and(|m| m.len() > 0)
            && let Err(e) = std::fs::copy(&beside, to.with_extension(extension))
        {
            say!("  keeping {}: {e}", beside.display());
        }
    }
    Some(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What libinput says, and not the command that asks for it, which the
    /// log has, too.
    #[test]
    fn what_is_built_beside_the_machines_leaves_them_the_cpus() {
        let policy = || {
            let this = std::fs::read_link("/proc/thread-self").unwrap();
            let mut chrt = Command::new("chrt");
            chrt.arg("--pid").arg(this.file_name().unwrap());
            // The program's own, inherited from the thread.
            let program = util::output(Command::new("sh").args(["-c", "chrt --pid $$"])).unwrap();
            (util::output(&mut chrt).unwrap(), program)
        };
        let (thread, program) = behind_the_machines(policy).unwrap();
        assert!(thread.contains("SCHED_IDLE"), "{thread}");
        assert!(program.contains("SCHED_IDLE"), "{program}");
        // This thread stays as it was: the machines start from it.
        assert!(!policy().0.contains("SCHED_IDLE"));
    }

    #[test]
    fn a_log_says_that_input_was_lost() {
        let keys =
            "libinput info: event1  - AT Translated Set 2 keyboard: SYN_DROPPED event - some";
        let moves = "libinput info: event2  - QEMU Virtio Tablet: SYN_DROPPED event - some";
        let (begins, ends) = ("BEIZE-FAST-MOUSE begins 1", "BEIZE-FAST-MOUSE ends 2");
        let lost = |lines: &[&'static str]| lost_input(lines.iter().copied());
        assert_eq!(lost(&[keys]), [keys]);
        assert_eq!(lost(&[moves]), [moves]);
        assert!(lost(&["-o cat | grep -F SYN_DROPPED || true"]).is_empty());
        // The fast mouse excuses its own moves, no key and nothing after it.
        assert!(lost(&[begins, moves, ends]).is_empty());
        assert_eq!(lost(&[begins, keys, ends, moves]), [keys, moves]);
    }

    /// What `usual.rs` judges, and it sees nothing else of a run.
    #[test]
    fn a_runs_times_are_kept_with_what_it_computed() {
        let done = |scenario, took, cpu| Done {
            scenario,
            took: Duration::from_secs(took),
            cpu: Duration::from_secs(cpu),
            failed: None,
            said: Vec::new(),
        };
        let times = kept_times(
            &[done(Wifi, 70, 21), done(DesktopLock, 139, 88)],
            Duration::from_secs(330),
        );
        assert_eq!(times, "wifi 70 21\ndesktop-lock 139 88\nbeside 0 330\n");
        let slow = slower(&times.replace(" 21\n", " 210\n"));
        assert!(slow.iter().any(|s| s.scenario.as_deref() == Some("wifi")));
    }

    #[test]
    fn the_longest_scenario_starts_first() {
        let mut order = [Sound, EmergencyGate, DesktopLock, Wifi];
        longest_first(&mut order, "");
        assert_eq!(order, [Sound, EmergencyGate, DesktopLock, Wifi], "no times");
        longest_first(&mut order, "sound 53\nemergency-gate 9\ndesktop-lock 139\n");
        assert_eq!(order, [Wifi, DesktopLock, Sound, EmergencyGate]);
    }

    /// As on the owner's PC: six machines at once, one of them large, and the
    /// second large one as soon as the first is done.
    #[test]
    fn two_large_machines_do_not_take_the_room_of_three() {
        let wsl = Room::of(24, Some(16_214_988), true);
        let mut waiting: VecDeque<Scenario> = [
            Animations,
            Desktop,
            DesktopLock,
            Notifications,
            Wifi,
            Sound,
            Files,
            Camera,
        ]
        .into();
        let mut running = Vec::new();
        while let Some(at) = pick(&waiting, &running, wsl) {
            running.extend(waiting.remove(at));
        }
        assert_eq!(
            running,
            [Animations, DesktopLock, Notifications, Wifi, Sound, Files]
        );
        running.remove(0);
        assert_eq!(pick(&waiting, &running, wsl), Some(0), "Desktop is next");
        // With nothing small left, it waits for no one.
        let waiting: VecDeque<Scenario> = [Desktop].into();
        assert_eq!(pick(&waiting, &[Animations, Wifi], wsl), Some(0));
        // A small host runs whatever comes first, alone.
        let runner = Room::of(4, Some(16 * 1024 * 1024), true);
        assert_eq!(pick(&waiting, &[], runner), Some(0));
        assert_eq!(pick(&waiting, &[Wifi], runner), None);
    }

    /// A scenario in no share would never run in the CI's full test.
    #[test]
    fn the_shares_hold_every_scenario_once() {
        let mut all: Vec<String> = AFTER_INSTALL.into_iter().map(name).collect();
        all.sort();
        for of in 1..=AFTER_INSTALL.len() {
            let mut dealt: Vec<String> = (1..=of)
                .flat_map(|number| {
                    let share = format!("{number}/{of}").parse::<Share>().unwrap();
                    let scenarios = share.scenarios();
                    assert!(!scenarios.is_empty(), "{share:?}: empty means all");
                    scenarios
                })
                .collect();
            dealt.sort();
            assert_eq!(dealt, all, "of {of}");
        }
    }

    #[test]
    fn what_is_no_share() {
        // More shares than scenarios: some would run nothing.
        let too_many = format!("1/{}", AFTER_INSTALL.len() + 1);
        for text in ["", "2", "0/4", "5/4", "1/0", "a/4", &too_many] {
            assert!(text.parse::<Share>().is_err(), "{text:?}");
        }
    }
}

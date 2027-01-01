//! A virtual machine like the owner's PC: Secure Boot firmware with its own
//! variable store, a software TPM, a virtio disk and a network card.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use super::console::{Answers, TAMPER_TIMEOUT, watch_boot};
use super::debug::POWER_OFF_TIMEOUT;
use crate::layout::{self, MIB};
use crate::paths::Paths;
use crate::say;
use crate::tree;
use crate::{secureboot, util};

/// OVMF build that enforces Secure Boot (requires SMM).
const OVMF_CODE: &str = "/usr/share/OVMF/OVMF_CODE_4M.secboot.fd";

/// Size of the virtual disk the image is installed on for tests: the shipped
/// image is minimal, first boot grows into the remaining space. Sparse: only
/// what is written takes space on the host.
const TEST_DISK_SIZE: u64 = 16384 * MIB;
const _: () = assert!(TEST_DISK_SIZE >= layout::MIN_DISK_SIZE);

/// QEMU user networking ("slirp"): its DHCP server hands out this gateway and
/// this DNS server – the guest must learn both from the network (ADR 0011).
pub(super) const SLIRP_GATEWAY: &str = "10.0.2.2";

pub(super) const SLIRP_DNS: &str = "10.0.2.3";

/// A virtual machine: a disk, its own firmware variable store and its own
/// TPM (the state directory of an swtpm instance).
#[derive(Clone)]
pub(super) struct Machine {
    pub(super) disk: PathBuf,
    pub(super) vars: PathBuf,
    pub(super) tpm: PathBuf,
    /// Extra SMBIOS type 11 OEM strings, as a manipulated firmware could set.
    pub(super) smbios: Vec<String>,
    /// Where Beize looks for updates by itself (ADR 0020): never at its own
    /// place, a test asks nobody outside.
    pub(super) update_source: String,
    /// The hardware clock's time at power-on (QEMU `-rtc base=`); `None`:
    /// the host's time, like a working clock.
    pub(super) rtc: Option<&'static str>,
    /// Where the console of each boot is logged.
    pub(super) logs: PathBuf,
    /// Where pictures of its screen go: its own, for machines run side by
    /// side. In one directory they wrote the same files, and a check could
    /// read half a picture, or another machine's (19.12.).
    pub(super) screens: PathBuf,
    /// An unsigned kernel module the boot report tries to load (ADR 0015),
    /// passed in through QEMU's fw_cfg.
    pub(super) unsigned_module: PathBuf,
    /// A USB stick plugged in (a raw disk image), as the owner brings an
    /// update to a computer without another one to serve it (ADR 0020).
    pub(super) usb_stick: Option<PathBuf>,
    /// A USB disk that can stop answering (`console::stick_disk`), and the
    /// chipset's watchdog able to restart the machine, as on a PC (QEMU
    /// straps it off): for a restart that hangs.
    pub(super) stuck_disk: Option<PathBuf>,
    /// Beize's test programs (`test_medium`), read-only: in the guest
    /// `/dev/disk/by-id/virtio-beize-test`. Never part of the image.
    pub(super) test_medium: Option<PathBuf>,
    /// A virtio tablet beside the PS/2 mouse: an absolute pointer, so tests
    /// put it on a pixel (`console::drag`); libinput accelerates the mouse.
    pub(super) tablet: bool,
    /// A sound card: QEMU's Intel HDA with a duplex codec (ADR 0035), the
    /// driver of the owner's PC; its sound goes nowhere (`-audiodev none`),
    /// at the pace of a real card.
    pub(super) sound: bool,
    /// The screen's size, width and height, as its EDID names it; `None`:
    /// QEMU's 1280x800, which the smoke test's references have.
    pub(super) screen: Option<(u32, u32)>,
    /// The factor the desktop draws at (ADR 0034), as the test sets it in
    /// `BEIZE_SCALE`: checks of the screen measure in points times this.
    pub(super) scale: f64,
    /// It draws a desktop whose frames are measured, with many windows: more
    /// CPUs and memory (`DRAWING_CPUS`, `DRAWING_MEMORY_MIB`).
    pub(super) drawing: bool,
}

/// No server is there: as a computer without a network.
const NO_UPDATES: &str = "http://127.0.0.1:1/";

/// A test VM's memory: a boot to the end of the boot report uses ~310 MiB
/// (measured 25.10., MemTotal less MemAvailable), so 1 GiB leaves it room.
/// Each VM holds all of it from the start (`prealloc`); with 2 GiB each,
/// five side by side held 10 of WSL's 16 GiB.
const MEMORY_MIB: u32 = 1024;

/// With many windows: ~560 MiB in use under the load test (12 windows on
/// lavapipe; the user's slice peaked at 486 MiB), measured 25.10.
const DRAWING_MEMORY_MIB: u32 = 1536;

impl Machine {
    pub(super) fn named(paths: &Paths, name: &str) -> Self {
        Self {
            disk: paths.variant_work.join(format!("{name}.img")),
            vars: paths.variant_work.join(format!("{name}-vars.fd")),
            tpm: paths.variant_work.join(format!("{name}-tpm")),
            smbios: Vec::new(),
            update_source: NO_UPDATES.to_owned(),
            rtc: None,
            logs: boot_logs(paths),
            screens: boot_logs(paths).join(name),
            unsigned_module: paths.out.join("unsigned-module.ko"),
            usb_stick: None,
            stuck_disk: None,
            test_medium: None,
            tablet: false,
            sound: false,
            screen: None,
            scale: 1.0,
            drawing: false,
        }
    }

    /// QEMU's control socket (QMP) while the machine runs: the tests type on
    /// its keyboard through it.
    pub(super) fn qmp(&self) -> PathBuf {
        self.vars.with_extension("qmp")
    }

    fn cpus(&self) -> usize {
        if self.drawing { DRAWING_CPUS } else { CPUS }
    }

    fn memory_mib(&self) -> u32 {
        if self.drawing {
            DRAWING_MEMORY_MIB
        } else {
            MEMORY_MIB
        }
    }

    /// The machine's name, as in its file names.
    pub(super) fn name(&self) -> String {
        self.disk
            .file_stem()
            .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
    }

    /// Installs the current image onto a fresh test disk (`name.img`); see
    /// [`Self::install_from`].
    pub(super) fn install(paths: &Paths, name: &str) -> Result<Self> {
        Self::install_from(paths, name, &paths.image.join("disk.img"))
    }

    /// Installs `image` onto a fresh test disk, with a factory-new TPM and
    /// firmware in setup mode, and powers it on once: systemd-boot enrolls
    /// the image's keys and reboots – the same first start as on real
    /// hardware after clearing its Secure Boot keys (ADR 0010).
    pub(super) fn install_from(paths: &Paths, name: &str, image: &Path) -> Result<Self> {
        let machine = Self::named(paths, name);
        ensure!(
            image.exists(),
            "{} is missing; run `bz build`",
            image.display()
        );
        copy_sparse(image, &machine.disk)?;
        // The image is a few GiB, of which ~100 MiB are written. A dense copy
        // filled the CI runner's disk until the runner died without a log.
        let allocated = |path: &Path| -> Result<u64> { Ok(fs::metadata(path)?.blocks() * 512) };
        ensure!(
            allocated(&machine.disk)? <= allocated(image)? + MIB,
            "the copy of {} is not sparse",
            image.display()
        );
        fs::OpenOptions::new()
            .write(true)
            .open(&machine.disk)?
            .set_len(TEST_DISK_SIZE)?;
        // Like any install onto a larger disk: the backup GPT must move to the
        // real end of the disk, or firmware rejects the partition table.
        util::output(
            Command::new("sfdisk")
                .args(["--relocate", "gpt-bak-std"])
                .arg(&machine.disk),
        )?;
        fs::copy(secureboot::OVMF_VARS, &machine.vars)
            .with_context(|| format!("copying {}; install ovmf", secureboot::OVMF_VARS))?;
        new_tpm(&machine.tpm)?;
        enroll_keys(&machine)?;
        Ok(machine)
    }

    /// A copy of this machine's state – disk, firmware variables and TPM –
    /// as machine `name`, to change and boot without touching this one.
    pub(super) fn copy_as(&self, paths: &Paths, name: &str) -> Result<Self> {
        let copy = Self::named(paths, name);
        tree::remove(&copy.tpm)?;
        for (from, to) in [
            (&self.disk, &copy.disk),
            (&self.vars, &copy.vars),
            (&self.tpm, &copy.tpm),
        ] {
            copy_sparse(from, to)?;
        }
        Ok(copy)
    }

    /// Removes the machine's files, the control socket QEMU leaves behind
    /// included.
    pub(super) fn remove(self) -> Result<()> {
        fs::remove_file(&self.disk)?;
        fs::remove_file(&self.vars)?;
        fs::remove_dir_all(&self.tpm)?;
        tree::remove(&self.qmp())
    }
}

/// Copies `from` (a file or directory) to `to`, keeping disks sparse (mostly
/// unwritten). `fs::copy` writes the holes out: on ext4 it copies through the
/// page cache.
fn copy_sparse(from: &Path, to: &Path) -> Result<()> {
    util::run(
        Command::new("cp")
            .args(["--archive", "--sparse=always", "--reflink=auto"])
            .arg(from)
            .arg(to),
    )
}

/// A warning when the host's kernel does not preempt its own work for the
/// VMs: without preemption (`preempt=none`, or no `preempt=` on its command
/// line and `CONFIG_PREEMPT_NONE`) a kernel worker keeps its CPU for as long
/// as it runs. Under WSL that is the free page reporting to Hyper-V
/// (`page_reporting_process`, every 2 s), with much to report when VMs give
/// their memory back: measured 25.10. it held a CPU for up to 141 ms –
/// beside it, a guest stood still, and the desktop's timing checks failed
/// in 4 of 12 runs; with `preempt=full` the longest was 32 ms. Without the
/// kernel's configuration nothing is said.
pub(super) fn preemption_warning() -> Option<String> {
    let cmdline = fs::read_to_string("/proc/cmdline").ok()?;
    let config = || {
        let config = Command::new("gzip")
            .args(["--decompress", "--stdout", "/proc/config.gz"])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&config.stdout).into_owned())
    };
    without_preemption(&cmdline, config)?.then(|| {
        "warning: this machine's kernel runs without preemption: a kernel worker can stop \
         a VM for 100 ms and more, and the desktop's timing checks fail at times. Under \
         WSL: `kernelCommandLine = preempt=full` in `[wsl2]` of %UserProfile%\\.wslconfig, \
         then `wsl --shutdown` (docs/werkbank.md)"
            .to_string()
    })
}

/// Whether a kernel started with `cmdline` runs without preemption: its
/// `preempt=`, or else the default of its configuration (read only then).
fn without_preemption(cmdline: &str, config: impl FnOnce() -> Option<String>) -> Option<bool> {
    match cmdline
        .split_whitespace()
        .find_map(|arg| arg.strip_prefix("preempt="))
    {
        Some(mode) => Some(mode == "none"),
        None => Some(
            config()?
                .lines()
                .any(|line| line == "CONFIG_PREEMPT_NONE=y"),
        ),
    }
}

/// What a VM takes on the host beside its guest's memory. Measured 25.10.
/// over a whole smoke test: the largest QEMU held 1.6 GB (the desktop's,
/// 1.5 GiB guest), the others 1.1 GB.
const VM_OVERHEAD_MIB: u64 = 160;

/// What stays for the host: bz beside the VMs (the releases and images the
/// scenarios build) and the disks' page cache. With eleven VMs at once 3 GiB
/// were still available at the least (19.12.).
const HOST_RESERVE_MIB: u64 = 1728;

/// The virtual CPUs of a test VM. Two: a start waits for most of its time, and
/// with more virtual CPUs than the host has real ones they hold each other
/// up – eight starts side by side took 27 s with four each, 14 s with two
/// (19.12., 24 CPUs).
const CPUS: usize = 2;

/// Where lavapipe's frames are counted against the screen's pace.
const DRAWING_CPUS: usize = 4;

/// What the VMs side by side may take of the host.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Room {
    cpus: usize,
    memory_mib: u64,
}

impl Room {
    /// All there is, on any machine: a quarter more virtual CPUs than real
    /// ones, less four for bz itself; the memory less `HOST_RESERVE_MIB`.
    /// A VM waits more than it computes: measured 19.12. on 24 CPUs, seven
    /// VMs kept a third of them busy, and each scenario took a twentieth
    /// longer than with five. On the CI's runner (4 CPUs) this leaves one at
    /// a time, as measured there 2026-10-17: two side by side took as long
    /// as one after the other, and one ran into its timeout.
    pub(super) fn of_host() -> Self {
        let cpus = thread::available_parallelism().map_or(1, |n| n.get());
        let memory_kib = fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|info| util::meminfo_kib(&info, "MemTotal"));
        Self::of(cpus, memory_kib, nested())
    }

    pub(super) fn of(cpus: usize, memory_kib: Option<u64>, nested: bool) -> Self {
        let memory_mib = memory_kib.map_or(u64::MAX, |kib| {
            (kib / 1024).saturating_sub(HOST_RESERVE_MIB)
        });
        Self {
            cpus: (cpus * 5 / 4).saturating_sub(4),
            memory_mib: if nested {
                memory_mib.min(NESTED_MEMORY_MIB)
            } else {
                memory_mib
            },
        }
    }

    /// What a VM takes (`Machine::drawing`).
    pub(super) fn of_vm(drawing: bool) -> Self {
        let (cpus, memory_mib) = if drawing {
            (DRAWING_CPUS, DRAWING_MEMORY_MIB)
        } else {
            (CPUS, MEMORY_MIB)
        };
        Self {
            cpus,
            memory_mib: u64::from(memory_mib) + VM_OVERHEAD_MIB,
        }
    }

    /// What is left without `vm`; None if it does not fit.
    pub(super) fn without(self, vm: Self) -> Option<Self> {
        Some(Self {
            cpus: self.cpus.checked_sub(vm.cpus)?,
            memory_mib: self.memory_mib.checked_sub(vm.memory_mib)?,
        })
    }
}

/// The host's CPUs a machine runs on, while it runs, where the host is a
/// virtual machine itself.
///
/// There the hypervisor below keeps a table of its own for the memory of the
/// machines in the machine, and KVM empties all of it each time a virtual CPU
/// changes the CPU (`vmx_vcpu_load_vmcs`: `KVM_REQ_TLB_FLUSH`, INVEPT of all
/// contexts), also what the other machines have in it. Under WSL that was 600
/// times a second and 1.7 million entries to look at again, two CPUs for a
/// machine's two virtual ones still 400 times; with one for each, once (27.12.).
pub(super) struct Seat(Vec<usize>);

/// How many machines run on each CPU.
static SEATS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

impl Seat {
    /// The CPUs the fewest machines run on; None if the host is no virtual
    /// machine: its scheduler knows better.
    pub(super) fn take(machine: &Machine) -> Option<Self> {
        nested().then(|| {
            let cpus = thread::available_parallelism().map_or(1, |n| n.get());
            let mut taken = SEATS.lock().unwrap_or_else(PoisonError::into_inner);
            taken.resize(cpus, 0);
            Self(Self::fewest(&mut taken, machine.cpus()))
        })
    }

    fn fewest(taken: &mut [usize], count: usize) -> Vec<usize> {
        let mut free: Vec<usize> = (0..taken.len()).collect();
        free.sort_by_key(|&cpu| taken[cpu]);
        free.truncate(count);
        for &cpu in &free {
            taken[cpu] += 1;
        }
        free
    }

    /// Puts each virtual CPU of the QEMU `pid` on its CPU as soon as it is
    /// there: until then it holds the guest's memory ready.
    pub(super) fn seat(&self, pid: u32) {
        let cpus = self.0.clone();
        thread::spawn(move || {
            let mut left: Vec<(String, usize)> = cpus
                .into_iter()
                .enumerate()
                .map(|(n, cpu)| (format!("CPU {n}/KVM"), cpu))
                .collect();
            while let Ok(threads) = fs::read_dir(format!("/proc/{pid}/task")) {
                for thread in threads.flatten() {
                    let name = fs::read_to_string(thread.path().join("comm")).unwrap_or_default();
                    let Some(at) = left.iter().position(|(n, _)| n == name.trim_end()) else {
                        continue;
                    };
                    let (_, cpu) = left.swap_remove(at);
                    let _ = Command::new("taskset")
                        .args(["--cpu-list", "--pid", &cpu.to_string()])
                        .arg(thread.file_name())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                if left.is_empty() {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
        });
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut taken = SEATS.lock().unwrap_or_else(PoisonError::into_inner);
        for &cpu in &self.0 {
            taken[cpu] -= 1;
        }
    }
}

/// Whether this computer is a virtual machine, as WSL and the CI's runners.
fn nested() -> bool {
    fs::read_to_string("/proc/cpuinfo").is_ok_and(|info| {
        info.lines()
            .find(|l| l.starts_with("flags"))
            .is_some_and(|flags| flags.split_whitespace().any(|f| f == "hypervisor"))
    })
}

/// What the VMs side by side may hold where the host is a virtual machine
/// itself (`Seat`). The hypervisor below has one table for the memory of all of
/// them, under WSL 40960 pages. With eleven machines (14 GiB) it was full, and
/// for up to nine seconds at a time Hyper-V only moved its entries about, five
/// million a second: every machine at full load and all but standing, a frame
/// took up to 9.4 s, and whichever scenario waited then was red. That is what
/// "all VMs stood still" was, 25. to 27.12. The longest frame with a CPU of its
/// own for each virtual one: 14 GiB 3.1 s, 10.5 GB 1.7 s, 8 GB 1.0 to 2.2 s, for which a
/// smoke test takes 350 s instead of 250.
const NESTED_MEMORY_MIB: u64 = 8000;

/// Certificates the firmware must hold after enrollment (profile "with
/// Windows"): Beize's own, Microsoft's KEK (Windows' Secure Boot updates)
/// and db (Windows boot manager, option ROMs).
const ENROLLED: [(&str, &str); 6] = [
    ("PK", "Beize"),
    ("KEK", "Beize"),
    ("KEK", "Microsoft Corporation KEK 2K CA 2023"),
    ("db", "Beize"),
    ("db", "Windows UEFI CA 2023"),
    ("db", "Microsoft Option ROM UEFI CA 2023"),
];

/// Powers a machine in setup mode on once and requires systemd-boot to
/// enroll the keys from the ESP and reboot, leaving PK, KEK, db and dbx set.
fn enroll_keys(machine: &Machine) -> Result<()> {
    say!("  first power-on: enrolling the Secure Boot keys");
    // Wait for the end of the enrollment, not its start: writing the
    // variables takes seconds on a slow CI runner, and only the reboot
    // after it gets the short grace period of `watch_boot`.
    let run = watch_boot(
        machine,
        TAMPER_TIMEOUT,
        POWER_OFF_TIMEOUT,
        &Answers::none(),
        |line| {
            line.contains("Secure Boot keys successfully enrolled")
                .then_some(())
        },
    )?;
    ensure!(
        run.answer.is_some(),
        "systemd-boot did not enroll the Secure Boot keys"
    );
    ensure!(
        run.powered_off,
        "the machine did not reboot after enrolling the Secure Boot keys"
    );
    let firmware = util::output(
        Command::new("virt-fw-vars")
            .arg("--input")
            .arg(&machine.vars)
            .args(["--print", "--verbose"]),
    )?;
    let enrolled = enrolled_certificates(&firmware);
    for (var, name) in ENROLLED {
        ensure!(
            enrolled
                .iter()
                .any(|(v, subject)| v == var && subject.contains(name)),
            "after enrollment {var} holds no certificate \"{name}\"; it holds: {enrolled:?}"
        );
    }
    ensure!(
        firmware.lines().any(|line| line.starts_with("name=dbx")),
        "after enrollment the firmware has no revocation list (dbx)"
    );
    Ok(())
}

/// (variable, certificate subject) pairs from `virt-fw-vars --print --verbose`.
fn enrolled_certificates(firmware: &str) -> Vec<(String, String)> {
    let mut variable = String::new();
    let mut found = Vec::new();
    for line in firmware.lines() {
        if let Some(rest) = line.strip_prefix("name=") {
            variable = rest.split_whitespace().next().unwrap_or("").to_owned();
        } else if let Some(subject) = line.trim().strip_prefix("subject ") {
            found.push((variable.clone(), subject.to_owned()));
        }
    }
    found
}

/// Where packages install programs that only test Beize (`[files] build`).
const TEST_PROGRAMS: &str = "usr/lib/beize/test";

/// An EROFS image of the test programs the packages installed into the
/// sysroot, or None if there are none. It goes into the VM beside the disk
/// (`Machine::test_medium`), so the image itself carries no test code. Made
/// once a run: the scenarios beside each other share it, and one that made
/// it anew took it from a VM about to open it.
pub(super) fn test_medium(paths: &Paths) -> Result<Option<PathBuf>> {
    let programs = paths.sysroot.join(TEST_PROGRAMS);
    if !programs.is_dir() {
        return Ok(None);
    }
    static MADE: Mutex<bool> = Mutex::new(false);
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    let medium = paths.variant_work.join("test-medium.erofs");
    if *made {
        return Ok(Some(medium));
    }
    let _ = fs::remove_file(&medium);
    util::run(
        Command::new("mkfs.erofs")
            .arg("--all-root")
            .arg(format!("-T{}", crate::packages::BUILD_EPOCH))
            .arg("-Lbeize-test")
            .arg(&medium)
            .arg(&programs),
    )?;
    *made = true;
    Ok(Some(medium))
}

/// Creates an empty TPM state directory; swtpm initialises a factory-new TPM in it.
pub(super) fn new_tpm(dir: &Path) -> Result<()> {
    tree::recreate(dir)?;
    Ok(())
}

/// A running software TPM, stopped when dropped. It also ends by itself as
/// soon as QEMU closes the control connection.
pub(super) struct Swtpm {
    child: Child,
    socket: PathBuf,
}

impl Swtpm {
    pub(super) fn start(state: &Path) -> Result<Self> {
        let socket = state.join("swtpm.sock");
        let _ = fs::remove_file(&socket);
        let child = Command::new("swtpm")
            .args(["socket", "--tpm2", "--tpmstate"])
            .arg(format!("dir={}", state.display()))
            .arg("--ctrl")
            .arg(format!("type=unixio,path={},terminate", socket.display()))
            .arg("--log")
            .arg(format!("file={}", state.join("swtpm.log").display()))
            .stdin(Stdio::null())
            .spawn()
            .context("starting swtpm; install the `swtpm` package")?;
        let mut tpm = Self { child, socket };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !tpm.socket.exists() {
            if let Some(status) = tpm.child.try_wait()? {
                bail!(
                    "swtpm exited with {status}; see {}/swtpm.log",
                    state.display()
                );
            }
            ensure!(
                Instant::now() < deadline,
                "swtpm did not open {}",
                tpm.socket.display()
            );
            thread::sleep(Duration::from_millis(20));
        }
        Ok(tpm)
    }

    /// QEMU arguments attaching this TPM as a CRB device (like Intel PTT).
    pub(super) fn qemu_args(&self) -> Vec<String> {
        vec![
            "-chardev".into(),
            format!("socket,id=chrtpm,path={}", self.socket.display()),
            "-tpmdev".into(),
            "emulator,id=tpm0,chardev=chrtpm".into(),
            "-device".into(),
            "tpm-crb,tpmdev=tpm0".into(),
        ]
    }
}

impl Drop for Swtpm {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Where boot consoles are logged, one file per boot.
fn boot_logs(paths: &Paths) -> PathBuf {
    paths.work.join("logs/boot")
}

/// Empties the boot logs: they always belong to the latest `bz smoke`,
/// `bz debug` or `bz run`, numbered in the order of its boots.
pub(super) fn clear_boot_logs(paths: &Paths) -> Result<()> {
    let logs = boot_logs(paths);
    tree::remove(&logs)?;
    Ok(())
}

/// Removes the machines failed or interrupted scenarios left in `work`
/// (some 450 MB each), not the installation `--only` starts from.
pub(super) fn clear_machines(work: &Path) -> Result<()> {
    let Ok(entries) = fs::read_dir(work) else {
        return Ok(());
    };
    for entry in entries {
        let file = entry?.file_name();
        let Some(name) = file.to_str().and_then(|f| f.strip_suffix(".img")) else {
            continue;
        };
        if name.starts_with("smoke-") {
            for part in [".img", "-vars.fd", "-vars.qmp", "-vars.seccomp", "-tpm"] {
                tree::remove(&work.join(format!("{name}{part}")))?;
            }
        }
    }
    Ok(())
}

/// Applies `virt-fw-vars` options to a machine's firmware variables in place.
pub(super) fn edit_firmware(machine: &Machine, options: &[&str]) -> Result<()> {
    let edited = machine.vars.with_extension("edited");
    util::output(
        Command::new("virt-fw-vars")
            .arg("--input")
            .arg(&machine.vars)
            .arg("--output")
            .arg(&edited)
            .args(options),
    )?;
    fs::rename(&edited, &machine.vars)?;
    Ok(())
}

/// Makes systemd-boot start `entry` once on the next boot (its
/// LoaderEntryOneShot variable), as `bootctl set-oneshot` would.
pub(super) fn boot_once(machine: &Machine, entry: &str) -> Result<()> {
    // UTF-16LE with the terminating NUL; non-volatile, boot and runtime access.
    let data: Vec<u8> = entry
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let data = crate::util::hex(&data);
    let json = machine.vars.with_extension("oneshot.json");
    fs::write(
        &json,
        format!(
            r#"{{"version": 2, "variables": [{{"name": "LoaderEntryOneShot", "guid": "4a67b082-0a4c-41cf-b6c7-440b29bb8c4f", "attr": 7, "data": "{data}"}}]}}"#
        ),
    )?;
    let edited = edit_firmware(machine, &["--set-json", &json.to_string_lossy()]);
    fs::remove_file(&json)?;
    edited
}

pub(super) fn qemu(machine: &Machine, tpm: &Swtpm) -> Result<Command> {
    if !Path::new(OVMF_CODE).exists() {
        bail!("{OVMF_CODE} is missing; install the `ovmf` package");
    }
    let mut cmd = without_io_uring(
        &machine.vars.with_extension("seccomp"),
        "qemu-system-x86_64",
    )?;
    // Secure Boot firmware keeps its variables in SMM-protected flash.
    if kvm_available() {
        // A guest under KVM takes the wall clock from the host (kvmclock),
        // not from the hardware clock. A machine with its own hardware clock
        // time goes without it, like a real PC.
        let cpu = if machine.rtc.is_some() {
            "host,-kvmclock"
        } else {
            "host"
        };
        cmd.args(["-machine", "q35,smm=on,accel=kvm", "-cpu", cpu]);
    } else {
        say!("  warning: /dev/kvm not accessible, falling back to slow emulation");
        cmd.args(["-machine", "q35,smm=on,accel=tcg", "-cpu", "max"]);
    }
    // Only the devices named here, as a PC has them: QEMU's own default CD
    // drive took the kernel 0.25 s each boot (ata3, #39).
    cmd.arg("-nodefaults")
        // Its threads have names: `Seat` looks for the virtual CPUs'.
        .args(["-name", "debug-threads=on"])
        .args(["-global", "driver=cfi.pflash01,property=secure,value=on"])
        .arg("-smp")
        .arg(machine.cpus().to_string())
        .args(["-m", &format!("{}M", machine.memory_mib()), "-no-reboot"])
        // virtio-gpu, the GPU VMs use today, in the standard VGA's place
        // (the other devices keep their PCI addresses): atomic KMS with a
        // cursor plane for the compositor, lavapipe draws into its dumb
        // buffers (ADR 0027 §6).
        .args(["-vga", "virtio"]);
    if let Some((width, height)) = machine.screen {
        cmd.args(["-global", &format!("virtio-vga.xres={width}")])
            .args(["-global", &format!("virtio-vga.yres={height}")]);
    }
    cmd
        // The RAM exists before the guest starts, as on a real PC. Beize's
        // kernel clears all memory at boot (INIT_ON_FREE, ADR 0015); without
        // this the host would only then provide each page, and the kernel
        // phase would measure the host's paging – on the nested CI runner
        // 0.6–4 s depending on what the job touched before.
        .args([
            "-object",
            &format!(
                "memory-backend-ram,id=ram,size={}M,prealloc=on",
                machine.memory_mib()
            ),
        ])
        .args(["-machine", "memory-backend=ram"])
        .arg("-drive")
        .arg(format!(
            "if=pflash,format=raw,unit=0,readonly=on,file={OVMF_CODE}"
        ))
        .arg("-drive")
        .arg(format!(
            "if=pflash,format=raw,unit=1,file={}",
            machine.vars.display()
        ))
        .arg("-drive")
        .arg(format!(
            "if=virtio,format=raw,file={}",
            machine.disk.display()
        ))
        .args(tpm.qemu_args())
        .arg("-qmp")
        .arg(format!(
            "unix:{},server=on,wait=off",
            machine.qmp().display()
        ))
        // One wired port behind QEMU's NAT with DHCP; virtio like the disk.
        .args(["-nic", "user,model=virtio-net-pci"]);
    // A drop-in as a credential (systemd-debug-generator).
    let source = format!(
        "[Service]\nEnvironment=BEIZE_UPDATE_SOURCE={}\n",
        machine.update_source
    );
    cmd.arg("-smbios").arg(format!(
        "type=11,value=io.systemd.credential.binary:systemd.unit-dropin.beize-update@.service={}",
        util::base64(source.as_bytes())
    ));
    for value in &machine.smbios {
        cmd.arg("-smbios").arg(format!("type=11,value={value}"));
    }
    if let Some(stick) = &machine.usb_stick {
        // On a slot of its own: the other devices keep their PCI addresses,
        // which the firmware's boot entries name (a PC has its USB
        // controller always).
        cmd.args(["-device", "qemu-xhci,id=xhci,addr=0x10"])
            .arg("-drive")
            .arg(format!(
                "if=none,id=stick,format=raw,file={}",
                stick.display()
            ))
            .args(["-device", "usb-storage,bus=xhci.0,drive=stick"]);
    }
    if let Some(disk) = &machine.stuck_disk {
        cmd.args(["-global", "ICH9-LPC.noreboot=false"])
            .args(["-device", "qemu-xhci,id=xhci,addr=0x10"])
            .arg("-drive")
            .arg(format!(
                "if=none,id=stuck,format=raw,file=blkdebug::{}",
                disk.display()
            ))
            .args(["-device", "usb-storage,bus=xhci.0,drive=stuck"]);
    }
    if let Some(medium) = &machine.test_medium {
        // On a slot of its own, like the stick.
        cmd.arg("-drive")
            .arg(format!(
                "if=none,id=test,format=raw,readonly=on,file={}",
                medium.display()
            ))
            .args([
                "-device",
                "virtio-blk-pci,drive=test,serial=beize-test,addr=0x11",
            ]);
    }
    if machine.sound {
        // On a slot of its own, like the tablet.
        // Beside it an AC'97 chip, for which Beize builds no driver: the
        // shell says so (ADR 0035 §6).
        cmd.args(["-audiodev", "none,id=sound"])
            .args(["-device", "intel-hda,id=hda,addr=0x14"])
            .args(["-device", "hda-duplex,bus=hda.0,audiodev=sound"])
            .args(["-device", "AC97,audiodev=sound,addr=0x15"]);
    }
    if machine.tablet {
        // On a slot of its own, like the test medium.
        cmd.args(["-device", "virtio-tablet-pci,id=tablet,addr=0x12"]);
    }
    if let Some(base) = machine.rtc {
        cmd.arg("-rtc").arg(format!("base={base}"));
    }
    if machine.unsigned_module.exists() {
        cmd.arg("-fw_cfg").arg(format!(
            "name=opt/org.beize/unsigned-module,file={}",
            machine.unsigned_module.display()
        ));
    }
    Ok(cmd)
}

/// `program`, for which the kernel has no `io_uring`; `filter` is where the
/// seccomp filter for it lies.
///
/// QEMU 10.2's main loop waits with it and at times misses that a command to
/// the TPM is due (<https://gitlab.com/qemu-project/qemu/-/work_items/4581>,
/// still in 11.1.1): the firmware then polls the TPM until something else
/// wakes QEMU. On an idle host 6 of 40 starts hung so, without `io_uring` 0
/// of 80 (27.12.). QEMU then waits with epoll.
fn without_io_uring(filter: &Path, program: &str) -> Result<Command> {
    const IO_URING_SETUP: u32 = 425;
    const ENOSYS: u32 = 38;
    // Classic BPF (linux/filter.h): code, jump if true, if false, value.
    let program_text: [(u16, u8, u8, u32); 4] = [
        // The system call's number,
        (0x20, 0, 0, 0),
        // if it is this one,
        (0x15, 0, 1, IO_URING_SETUP),
        // is unknown (SECCOMP_RET_ERRNO);
        (0x06, 0, 0, 0x0005_0000 | ENOSYS),
        // all others are allowed (SECCOMP_RET_ALLOW).
        (0x06, 0, 0, 0x7fff_0000),
    ];
    let bytes: Vec<u8> = program_text
        .iter()
        .flat_map(|&(code, yes, no, value)| {
            let [a, b] = code.to_ne_bytes();
            let [c, d, e, f] = value.to_ne_bytes();
            [a, b, yes, no, c, d, e, f]
        })
        .collect();
    fs::write(filter, bytes).with_context(|| format!("writing {}", filter.display()))?;
    let mut cmd = Command::new("setpriv");
    cmd.args(["--no-new-privs", "--seccomp-filter"])
        .arg(filter)
        .arg(program);
    Ok(cmd)
}

fn kvm_available() -> bool {
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/kvm")
        .is_ok()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{Room, Seat, clear_machines, without_io_uring, without_preemption};

    #[test]
    fn what_a_red_run_left_goes_and_the_installation_stays() {
        let work = std::env::temp_dir().join(format!("bz-machines-{}", std::process::id()));
        let _ = fs::remove_dir_all(&work);
        for machine in ["smoke", "smoke-sound", "run"] {
            fs::create_dir_all(work.join(format!("{machine}-tpm"))).unwrap();
            for part in [".img", "-vars.fd", "-vars.qmp", "-vars.seccomp"] {
                fs::write(work.join(format!("{machine}{part}")), "").unwrap();
            }
        }
        clear_machines(&work).unwrap();
        let mut left: Vec<_> = fs::read_dir(&work)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        let parts = ["-tpm", "-vars.fd", "-vars.qmp", "-vars.seccomp", ".img"];
        let stay = ["run", "smoke"].map(|m| parts.map(|p| format!("{m}{p}")));
        assert_eq!(left, stay.concat());
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn the_machines_run_without_io_uring() {
        let filter = std::env::temp_dir().join(format!("bz-seccomp-{}", std::process::id()));
        let said = without_io_uring(&filter, "perl")
            .unwrap()
            .args(["-e", "syscall(425, 1, 0); print $! + 0"])
            .output()
            .unwrap();
        fs::remove_file(&filter).unwrap();
        // ENOSYS; a kernel that has it would say EFAULT to that call.
        assert_eq!(String::from_utf8_lossy(&said.stdout), "38", "{said:?}");
    }

    #[test]
    fn as_many_vms_as_the_host_holds() {
        let side_by_side = |room: Room, drawing| {
            std::iter::successors(Some(room), |left| left.without(Room::of_vm(drawing))).count() - 1
        };
        // 24 CPUs, 15.5 GiB, no virtual machine.
        let pc = Room::of(24, Some(16_214_988), false);
        assert_eq!(side_by_side(pc, true), 6);
        assert_eq!(side_by_side(pc, false), 11);
        // Beside the two whose frames are measured, as the gate begins.
        let drawing = Room::of_vm(true);
        let left = pc.without(drawing).and_then(|left| left.without(drawing));
        assert_eq!(left.map(|left| side_by_side(left, false)), Some(9));
        // The owner's PC under WSL: the hypervisor below holds no more.
        let wsl = Room::of(24, Some(16_214_988), true);
        assert_eq!(side_by_side(wsl, true), 4);
        assert_eq!(side_by_side(wsl, false), 6);
        // The CI's runner: none fits, so one at a time (`Smoke::next`).
        let runner = Room::of(4, Some(16 * 1024 * 1024), true);
        assert_eq!(side_by_side(runner, false), 0);
    }

    #[test]
    fn each_virtual_cpu_has_the_cpu_with_the_fewest() {
        let mut taken = vec![0; 6];
        assert_eq!(Seat::fewest(&mut taken, 4), [0, 1, 2, 3]);
        assert_eq!(Seat::fewest(&mut taken, 2), [4, 5]);
        // All are taken: one more on each.
        assert_eq!(Seat::fewest(&mut taken, 2), [0, 1]);
        assert_eq!(taken, [2, 2, 1, 1, 1, 1]);
    }

    const NONE: &str = "CONFIG_PREEMPT_BUILD=y\nCONFIG_PREEMPT_NONE=y\nCONFIG_PREEMPT_DYNAMIC=y\n";
    const FULL: &str = "CONFIG_PREEMPT_BUILD=y\nCONFIG_PREEMPT=y\nCONFIG_PREEMPT_DYNAMIC=y\n";

    #[test]
    fn the_command_line_decides_before_the_configuration() {
        let unread = || -> Option<String> { panic!("read the configuration") };
        assert_eq!(
            without_preemption("console=hvc0 preempt=full", unread),
            Some(false)
        );
        assert_eq!(
            without_preemption("preempt=lazy quiet", unread),
            Some(false)
        );
        assert_eq!(without_preemption("preempt=none", unread), Some(true));
    }

    #[test]
    fn without_preempt_the_configuration_decides() {
        assert_eq!(
            without_preemption("console=hvc0", || Some(NONE.into())),
            Some(true)
        );
        assert_eq!(
            without_preemption("console=hvc0", || Some(FULL.into())),
            Some(false)
        );
        assert_eq!(without_preemption("console=hvc0", || None), None);
    }
}

//! Restarts and sleep that hang in the kernel (ADR 0020): on the owner's PC
//! a restart stood still with a black screen until the power button was held
//! (15.12. and 19.12.2026), as the driver of the hardware watchdog had
//! stopped it; on 22.12. it hung on the way to sleep.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, ensure};

use super::Installed;
use crate::layout::MIB;
use crate::paths::Paths;
use crate::say;
use crate::vm::console::{self, Answers};
use crate::vm::debug::Shell;
use crate::vm::machine::Machine;
use crate::vm::run::DEBUG_CONSOLE_CREDENTIALS;

/// What the kernel says when it restarts the computer itself.
const RESTARTS: &str = "reboot: Restarting system";
const PANIC: &str = "Kernel panic";

/// The kernel flushes the disk, which never answers, when its device goes to
/// sleep or is shut down.
const FLUSHED: &str = "echo 'temporary write back' | tee /sys/class/scsi_disk/*/cache_type";

/// The installation with the disk that will not answer.
fn with_stuck_disk(paths: &Paths, installed: &Installed, name: &str) -> Result<(Machine, PathBuf)> {
    let mut machine = installed.machine.copy_as(paths, name)?;
    let disk = paths.variant_work.join(format!("{name}-disk.img"));
    fs::File::create(&disk)?.set_len(64 * MIB)?;
    machine.stuck_disk = Some(disk.clone());
    Ok((machine, disk))
}

fn boot(machine: &Machine) -> Result<Shell> {
    Shell::boot(machine, &Answers::none(), &DEBUG_CONSOLE_CREDENTIALS, false)
}

/// Both ways a restart that hangs ends by itself:
///
/// - A task that waits for good, once `system-shutdown/beize-hang-ends` has
///   run: the kernel panics, its log is there at the next start.
/// - The kernel waits for a disk that never answers, shutting its devices
///   down: the chipset's watchdog restarts the computer – it does so only
///   with `watchdog.stop_on_reboot=0`.
///
/// With shorter times than Beize's, or the test would take minutes.
pub(super) fn hanging_restart(paths: &Paths, installed: &Installed) -> Result<()> {
    let (machine, disk) = with_stuck_disk(paths, installed, "smoke-hanging-restart")?;

    let shell = boot(&machine)?;
    let settings = "cd /proc/sys/kernel && echo BEIZE-HANG $(cat hung_task_timeout_secs \
                    hung_task_check_interval_secs hung_task_panic softlockup_panic)";
    let before = shell.capture(settings)?;
    ensure!(
        before.iter().any(|l| l == "BEIZE-HANG 120 0 0 0"),
        "while the system is used, a task that waits must not panic the kernel: {before:?}"
    );
    let after = shell.capture(&format!(
        "/usr/lib/systemd/system-shutdown/beize-hang-ends reboot; {settings}; \
         dmesg | grep -o 'beize: from here on a hang panics.*' | sed 's/^/BEIZE-SAID /'"
    ))?;
    ensure!(
        after.iter().any(|l| l == "BEIZE-HANG 60 10 1 1"),
        "on the way down, a kernel that hangs should panic: {after:?}"
    );
    ensure!(
        after.iter().any(|l| l.starts_with("BEIZE-SAID ")),
        "the kernel's log, all that is left of a hang, does not say so: {after:?}"
    );
    // systemd takes in all changes of the mount table: past its limit (5 a
    // second) no unit would mount until that second was over, 1 s of each
    // start on the owner's PC (system.conf.d/beize-mounts.conf).
    let lines = shell.capture(
        "mkdir -p /run/m && printf '[Mount]\\nWhat=tmpfs\\nWhere=/run/m\\nType=tmpfs\\n' \
         > /run/systemd/system/run-m.mount && systemctl daemon-reload && sleep 1.1; \
         for i in 1 2 3 4 5 6 7 8 9 10; do mkdir -p /run/m$i; mount -t tmpfs m /run/m$i; done; \
         t=$(date +%s%N); systemctl start run-m.mount; \
         echo BEIZE-MOUNTED $((($(date +%s%N) - t) / 1000000))",
    )?;
    let took: u32 = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-MOUNTED ")?.trim().parse().ok())
        .with_context(|| format!("no time of the mount: {lines:?}"))?;
    ensure!(
        took < 400,
        "after ten other mounts a unit's took {took} ms: systemd held it back"
    );
    say!("  ok: after ten other mounts a unit mounted within {took} ms");
    // A task waiting for pages to be written to a suspended device waits for
    // good. (Not one waiting for its own read or flush: block I/O is kept
    // out of the hung task detector, `blk_io_schedule`, `blk_wait_io`.)
    let (ended, said) = shell.ends_saying(
        "echo 5 > /proc/sys/kernel/hung_task_timeout_secs; \
         dmsetup create stuck --table '0 2048 linear /dev/sda 0' && dmsetup suspend --nolockfs stuck && \
         dd if=/dev/zero of=/dev/mapper/stuck bs=4096 count=1 conv=fsync",
        Duration::from_secs(60),
    )?;
    ensure!(
        ended && said.iter().any(|l| l.contains(PANIC)),
        "a task that hung on the way down did not restart the computer (ended: {ended})"
    );

    let shell = boot(&machine)?;
    let lines = shell.capture(
        "grep -rlF 'hung_task: blocked tasks' /var/lib/systemd/pstore | sed 's/^/BEIZE-TRACE /'",
    )?;
    ensure!(
        lines.iter().any(|l| l.starts_with("BEIZE-TRACE /")),
        "the next start has no log of the kernel that hung: {lines:?}"
    );
    say!("  ok: a kernel that hangs on the way down panics, restarts and leaves its log");

    let lines = shell.capture(&format!(
        "{FLUSHED}; \
         busctl set-property org.freedesktop.systemd1 /org/freedesktop/systemd1 \
         org.freedesktop.systemd1.Manager RebootWatchdogUSec t 20000000; \
         echo BEIZE-WATCHDOG $(journalctl -b -k -o cat | grep -c 'iTCO_wdt.*: initialized') \
         $(ls /dev/watchdog0) $(systemctl show -P RebootWatchdogUSec) \
         $(cat /sys/class/scsi_disk/*/cache_type)"
    ))?;
    ensure!(
        lines
            .iter()
            .any(|l| l == "BEIZE-WATCHDOG 1 /dev/watchdog0 20s write back"),
        "no watchdog of the chipset's, or no disk to flush: {lines:?}"
    );
    let stuck = console::stick_disk(&machine.qmp())?;
    shell.begin("exec systemctl reboot");
    // The TCO timer restarts the computer when it ran out twice.
    let fired = stuck.watchdog_fires(Duration::from_secs(90))?;
    let (_, said) = shell.ends_saying("", Duration::ZERO)?;
    ensure!(
        !said
            .iter()
            .any(|l| l.contains(RESTARTS) || l.contains(PANIC)),
        "the restart did not hang at the disk: nothing was tested"
    );
    ensure!(
        fired,
        "a restart that hung in the kernel stayed so: the watchdog did not end it"
    );
    say!("  ok: the chipset's watchdog ended a restart that hung while devices were shut down");
    fs::remove_file(&disk)?;
    machine.remove()
}

/// A device that hangs going to sleep ends in a panic that names it
/// (`CONFIG_DPM_WATCHDOG`): the same disk, after 5 s instead of 120.
pub(super) fn hanging_sleep(paths: &Paths, installed: &Installed) -> Result<()> {
    let (machine, disk) = with_stuck_disk(paths, installed, "smoke-hanging-sleep")?;
    let shell = boot(&machine)?;
    // Only the devices sleep (`pm_test`): that is where it hung. One after
    // the other, the stick first: beside others QEMU itself waited for the
    // held flush in 5 of 10 runs, the whole machine with it.
    let lines = shell.capture(&format!(
        "{FLUSHED}; cd /proc/sys/kernel; echo BEIZE-SLEEP $(cat dpm_watchdog_timeout_secs) \
         $(cat /sys/class/scsi_disk/*/cache_type); \
         echo 5 > dpm_watchdog_timeout_secs; echo devices > /sys/power/pm_test; \
         echo 0 > /sys/power/pm_async"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-SLEEP 120 write back"),
        "no watchdog over devices going to sleep, or no disk to flush: {lines:?}"
    );
    let stuck = console::stick_disk(&machine.qmp())?;
    shell.begin("echo mem > /sys/power/state");
    // 5 s, then `panic=10`.
    let restarted = stuck.restarts(Duration::from_secs(60))?;
    drop(shell);
    ensure!(
        restarted,
        "a device that hung going to sleep did not restart the computer"
    );

    let shell = boot(&machine)?;
    let lines = shell.capture(
        "grep -rhoE 'sd [0-9:]+: unrecoverable failure' /var/lib/systemd/pstore | \
         sort -u | sed 's/^/BEIZE-TRACE /'",
    )?;
    ensure!(
        lines.iter().any(|l| l.starts_with("BEIZE-TRACE sd ")),
        "the next start has no log naming the device that hung: {lines:?}"
    );
    // The crash left the boot partition marked as in use: checked, it is
    // mounted clean. Without fsck.vfat it stayed marked for good.
    let lines = shell.capture(
        "ls /boot > /dev/null; journalctl -b -q -o cat | \
         grep -oiE 'dirty bit is set|removing dirty bit|not properly unmounted\\. Some' | \
         sed 's/^/BEIZE-FAT /'",
    )?;
    ensure!(
        lines.iter().any(|l| l.ends_with("emoving dirty bit"))
            && !lines.iter().any(|l| l.ends_with(". Some")),
        "the boot partition was not repaired after the crash: {lines:?}"
    );
    say!("  ok: the boot partition, in use as the computer crashed, was repaired");
    say!(
        "  ok: a device that hangs going to sleep restarts the computer, which then knows which one"
    );
    drop(shell);
    fs::remove_file(&disk)?;
    machine.remove()
}

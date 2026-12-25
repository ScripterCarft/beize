//! `beize-tpm` – Beize's TPM helper (ADR 0010, ADR 0016).
//!
//! `beize-tpm reseal` runs once the root partition is unlocked and mounted at
//! /sysroot. After an ordinary boot (the TPM unlocked) it only keeps the
//! record of which TPM the data is bound to. After the owner unlocked with
//! the recovery key, because the TPM refused, it binds the TPM slot to the
//! current state – but only if that state may be approved:
//! - the measured Secure Boot state matches the profile (see `policy`);
//! - on a different TPM (new mainboard, or a swapped chip) only after the
//!   owner explicitly confirms it.
//!
//! `beize-tpm check-boot` runs before the root partition is unlocked: if
//! anything was added to this boot (PCR 12 – kernel parameters from SMBIOS,
//! credentials, add-ons), it refuses to go on, so the owner is never asked
//! for the recovery key in a changed boot.
//!
//! `beize-tpm emergency` is what the console offers when a start fails, in the
//! initrd and in the system: an emergency shell only with the recovery key
//! (see `emergency`, ADR 0016).
//!
//! `beize-tpm keymap save|load` keeps the owner's console keymap in an EFI
//! variable for the initrd, where the recovery key is typed (see `keymap`,
//! ADR 0017).
//!
//! `beize-tpm wipe-keys VERB` runs last in an orderly shutdown: it wipes the
//! encrypted volumes' keys from memory and then withdraws the request that
//! the firmware clear memory (see `memory`).
//!
//! Everything it prints goes to the console; the recovery key never does.

mod check_key;
mod efi;
mod emergency;
mod eventlog;
mod keymap;
mod keyring;
mod luks;
mod memory;
mod policy;
mod trial;

use std::ffi::c_int;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use crate::policy::Boot;

const EVENT_LOG: &str = "/sys/kernel/security/tpm0/binary_bios_measurements";
const PCR7: &str = "/sys/class/tpm/tpm0/pcr-sha256/7";
const PCR12: &str = "/sys/class/tpm/tpm0/pcr-sha256/12";
const PROFILE: &str = "/usr/lib/beize/secureboot";
/// The TPM's storage root key, as systemd-tpm2-setup-early found it this boot.
const CURRENT_SRK: &str = "/run/systemd/tpm2-srk-public-key.pem";
/// The SRK of the TPM the data is bound to. systemd keeps its own copy in
/// /var/lib/systemd, but overwrites it when the TPM changes.
const BOUND_SRK: &str = "/sysroot/var/lib/beize/tpm-srk.pem";

fn main() -> ExitCode {
    let command = std::env::args().nth(1);
    let result = match command.as_deref() {
        Some("reseal") => reseal(),
        Some("check-boot") => check_boot(),
        Some("emergency") => emergency::run(),
        Some("keymap") => keymap::run(std::env::args().nth(2).as_deref()),
        Some("wipe-keys") => memory::run(std::env::args().nth(2).as_deref()),
        Some("check-key") => check_key::run(),
        Some("recovery-unconfirmed") => luks::recovery_unconfirmed(
            std::env::args().nth(2).as_deref(),
            std::env::args().nth(3).as_deref(),
        ),
        _ => Err(
            "usage: beize-tpm reseal | check-boot | emergency | check-key | keymap save|load \
             | wipe-keys VERB | recovery-unconfirmed set|clear|check DEVICE"
                .into(),
        ),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("beize-tpm: {error}");
            ExitCode::FAILURE
        }
    }
}

fn check_boot() -> Result<(), String> {
    if !Path::new(PCR12).exists() {
        // No TPM (e.g. switched off in the firmware): nothing to check, and
        // without a TPM only the recovery key opens the data anyway.
        println!("No security chip (TPM) found: this start cannot be checked.");
        return Ok(());
    }
    // Anything but a clean PCR 12 – including one that cannot be read – stops
    // the boot here. This never returns then: systemd-cryptsetup@root is
    // ordered after this unit, so it never gets to unlock or to ask.
    match read_pcr(PCR12).map(policy::boot) {
        Ok(Boot::Unchanged) => return Ok(()),
        Ok(Boot::Recovery) => {
            println!();
            println!("Beize recovery: enter the recovery key of this computer.");
            return Ok(());
        }
        Ok(Boot::WithoutAdditions) => {
            println!();
            println!("Beize without the desktop: enter the recovery key of this computer.");
            return Ok(());
        }
        Ok(Boot::Changed) => {
            println!();
            println!("This start was changed: something was added to it (kernel parameters,");
            println!("credentials or add-ons, e.g. through the firmware). Beize does not open");
            println!("your data in a changed start. Do not enter the recovery key.");
            // What was added, as the event log names it.
            if let Ok(events) = read(EVENT_LOG).and_then(|log| eventlog::parse(&log)) {
                for event in events.iter().filter(|e| e.pcr == 12) {
                    println!("  added: {}", eventlog::describe(&event.data));
                }
            }
        }
        Err(error) => {
            println!();
            println!("This start cannot be checked ({error}); Beize does not open your data.");
        }
    }
    println!("The computer turns off in 60 seconds.");
    std::thread::sleep(std::time::Duration::from_secs(60));
    power_off()
}

/// Turns the computer off at once, without stopping services: nothing has
/// been unlocked or written in the initrd at this point.
fn power_off() -> ! {
    const RB_POWER_OFF: c_int = 0x4321_fedc;
    unsafe extern "C" {
        fn sync();
        fn reboot(cmd: c_int) -> c_int;
    }
    // SAFETY: plain system calls without pointers; reboot only returns on error.
    unsafe {
        sync();
        reboot(RB_POWER_OFF);
    }
    // Not on with the start all the same: that would open the data.
    println!(
        "The computer could not be turned off ({}). Turn it off with its power button.",
        std::io::Error::last_os_error()
    );
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}

fn reseal() -> Result<(), String> {
    // No TPM to bind to: a computer may have none. What the data is bound to
    // stays as it was.
    if !Path::new(CURRENT_SRK).exists() {
        println!("No TPM in this start: nothing to bind the data to.");
        return Ok(());
    }
    let current_srk = read(CURRENT_SRK)?;
    let bound_srk = fs::read(BOUND_SRK).ok();

    let typed = keyring::cached_passphrases("cryptsetup")?;
    if typed.is_empty() {
        // The TPM unlocked: it is the one the data is bound to. Or the kernel
        // forgot the recovery key by now (`keyring`, 2.5 minutes), after a long
        // check of the file system: a TPM other than the one bound to is
        // adopted only with the owner's yes, so it is not recorded here.
        match bound_srk {
            None => record_srk(&current_srk)?,
            Some(bound) if bound != current_srk => println!(
                "This is another security chip than the one the data is bound to, and the \
                 recovery key is no longer known: the next start asks for it again."
            ),
            Some(_) => {}
        }
        return Ok(());
    }

    // Unlocked with the recovery key: the TPM refused this boot's state.
    if !secure_boot_on() {
        println!("Secure Boot is off: the TPM stays bound to the previous state.");
        return Ok(());
    }
    match policy::boot(read_pcr(PCR12)?) {
        Boot::Unchanged => {}
        // The TPM refuses the recovery profile and the start without the
        // desktop by design; binding to one would take the binding from the
        // ordinary start.
        Boot::Recovery | Boot::WithoutAdditions => return Ok(()),
        Boot::Changed => {
            println!("The data stays bound to the previous state: the boot was changed (PCR 12).");
            return Ok(());
        }
    }
    let events = eventlog::parse(&read(EVENT_LOG)?)?;
    let profile = policy::Profile::load(Path::new(PROFILE))?;
    if let Err(reason) = policy::check(&events, read_pcr(PCR7)?, &profile) {
        println!("The data stays bound to the previous state: {reason}.");
        println!("The recovery key will be needed again on the next start.");
        return Ok(());
    }

    if bound_srk.as_deref() != Some(current_srk.as_slice()) && !confirm_new_tpm()? {
        println!("The new security chip was not adopted; the recovery key will be needed again.");
        return Ok(());
    }

    let device = root_luks_device()?;
    // Every key typed in this boot is cached, a mistyped one too: the one that
    // opened the data. Before anything is wiped – wiping a slot needs no key.
    let mut recovery_key = None;
    for passphrase in typed {
        // As typed: without its dashes it opened the data all the same.
        let key = emergency::normalized(&passphrase);
        if luks::opens(&device, &key)? {
            recovery_key = Some(key);
            break;
        }
    }
    let recovery_key =
        recovery_key.ok_or("none of the keys typed in this boot opens the root partition")?;
    println!("The security chip did not recognise this computer's state (firmware or");
    println!("Secure Boot changed); binding the data to the current state.");
    // Wipe first, then enroll: on a new TPM the PCR values match the old slot
    // and systemd-cryptenroll would take it for current and do nothing.
    // Should enrolling fail, the recovery key still opens the data.
    cryptenroll(&recovery_key, &["--wipe-slot=tpm2"], &device)?;
    // PCR 7 and 12, and the signed PCR 11 policy (public key from the UKI)
    // with policy reference "initrd" – as systemd-repart enrolls on first boot.
    cryptenroll(
        &recovery_key,
        &[
            "--tpm2-device=auto",
            "--tpm2-pcrs=7+12",
            "--tpm2-public-key-policyref=initrd",
        ],
        &device,
    )?;
    record_srk(&current_srk)
}

fn read(path: &str) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("reading {path}: {e}"))
}

/// The SHA-256 bank value of a PCR, from the kernel's sysfs (hex text).
fn read_pcr(path: &str) -> Result<[u8; 32], String> {
    let text = String::from_utf8(read(path)?).map_err(|_| format!("{path} is not text"))?;
    let hex = text.trim();
    if hex.len() != 64 || !hex.is_ascii() {
        return Err(format!("{path} does not hold a SHA-256 value"));
    }
    let mut value = [0u8; 32];
    for (i, byte) in value.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16)
            .map_err(|_| format!("{path} does not hold a SHA-256 value"))?;
    }
    Ok(value)
}

/// The SecureBoot EFI variable: 4 attribute bytes, then 1 for enabled.
fn secure_boot_on() -> bool {
    fs::read("/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c")
        .is_ok_and(|v| v.get(4) == Some(&1))
}

/// Written beside it and renamed over it: a power cut leaves the old record
/// or the new one, never an empty file (which would look like a new TPM).
fn record_srk(srk: &[u8]) -> Result<(), String> {
    let path = Path::new(BOUND_SRK);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    }
    let temporary = path.with_extension("pem.new");
    fs::File::create(&temporary)
        .and_then(|mut file| file.write_all(srk).and_then(|()| file.sync_all()))
        .and_then(|()| fs::rename(&temporary, path))
        .map_err(|e| format!("writing {BOUND_SRK}: {e}"))
}

/// Asks the owner on the console whether to adopt a different TPM.
fn confirm_new_tpm() -> Result<bool, String> {
    println!("This computer has a different security chip (TPM) than the one the data");
    println!("is bound to - expected after replacing the mainboard, but not otherwise.");
    let output = Command::new("systemd-ask-password")
        .args(["--echo=yes", "--timeout=300", "--id=beize-tpm-adopt"])
        .arg("New security chip found. Type yes to bind the data to it:")
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("starting systemd-ask-password: {e}"))?;
    Ok(output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "yes")
}

/// The LUKS volume below the device-mapper device "root".
fn root_luks_device() -> Result<PathBuf, String> {
    let blocks = fs::read_dir("/sys/block").map_err(|e| format!("reading /sys/block: {e}"))?;
    for block in blocks.flatten() {
        let dm = block.path().join("dm");
        if fs::read_to_string(dm.join("name")).is_ok_and(|n| n.trim() == "root")
            && let Some(slave) = fs::read_dir(block.path().join("slaves"))
                .ok()
                .and_then(|mut s| s.next())
                .and_then(Result::ok)
        {
            return Ok(Path::new("/dev").join(slave.file_name()));
        }
    }
    Err("no LUKS volume below /dev/mapper/root".into())
}

/// Runs systemd-cryptenroll, unlocking with the recovery key passed on stdin
/// (never as an argument, never in a file).
fn cryptenroll(recovery_key: &str, args: &[&str], device: &Path) -> Result<(), String> {
    let mut child = Command::new("systemd-cryptenroll")
        .arg("--unlock-key-file=/dev/stdin")
        .args(args)
        .arg(device)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("starting systemd-cryptenroll: {e}"))?;
    child
        .stdin
        .take()
        .ok_or("no stdin for systemd-cryptenroll")?
        .write_all(recovery_key.as_bytes())
        .map_err(|e| format!("passing the key to systemd-cryptenroll: {e}"))?;
    let status = child
        .wait()
        .map_err(|e| format!("waiting for systemd-cryptenroll: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "systemd-cryptenroll {} failed with {status}",
            args.join(" ")
        ))
    }
}

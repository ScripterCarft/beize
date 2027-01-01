//! The installable disk image: ESP with the signed boot chain, plus `/usr`
//! slot A (data and dm-verity hash tree). Everything else is created on first
//! boot (ADR 0007, ADR 0008).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};

use crate::layout::{
    self, ESP_CLUSTER_SIZE, ESP_SIZE, ESP_TYPE, MIB, USR_SLOT_SIZE, USR_TYPE, USR_VERITY_SLOT_SIZE,
    USR_VERITY_TYPE,
};
use crate::packages::BUILD_EPOCH;
use crate::paths::Paths;
use crate::say;
use crate::stamp::{Fingerprint, Stamp};
use crate::usr::{self, Packing};
use crate::variant::Variant;
use crate::{initrd, kernel, microcode, sbom, secureboot, stamp, tree, util};

const SECTOR: u64 = 512;
/// The ESP starts at 1 MiB; 1 MiB at the end holds the backup GPT.
const ESP_START: u64 = MIB / SECTOR;
const USR_START: u64 = ESP_START + ESP_SIZE / SECTOR;
/// Byte offset of /usr slot A (its EROFS data) inside the disk image.
pub const USR_OFFSET: u64 = USR_START * SECTOR;
const USR_VERITY_START: u64 = USR_START + USR_SLOT_SIZE / SECTOR;
pub const USR_VERITY_OFFSET: u64 = USR_VERITY_START * SECTOR;
/// Byte offset of the ESP inside the disk image (for mtools `-i disk@@offset`).
pub const ESP_OFFSET: u64 = ESP_START * SECTOR;

/// Fixed identifiers keep the image reproducible; `bz install` gives the
/// disk its own.
const DISK_GUID: &str = "6265697A-6500-4000-8000-000000000001";
const ESP_GUID: &str = "6265697A-6500-4000-8000-000000000002";
const ESP_VOLUME_ID: &str = "42454953";

/// Boot loader configuration, explained in the file: the one in `/usr`,
/// which a successful boot of a new version brings onto the ESP (ADR 0024).
const LOADER_CONF: &str = include_str!("../../../system/usr/lib/beize/loader.conf");

/// The UKI's profiles, entries of their own in systemd-boot's menu (ADR
/// 0018). The recovery has no signed PCR 11 policy (`--sign-profile`): it
/// starts the emergency gate in the system (rescue.target); the TPM refuses
/// it, so only the recovery key opens the data – also when the owner forgot
/// their password and the start itself works.
/// The menu shows the OS name, with the profile's title in parentheses.
const MAIN_PROFILE_ID: &str = "beize";
const MAIN_PROFILE: &str = "ID=beize";
const RECOVERY_PROFILE: &str = "TITLE=Recovery\nID=recovery";
/// systemd-boot's entry of the recovery profile.
pub const RECOVERY_ENTRY: &str = "@recovery";
/// Added to the recovery's command line; beize-tpm's gate looks for
/// `beize.recovery`.
const RECOVERY_PARAMETERS: &str = "systemd.unit=rescue.target beize.recovery";

/// A variant that extends another (the desktop) gets a third profile: the
/// start without its additions, titled and named after the variant it
/// extends, `(Basis)` (ADR 0025). Its units hang only under
/// graphical.target, so this runs exactly the base – to tell a fault of
/// the base from one of the desktop without reinstalling, as the safe mode
/// of macOS and Windows. The same signed UKI and `/usr`, only another
/// systemd target. Its PCR 11 policy is signed like Beize's own. That does not open
/// the data: it is bound to the PCR 12 of an ordinary start too, which this
/// profile changes (`@2`), so the recovery key opens it here (beize-tpm
/// knows the profile as profile 2). A TPM binding of its own needs its own
/// decision.
const WITHOUT_ADDITIONS_PARAMETERS: &str = "systemd.unit=multi-user.target";

/// What a start with a picture adds to the command line (the desktop's own;
/// the recovery and the start without additions have text): the boot image's
/// picture stays, as neither the kernel nor systemd writes over it. The
/// kernel's console takes the screen with the first text (60-devices.config),
/// which is then worth it: a unit that failed or hangs (`quiet`: systemd's
/// `show_status=auto`), a question, an emergency. The kernel says nothing
/// below an alert – `watchdog did not stop!` (critical) comes at every
/// restart –; all of it is in the journal.
///
/// The VM's serial port says everything all the same: the tests read it.
fn picture_parameters(target: Target) -> &'static str {
    match target {
        Target::Vm | Target::Trial => "quiet systemd.show_status=yes",
        Target::Hardware => "quiet loglevel=2",
    }
}

/// systemd-boot's entry of the start without `extended`'s additions.
pub fn without_additions_entry(extended: &Variant) -> String {
    format!("@{}", extended.id)
}

/// The trust profile every image is built for; selectable once there is a
/// second one.
const PROFILE: secureboot::Profile = secureboot::Profile::WithWindows;

/// Where an image boots. The images differ only in their command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// QEMU in `bz smoke`/`bz run`: the serial port is the console the tests
    /// read, and test hooks arrive as credentials (SMBIOS type 11).
    Vm,
    /// As `Vm`, for an image that is made and booted once, in a test of
    /// something else than what it holds.
    Trial,
    /// Real hardware: the screen is the console – where systemd asks for the
    /// recovery key – and no credentials are imported: SMBIOS OEM strings can
    /// be rewritten from another operating system on some boards.
    Hardware,
}

impl Target {
    fn packing(self) -> Packing {
        match self {
            Target::Vm | Target::Hardware => Packing::Shipped,
            Target::Trial => Packing::Quick,
        }
    }
}

/// The kernel command line, sealed into the signed UKI. `usrhash=` pins
/// `/usr` to exactly the slot whose content matches the root hash (systemd
/// finds data and hash partition by the UUIDs derived from it) and makes the
/// kernel verify every block read. The root partition is discovered on the
/// boot disk (and created there on first boot). Both are mounted `nosuid`
/// and `nodev`: no file on them grants privileges or opens a device, not
/// even one placed there later (ADR 0018). A kernel panic, or PID 1's
/// crash, restarts after 10 s – systemd's wait after a crash – instead of
/// standing still: a new version on trial gets to the previous one that way
/// (ADR 0020). The hardware watchdog keeps counting through a restart
/// (`watchdog.stop_on_reboot=0`): systemd leaves it running for the rest of
/// the shutdown on purpose, but iTCO_wdt asks the kernel to stop it before
/// the first device is shut down, so a driver that hung there hung for good
/// (0.5.142 and 0.5.145 on the owner's PC). The last `console=` becomes
/// /dev/console; kernel messages go to every one named.
///
/// In the VM the console is a serial port, which cannot tell its size: PID 1
/// would ask the terminal at its other end (CSI 18 t) and wait 333 ms for an
/// answer, in the initrd and after switching root – `bz` answers nothing,
/// and an answer after that wait would end up as typed input. So the size
/// is on the command line, as systemd-vmspawn passes it to its VMs: 80×24,
/// what systemd assumes for a terminal that does not say. And so is its type,
/// which systemd asks for in the same way (DCS + q) and waits as long.
fn kernel_cmdline(root_hash: &str, target: Target) -> String {
    let common = format!(
        "usrhash={root_hash} mount.usr=/dev/mapper/usr mount.usrfstype=erofs \
         mount.usrflags=ro,nosuid,nodev rw rootflags=nosuid,nodev loglevel=4 \
         panic=10 systemd.crash_action=reboot watchdog.stop_on_reboot=0"
    );
    match target {
        Target::Vm | Target::Trial => format!(
            "{common} console=tty0 console=ttyS0,115200 \
             systemd.tty.columns.console=80 systemd.tty.rows.console=24 \
             systemd.tty.columns.ttyS0=80 systemd.tty.rows.ttyS0=24 \
             systemd.tty.term.console=vt220 systemd.tty.term.ttyS0=vt220"
        ),
        // The screen alone (ADR 0010): a serial console printed every kernel
        // message synchronously to a COM port nothing listens on, and
        // systemd started a login prompt there (0.5.106's journal).
        Target::Hardware => format!("{common} console=tty0 systemd.import_credentials=no"),
    }
}

/// The UKI of `version` on the ESP, as an mtools path.
fn uki_path_on_esp(version: &str) -> String {
    format!("::/EFI/Linux/{}", layout::uki_name(version))
}

/// The UKI before signing; kept for the Secure Boot rejection test.
pub fn unsigned_uki(paths: &Paths) -> PathBuf {
    paths.image.join(UNSIGNED_UKI)
}

const UNSIGNED_UKI: &str = "beize.unsigned.efi";

/// Where `bz sign` puts the boot chain and disk image for real hardware.
pub fn production_dir(paths: &Paths) -> PathBuf {
    paths.image.join("production")
}

/// ukify from Beize's own systemd build, using systemd-measure from the same
/// build: both must match the stub and the systemd inside the image (e.g. the
/// signed PCR policies systemd expects). systemd-measure is a target binary;
/// it runs on the build host through the sysroot's dynamic loader.
fn ukify(paths: &Paths) -> Result<Command> {
    let ukify = paths.sysroot.join("usr/lib/beize-build/ukify");
    ensure!(
        ukify.exists(),
        "{} is missing; run `bz package systemd`",
        ukify.display()
    );
    let tools = paths.work.join("uki-tools");
    fs::create_dir_all(&tools)?;
    let measure = tools.join("systemd-measure");
    let sysroot = paths.sysroot.display();
    let script = format!(
        "#!/bin/sh\n\
         exec '{sysroot}/usr/lib/ld-linux-x86-64.so.2' \
         --library-path '{sysroot}/usr/lib:{sysroot}/usr/lib/systemd' \
         '{sysroot}/usr/lib/systemd/systemd-measure' \"$@\"\n"
    );
    // Written only when it differs: `bz smoke` builds images side by side,
    // and rewriting a script another build is running fails (ETXTBSY).
    if fs::read_to_string(&measure).ok().as_deref() != Some(script.as_str()) {
        fs::write(&measure, script)?;
        fs::set_permissions(&measure, fs::Permissions::from_mode(0o755))?;
    }
    let mut cmd = Command::new("python3");
    cmd.arg(ukify).arg("--tools").arg(&tools);
    Ok(cmd)
}

/// The name of the stamp of the variant's test image.
pub fn stamp_name(paths: &Paths) -> String {
    format!("image-{}", paths.variant.id)
}

/// Builds the variant's boot chain, signs it with the test keys and writes
/// `out/<variant>/disk.img`.
pub fn build(paths: &Paths) -> Result<PathBuf> {
    let microcode = microcode::build(paths)?;
    let disk = paths.image.join("disk.img");
    let mut inputs = Fingerprint::new()?;
    for built in ["vmlinuz", "kernel.release", "initrd.cpio.zst"] {
        inputs = inputs.file(&paths.out.join(built))?;
    }
    inputs = inputs
        .tree(&initrd::modules_tree(paths))?
        .file(&microcode)?
        // The boot image's picture.
        .file(&paths.root.join("os/beize-mark/src/lib.rs"))?
        // The /usr tree, by the fingerprint of the step that assembled it.
        .file(&stamp::file(paths, &usr::stamp_name(paths)))?
        .tree(&paths.sysroot.join("usr/lib/systemd/boot/efi"))?
        .file(&paths.sysroot.join("usr/lib/beize-build/ukify"))?
        .tree(&secureboot::microsoft_dir(paths))?;
    // The test keys, not the enrollment files made from them: those carry
    // the time of signing and differ on every build.
    let test_keys = secureboot::test_keys_dir(paths);
    if test_keys.is_dir() {
        for entry in fs::read_dir(&test_keys)? {
            let path = entry?.path();
            if path.is_file() {
                inputs = inputs.file(&path)?;
            }
        }
    }
    let stamp = Stamp::new(
        paths,
        &stamp_name(paths),
        inputs,
        &[&disk, &unsigned_uki(paths), &paths.image.join("beize.efi")],
    );
    // The SBOM always: its inputs (recipes' metadata, the buildroot) are not
    // the image's, and writing it takes a moment.
    sbom::write(paths, layout::OS_VERSION, &paths.image.join(sbom::FILE))?;
    if stamp.is_current() {
        say!("  disk image is up to date");
        return Ok(disk);
    }
    stamp.clear()?;
    let keys = secureboot::Keys::test(paths, PROFILE)?;
    let version = layout::OS_VERSION;
    let disk = assemble(paths, &keys, version, &paths.image, Target::Vm)?;
    stamp.write()?;
    Ok(disk)
}

/// Builds the boot chain and disk image for real hardware into
/// `out/production/`, signed with the owner's keys from `store`.
pub fn sign(paths: &Paths, store: &secureboot::Store) -> Result<PathBuf> {
    let keys = secureboot::Keys::production(store, &secureboot::production_public_dir(paths))?;
    let out = production_dir(paths);
    fs::create_dir_all(&out)?;
    let version = layout::OS_VERSION;
    assemble(paths, &keys, version, &out, Target::Hardware)
}

/// What boots one version of Beize, signed with one set of keys: `/usr`
/// packed for them, the UKI that pins it – with the kernel and modules of
/// these keys – and systemd-boot.
pub struct BootChain {
    pub usr: usr::Packed,
    pub uki: PathBuf,
    pub boot_loader: PathBuf,
}

/// Builds the boot chain of `version` for `target` with `keys` into `out`.
pub fn boot_chain(
    paths: &Paths,
    keys: &secureboot::Keys,
    version: &str,
    target: Target,
    out: &Path,
) -> Result<BootChain> {
    let microcode = microcode::archive(paths);
    let initrd = paths.out.join("initrd.cpio.zst");
    for input in [&microcode, &initrd] {
        if !input.exists() {
            bail!("{} is missing; run `bz build`", input.display());
        }
    }
    let kernel = kernel::image_for(paths, &keys.module_key().1, out)?;
    let initrd_modules = initrd::pack_modules(paths, keys, out)?;
    let release = fs::read_to_string(paths.out.join("kernel.release"))
        .context("reading kernel.release; run `bz kernel`")?;
    // Boot loader and UKI stub come from Beize's own systemd build. The
    // signed boot loader goes into /usr too, for its updates (ADR 0020).
    let efi_dir = paths.sysroot.join("usr/lib/systemd/boot/efi");
    let boot_loader = out.join("systemd-bootx64.efi");
    keys.sign(paths, &efi_dir.join("systemd-bootx64.efi"), &boot_loader)?;
    let usr = usr::pack(paths, keys, version, &boot_loader, target.packing(), out)?;

    util::step("Building Unified Kernel Image");
    let os_release = out.join("os-release");
    fs::write(&os_release, layout::os_release(version, &paths.variant))?;
    let unsigned_uki = out.join(UNSIGNED_UKI);
    let (pcr_private, pcr_public) = keys.pcr_key();
    let profile = profile_initrd(keys, out)?;
    let cmdline = kernel_cmdline(&usr.root_hash, target);
    // The desktop starts with a picture, the base with text.
    let with_picture = paths.variant.extended().is_some();
    let picture = out.join("splash.bmp");
    let mut main_cmdline = cmdline.clone();
    if with_picture {
        fs::write(&picture, beize_mark::boot_picture())?;
        main_cmdline = format!("{cmdline} {}", picture_parameters(target));
    }
    let recovery_profile = out.join("profile-recovery.efi");
    util::run(
        ukify(paths)?
            .arg("build")
            .arg(format!("--profile={RECOVERY_PROFILE}"))
            .arg(format!("--cmdline={cmdline} {RECOVERY_PARAMETERS}"))
            .arg("--output")
            .arg(&recovery_profile),
    )?;
    let mut extra_profiles = vec![recovery_profile];
    let mut signed_profiles = vec![MAIN_PROFILE_ID.to_owned()];
    if let Some(extended) = paths.variant.extended() {
        let without = out.join(format!("profile-{}.efi", extended.id));
        util::run(
            ukify(paths)?
                .arg("build")
                .arg(format!(
                    "--profile=TITLE={}\nID={}",
                    extended.name, extended.id
                ))
                .arg(format!(
                    "--cmdline={cmdline} {WITHOUT_ADDITIONS_PARAMETERS}"
                ))
                .arg("--output")
                .arg(&without),
        )?;
        extra_profiles.push(without);
        signed_profiles.push(extended.id);
    }
    util::run(
        ukify(paths)?
            .arg("build")
            .arg("--linux")
            .arg(&kernel)
            // CPU microcode (.ucode), applied before the kernel does anything else.
            .arg("--microcode")
            .arg(&microcode)
            .arg("--initrd")
            .arg(&initrd)
            .arg("--initrd")
            .arg(&initrd_modules)
            // The Secure Boot profile of these keys, signed with the UKI.
            .arg("--initrd")
            .arg(&profile)
            .arg("--stub")
            .arg(efi_dir.join("linuxx64.efi.stub"))
            .arg(format!("--cmdline={main_cmdline}"))
            .args(with_picture.then(|| format!("--splash={}", picture.display())))
            .arg(format!("--os-release=@{}", os_release.display()))
            .arg(format!("--uname={}", release.trim()))
            // Signed PCR 11 policies (.pcrsig) and their public key (.pcrpkey).
            // The data is bound to the one that holds in the initrd only.
            .arg("--pcr-private-key")
            .arg(&pcr_private)
            .arg("--pcr-public-key")
            .arg(&pcr_public)
            .arg("--sign-initrd-pcrs")
            // Beize is the base profile (0), everything before it is shared;
            // the recovery (1) and the start without additions (2) override
            // only the command line.
            .arg(format!("--profile={MAIN_PROFILE}"))
            .args(
                extra_profiles
                    .iter()
                    .flat_map(|p| ["--join-profile".as_ref(), p.as_os_str()]),
            )
            .args(
                signed_profiles
                    .iter()
                    .map(|id| format!("--sign-profile={id}")),
            )
            .arg("--output")
            .arg(&unsigned_uki),
    )?;

    util::step("Signing Unified Kernel Image");
    let uki = out.join("beize.efi");
    keys.sign(paths, &unsigned_uki, &uki)?;
    Ok(BootChain {
        usr,
        uki,
        boot_loader,
    })
}

/// Builds the boot chain of `version` for `target` with `keys` and writes
/// the disk image, all into `out`.
pub fn assemble(
    paths: &Paths,
    keys: &secureboot::Keys,
    version: &str,
    out: &Path,
    target: Target,
) -> Result<PathBuf> {
    let BootChain {
        usr,
        uki,
        boot_loader,
    } = boot_chain(paths, keys, version, target, out)?;

    util::step("Writing disk image");
    let disk_size = USR_VERITY_START * SECTOR + USR_VERITY_SLOT_SIZE + MIB;
    let disk = out.join("disk.img");
    let file = File::create(&disk)?;
    file.set_len(disk_size)?;
    drop(file);

    partition(&disk, &usr.root_hash, version)?;
    util::run(
        fat_tool("mkfs.vfat")
            .args(["-F", "32", "-n", "BEIZE-ESP", "-i", ESP_VOLUME_ID])
            .args(["-S", &SECTOR.to_string()])
            .args(["-s", &(ESP_CLUSTER_SIZE / SECTOR).to_string()])
            .arg(format!("--offset={ESP_START}"))
            .arg(&disk)
            .arg((ESP_SIZE / 1024).to_string()),
    )?;
    let esp = format!("{}@@{ESP_OFFSET}", disk.display());
    util::run(fat_tool("mmd").args(["-i", &esp]).args([
        "::/EFI",
        "::/EFI/BOOT",
        "::/EFI/systemd",
        "::/EFI/Linux",
        "::/loader",
        "::/loader/keys",
        "::/loader/keys/auto",
    ]))?;
    let loader_conf = out.join("loader.conf");
    fs::write(&loader_conf, LOADER_CONF)?;
    for (file, dest) in [
        // Removable-media path: what firmware boots without NVRAM entries.
        (&boot_loader, "::/EFI/BOOT/BOOTX64.EFI".to_owned()),
        (
            &boot_loader,
            "::/EFI/systemd/systemd-bootx64.efi".to_owned(),
        ),
        // Type #2 entry with boot counter, discovered by systemd-boot.
        (&uki, uki_path_on_esp(version)),
        (&loader_conf, "::/loader/loader.conf".to_owned()),
    ] {
        util::run(fat_tool("mcopy").args(["-i", &esp]).arg(file).arg(dest))?;
    }
    for file in secureboot::ENROLL_FILES {
        util::run(
            fat_tool("mcopy")
                .args(["-i", &esp])
                .arg(keys.enroll_dir().join(file))
                .arg(format!("::/loader/keys/auto/{file}")),
        )?;
    }
    write_at(&disk, USR_START * SECTOR, &usr.image)?;
    write_at(&disk, USR_VERITY_START * SECTOR, &usr.verity)?;

    say!(
        "  disk image -> {} ({} MiB, sparse)",
        disk.display(),
        disk_size / MIB
    );
    Ok(disk)
}

/// A second initrd archive with the Secure Boot profile of `keys` under
/// `/usr/lib/beize/secureboot/`: what beize-tpm checks the firmware against.
/// It differs between test and production keys, so it is not part of the
/// shared initrd; inside the UKI it is signed like everything else.
fn profile_initrd(keys: &secureboot::Keys, out: &Path) -> Result<PathBuf> {
    let root = out.join("profile-initrd");
    tree::remove(&root)?;
    let dir = root.join("usr/lib/beize/secureboot");
    fs::create_dir_all(&dir)?;
    for file in secureboot::PROFILE_FILES {
        fs::copy(keys.enroll_dir().join(file), dir.join(file))?;
    }
    let archive = out.join("profile.cpio.zst");
    tree::normalize_mtimes(&root)?;
    initrd::pack(&root, &archive)?;
    fs::remove_dir_all(&root)?;
    Ok(archive)
}

/// A dosfstools or mtools command. Both date what they write – the file
/// system, directories, files – by SOURCE_DATE_EPOCH: the same build gives
/// the same ESP.
fn fat_tool(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.env("SOURCE_DATE_EPOCH", BUILD_EPOCH.to_string());
    cmd
}

fn partition(disk: &Path, root_hash: &str, version: &str) -> Result<()> {
    let (data_uuid, verity_uuid) = layout::verity_partition_uuids(root_hash)?;
    let label = layout::usr_label(version);
    // GUID:60 marks the slot read-only (UAPI.2), as sysupdate marks the slots
    // it writes (ADR 0020).
    let layout = format!(
        "label: gpt
label-id: {DISK_GUID}
unit: sectors
         start={ESP_START}, size={}, type={ESP_TYPE}, uuid={ESP_GUID}, name=\"esp\"
         start={USR_START}, size={}, type={USR_TYPE}, uuid={data_uuid}, name=\"{label}\", attrs=\"GUID:60\"
         start={USR_VERITY_START}, size={}, type={USR_VERITY_TYPE}, uuid={verity_uuid}, name=\"{label}\", attrs=\"GUID:60\"
",
        ESP_SIZE / SECTOR,
        USR_SLOT_SIZE / SECTOR,
        USR_VERITY_SLOT_SIZE / SECTOR,
    );
    if util::verbose() {
        say!("  $ sfdisk {}", disk.display());
    }
    let mut child = Command::new("sfdisk")
        .arg("--quiet")
        .arg(disk)
        .stdin(Stdio::piped())
        .spawn()
        .context("starting sfdisk")?;
    child
        .stdin
        .take()
        .context("sfdisk stdin")?
        .write_all(layout.as_bytes())?;
    let status = child.wait()?;
    if !status.success() {
        bail!("sfdisk failed with {status}");
    }
    Ok(())
}

fn write_at(disk: &Path, offset: u64, content: &Path) -> Result<()> {
    let mut out = OpenOptions::new().write(true).open(disk)?;
    out.seek(SeekFrom::Start(offset))?;
    io::copy(&mut File::open(content)?, &mut out)?;
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An update fetches little only from an image packed like the one before,
    /// and only such a one has its size checked.
    #[test]
    fn what_ships_and_what_stands_for_it_are_packed_alike() {
        assert_eq!(Target::Hardware.packing(), Packing::Shipped);
        assert_eq!(Target::Vm.packing(), Packing::Shipped);
        assert_eq!(Target::Trial.packing(), Packing::Quick);
    }

    /// The images for VM tests and real hardware must differ in nothing but
    /// the console order and the credential import: what the tests check is
    /// what runs on hardware.
    #[test]
    fn hardware_and_vm_command_lines_differ_only_where_intended() {
        let vm = kernel_cmdline("abc", Target::Vm);
        let hardware = kernel_cmdline("abc", Target::Hardware);
        let words = |line: &str| line.split(' ').map(str::to_owned).collect::<Vec<_>>();
        let strip = |mut w: Vec<String>| {
            w.retain(|w| {
                !w.starts_with("console=")
                    && !w.starts_with("systemd.tty.")
                    && w != "systemd.import_credentials=no"
            });
            w
        };
        assert_eq!(strip(words(&vm)), strip(words(&hardware)));
        // A restart that hangs in the kernel ends by the watchdog.
        assert!(words(&hardware).contains(&"watchdog.stop_on_reboot=0".to_owned()));
        // The last console= is /dev/console: the serial port in the VM; on
        // hardware the screen alone.
        fn consoles(line: &str) -> Vec<&str> {
            line.split(' ')
                .filter(|w| w.starts_with("console="))
                .collect()
        }
        assert_eq!(consoles(&vm), ["console=tty0", "console=ttyS0,115200"]);
        assert_eq!(consoles(&hardware), ["console=tty0"]);
        // Only the VM's serial console gets its size from the command line.
        assert!(vm.contains(" systemd.tty.columns.console=80 systemd.tty.rows.console=24 "));
        assert!(vm.contains(" systemd.tty.term.console=vt220 systemd.tty.term.ttyS0=vt220"));
        assert!(!hardware.contains("systemd.tty."));
        assert!(hardware.ends_with("systemd.import_credentials=no"));
        assert!(!vm.contains("import_credentials"));
        // With a picture the VM is louder, and only that: the tests read its
        // serial port, and what it runs is the start with a picture.
        assert!(!vm.contains("quiet") && !hardware.contains("quiet"));
        let louder = picture_parameters(Target::Vm).strip_prefix("quiet ");
        assert_eq!(louder, Some("systemd.show_status=yes"));
        assert_eq!(picture_parameters(Target::Hardware), "quiet loglevel=2");
    }
}

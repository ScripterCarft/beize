//! `beize-updated` – Beize's updater (ADR 0020), the one way the system
//! changes, like softwareupdated on the Mac. One process per request
//! (beize-update.socket, Accept=yes); it has no network.
//!
//! - `Install` source → version (root): brings the source's release
//!   (`bring`), then systemd-sysupdate writes /usr and its hash tree into the
//!   free slot and the UKI, with three boot attempts, onto the ESP. The new
//!   version starts with the next boot; if it fails three times, systemd-boot
//!   starts the previous one again.
//! - `Check` due → version: the same from Beize's own place, if there is a
//!   newer version than any here; with `due` only once a day.
//! - `Restart`: the firmware's next start is Beize's.
//! - `Rollback` → version (root): the previous version starts from now on.
//! - `Refresh`: the status as things are now, for who shows it.
//! - `Dismiss`: the person knows that a version did not start.
//!
//! What it does and what waits stands in the status
//! (`beize_update_client::Status`), written anew with every request.

mod bring;
mod kept;
mod versions;

use std::fs::{self, File};
use std::os::fd::{AsFd, AsRawFd};
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

use beize_systemd::bus::{Bus, Event};
use beize_systemd::polkit;
use beize_update::{Caller, INTERFACE, Refused, error, list, running_version, version_reply};
use beize_update_client::{Doing, STATUS_DIR, STATUS_FILE, Status};
use beize_varlink::json::Object;

use kept::Kept;
use versions::Versions;

const SYSUPDATE: &str = "/usr/lib/systemd/systemd-sysupdate";
const BOOTCTL: &str = "/usr/bin/bootctl";
/// One update at a time.
const LOCK: &str = "/var/lib/beize-update/lock";
/// There while systemd-sysupdate writes: a start after power was lost then
/// clears what it left (beize-update-cleanup.service, `ConditionPathExists=`);
/// every other start skips that step and its wait for the ESP.
const WRITING: &str = "/var/lib/beize-update/writing";
/// Beize's own place for releases, and what names another (the smoke test's
/// server, a mirror): the signature makes the way there irrelevant.
const SOURCE: &str = "https://github.com/ScripterCarft/beize/releases/latest/download";
const SOURCE_VARIABLE: &str = "BEIZE_UPDATE_SOURCE";
/// How often a source is asked.
const DAY: u64 = 24 * 60 * 60;

/// polkit's actions (io.beize.update.policy).
const MAY_CHECK: &str = "io.beize.update.check";
const MAY_RESTART: &str = "io.beize.update.restart";

fn main() -> ExitCode {
    beize_update::serve(INTERFACE, |method, params, caller| match method {
        "Install" => {
            only_root(caller)?;
            let source = params.str("source").unwrap_or("");
            install(source, Asked::Install).map(|version| version_reply(&version))
        }
        "Rollback" => {
            only_root(caller)?;
            rollback().map(|version| version_reply(&version))
        }
        "Check" => {
            allowed(caller, MAY_CHECK)?;
            check(&params).map(|version| version_reply(&version))
        }
        // Anybody: it tells what anybody may read, and does nothing new.
        "Refresh" => refresh().map(|()| String::new()),
        "Dismiss" => {
            allowed(caller, MAY_CHECK)?;
            dismiss().map(|()| String::new())
        }
        "Restart" => {
            allowed(caller, MAY_RESTART)?;
            versions::beize_starts_next()
                .map(|()| String::new())
                .map_err(Refused::failed)
        }
        _ => Err(Refused::failed(format!("no method {method:?}"))),
    })
}

fn running() -> Result<String, Refused> {
    running_version().map_err(Refused::failed)
}

fn only_root(caller: &Caller) -> Result<(), Refused> {
    if caller.uid == 0 {
        return Ok(());
    }
    Err(Refused(error::NOT_ALLOWED, "only root may do this".into()))
}

/// Root, or whom polkit lets: the person at the computer (ADR 0020, table).
/// It never asks a question here, so its answer is waited for.
fn allowed(caller: &Caller, action: &str) -> Result<(), Refused> {
    if caller.uid == 0 {
        return Ok(());
    }
    let asked = || -> Result<bool, String> {
        let mut bus = Bus::system()?;
        let who = (caller.pidfd.as_fd(), caller.uid);
        let check = polkit::Check::send(&mut bus, who, action, false)?;
        loop {
            for event in bus.process()? {
                if let Event::Reply { cookie, result } = event
                    && cookie == check.cookie()
                {
                    return check.answer(result);
                }
            }
            bus.wait()?;
        }
    };
    match asked() {
        Ok(true) => Ok(()),
        Ok(false) => Err(Refused(
            error::NOT_ALLOWED,
            format!("{action} is not allowed"),
        )),
        Err(e) => Err(Refused::failed(e)),
    }
}

/// The status as it changes: replaced as a whole, so that nobody reads half
/// of one.
struct Teller {
    status: Status,
}

impl Teller {
    fn know(&mut self, versions: &Versions, running: &str, kept: &Kept) {
        let ready = versions.ready(running, kept.left.as_deref());
        self.status = Status {
            doing: Doing::Nothing,
            fell_back: versions
                .worn_out(running)
                .filter(|v| kept.dismissed.as_deref() != Some(v))
                .filter(|v| ready.as_ref().is_none_or(|ready| list::newer(v, ready))),
            ready,
            checked: kept.checked,
            failure: kept.failure.clone(),
            failing: kept.failing(now()),
        };
        self.tell();
    }

    fn doing(&mut self, doing: Doing) {
        if self.status.doing != doing {
            self.status.doing = doing;
            self.tell();
        }
    }

    /// Not told is no reason to stop an update.
    fn tell(&self) {
        let file = format!("{STATUS_DIR}/{STATUS_FILE}");
        let new = format!("{STATUS_DIR}/.{STATUS_FILE}");
        if let Err(e) =
            fs::write(&new, self.status.to_json()).and_then(|()| fs::rename(&new, &file))
        {
            eprintln!("{file}: {e}");
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Who wants a release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    /// Root names a source: anything newer than what runs.
    Install,
    /// A check: nothing that waits already, that did not start, or that the
    /// owner left.
    Check,
    /// The timer's, about once an hour: it says what waits, and asks once a
    /// day.
    Due,
}

/// Asks Beize's own place, or [`SOURCE_VARIABLE`]'s.
fn check(params: &Object) -> Result<String, Refused> {
    let source = std::env::var(SOURCE_VARIABLE).unwrap_or_else(|_| SOURCE.to_owned());
    let due = params.bool("due") == Some(true);
    install(&source, if due { Asked::Due } else { Asked::Check })
}

/// Installs the source's release if it is new, and keeps how it went.
fn install(source: &str, asked: Asked) -> Result<String, Refused> {
    let _lock = lock(Wait::No)?;
    let mut kept = Kept::read();
    if asked == Asked::Due && !kept.due(now(), DAY) {
        know(&mut kept)?;
        let reason = "asked less than a day ago".to_owned();
        return Err(Refused(error::NO_UPDATE, reason));
    }
    let done = bring_and_write(source, asked, &mut kept);
    if let Ok(version) = &done
        && kept.takes_back(version)
    {
        set_default("")?;
        kept.left = None;
    }
    kept.learn(now(), &done);
    if let Err(e) = kept.write() {
        eprintln!("{e}");
    }
    know(&mut kept)?;
    done
}

fn bring_and_write(source: &str, asked: Asked, kept: &mut Kept) -> Result<String, Refused> {
    let mut teller = know(kept)?;
    let running = running()?;
    refuse_on_trial(&running)?;
    teller.doing(Doing::Checking);
    let than = match asked {
        Asked::Install => running,
        _ => Versions::read()?.newest(&running, kept.left.as_deref()),
    };
    write(source, &than, &mut teller)
}

/// Reads what is here and tells it. If the owner went back from a version
/// and another one waits now, that starts – looked at with every request: the
/// power may have gone right after it was written.
fn know(kept: &mut Kept) -> Result<Teller, Refused> {
    let running = running()?;
    let versions = Versions::read()?;
    if let Some(left) = kept.left.clone() {
        let ready = versions.ready(&running, Some(&left));
        // What starts is no longer fixed once it is not the version before
        // that is wanted: with that forgotten, nothing would free it.
        let over = list::newer(ready.as_deref().unwrap_or(&running), &left);
        if over || ready.is_some() {
            set_default("")?;
        }
        if over {
            kept.left = None;
            kept.write().map_err(Refused::failed)?;
        }
    }
    let mut teller = Teller {
        status: Status::default(),
    };
    teller.know(&versions, &running, kept);
    Ok(teller)
}

fn refresh() -> Result<(), Refused> {
    match lock(Wait::No) {
        Ok(_lock) => {
            // Nobody brings one now: the power went while one was brought.
            let _ = fs::remove_dir_all(beize_update::VERIFIED);
            know(&mut Kept::read()).map(drop)
        }
        // Whoever holds it tells how far it is.
        Err(Refused(error::BUSY, _)) => Ok(()),
        Err(refused) => Err(refused),
    }
}

/// An update replaces the version not running, which is then the last good one
/// if this one is on trial: with both bad, nothing would start. As Android's
/// A/B and ChromeOS update only from a slot marked successful. After
/// boot-complete.target systemd-bless-boot has marked this start good; the
/// variable stays (`beize_tpm::trial`). Without a last good one, as after an
/// installation, there is nothing to keep: a start that never counts as good
/// needs the update that mends it.
fn refuse_on_trial(running: &str) -> Result<(), Refused> {
    if !versions::counted() || Versions::read()?.previous(running).is_none() {
        return Ok(());
    }
    let blessed = Command::new("systemctl")
        .args(["is-active", "--quiet", "systemd-bless-boot.service"])
        .status()
        .is_ok_and(|status| status.success());
    if blessed {
        return Ok(());
    }
    Err(Refused(
        error::NOT_YET,
        "this start has not been marked good yet: restart, or fix what failed, first".into(),
    ))
}

fn write(source: &str, than: &str, teller: &mut Teller) -> Result<String, Refused> {
    let brought = bring::release(source, than, &mut |version, percent| {
        teller.doing(Doing::Loading {
            version: version.to_owned(),
            percent,
        });
    });
    let installed = brought.and_then(|version| {
        // It takes the place of one that waited.
        teller.status.ready = None;
        teller.doing(Doing::Installing {
            version: version.clone(),
        });
        sysupdate(&version)?;
        Ok(version)
    });
    // Whatever happened: a refused release may be gigabytes.
    let _ = fs::remove_dir_all(beize_update::VERIFIED);
    let version = installed?;
    // sysupdate says yes to a version it has, also one that used up its tries.
    if !Versions::read()?.starts(&version) {
        return Err(Refused::failed(format!(
            "{version} did not start here before and has no tries left; a newer update is needed"
        )));
    }
    eprintln!("installed {version}; it starts with the next boot");
    Ok(version)
}

/// systemd-sysupdate writes the checked release into the free slot and the
/// ESP.
fn sysupdate(version: &str) -> Result<(), Refused> {
    // What an install cut short left: sysupdate refuses the same version until
    // it is gone ("Vacuum it to try installing again"). Only partial instances
    // and those beyond InstancesMax go; a failure here shows in the update.
    run(SYSUPDATE, &["vacuum"], "clear the slots")?;
    mark_writing()?;
    // If it fails the mark stays: what it left goes with the next start.
    run(SYSUPDATE, &["update", version], "write the update")?;
    fs::remove_file(WRITING).map_err(|e| Refused::failed(format!("{WRITING}: {e}")))
}

fn run(program: &str, args: &[&str], what: &str) -> Result<(), Refused> {
    let status = Command::new(program)
        .args(args)
        .status()
        .map_err(|e| Refused::failed(format!("{program}: {e}")))?;
    if status.success() {
        return Ok(());
    }
    Err(Refused::failed(format!(
        "{program} could not {what} ({status})"
    )))
}

/// Sets [`WRITING`] so that it outlasts a power failure: file and directory
/// are on the disk before sysupdate writes anything.
fn mark_writing() -> Result<(), Refused> {
    let failed = |e: std::io::Error| Refused::failed(format!("{WRITING}: {e}"));
    File::create(WRITING)
        .and_then(|file| file.sync_all())
        .map_err(failed)?;
    let dir = Path::new(WRITING).parent().unwrap_or(Path::new("/"));
    File::open(dir)
        .and_then(|dir| dir.sync_all())
        .map_err(failed)
}

/// Which UKI systemd-boot starts when nobody chooses (`LoaderEntryDefault`);
/// empty: the newest.
fn set_default(uki: &str) -> Result<(), Refused> {
    run(BOOTCTL, &["set-default", uki], "set what starts")
}

/// The version before this one starts from now on, until one newer than this
/// appears.
fn rollback() -> Result<String, Refused> {
    let _lock = lock(Wait::No)?;
    let running = running()?;
    let versions = Versions::read()?;
    let Some(previous) = versions.previous(&running) else {
        let reason = match versions.ready(&running, None) {
            Some(ready) => format!("{ready} is installed and took the previous version's place"),
            None => "there is no other version here that has started before".to_owned(),
        };
        return Err(Refused::failed(reason));
    };
    // First what it is left for: with the default alone the next check would
    // bring this version back.
    let mut kept = Kept::read();
    kept.left = Some(running.clone());
    kept.write().map_err(Refused::failed)?;
    set_default(&versions::uki_name(&previous))?;
    know(&mut kept)?;
    eprintln!("{previous} starts with the next boot, instead of {running}");
    Ok(previous)
}

fn dismiss() -> Result<(), Refused> {
    // Read while a check runs: known once that is over, not forgotten.
    let _lock = lock(Wait::Yes)?;
    let mut kept = Kept::read();
    kept.dismissed = Versions::read()?.worn_out(&running()?);
    kept.write().map_err(Refused::failed)?;
    know(&mut kept).map(drop)
}

/// Whether to wait for another request that changes something.
#[derive(PartialEq, Eq)]
enum Wait {
    Yes,
    No,
}

/// An exclusive lock on [`LOCK`], released when the file is closed.
fn lock(wait: Wait) -> Result<File, Refused> {
    unsafe extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;
    let file = File::create(LOCK).map_err(|e| Refused::failed(format!("{LOCK}: {e}")))?;
    let operation = if wait == Wait::Yes {
        LOCK_EX
    } else {
        LOCK_EX | LOCK_NB
    };
    // SAFETY: a valid, open file descriptor.
    if unsafe { flock(file.as_raw_fd(), operation) } != 0 {
        return Err(Refused(
            error::BUSY,
            "another update is being installed".into(),
        ));
    }
    Ok(file)
}

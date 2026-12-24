//! The computer the logic works on (`logic::System`): systemd and logind on
//! the system bus, the VTs, the GPUs held open, the marks in `/run`.

use std::ffi::c_int;
use std::fs::{self, File};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use beize_login::{CONTROL, is_person, uid_of};
use beize_systemd::bus::{Bus, Match, Value, Wait};
use beize_systemd::login::SLEPT;
use beize_varlink::{error_message, write_message};

use crate::logic::{Phase, System, Unit};
use crate::{sd_notify, sd_pid_notify_with_fds, vt};

pub const SYSTEMD: (&str, &str, &str) = (
    "org.freedesktop.systemd1",
    "/org/freedesktop/systemd1",
    "org.freedesktop.systemd1.Manager",
);
const LOGIND: (&str, &str, &str) = (
    "org.freedesktop.login1",
    "/org/freedesktop/login1",
    "org.freedesktop.login1.Manager",
);
pub const UNIT: &str = "org.freedesktop.systemd1.Unit";
pub const SERVICE: &str = "org.freedesktop.systemd1.Service";
/// systemd's answer for a unit it does not have loaded.
pub const NO_SUCH_UNIT: &str = "org.freedesktop.systemd1.NoSuchUnit";
const LOGIND_SESSION: &str = "org.freedesktop.login1.Session";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
pub const GREETER_UNIT: &str = "beize-greeter.service";
/// The start's light, running since the initrd (os/beize-splash).
const SPLASH_UNIT: &str = "beize-splash.service";
/// The console's login on VT 1: what takes over if the greeter cannot.
const CONSOLE_LOGIN: &str = "getty@tty1.service";
/// Sessions' units: `beize-session-<name>-<n>.service`.
pub const SESSION_UNITS: &str = "beize-session-";
/// What a session runs, as a login on the console ran it (ADR 0027 §6).
const SESSION_PROGRAM: &str = "/usr/bin/beize-session";
/// /usr/lib/pam.d/beize-session: account and session only; the password
/// was checked by `beize-login-auth`.
const PAM_SESSION: &str = "beize-session";
/// Its own unit: the sessions' units are ordered before it.
const SUPERVISOR_UNIT: &str = "beize-login.service";
/// The last picture as the computer goes down: once the sessions are gone.
const DOWN_UNIT: &str = "beize-splash-down.service";
/// Where each session is, a file each named for its unit holding its
/// phase: what a restart must not forget (RuntimeDirectory= of
/// beize-login.service).
pub const PHASES: &str = "/run/beize-login/sessions";

/// A followed unit: its PropertiesChanged come for as long as this is kept.
pub struct Following {
    /// The unit's object path, whose PropertiesChanged say how it is.
    pub path: String,
    _match: Match,
}

pub struct Computer {
    pub bus: Bus,
    /// The greeter's unit.
    greeter: Option<Following>,
    /// The start's light, if it runs.
    splash: Option<Following>,
    /// The GPUs, held open (see the program's doc).
    held: Vec<(String, File)>,
    /// What was ordered (`order`) and is not answered yet, by its cookie.
    orders: Vec<(u64, String)>,
    /// systemd knows how the start ended (`started`).
    told_started: bool,
    /// The status systemd was told last.
    status: String,
}

impl Computer {
    pub fn new(bus: Bus, stored: Vec<(String, OwnedFd)>) -> Self {
        let mut computer = Computer {
            bus,
            greeter: None,
            splash: None,
            held: held_before(stored),
            orders: Vec::new(),
            told_started: false,
            status: String::new(),
        };
        // Who starts it wants a greeter: four tries anew, also after the
        // console's login had taken over.
        computer.forget_greeter_starts();
        computer.greeter = computer.watch(GREETER_UNIT);
        computer
    }

    /// Has systemd start or stop a unit.
    fn unit_job(&mut self, member: &str, unit: &str, what: &str) {
        self.order(
            SYSTEMD,
            member,
            &[Value::str(unit), Value::str("replace")],
            what.to_owned(),
        );
    }

    pub fn is_greeter(&self, path: &str) -> bool {
        self.greeter.as_ref().is_some_and(|g| g.path == path)
    }

    pub fn is_splash(&self, path: &str) -> bool {
        self.splash.as_ref().is_some_and(|s| s.path == path)
    }

    /// Whether the unit at `path` runs, or is on its way to.
    pub fn runs(&self, path: &str) -> bool {
        matches!(
            self.property(path, UNIT, "ActiveState").as_deref(),
            Some("active" | "activating" | "reloading")
        )
    }

    /// Whether nothing is left of the unit at `path`. Told to stop, it no
    /// longer runs, but until it has ended it keeps what it has open: the
    /// light the GPU, which the greeter then did not get (24.12.).
    pub fn has_ended(&self, path: &str) -> bool {
        !matches!(
            self.property(path, UNIT, "ActiveState").as_deref(),
            Some("active" | "activating" | "reloading" | "refreshing" | "deactivating")
        )
    }

    /// Tells systemd or logind to do something whose answer nothing here
    /// waits for: a service that answers late (25 s at most, sd-bus'
    /// default) holds up no one signing in or out. What failed, the journal
    /// says (`ordered`); the bus keeps the order of what was sent.
    fn order(&mut self, to: (&str, &str, &str), member: &str, args: &[Value], what: String) {
        match self.bus.call_async(to, member, args, Wait::Default) {
            Ok(cookie) => self.orders.push((cookie, what)),
            Err(e) => eprintln!("beize-login: {what}: {e}"),
        }
    }

    /// An order's answer.
    pub fn ordered(&mut self, cookie: u64, error: Option<beize_systemd::bus::Error>) {
        let Some(at) = self.orders.iter().position(|(c, _)| *c == cookie) else {
            return;
        };
        let (_, what) = self.orders.swap_remove(at);
        // A greeter not loaded has no start limit to reset.
        if let Some(e) = error.filter(|e| !(what == FORGET_STARTS && e.name == NO_SUCH_UNIT)) {
            eprintln!("beize-login: {what}: {e}");
        }
    }

    /// Follows the state of `unit`: dropped, the following ends.
    pub fn watch(&mut self, unit: &str) -> Option<Following> {
        let path = self.unit_path(unit)?;
        match self.bus.follow_signal(
            Some(SYSTEMD.0),
            Some(&path),
            Some(PROPERTIES),
            Some("PropertiesChanged"),
        ) {
            Ok(following) => Some(Following {
                path,
                _match: following,
            }),
            Err(e) => {
                eprintln!("beize-login: following {unit}: {e}");
                None
            }
        }
    }

    fn unit_path(&self, unit: &str) -> Option<String> {
        let reply = call(&self.bus, SYSTEMD, "LoadUnit", &[Value::str(unit)]).ok()?;
        reply.first()?.as_str().map(str::to_owned)
    }

    /// A unit's property that is a string.
    pub fn property(&self, path: &str, interface: &str, key: &str) -> Option<String> {
        let reply = self
            .bus
            .call(
                SYSTEMD.0,
                path,
                PROPERTIES,
                "Get",
                &[Value::str(interface), Value::str(key)],
            )
            .ok()?;
        reply.first()?.plain().as_str().map(str::to_owned)
    }

    /// `uid`'s session on seat 0 that a desktop runs in: class user, type
    /// wayland, not closing – not a console login, not one on its way out
    /// (with KillUserProcesses=no logind keeps those, `closing`).
    fn user_session(&self, uid: u32) -> Option<String> {
        let reply = call(&self.bus, LOGIND, "ListSessions", &[]).ok()?;
        let candidates: Vec<String> = reply
            .first()?
            .items()
            .iter()
            .filter_map(|item| {
                let Value::Struct(fields) = item else {
                    return None;
                };
                let mine = fields.get(1)?.as_u64()? == u64::from(uid)
                    && fields.get(3)?.as_str()? == "seat0";
                mine.then(|| fields.first()?.as_str().map(str::to_owned))?
            })
            .collect();
        candidates.into_iter().find_map(|id| {
            let text = |key| {
                self.session_property(&id, key)
                    .and_then(|v| v.plain().as_str().map(str::to_owned))
            };
            let fits = text("Class").as_deref() == Some("user")
                && text("Type").as_deref() == Some("wayland")
                && matches!(text("State").as_deref(), Some("online" | "active"));
            fits.then_some(id)
        })
    }

    fn session_property(&self, id: &str, key: &str) -> Option<Value> {
        let reply = call(&self.bus, LOGIND, "GetSession", &[Value::str(id)]).ok()?;
        let path = reply.first()?.as_str()?.to_owned();
        let reply = self
            .bus
            .call(
                LOGIND.0,
                &path,
                PROPERTIES,
                "Get",
                &[Value::str(LOGIND_SESSION), Value::str(key)],
            )
            .ok()?;
        reply.into_iter().next()
    }

    /// The transient unit of a session: a login like any other – PAM's
    /// account and session, pam_systemd opens it at logind with these
    /// variables, the VT as its TTY (ADR 0036 §1.3).
    fn start_unit(&self, unit: &str, name: &str, slept: Duration, vt: u32) -> Result<(), String> {
        let property =
            |key: &str, value: Value| Value::Struct(vec![Value::str(key), Value::variant(value)]);
        let environment = [
            "XDG_SESSION_TYPE=wayland".to_owned(),
            "XDG_SESSION_CLASS=user".to_owned(),
            "XDG_SEAT=seat0".to_owned(),
            format!("XDG_VTNR={vt}"),
            format!("{SLEPT}={}", slept.as_nanos()),
        ];
        let properties = vec![
            property("Description", Value::str(&format!("Session of {name}"))),
            property("User", Value::str(name)),
            property("PAMName", Value::str(PAM_SESSION)),
            property("TTYPath", Value::str(&format!("/dev/tty{vt}"))),
            property("Environment", Value::strs(&environment)),
            property(
                "ExecStart",
                Value::Array(
                    "(sasb)".into(),
                    vec![Value::Struct(vec![
                        Value::str(SESSION_PROGRAM),
                        Value::strs(&[SESSION_PROGRAM.to_owned()]),
                        Value::Bool(false),
                    ])],
                ),
            ),
            // Its output in the journal, never on the VT.
            property("StandardOutput", Value::str("journal")),
            property("StandardError", Value::str("journal")),
            // Going down, the supervisor stops first (the order of stopping
            // is that of starting, reversed): no greeter for a system on
            // its way out.
            property(
                "Before",
                Value::strs(&[SUPERVISOR_UNIT, DOWN_UNIT].map(str::to_owned)),
            ),
            // Gone once it ended.
            property("CollectMode", Value::str("inactive-or-failed")),
        ];
        call(
            &self.bus,
            SYSTEMD,
            "StartTransientUnit",
            &[
                Value::str(unit),
                Value::str("fail"),
                Value::Array("(sv)".into(), properties),
                Value::Array("(sa(sv))".into(), Vec::new()),
            ],
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    }
}

impl System for Computer {
    type Caller = UnixStream;
    type Following = Following;

    fn person(&self, name: &str) -> Option<u32> {
        uid_of(name).filter(|_| is_person(name))
    }

    fn front(&self) -> Option<u32> {
        vt::active()
            .inspect_err(|e| eprintln!("beize-login: the VT in front: {e}"))
            .ok()
    }

    fn activate(&mut self, vt: u32) {
        if let Err(e) = vt::activate(vt) {
            eprintln!("beize-login: switching to VT {vt}: {e}");
        }
    }

    fn back_to_text(&mut self, vt: u32) {
        if let Err(e) = vt::text(vt) {
            eprintln!("beize-login: VT {vt} back into text mode: {e}");
        }
    }

    fn splash_to_front(&mut self) -> bool {
        // Followed before it is asked for: its end in between is not missed.
        self.splash = self.watch(SPLASH_UNIT);
        let runs = self
            .splash
            .as_ref()
            .is_some_and(|splash| self.runs(&splash.path));
        if !runs {
            self.splash = None;
            return false;
        }
        if let Err(e) = vt::to_front(vt::SPLASH) {
            eprintln!("beize-login: the start's light to the front: {e}");
        }
        true
    }

    fn stop_splash(&mut self) {
        // It is the GPU's master now, so holding it opens none; held, the
        // GPU goes on showing what the light showed last.
        self.hold_gpus();
        self.unit_job("StopUnit", SPLASH_UNIT, "stopping the start's light");
    }

    fn greeter_running(&self) -> bool {
        self.greeter
            .as_ref()
            .is_some_and(|greeter| self.runs(&greeter.path))
    }

    fn start_greeter(&mut self) {
        // VT 1 is ours to put into graphics mode while it is root's: once
        // the greeter's session has it, logind did so (TakeControl) and
        // gave the VT to the greeter's user.
        let ours = fs::metadata(format!("/dev/tty{}", vt::GREETER)).is_ok_and(|tty| tty.uid() == 0);
        if ours && let Err(e) = vt::graphics(vt::GREETER) {
            eprintln!("beize-login: VT 1 into graphics mode: {e}");
        }
        self.unit_job("StartUnit", GREETER_UNIT, "starting the greeter");
    }

    fn stop_greeter(&mut self) {
        self.unit_job("StopUnit", GREETER_UNIT, "stopping the greeter");
        self.forget_greeter_starts();
    }

    fn forget_greeter_starts(&mut self) {
        self.order(
            SYSTEMD,
            "ResetFailedUnit",
            &[Value::str(GREETER_UNIT)],
            FORGET_STARTS.into(),
        );
    }

    fn start_console_login(&mut self) {
        // The console wants the screen: no one holds the GPUs from here on.
        for (name, _) in self.held.drain(..) {
            unstore(&name);
        }
        self.unit_job("StartUnit", CONSOLE_LOGIN, "starting the console's login");
    }

    fn start_session(
        &mut self,
        name: &str,
        slept: Duration,
        taken: &[u32],
    ) -> Result<Unit<Self>, String> {
        let vt = vt::free(taken).map_err(|e| format!("a VT for {name}: {e}"))?;
        vt::graphics(vt).map_err(|e| format!("VT {vt} into graphics mode: {e}"))?;
        let unit = session_unit(name);
        if let Err(e) = self.start_unit(&unit, name, slept, vt) {
            self.back_to_text(vt);
            return Err(format!("starting {unit}: {e}"));
        }
        let Some(following) = self.watch(&unit) else {
            // Unfollowed, its end would go unseen: not opened at all.
            self.unit_job("StopUnit", &unit, &format!("stopping {unit}"));
            self.back_to_text(vt);
            return Err(format!("following {unit}"));
        };
        Ok(Unit {
            unit,
            vt,
            following,
        })
    }

    fn end_session(&mut self, uid: u32) {
        if let Some(id) = self.user_session(uid) {
            self.order(
                LOGIND,
                "TerminateSession",
                &[Value::str(&id)],
                format!("ending session {id}"),
            );
        }
    }

    fn keep(&mut self, unit: &str, phase: Option<Phase>) {
        let mark = phase_mark(unit);
        let text = match phase {
            Some(Phase::Shown) => "shown",
            Some(Phase::Ending) => "ending",
            // What has no mark starts.
            Some(Phase::Starting) | None => {
                let _ = fs::remove_file(mark);
                return;
            }
        };
        if let Err(e) = fs::write(mark, text) {
            eprintln!("beize-login: keeping {unit} {text}: {e}");
        }
    }

    fn answer(&mut self, mut caller: UnixStream, answer: Result<(), &str>) {
        let _ = match answer {
            Ok(()) => write_message(&mut caller, "{\"parameters\":{}}"),
            Err(reason) => write_message(
                &mut caller,
                &error_message(CONTROL, "SessionFailed", reason),
            ),
        };
    }

    /// Opens every GPU not held yet, once its master (a compositor) has it:
    /// a process that opens a GPU without a master becomes its master.
    /// Keeps each in the fd store; lets go of the ones that are gone (held,
    /// an unplugged GPU's device would stay alive in the kernel forever).
    fn hold_gpus(&mut self) {
        self.held.retain(|(name, file)| {
            let there = same_card(name, file);
            if !there {
                eprintln!("beize-login: {name} is gone: let go");
                unstore(name);
            }
            there
        });
        let Ok(entries) = std::fs::read_dir("/dev/dri") else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("card") || self.held.iter().any(|(held, _)| *held == name) {
                continue;
            }
            match File::open(entry.path()) {
                Ok(file) => {
                    drop_master(&file);
                    store(&name, &file);
                    self.held.push((name, file));
                }
                Err(e) => eprintln!("beize-login: holding {name}: {e}"),
            }
        }
    }

    fn started(&mut self) {
        // Once (Type=notify; see beize-login.service).
        if !std::mem::replace(&mut self.told_started, true) {
            // SAFETY: a NUL-ended string sd_notify only reads.
            unsafe { sd_notify(0, c"READY=1".as_ptr()) };
        }
    }

    /// The unit's status, also for the smoke test, which may read it
    /// without rights.
    fn status(&mut self, text: &str) {
        if self.status == text {
            return;
        }
        text.clone_into(&mut self.status);
        if let Ok(line) = std::ffi::CString::new(format!("STATUS={text}")) {
            // SAFETY: a NUL-ended string sd_notify only reads.
            unsafe { sd_notify(0, line.as_ptr()) };
        }
    }

    fn say(&mut self, text: &str) {
        eprintln!("beize-login: {text}");
    }
}

/// The order of `forget_greeter_starts`.
const FORGET_STARTS: &str = "resetting the greeter's start limit";

/// The GPUs held before a restart, back from the fd store: each still the
/// card of its name (the same device number), the others let go. Held all
/// along, a compositor crashing while this supervisor restarts never makes
/// the kernel restore the console (lastclose) – logind keeps its sessions'
/// devices the same way.
fn held_before(stored: Vec<(String, OwnedFd)>) -> Vec<(String, File)> {
    let mut held = Vec::new();
    for (name, fd) in stored {
        let file = File::from(fd);
        if same_card(&name, &file) {
            eprintln!("beize-login: holds {name} from before its restart");
            held.push((name, file));
        } else {
            eprintln!("beize-login: {name} is gone since its restart: let go");
            unstore(&name);
        }
    }
    held
}

/// Whether `file` is still the GPU `/dev/dri/<name>` is: a card unplugged,
/// and another may come under its name.
fn same_card(name: &str, file: &File) -> bool {
    let (Ok(held), Ok(now)) = (file.metadata(), fs::metadata(format!("/dev/dri/{name}"))) else {
        return false;
    };
    held.rdev() == now.rdev()
}

/// Keeps a held GPU in systemd's fd store under its name: a restart gets it
/// back (`listeners`), it stays open meanwhile.
fn store(name: &str, file: &File) {
    let Ok(state) = std::ffi::CString::new(format!("FDSTORE=1\nFDNAME={name}")) else {
        return;
    };
    let fd = std::os::fd::AsRawFd::as_raw_fd(file);
    // SAFETY: a NUL-ended string and one open fd, both only read.
    if unsafe { sd_pid_notify_with_fds(0, 0, state.as_ptr(), &fd, 1) } <= 0 {
        eprintln!("beize-login: {name} not in the fd store: a restart lets it go");
    }
}

/// Takes a GPU that is gone out of the fd store.
fn unstore(name: &str) {
    if let Ok(state) = std::ffi::CString::new(format!("FDSTOREREMOVE=1\nFDNAME={name}")) {
        // SAFETY: a NUL-ended string sd_notify only reads.
        unsafe { sd_notify(0, state.as_ptr()) };
    }
}

/// Gives up being the GPU's master, should this process have become it
/// after all (DRM_IOCTL_DROP_MASTER).
fn drop_master(file: &File) {
    const DRM_IOCTL_DROP_MASTER: std::ffi::c_ulong = 0x641f;
    unsafe extern "C" {
        fn ioctl(fd: c_int, request: std::ffi::c_ulong, ...) -> c_int;
    }
    let fd: OwnedFd = match file.as_fd().try_clone_to_owned() {
        Ok(fd) => fd,
        Err(_) => return,
    };
    // SAFETY: an open GPU; the ioctl takes no argument and fails harmlessly
    // (EINVAL) when this process is not the master.
    unsafe { ioctl(std::os::fd::AsRawFd::as_raw_fd(&fd), DRM_IOCTL_DROP_MASTER) };
}

/// A new session's unit: the name, and the time since boot – never the
/// name of a unit of the same account still on its way out.
fn session_unit(name: &str) -> String {
    let since_boot = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
    let ms = since_boot.tv_sec * 1000 + since_boot.tv_nsec / 1_000_000;
    format!("{SESSION_UNITS}{name}-{ms}.service")
}

/// The mark of where a session is.
pub fn phase_mark(unit: &str) -> String {
    format!("{PHASES}/{unit}")
}

pub fn call(
    bus: &Bus,
    (destination, path, interface): (&str, &str, &str),
    member: &str,
    args: &[Value],
) -> Result<Vec<Value>, beize_systemd::bus::Error> {
    bus.call(destination, path, interface, member, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_unit_names_its_account() {
        let unit = session_unit("anna-lena");
        assert!(unit.starts_with("beize-session-anna-lena-"), "{unit}");
        assert_eq!(crate::name_of_unit(&unit), Some("anna-lena"));
    }
}

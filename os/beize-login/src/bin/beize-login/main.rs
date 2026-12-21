//! `beize-login` – the supervisor of the screen between power-on and the
//! desktop (ADR 0036 §1.2), like GDM's daemon: root, always running, small.
//!
//! - It starts the greeter (`beize-greeter.service`, a session of class
//!   greeter on VT 1) and brings it back whenever no session is shown. If
//!   the greeter cannot start at all, the console's login takes VT 1 (it
//!   conflicts with this unit, which then stops): never a black screen
//!   without a way in.
//! - `beize-login-auth` asks it to open an account's session once PAM
//!   allowed it (`OpenSession`, root only): a transient unit that is a login
//!   like any other (`PAMName=beize-session`, its own VT), which runs
//!   `beize-session`. It puts the VT into graphics mode, so the console
//!   never shows, but switches to it only once the session's compositor is
//!   prepared in the background (`Prepared`: GPU, shell): until then the
//!   greeter stays in front, alive. It answers once the compositor shows
//!   its first frame (`Ready`) and only then stops the greeter. If the
//!   session ends before, the greeter is still there. An
//!   account signed in already is switched to, and the greeter goes once
//!   that desktop shows again; one starting is waited for; one logging out
//!   ends first – an account never has two sessions, which would share its
//!   one service manager and so its one desktop.
//! - Logging out (`Logout`, from the session's own shell) switches first and
//!   ends after: the greeter starts on VT 1, comes to the front once it is
//!   prepared – the desktop stays alive until then –, and once it shows,
//!   logind ends the session. A session not in front ends at once.
//! - A compositor whose lock screen keeps failing asks the greeter to
//!   unlock (`LockBroken`, ADR 0036 §1.5): the greeter comes to the front,
//!   and the account signing in there unlocks its session, answered on that
//!   same connection, held open until then.
//! - Compositors say `Prepared`, `Ready` and `LockBroken` and shells
//!   `Logout` on the session socket. Only
//!   a user's own compositor or shell counts (`peer`); the user it runs as
//!   comes from the kernel (SO_PEERCRED) in the system's user namespace – not
//!   in the compositor's, where root would be 65534.
//! - It holds every GPU open, without being its master: the last process
//!   closing a GPU makes the kernel restore the console with a mode set.
//!   systemd keeps them over its restarts (the fd store); a GPU that is
//!   gone it lets go.
//! - A session's end it sees in its unit's state (PropertiesChanged), not
//!   only when systemd forgets the unit – and forgetting alone, as in every
//!   `daemon-reload` and `daemon-reexec`, is no end: only systemd saying the
//!   unit is no more (`NoSuchUnit`) or its state is.
//! - Restarted, it finds what it had: the sessions by their units, where
//!   each was by a mark in `/run/beize-login/sessions` (kept over a restart,
//!   `RuntimeDirectory=`): `shown` once its desktop showed, `ending` once it
//!   logs out, none while it starts. A unit's state cannot say it – the
//!   session's unit is active from its first moment.
//! - The sessions' units are ordered before it: going down, it stops first
//!   and never brings the greeter back to a system on its way out.
//!
//! systemd passes its sockets (`beize-login-control.socket`,
//! `beize-login-session.socket`), named by `FileDescriptorName=`.

mod vt;

use std::ffi::{CStr, c_char, c_int};
use std::fs::{self, File};
use std::io;
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use beize_login::{CONTROL, GREETER_USER, MAX_MESSAGE, SESSION, is_person, peer, uid_of};
use beize_systemd::bus::{Bus, Event, Match, Value, Wait};
use beize_varlink::json::Json;
use beize_varlink::{error_message, read_message, write_message};
use rustix::event::{PollFd, PollFlags, poll};

const SYSTEMD: (&str, &str, &str) = (
    "org.freedesktop.systemd1",
    "/org/freedesktop/systemd1",
    "org.freedesktop.systemd1.Manager",
);
const LOGIND: (&str, &str, &str) = (
    "org.freedesktop.login1",
    "/org/freedesktop/login1",
    "org.freedesktop.login1.Manager",
);
const UNIT: &str = "org.freedesktop.systemd1.Unit";
const SERVICE: &str = "org.freedesktop.systemd1.Service";
/// systemd's answer for a unit it does not have loaded.
const NO_SUCH_UNIT: &str = "org.freedesktop.systemd1.NoSuchUnit";
const LOGIND_SESSION: &str = "org.freedesktop.login1.Session";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const GREETER_UNIT: &str = "beize-greeter.service";
/// The console's login on VT 1: what takes over if the greeter cannot.
const CONSOLE_LOGIN: &str = "getty@tty1.service";
/// Sessions' units: `beize-session-<name>-<n>.service`.
const SESSION_UNITS: &str = "beize-session-";
/// What a session runs, as a login on the console ran it (ADR 0027 §6).
const SESSION_PROGRAM: &str = "/usr/bin/beize-session";
/// /usr/lib/pam.d/beize-session: account and session only; the password
/// was checked by `beize-login-auth`.
const PAM_SESSION: &str = "beize-session";
/// Its own unit: the sessions' units are ordered before it.
const SUPERVISOR_UNIT: &str = "beize-login.service";
/// Where each session is, a file each named for its unit holding its
/// phase: what a restart must not forget (RuntimeDirectory= of
/// beize-login.service).
const PHASES: &str = "/run/beize-login/sessions";

/// How long a compositor's connection may take to say what it wants.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// Connections on the session socket at once per user: no one floods the
/// supervisor.
const CONNECTIONS_PER_USER: usize = 4;

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_notify(unset_environment: c_int, state: *const c_char) -> c_int;
    fn sd_listen_fds_with_names(unset_environment: c_int, names: *mut *mut *mut c_char) -> c_int;
    fn sd_pid_notify_with_fds(
        pid: c_int,
        unset_environment: c_int,
        state: *const c_char,
        fds: *const c_int,
        n_fds: u32,
    ) -> c_int;
}

/// The first fd systemd passes.
const SD_LISTEN_FDS_START: c_int = 3;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("beize-login: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Where a session's desktop is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// Its desktop does not show yet.
    Starting,
    Shown,
    /// Logging out: ended once the greeter shows, or at once when it is not
    /// in front.
    Ending,
}

/// A session this supervisor opened (or found, after a restart).
struct Session {
    name: String,
    uid: u32,
    unit: String,
    /// The unit's object path, whose PropertiesChanged say how it is.
    path: String,
    vt: u32,
    phase: Phase,
    /// `beize-login-auth`s waiting until the desktop shows.
    waiting: Vec<UnixStream>,
    /// Its compositor, whose lock screen keeps failing: it hears once the
    /// account signed in at the greeter (`lock_broken`).
    unlocking: Option<UnixStream>,
    /// Its PropertiesChanged come for as long as it is here.
    _following: Match,
}

/// What a connection on the session socket asked, by whom.
enum Asked {
    /// A user's compositor is prepared while its session is not in front.
    Prepared { uid: u32 },
    /// A compositor shows (`compositor`: it is the user's compositor).
    Ready { uid: u32, compositor: bool },
    /// The greeter's compositor has no screen to show on.
    NoScreen { uid: u32 },
    /// The user's shell asks to log out.
    Logout { uid: u32 },
    /// A user's compositor whose lock screen keeps failing asks the
    /// greeter to unlock; `stream` hears once it did.
    LockBroken { uid: u32, stream: UnixStream },
}

/// Fields drop in order: the matches before the bus.
struct Supervisor {
    sessions: Vec<Session>,
    /// The greeter's unit path and the following of its state.
    greeter: Option<(String, Match)>,
    /// Sign-ins of an account whose session is still logging out: opened
    /// once that one ended.
    pending: Vec<(String, UnixStream)>,
    /// The GPUs, held open (see the module's doc).
    held: Vec<(String, File)>,
    /// The greeter shows on VT 1 now.
    greeter_shown: bool,
    greeter_uid: u32,
    /// The GPUs' chain while one may still start: the greeter waits for it,
    /// never taking the firmware's picture while the GPU's driver comes
    /// (as GDM, `udev_is_settled`). Gone once none starts.
    gpus: Option<beize_devices::Watch>,
    /// The greeter is to come once no GPU starts any more.
    greeter_waits: bool,
    /// systemd knows how the start ended (`started`).
    told_started: bool,
    bus: Bus,
    /// What was ordered (`order`) and is not answered yet, by its cookie.
    orders: Vec<(u64, String)>,
}

fn run() -> Result<(), String> {
    let (control, session, stored) = listeners()?;
    let mut bus = Bus::system()?;
    call(&bus, SYSTEMD, "Subscribe", &[]).map_err(|e| format!("following systemd: {e}"))?;
    bus.match_signal(
        Some(SYSTEMD.0),
        Some(SYSTEMD.1),
        Some(SYSTEMD.2),
        Some("UnitRemoved"),
    )?;
    let greeter_uid = uid_of(GREETER_USER).ok_or(format!("there is no user {GREETER_USER}"))?;
    let mut supervisor = Supervisor {
        sessions: Vec::new(),
        greeter: None,
        pending: Vec::new(),
        held: held_before(stored),
        greeter_shown: false,
        greeter_uid,
        gpus: Some(beize_devices::watch()),
        greeter_waits: false,
        told_started: false,
        bus,
        orders: Vec::new(),
    };
    // Who starts it wants a greeter: four tries anew, also after the
    // console's login had taken over.
    supervisor.forget_greeter_starts();
    // Asked before anything wants the greeter.
    supervisor.gpus_turn();
    supervisor.greeter = supervisor.watch(GREETER_UNIT);
    supervisor.adopt();

    // The session socket's connections are read on threads of their own:
    // a slow or silent caller never holds up the rest. They hand what was
    // asked to this thread and wake it through `waker`.
    let (asked_tx, asked_rx) = mpsc::channel();
    let (waker, woken) = UnixStream::pair().map_err(|e| format!("a waker: {e}"))?;
    let counts = Arc::new(Mutex::new(Vec::<(u32, usize)>::new()));
    loop {
        let gpus_wait = supervisor
            .gpus
            .as_ref()
            .and_then(beize_devices::Watch::timeout);
        let wait = [supervisor.bus.timeout(), gpus_wait]
            .into_iter()
            .flatten()
            .min()
            .map(|d| rustix::time::Timespec {
                tv_sec: i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
                tv_nsec: i64::from(d.subsec_nanos()),
            });
        let mut bus_flags = PollFlags::IN;
        if supervisor.bus.wants_write() {
            bus_flags |= PollFlags::OUT;
        }
        let ready = {
            let bus = supervisor.bus.fd().ok_or("the system bus is gone")?;
            let mut fds = vec![
                PollFd::new(&control, PollFlags::IN),
                PollFd::new(&session, PollFlags::IN),
                PollFd::new(&woken, PollFlags::IN),
                PollFd::new(&bus, bus_flags),
            ];
            if let Some(gpus) = supervisor.gpus.as_ref().and_then(beize_devices::Watch::fd) {
                fds.push(PollFd::from_borrowed_fd(gpus, PollFlags::IN));
            }
            match poll(&mut fds, wait.as_ref()) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(format!("waiting: {e}")),
            }
            [fds[0].revents(), fds[1].revents(), fds[2].revents()]
        };
        supervisor.gpus_turn();
        if ready[0].contains(PollFlags::IN)
            && let Ok((stream, _)) = control.accept()
        {
            supervisor.control(stream);
        }
        if ready[1].contains(PollFlags::IN)
            && let Ok((stream, _)) = session.accept()
        {
            serve(stream, &asked_tx, &waker, &counts);
        }
        if ready[2].contains(PollFlags::IN) {
            let mut byte = [0u8; 64];
            let _ = io::Read::read(&mut &woken, &mut byte);
        }
        supervisor.asked(&asked_rx);
        let events = supervisor
            .bus
            .process()
            .map_err(|e| format!("the system bus: {e}"))?;
        for event in events {
            let signal = match event {
                Event::Signal(signal) => signal,
                Event::Reply { cookie, result } => {
                    supervisor.ordered(cookie, result.err());
                    continue;
                }
                Event::Call(_) => continue,
            };
            match signal.member.as_str() {
                "UnitRemoved" => {
                    if let Some(unit) = signal.args.first().and_then(Value::as_str) {
                        supervisor.unit_gone(unit);
                    }
                }
                "PropertiesChanged" => supervisor.unit_changed(&signal.path),
                _ => {}
            }
        }
    }
}

/// The two sockets systemd passed, by their names, and the GPUs it kept in
/// the fd store over a restart (`card1`, …; see `hold_gpus`).
#[allow(clippy::type_complexity)]
fn listeners() -> Result<(UnixListener, UnixListener, Vec<(String, OwnedFd)>), String> {
    let mut names: *mut *mut c_char = std::ptr::null_mut();
    // SAFETY: a valid out pointer; the names stay ours (a strv, freed with
    // the process – read once).
    let count = unsafe { sd_listen_fds_with_names(1, &mut names) };
    if count < 0 || names.is_null() {
        return Err("systemd passed no sockets".into());
    }
    let mut control = None;
    let mut session = None;
    let mut stored = Vec::new();
    for i in 0..count {
        // SAFETY: `count` names, each NUL-ended.
        let name = unsafe { CStr::from_ptr(*names.add(i as usize)) };
        // SAFETY: systemd passed this fd to us alone: a listening socket,
        // or a GPU from the fd store.
        let fd = unsafe { OwnedFd::from_raw_fd(SD_LISTEN_FDS_START + i) };
        match name.to_bytes() {
            b"control" => control = Some(UnixListener::from(fd)),
            b"session" => session = Some(UnixListener::from(fd)),
            gpu if gpu.starts_with(b"card") => {
                stored.push((name.to_string_lossy().into_owned(), fd));
            }
            _ => {}
        }
    }
    match (control, session) {
        (Some(control), Some(session)) => Ok((control, session, stored)),
        _ => Err("systemd passed not both sockets (control, session)".into()),
    }
}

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

/// Reads one request of a connection on the session socket, on a thread
/// of its own, and hands it over.
fn serve(
    mut stream: UnixStream,
    asked: &Sender<Asked>,
    waker: &UnixStream,
    counts: &Arc<Mutex<Vec<(u32, usize)>>>,
) {
    let Ok(uid) = beize_varlink::peer_uid(&stream) else {
        return;
    };
    {
        let Ok(mut counts) = counts.lock() else {
            return;
        };
        let count = match counts.iter_mut().find(|(u, _)| *u == uid) {
            Some(entry) => entry,
            None => {
                counts.push((uid, 0));
                let last = counts.len() - 1;
                &mut counts[last]
            }
        };
        if count.1 >= CONNECTIONS_PER_USER {
            // Never silent: a Ready dropped here leaves a screen unshown.
            eprintln!(
                "beize-login: uid {uid} has {CONNECTIONS_PER_USER} connections open: refused"
            );
            return;
        }
        count.1 += 1;
    }
    let asked = asked.clone();
    let Ok(waker) = waker.try_clone() else {
        return;
    };
    let counts = Arc::clone(counts);
    let spawned = thread::Builder::new()
        .name("session".into())
        .spawn(move || {
            let _ = stream.set_read_timeout(Some(REQUEST_TIMEOUT));
            if let Ok(Some(request)) = read_message(&mut stream, MAX_MESSAGE) {
                let method = Json::parse(request.expose(), false)
                    .ok()
                    .and_then(|r| beize_varlink::method(r.object(), SESSION).map(str::to_owned));
                let what = match method.as_deref() {
                    Some("Prepared") if peer::runs_in(&stream, uid, &[peer::COMPOSITOR]) => {
                        Ok(Asked::Prepared { uid })
                    }
                    Some("Ready") => Ok(Asked::Ready {
                        uid,
                        compositor: peer::runs_in(&stream, uid, &[peer::COMPOSITOR]),
                    }),
                    Some("NoScreen") if peer::runs_in(&stream, uid, &[peer::COMPOSITOR]) => {
                        Ok(Asked::NoScreen { uid })
                    }
                    // From the desktop: its shell's Beize menu (or the
                    // compositor). Refused, the shell asks logind itself.
                    Some("Logout")
                        if peer::runs_in(&stream, uid, &[peer::SHELL, peer::COMPOSITOR]) =>
                    {
                        Ok(Asked::Logout { uid })
                    }
                    Some("Logout") => Err(error_message(SESSION, "NotAllowed", "")),
                    // Answered once the greeter unlocked (`lock_broken`).
                    Some("LockBroken") if peer::runs_in(&stream, uid, &[peer::COMPOSITOR]) => {
                        match stream.try_clone() {
                            Ok(stream) => Ok(Asked::LockBroken { uid, stream }),
                            Err(_) => Err(error_message(SESSION, "Failed", "")),
                        }
                    }
                    Some("LockBroken") => Err(error_message(SESSION, "NotAllowed", "")),
                    _ => Err(error_message("org.varlink.service", "MethodNotFound", "")),
                };
                let later = matches!(what, Ok(Asked::LockBroken { .. }));
                let reply = match what {
                    Ok(what) => {
                        let _ = asked.send(what);
                        let _ = io::Write::write(&mut &waker, &[1]);
                        "{\"parameters\":{}}".to_owned()
                    }
                    Err(error) => error,
                };
                if !later {
                    let _ = write_message(&mut stream, &reply);
                }
            }
            if let Ok(mut counts) = counts.lock()
                && let Some(entry) = counts.iter_mut().find(|(u, _)| *u == uid)
            {
                entry.1 = entry.1.saturating_sub(1);
            }
        });
    if spawned.is_err() {
        eprintln!("beize-login: no thread for a request");
    }
}

/// A person's session at logind, as `user_session` finds it.
struct LogindSession {
    id: String,
}

impl Supervisor {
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
    fn ordered(&mut self, cookie: u64, error: Option<beize_systemd::bus::Error>) {
        let Some(at) = self.orders.iter().position(|(c, _)| *c == cookie) else {
            return;
        };
        let (_, what) = self.orders.swap_remove(at);
        // A greeter not loaded has no start limit to reset.
        if let Some(e) = error.filter(|e| !(what == FORGET_STARTS && e.name == NO_SUCH_UNIT)) {
            eprintln!("beize-login: {what}: {e}");
        }
    }

    /// What there is after a (re)start: the sessions of people on seat 0 as
    /// if this supervisor had opened them, each where it was – starting
    /// while its unit starts, logging out where marked so or while its unit
    /// stops – and the greeter in front unless a desktop is. A session whose
    /// unit stops still counts until it has ended: its person signs in again
    /// only then (`open_session`), never into a second session beside it.
    fn adopt(&mut self) {
        let units: Vec<String> = call(
            &self.bus,
            SYSTEMD,
            "ListUnitsByPatterns",
            &[
                Value::strs(&["active", "activating", "deactivating"].map(str::to_owned)),
                Value::strs(&[format!("{SESSION_UNITS}*.service")]),
            ],
        )
        .ok()
        .and_then(|reply| {
            let list = reply.into_iter().next()?;
            Some(
                list.items()
                    .iter()
                    .filter_map(|item| match item {
                        Value::Struct(fields) => fields.first()?.as_str().map(str::to_owned),
                        _ => None,
                    })
                    .collect(),
            )
        })
        .unwrap_or_default();
        for unit in units {
            let Some(name) = name_of_unit(&unit) else {
                continue;
            };
            let Some(uid) = uid_of(name).filter(|_| is_person(name)) else {
                continue;
            };
            let Some((path, following)) = self.watch(&unit) else {
                continue;
            };
            // Read once it is followed: an end between the list and here
            // would go unseen.
            let state = self.property(&path, UNIT, "ActiveState");
            if matches!(state.as_deref(), Some("inactive" | "failed")) {
                continue;
            }
            let vt = self
                .property(&path, SERVICE, "TTYPath")
                .and_then(|tty| tty.strip_prefix("/dev/tty")?.parse().ok())
                .unwrap_or(0);
            let phase = if state.as_deref() == Some("deactivating") {
                Phase::Ending
            } else {
                match fs::read_to_string(phase_mark(&unit)).as_deref() {
                    Ok("shown") => Phase::Shown,
                    Ok("ending") => Phase::Ending,
                    _ => Phase::Starting,
                }
            };
            eprintln!("beize-login: {name}'s session is there ({unit}, {phase:?})");
            self.sessions.push(Session {
                name: name.to_owned(),
                uid,
                unit,
                path,
                vt,
                phase,
                waiting: Vec::new(),
                unlocking: None,
                _following: following,
            });
        }
        // Marks of sessions that ended while it was not running.
        if let Ok(marks) = fs::read_dir(PHASES) {
            for mark in marks.flatten() {
                let unit = mark.file_name();
                if !self.sessions.iter().any(|s| *s.unit == *unit) {
                    let _ = fs::remove_file(mark.path());
                }
            }
        }
        // A compositor has each GPU in use: holding it now opens no master.
        self.hold_gpus();
        let front = vt::active().ok();
        self.greeter_shown = front == Some(vt::GREETER) && self.greeter_running();
        let shown_in_front = self
            .sessions
            .iter()
            .find(|s| s.phase == Phase::Shown && front == Some(s.vt))
            .map(|s| s.name.clone());
        // One starting: whether it said it is prepared is not known (it may
        // have before this restart). Its desktop comes to the front – a
        // compositor in front shows unprepared, too – and the greeter goes
        // once it shows (Logik A3: before, the greeter came, and its stop
        // left VT 1 dead in front).
        let starting = self
            .sessions
            .iter()
            .find(|s| s.phase == Phase::Starting && s.vt != 0)
            .map(|s| (s.name.clone(), s.vt));
        if self.greeter_shown && starting.is_none() {
            status("the greeter shows");
            self.started();
            self.end_logged_out();
        } else if let Some(name) = shown_in_front {
            status(&format!("{name}'s desktop shows"));
            self.started();
            self.stop_greeter();
        } else if let Some((name, vt)) = starting {
            status(&format!("{name}'s desktop starts"));
            self.greeter_shown = false;
            if front != Some(vt)
                && let Err(e) = vt::activate(vt)
            {
                eprintln!("beize-login: switching to VT {vt}: {e}");
            }
        } else {
            // Nothing shows, or one logging out does: the greeter comes,
            // and then it ends.
            self.show_greeter();
        }
    }

    /// Follows the state of `unit`: its path and the match, which ends the
    /// following when dropped.
    fn watch(&mut self, unit: &str) -> Option<(String, Match)> {
        let path = self.unit_path(unit)?;
        match self.bus.follow_signal(
            Some(SYSTEMD.0),
            Some(&path),
            Some(PROPERTIES),
            Some("PropertiesChanged"),
        ) {
            Ok(following) => Some((path, following)),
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
    fn property(&self, path: &str, interface: &str, key: &str) -> Option<String> {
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

    fn greeter_running(&self) -> bool {
        self.greeter.as_ref().is_some_and(|(path, _)| {
            matches!(
                self.property(path, UNIT, "ActiveState").as_deref(),
                Some("active" | "activating" | "reloading")
            )
        })
    }

    /// `uid`'s session on seat 0 that a desktop runs in: class user, type
    /// wayland, not closing – not a console login, not one on its way out
    /// (with KillUserProcesses=no logind keeps those, `closing`).
    fn user_session(&self, uid: u32) -> Option<LogindSession> {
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
            fits.then_some(LogindSession { id })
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

    /// A request of `beize-login-auth` (root only, by the socket's mode).
    fn control(&mut self, mut stream: UnixStream) {
        let _ = stream.set_read_timeout(Some(REQUEST_TIMEOUT));
        let request = match read_message(&mut stream, MAX_MESSAGE) {
            Ok(Some(request)) => request,
            _ => return,
        };
        let Ok(request) = Json::parse(request.expose(), false) else {
            return;
        };
        let object = request.object();
        let name = object
            .object("parameters")
            .and_then(|p| p.str("name"))
            .map(str::to_owned);
        match (beize_varlink::method(object, CONTROL), name) {
            (Some("OpenSession"), Some(name)) => self.open_session(&name, stream),
            _ => {
                let _ = write_message(
                    &mut stream,
                    &error_message("org.varlink.service", "InvalidParameter", ""),
                );
            }
        }
    }

    /// Opens `name`'s session – or switches to it if it is there, waits for
    /// it if it starts, opens it after if it is logging out; `waiting`
    /// hears once its desktop shows.
    fn open_session(&mut self, name: &str, mut waiting: UnixStream) {
        let Some(uid) = uid_of(name).filter(|_| is_person(name)) else {
            return failed(&mut waiting, &format!("{name} is no person's account"));
        };
        if let Some(at) = self.sessions.iter().position(|s| s.uid == uid) {
            match self.sessions[at].phase {
                Phase::Ending => {
                    eprintln!("beize-login: {name} signs in once the session before has ended");
                    self.pending.push((name.to_owned(), waiting));
                }
                // It comes to the front once prepared (found starting after
                // a restart, it already is).
                Phase::Starting => self.sessions[at].waiting.push(waiting),
                Phase::Shown => {
                    // Signed in already: back to that desktop, as macOS
                    // does. Its compositor says Ready once it shows again;
                    // only then does the greeter go (logind's switch is
                    // asynchronous).
                    let Some(found) = self.user_session(uid) else {
                        return failed(&mut waiting, &format!("{name}'s session is not at logind"));
                    };
                    eprintln!("beize-login: back to {name}'s session {}", found.id);
                    // Locked with a lock screen that keeps failing: it may
                    // unlock now, before it is in front again.
                    if let Some(mut unlocking) = self.sessions[at].unlocking.take() {
                        match write_message(&mut unlocking, "{\"parameters\":{}}") {
                            Ok(()) => eprintln!("beize-login: {name}'s session unlocks"),
                            Err(e) => eprintln!("beize-login: unlocking {name}'s session: {e}"),
                        }
                    }
                    match call(
                        &self.bus,
                        LOGIND,
                        "ActivateSession",
                        &[Value::str(&found.id)],
                    ) {
                        Ok(_) => self.sessions[at].waiting.push(waiting),
                        Err(e) => failed(&mut waiting, &format!("switching to {}: {e}", found.id)),
                    }
                }
            }
            return;
        }
        let taken: Vec<u32> = self.sessions.iter().map(|s| s.vt).collect();
        let vt = match vt::free(&taken) {
            Ok(vt) => vt,
            Err(e) => return failed(&mut waiting, &format!("a VT for {name}: {e}")),
        };
        if let Err(e) = vt::graphics(vt) {
            return failed(&mut waiting, &format!("VT {vt} into graphics mode: {e}"));
        }
        let unit = session_unit(name);
        if let Err(e) = self.start_session(&unit, name, vt) {
            back_to_text(vt);
            return failed(&mut waiting, &format!("starting {unit}: {e}"));
        }
        eprintln!("beize-login: {name}'s session starts on VT {vt} ({unit})");
        let Some((path, following)) = self.watch(&unit) else {
            // Unfollowed, its end would go unseen: not opened at all.
            self.order(
                SYSTEMD,
                "StopUnit",
                &[Value::str(&unit), Value::str("replace")],
                format!("stopping {unit}"),
            );
            back_to_text(vt);
            return failed(&mut waiting, &format!("following {unit}"));
        };
        // Its VT comes to the front once its desktop is prepared
        // (`prepared`); the greeter stays until then.
        status(&format!("{name}'s desktop starts"));
        self.sessions.push(Session {
            name: name.to_owned(),
            uid,
            unit,
            path,
            vt,
            phase: Phase::Starting,
            waiting: vec![waiting],
            unlocking: None,
            _following: following,
        });
    }

    /// The transient unit of a session: a login like any other – PAM's
    /// account and session, pam_systemd opens it at logind with these
    /// variables, the VT as its TTY (ADR 0036 §1.3).
    fn start_session(&self, unit: &str, name: &str, vt: u32) -> Result<(), String> {
        let property =
            |key: &str, value: Value| Value::Struct(vec![Value::str(key), Value::variant(value)]);
        let environment = [
            "XDG_SESSION_TYPE=wayland".to_owned(),
            "XDG_SESSION_CLASS=user".to_owned(),
            "XDG_SEAT=seat0".to_owned(),
            format!("XDG_VTNR={vt}"),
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
            property("Before", Value::strs(&[SUPERVISOR_UNIT.to_owned()])),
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

    /// What the session socket's threads handed over.
    fn asked(&mut self, asked: &Receiver<Asked>) {
        while let Ok(what) = asked.try_recv() {
            match what {
                Asked::Prepared { uid } => self.prepared(uid),
                Asked::Ready {
                    compositor: false,
                    uid,
                } => {
                    eprintln!("beize-login: Ready from uid {uid}, not its compositor: ignored");
                }
                Asked::Ready { uid, .. } if uid == self.greeter_uid => self.greeter_shows(),
                Asked::Ready { uid, .. } => self.desktop_shows(uid),
                Asked::NoScreen { uid } if uid == self.greeter_uid => {
                    eprintln!("beize-login: no screen is connected: the greeter waits for one");
                    status("no screen is connected");
                    self.started();
                    // Behind a desktop logging out, as prepared as it gets.
                    self.prepared(uid);
                }
                Asked::NoScreen { .. } => {}
                Asked::Logout { uid } => self.log_out(uid),
                Asked::LockBroken { uid, stream } => self.lock_broken(uid, stream),
            }
        }
    }

    /// `uid`'s compositor is prepared behind what is in front: its VT comes
    /// to the front now – a desktop starting, or the greeter behind a
    /// desktop logging out (ADR 0036 §1.4, "erst vorbereiten, dann
    /// umschalten").
    ///
    /// The greeter comes to the front unless a desktop that is not logging
    /// out is there – by what is in front now, not by what was asked
    /// before: a desktop that ended while the greeter prepared (logged out,
    /// crashed) leaves its VT, and a switch asked for at that moment the
    /// kernel may drop (the VT's owner just went); the greeter's word then
    /// still brings it to the front.
    fn prepared(&mut self, uid: u32) {
        let vt =
            if uid == self.greeter_uid {
                let front = vt::active().ok();
                // A desktop whose lock screen keeps failing wants it in front.
                if let Some(shown) = self.sessions.iter().find(|s| {
                    s.phase == Phase::Shown && front == Some(s.vt) && s.unlocking.is_none()
                }) {
                    eprintln!(
                        "beize-login: the greeter is prepared; {}'s desktop stays in front",
                        shown.name
                    );
                    return;
                }
                eprintln!("beize-login: the greeter is prepared");
                vt::GREETER
            } else {
                let Some(session) = self
                    .sessions
                    .iter()
                    .find(|s| s.uid == uid && s.phase == Phase::Starting)
                else {
                    return;
                };
                eprintln!("beize-login: {}'s desktop is prepared", session.name);
                session.vt
            };
        if vt::active().is_ok_and(|front| front == vt) {
            return;
        }
        if let Err(e) = vt::activate(vt) {
            eprintln!("beize-login: switching to VT {vt}: {e}");
            return;
        }
        // A desktop in front now; the greeter is shown once it says so.
        self.greeter_shown = false;
    }

    fn greeter_shows(&mut self) {
        eprintln!("beize-login: the greeter shows");
        status("the greeter shows");
        self.greeter_shown = true;
        self.started();
        self.forget_greeter_starts();
        self.hold_gpus();
        self.end_logged_out();
    }

    /// What counts towards the greeter's start limit is a greeter that
    /// never shows, not signing out often, nor one that went on purpose
    /// (every start counts, the supervisor's own too).
    fn forget_greeter_starts(&mut self) {
        self.order(
            SYSTEMD,
            "ResetFailedUnit",
            &[Value::str(GREETER_UNIT)],
            FORGET_STARTS.into(),
        );
    }

    /// Tells systemd, once, that the start ended well (Type=notify; see
    /// beize-login.service).
    fn started(&mut self) {
        if !std::mem::replace(&mut self.told_started, true) {
            // SAFETY: a NUL-ended string sd_notify only reads.
            unsafe { sd_notify(0, c"READY=1".as_ptr()) };
        }
    }

    /// Logging out: switched, now the sessions end.
    fn end_logged_out(&mut self) {
        let ending: Vec<u32> = self
            .sessions
            .iter()
            .filter(|s| s.phase == Phase::Ending)
            .map(|s| s.uid)
            .collect();
        for uid in ending {
            self.terminate(uid);
        }
    }

    /// `uid`'s compositor shows: the desktop starting, or one switched back
    /// to. Its waiting sign-ins hear it, and the greeter goes.
    fn desktop_shows(&mut self, uid: u32) {
        self.hold_gpus();
        let Some(session) = self.sessions.iter_mut().find(|s| {
            s.uid == uid
                && (s.phase == Phase::Starting
                    || (s.phase == Phase::Shown && !s.waiting.is_empty()))
        }) else {
            return;
        };
        eprintln!("beize-login: {}'s desktop shows", session.name);
        status(&format!("{}'s desktop shows", session.name));
        session.phase = Phase::Shown;
        mark(&session.unit, Phase::Shown);
        for mut waiting in session.waiting.drain(..) {
            let _ = write_message(&mut waiting, "{\"parameters\":{}}");
        }
        self.greeter_shown = false;
        self.started();
        self.stop_greeter();
    }

    /// `uid` logs out: switch first, end after (ADR 0036 §1.4) – a session
    /// not in front ends at once, no one sees it go.
    fn log_out(&mut self, uid: u32) {
        let Some(session) = self.sessions.iter_mut().find(|s| s.uid == uid) else {
            // Not a session of ours (a console login): logind ends it.
            self.terminate(uid);
            return;
        };
        if session.phase == Phase::Ending {
            // Asked twice (a second click while the greeter prepares): it
            // ends once the greeter shows, not before – ended now, its
            // desktop would leave the screen before the greeter is there.
            eprintln!("beize-login: {} logs out already", session.name);
            return;
        }
        eprintln!("beize-login: {} logs out", session.name);
        session.phase = Phase::Ending;
        for mut waiting in session.waiting.drain(..) {
            let _ = write_message(
                &mut waiting,
                &error_message(CONTROL, "SessionFailed", "the session logged out"),
            );
        }
        mark(&session.unit, Phase::Ending);
        let in_front = vt::active().map_or(true, |vt| vt == session.vt);
        if self.greeter_shown || !in_front {
            self.terminate(uid);
        } else {
            self.show_greeter();
        }
    }

    /// `uid`'s lock screen keeps failing (ADR 0036 §1.5, "Rückweg"): the
    /// greeter comes to the front, and once the account signs in there with
    /// its password, its compositor hears that it may unlock and the
    /// desktop is switched back to, as any session signed in already is
    /// (`open_session`). Signing in is unlocking: the same password, the same
    /// PAM and the same limit on guessing.
    fn lock_broken(&mut self, uid: u32, stream: UnixStream) {
        let Some(session) = self
            .sessions
            .iter_mut()
            .find(|s| s.uid == uid && s.phase == Phase::Shown)
        else {
            // Nothing to unlock: the compositor asks again.
            return;
        };
        eprintln!(
            "beize-login: {}'s lock screen keeps failing: the greeter unlocks",
            session.name
        );
        session.unlocking = Some(stream);
        self.show_greeter();
    }

    /// Ends `uid`'s desktop session at logind.
    fn terminate(&mut self, uid: u32) {
        let Some(found) = self.user_session(uid) else {
            return;
        };
        self.order(
            LOGIND,
            "TerminateSession",
            &[Value::str(&found.id)],
            format!("ending session {}", found.id),
        );
    }

    /// A followed unit's properties changed: a session that ended, or the
    /// greeter that cannot start.
    fn unit_changed(&mut self, path: &str) {
        if self.greeter.as_ref().is_some_and(|(p, _)| p == path) {
            // Only systemd giving up on it counts: a greeter stopped on
            // purpose may end `failed` too (stopped before it started).
            if self.property(path, UNIT, "ActiveState").as_deref() == Some("failed")
                && self.property(path, SERVICE, "Result").as_deref() == Some("start-limit-hit")
            {
                self.greeter_failed();
            }
            return;
        }
        let Some(unit) = self
            .sessions
            .iter()
            .find(|s| s.path == path)
            .map(|s| s.unit.clone())
        else {
            return;
        };
        if matches!(
            self.property(path, UNIT, "ActiveState").as_deref(),
            Some("inactive" | "failed")
        ) {
            self.session_ended(&unit);
        }
    }

    /// systemd forgot a unit: a session's, if it ended unseen. Forgetting
    /// is not ending: `daemon-reload` and `daemon-reexec` send UnitRemoved
    /// for every unit and load them again, running ones included. Only
    /// systemd saying there is no such unit, or that it is inactive, ends a
    /// session; any other answer (systemd re-executing, the bus busy)
    /// keeps it.
    fn unit_gone(&mut self, unit: &str) {
        if !self.sessions.iter().any(|s| s.unit == unit) {
            return;
        }
        // GetUnit, not LoadUnit: loading a unit that is gone would make a
        // stub of it, which systemd removes again – UnitRemoved once more,
        // round and round.
        let state = match call(&self.bus, SYSTEMD, "GetUnit", &[Value::str(unit)]) {
            Ok(reply) => reply
                .first()
                .and_then(Value::as_str)
                .and_then(|path| self.property(path, UNIT, "ActiveState")),
            Err(e) if e.name == NO_SUCH_UNIT => Some("inactive".to_owned()),
            Err(e) => {
                eprintln!("beize-login: whether {unit} still runs: {e}; kept");
                None
            }
        };
        if matches!(state.as_deref(), Some("inactive" | "failed")) {
            self.session_ended(unit);
        } else if state.is_some() {
            eprintln!("beize-login: systemd forgot {unit} for a moment; it runs on");
        }
    }

    fn session_ended(&mut self, unit: &str) {
        let Some(at) = self.sessions.iter().position(|s| s.unit == unit) else {
            return;
        };
        let session = self.sessions.remove(at);
        let _ = fs::remove_file(phase_mark(&session.unit));
        if session.phase == Phase::Starting {
            // It never showed: back to the greeter, which is still there.
            eprintln!(
                "beize-login: {}'s session ended before it showed",
                session.name
            );
            for mut waiting in session.waiting {
                let _ = write_message(
                    &mut waiting,
                    &error_message(CONTROL, "SessionFailed", "the desktop did not start"),
                );
            }
            if session.vt != 0 {
                back_to_text(session.vt);
            }
            self.show_greeter();
        } else {
            eprintln!("beize-login: {}'s session ended", session.name);
            // Its VT in front means its desktop went away under the person
            // (it crashed or hung): the greeter comes, never a dead VT.
            // Logged out, the greeter is already in front, or another
            // desktop is.
            let in_front = match vt::active() {
                Ok(vt) => vt == session.vt,
                Err(e) => {
                    eprintln!("beize-login: the VT in front: {e}");
                    !self.greeter_shown
                }
            };
            if in_front {
                self.show_greeter();
            }
        }
        // Who signed in meanwhile gets the new session now.
        let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|(name, _)| uid_of(name) == Some(session.uid));
        self.pending = later;
        for (name, waiting) in now {
            self.open_session(&name, waiting);
        }
    }

    /// Follows the GPUs' chain while one may start; once none does (or the
    /// device service does not answer: the login never waits on it), the
    /// greeter comes if it was wanted meanwhile.
    fn gpus_turn(&mut self) {
        let Some(gpus) = &mut self.gpus else {
            return;
        };
        let done = match gpus.take() {
            Ok(Some(chain)) if chain.starting(beize_devices::Kind::Display) => {
                eprintln!("beize-login: the greeter waits while a GPU starts: {chain}");
                false
            }
            Ok(Some(chain)) => {
                eprintln!("beize-login: no GPU starts any more: {chain}");
                true
            }
            Ok(None) => false,
            Err(e) => {
                eprintln!(
                    "beize-login: the device service: {e}; the greeter does not wait for GPUs"
                );
                true
            }
        };
        if done {
            self.gpus = None;
            if std::mem::take(&mut self.greeter_waits) {
                self.show_greeter();
            }
        }
    }

    /// The greeter, on VT 1, in front. Already running, it only comes to
    /// the front. While a GPU starts, once it is up (`gpus_turn`).
    fn show_greeter(&mut self) {
        if self.gpus.is_some() {
            if !self.greeter_waits {
                status("a GPU starts");
            }
            self.greeter_waits = true;
            return;
        }
        // Still shown in front: a desktop that never showed was never
        // switched to (it prepares behind the greeter).
        if self.greeter_shown && vt::active().is_ok_and(|front| front == vt::GREETER) {
            status("the greeter shows");
            return;
        }
        status("the greeter starts");
        // VT 1 is ours to put into graphics mode while it is root's: once
        // the greeter's session has it, logind did so (TakeControl) and
        // gave the VT to the greeter's user.
        let ours = fs::metadata(format!("/dev/tty{}", vt::GREETER)).is_ok_and(|tty| tty.uid() == 0);
        if ours && let Err(e) = vt::graphics(vt::GREETER) {
            eprintln!("beize-login: VT 1 into graphics mode: {e}");
        }
        // A desktop alive in front (one logging out) stays until the
        // greeter is prepared (`prepared`); a greeter running already, or
        // nothing to show in front – a session that ended or never showed,
        // the start –, and VT 1 comes at once.
        let running = self.greeter_running();
        let desktop_in_front =
            vt::active().is_ok_and(|front| self.sessions.iter().any(|s| s.vt == front));
        self.order(
            SYSTEMD,
            "StartUnit",
            &[Value::str(GREETER_UNIT), Value::str("replace")],
            "starting the greeter".into(),
        );
        if desktop_in_front && !running {
            status("the greeter prepares");
            return;
        }
        if let Err(e) = vt::activate(vt::GREETER) {
            eprintln!("beize-login: switching to the greeter: {e}");
        }
    }

    fn stop_greeter(&mut self) {
        self.order(
            SYSTEMD,
            "StopUnit",
            &[Value::str(GREETER_UNIT), Value::str("replace")],
            "stopping the greeter".into(),
        );
        self.forget_greeter_starts();
    }

    /// The greeter cannot start (systemd gave up on it): the console's
    /// login takes VT 1 in its text mode, as in the start without the
    /// desktop. It conflicts with this unit, which stops; sessions keep
    /// running, and a desktop in front stays in front. Whoever is logging
    /// out is ended now.
    fn greeter_failed(&mut self) {
        eprintln!("beize-login: the greeter cannot start; the console's login takes VT 1");
        status("the greeter cannot start");
        self.end_logged_out();
        let front = vt::active().ok();
        let desktop_in_front = self
            .sessions
            .iter()
            .any(|s| s.phase == Phase::Shown && front == Some(s.vt));
        back_to_text(vt::GREETER);
        if !desktop_in_front && let Err(e) = vt::activate(vt::GREETER) {
            eprintln!("beize-login: switching to the console's login: {e}");
        }
        if let Err(e) = call(
            &self.bus,
            SYSTEMD,
            "StartUnit",
            &[Value::str(CONSOLE_LOGIN), Value::str("replace")],
        ) {
            eprintln!("beize-login: starting the console's login: {e}");
        }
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
}

/// Tells `beize-login-auth` the session did not open.
fn failed(stream: &mut UnixStream, reason: &str) {
    eprintln!("beize-login: {reason}");
    let _ = write_message(stream, &error_message(CONTROL, "SessionFailed", reason));
}

/// The order of `forget_greeter_starts`.
const FORGET_STARTS: &str = "resetting the greeter's start limit";

/// Puts `vt` back into text mode: left in graphics mode with no one in
/// control, the kernel would not let it be left again.
fn back_to_text(vt: u32) {
    if let Err(e) = vt::text(vt) {
        eprintln!("beize-login: VT {vt} back into text mode: {e}");
    }
}

/// The mark of where a session is.
fn phase_mark(unit: &str) -> String {
    format!("{PHASES}/{unit}")
}

/// Keeps where `unit`'s session is over a restart.
fn mark(unit: &str, phase: Phase) {
    let text = match phase {
        Phase::Starting => return,
        Phase::Shown => "shown",
        Phase::Ending => "ending",
    };
    if let Err(e) = fs::write(phase_mark(unit), text) {
        eprintln!("beize-login: keeping {unit} {text}: {e}");
    }
}

/// What shows, as systemd's status of the unit (`systemctl status
/// beize-login`): for people, and for the smoke test, which may read it
/// without rights.
fn status(text: &str) {
    let Ok(line) = std::ffi::CString::new(format!("STATUS={text}")) else {
        return;
    };
    // SAFETY: a NUL-ended string sd_notify only reads.
    unsafe { sd_notify(0, line.as_ptr()) };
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

/// The account of a session's unit.
fn name_of_unit(unit: &str) -> Option<&str> {
    let rest = unit.strip_prefix(SESSION_UNITS)?.strip_suffix(".service")?;
    let (name, n) = rest.rsplit_once('-')?;
    n.bytes().all(|b| b.is_ascii_digit()).then_some(name)
}

fn call(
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
    fn a_sessions_unit_names_its_account() {
        let unit = session_unit("anna-lena");
        assert!(unit.starts_with("beize-session-anna-lena-"), "{unit}");
        assert_eq!(name_of_unit(&unit), Some("anna-lena"));
        assert_eq!(name_of_unit("beize-session-joe-17.service"), Some("joe"));
        assert_eq!(name_of_unit("beize-session-joe.service"), None);
        assert_eq!(name_of_unit("beize-session-joe-x1.service"), None);
        assert_eq!(name_of_unit("beize-greeter.service"), None);
    }
}

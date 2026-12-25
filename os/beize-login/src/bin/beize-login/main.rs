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
//! What it decides is in `logic`, walked through by its test in every order;
//! what it does to the computer in `computer`; here is what it hears.
//!
//! systemd passes its sockets (`beize-login-control.socket`,
//! `beize-login-session.socket`), named by `FileDescriptorName=`.

mod computer;
mod logic;
mod vt;

use std::ffi::{CStr, c_char, c_int};
use std::fs;
use std::io;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use beize_login::{CONTROL, GREETER_USER, MAX_MESSAGE, SESSION, is_person, peer, uid_of};
use beize_systemd::bus::{Bus, Event, Value};
use beize_systemd::login::slept;
use beize_varlink::json::Json;
use beize_varlink::{error_message, read_message, write_message};
use rustix::event::{PollFd, PollFlags, poll};

use computer::{Computer, NO_SUCH_UNIT, PHASES, SERVICE, SESSION_UNITS, SYSTEMD, UNIT, call};
use logic::{Login, Phase, Unit};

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

/// The longest the greeter waits for GPUs, as GDM's (`gdm-local-display-
/// factory.c`, 10 s): a driver that hangs in its start is no reason to have
/// no way in. It comes with what is there, and goes on the GPU once that is.
const GPUS_AT_MOST: Duration = Duration::from_secs(10);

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

/// Fields drop in order: what follows units before the bus in `login`.
struct Supervisor {
    /// The GPUs' chain while one may still start, and until when it is waited
    /// for. Gone once none does.
    gpus: Option<(beize_devices::Watch, Instant)>,
    login: Login<Computer>,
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
    // Asked before anything wants the greeter.
    let gpus = Some((beize_devices::watch(), Instant::now() + GPUS_AT_MOST));
    let mut supervisor = Supervisor {
        gpus,
        login: Login::new(Computer::new(bus, stored), greeter_uid),
    };
    supervisor.adopt();
    if supervisor.login.sessions().is_empty() {
        supervisor.login.system.prepare(greeter_uid);
    }

    // The session socket's connections are read on threads of their own:
    // a slow or silent caller never holds up the rest. They hand what was
    // asked to this thread and wake it through `waker`.
    let (asked_tx, asked_rx) = mpsc::channel();
    let (waker, woken) = UnixStream::pair().map_err(|e| format!("a waker: {e}"))?;
    let counts = Arc::new(Mutex::new(Vec::<(u32, usize)>::new()));
    loop {
        let gpus_wait = supervisor.gpus.as_ref().map(|(gpus, until)| {
            let left = until.saturating_duration_since(Instant::now());
            gpus.timeout().map_or(left, |timeout| timeout.min(left))
        });
        let wait = [supervisor.login.system.bus.timeout(), gpus_wait]
            .into_iter()
            .flatten()
            .min()
            .map(|d| rustix::time::Timespec {
                tv_sec: i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
                tv_nsec: i64::from(d.subsec_nanos()),
            });
        let mut bus_flags = PollFlags::IN;
        if supervisor.login.system.bus.wants_write() {
            bus_flags |= PollFlags::OUT;
        }
        let ready = {
            let bus = supervisor
                .login
                .system
                .bus
                .fd()
                .ok_or("the system bus is gone")?;
            let mut fds = vec![
                PollFd::new(&control, PollFlags::IN),
                PollFd::new(&session, PollFlags::IN),
                PollFd::new(&woken, PollFlags::IN),
                PollFd::new(&bus, bus_flags),
            ];
            if let Some(gpus) = supervisor.gpus.as_ref().and_then(|(gpus, _)| gpus.fd()) {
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
            .login
            .system
            .bus
            .process()
            .map_err(|e| format!("the system bus: {e}"))?;
        for event in events {
            let signal = match event {
                Event::Signal(signal) => signal,
                Event::Reply { cookie, result } => {
                    supervisor.login.system.ordered(cookie, result.err());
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

/// A user's connection, counted until it is dropped: however the request
/// ends, also where no thread could be started for it.
struct Counted {
    uid: u32,
    counts: Arc<Mutex<Vec<(u32, usize)>>>,
}

impl Drop for Counted {
    fn drop(&mut self) {
        if let Ok(mut counts) = self.counts.lock()
            && let Some(entry) = counts.iter_mut().find(|(u, _)| *u == self.uid)
        {
            entry.1 = entry.1.saturating_sub(1);
        }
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
    let counted = Counted {
        uid,
        counts: Arc::clone(counts),
    };
    let asked = asked.clone();
    let Ok(waker) = waker.try_clone() else {
        return;
    };
    let spawned = thread::Builder::new()
        .name("session".into())
        .spawn(move || {
            let _counted = counted;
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
        });
    if spawned.is_err() {
        eprintln!("beize-login: no thread for a request");
    }
}

impl Supervisor {
    /// What there is after a (re)start: the sessions of people on seat 0 as
    /// if this supervisor had opened them, each where it was – starting
    /// while its unit starts, logging out where marked so or while its unit
    /// stops – and the greeter in front unless a desktop is. A session whose
    /// unit stops still counts until it has ended: its person signs in again
    /// only then (`open_session`), never into a second session beside it.
    fn adopt(&mut self) {
        let units: Vec<String> = call(
            &self.login.system.bus,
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
            let Some(following) = self.login.system.watch(&unit) else {
                continue;
            };
            // Read once it is followed: an end between the list and here
            // would go unseen.
            let state = self
                .login
                .system
                .property(&following.path, UNIT, "ActiveState");
            if matches!(state.as_deref(), Some("inactive" | "failed")) {
                continue;
            }
            let vt = self
                .login
                .system
                .property(&following.path, SERVICE, "TTYPath")
                .and_then(|tty| tty.strip_prefix("/dev/tty")?.parse().ok())
                .unwrap_or(0);
            let phase = if state.as_deref() == Some("deactivating") {
                Phase::Ending
            } else {
                match fs::read_to_string(computer::phase_mark(&unit)).as_deref() {
                    Ok("shown") => Phase::Shown,
                    Ok("ending") => Phase::Ending,
                    _ => Phase::Starting,
                }
            };
            let name = name.to_owned();
            let unit = Unit {
                unit,
                vt,
                following,
            };
            self.login.found(name, uid, unit, phase);
        }
        // Marks of sessions that ended while it was not running.
        if let Ok(marks) = fs::read_dir(PHASES) {
            for mark in marks.flatten() {
                let unit = mark.file_name();
                if !self.login.sessions().iter().any(|s| *s.unit == *unit) {
                    let _ = fs::remove_file(mark.path());
                }
            }
        }
        self.login.begin();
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
        // As the password was given; unsaid, as of now.
        let slept = object
            .object("parameters")
            .and_then(|p| p.str("slept")?.parse().ok())
            .map_or_else(slept, Duration::from_nanos);
        match (beize_varlink::method(object, CONTROL), name) {
            (Some("OpenSession"), Some(name)) => self.login.open_session(&name, slept, stream),
            _ => {
                let _ = write_message(
                    &mut stream,
                    &error_message("org.varlink.service", "InvalidParameter", ""),
                );
            }
        }
    }

    /// What the session socket's threads handed over.
    fn asked(&mut self, asked: &Receiver<Asked>) {
        while let Ok(what) = asked.try_recv() {
            match what {
                Asked::Prepared { uid } => self.login.prepared(uid),
                Asked::Ready {
                    compositor: false,
                    uid,
                } => {
                    eprintln!("beize-login: Ready from uid {uid}, not its compositor: ignored");
                }
                Asked::Ready { uid, .. } => self.login.ready(uid),
                Asked::NoScreen { uid } => self.login.no_screen(uid),
                Asked::Logout { uid } => self.login.log_out(uid),
                Asked::LockBroken { uid, stream } => self.login.lock_broken(uid, stream),
            }
        }
    }

    /// A followed unit's properties changed: a session that ended, or the
    /// greeter that stopped or cannot start.
    fn unit_changed(&mut self, path: &str) {
        let computer = &self.login.system;
        let state = |path| computer.property(path, UNIT, "ActiveState");
        if computer.is_greeter(path) {
            // Only systemd giving up on it counts: a greeter stopped on
            // purpose may end `failed` too (stopped before it started).
            if state(path).as_deref() == Some("failed")
                && computer.property(path, SERVICE, "Result").as_deref() == Some("start-limit-hit")
            {
                self.login.greeter_failed();
            } else {
                self.login.greeter_changed();
            }
            return;
        }
        if computer.is_splash(path) {
            if computer.has_ended(path) {
                self.login.splash_gone();
            }
            return;
        }
        let Some(session) = self
            .login
            .sessions()
            .iter()
            .find(|s| s.following.path == path)
        else {
            return;
        };
        if matches!(state(path).as_deref(), Some("inactive" | "failed")) {
            let unit = session.unit.clone();
            self.login.session_ended(&unit);
        }
    }

    /// systemd forgot a unit: a session's, if it ended unseen. Forgetting
    /// is not ending: `daemon-reload` and `daemon-reexec` send UnitRemoved
    /// for every unit and load them again, running ones included. Only
    /// systemd saying there is no such unit, or that it is inactive, ends a
    /// session; any other answer (systemd re-executing, the bus busy)
    /// keeps it.
    fn unit_gone(&mut self, unit: &str) {
        if !self.login.sessions().iter().any(|s| s.unit == unit) {
            return;
        }
        // GetUnit, not LoadUnit: loading a unit that is gone would make a
        // stub of it, which systemd removes again – UnitRemoved once more,
        // round and round.
        let state = match call(
            &self.login.system.bus,
            SYSTEMD,
            "GetUnit",
            &[Value::str(unit)],
        ) {
            Ok(reply) => reply
                .first()
                .and_then(Value::as_str)
                .and_then(|path| self.login.system.property(path, UNIT, "ActiveState")),
            Err(e) if e.name == NO_SUCH_UNIT => Some("inactive".to_owned()),
            Err(e) => {
                eprintln!("beize-login: whether {unit} still runs: {e}; kept");
                None
            }
        };
        if matches!(state.as_deref(), Some("inactive" | "failed")) {
            self.login.session_ended(unit);
        } else if state.is_some() {
            eprintln!("beize-login: systemd forgot {unit} for a moment; it runs on");
        }
    }

    /// Follows the GPUs' chain while one may start, until none does (or the
    /// device service does not answer: the login never waits on it).
    fn gpus_turn(&mut self) {
        let Some((gpus, until)) = &mut self.gpus else {
            return;
        };
        let late = Instant::now() >= *until;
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
        if late && !done {
            eprintln!("beize-login: a GPU does not come: the greeter waits no longer");
        }
        if done || late {
            self.gpus = None;
            self.login.gpus_settled();
        }
    }
}

/// The account of a session's unit.
fn name_of_unit(unit: &str) -> Option<&str> {
    let rest = unit.strip_prefix(SESSION_UNITS)?.strip_suffix(".service")?;
    let (name, n) = rest.rsplit_once('-')?;
    n.bytes().all(|b| b.is_ascii_digit()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sessions_unit_names_its_account() {
        assert_eq!(name_of_unit("beize-session-joe-17.service"), Some("joe"));
        assert_eq!(name_of_unit("beize-session-joe.service"), None);
        assert_eq!(name_of_unit("beize-session-joe-x1.service"), None);
        assert_eq!(name_of_unit("beize-greeter.service"), None);
    }
}

//! `beize-app-init` – the first process of an app's sandbox (ADR 0039 §3),
//! PID 1 of its own process list. It starts the app, and starts it again in
//! the same sandbox when the person opens it once more or a link in it: two
//! sandboxes over one profile would each take it for theirs. It collects
//! what ends, as every PID 1 must, and ends with the last process.
//!
//! Before anything of the app runs it looks at what the sandbox was given of
//! the person's: each must be mounted at its place and be theirs. systemd
//! follows links as root, in the path it takes from and in the one it mounts
//! at, and both lead through directories the person can write: without this
//! a link would show them what only another account may read.

use std::ffi::c_int;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use beize_apps::place::{self, BE_THE_BUS, Launch, QUIET_VARIABLE, START, START_VARIABLE};
use rustix::fs::{AtFlags, CWD, Mode, OFlags, StatxAttributes, StatxFlags, openat, statx};
use rustix::thread::{self, CapabilitySet, CapabilitySets};

/// Who starts the sandbox says at once what to start in it.
const FIRST_WITHIN: c_int = 30_000;
/// A start is said in one breath.
const SAID_WITHIN: Duration = Duration::from_secs(2);
/// The app told to lock has heard it.
const LOCKS_WITHIN: Duration = Duration::from_secs(5);

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_notify(unset_environment: c_int, state: *const std::ffi::c_char) -> c_int;
}

fn main() -> ExitCode {
    let command: Vec<String> = std::env::args().skip(1).collect();
    if let [what, rules @ ..] = command.as_slice()
        && what == BE_THE_BUS
    {
        return match buses(rules) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    let mut parts = command.splitn(2, |word| word == "--");
    let (Some([files, given @ ..]), Some([program, args @ ..])) = (parts.next(), parts.next())
    else {
        eprintln!(
            "usage: beize-app-init <the app's files> <what is the person's>... -- \
             <program> [arguments]"
        );
        return ExitCode::from(2);
    };
    match run(files, given, program, args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// The session's bus with only the portal – its camera, too, if that is the first
/// of `rules` –, and with the others the system's with only what they name, as Flatpak gives them to its apps, in a unit of its
/// own beside the sandbox (`beize-app-bus.conf`): that is ready once the
/// proxy listens. By that unit's name the portal knows the app.
fn buses(rules: &[String]) -> Result<(), String> {
    const PROXY: &str = "/usr/bin/xdg-dbus-proxy";
    let e = |e: std::io::Error| format!("{PROXY}: {e}");
    let own = |name: &str| format!("{}/{name}", place::BUS_INSIDE);
    is_the_persons(place::SESSION_INSIDE)?;
    let (mut ours, its) = std::io::pipe().map_err(e)?;
    let mut proxy = Command::new(PROXY);
    // Its standard output is the pipe it says on that it is ready, and
    // whose other end it watches.
    proxy
        .arg("--fd=1")
        .arg(format!("unix:path={}", place::SESSION_INSIDE))
        .arg(own(place::BUS_OF_SESSION))
        .arg("--filter")
        .args(place::PORTAL);
    let rules = match rules {
        [first, rest @ ..] if first == place::CAMERA => {
            proxy.arg(place::CAMERA);
            rest
        }
        rules => rules,
    };
    if !rules.is_empty() {
        proxy
            .arg(format!("unix:path={}", place::SYSTEM_BUS))
            .arg(own(place::BUS_OF_SYSTEM))
            .arg("--filter")
            .args(rules);
    }
    let mut proxy = proxy.stdin(Stdio::null()).stdout(its).spawn().map_err(e)?;
    ours.read_exact(&mut [0]).map_err(e)?;
    // SAFETY: a NUL-terminated string that sd_notify only reads.
    unsafe { sd_notify(1, c"READY=1".as_ptr()) };
    match proxy.wait().map_err(e)? {
        ended if ended.success() => Ok(()),
        ended => Err(format!("{PROXY}: {ended}")),
    }
}

fn run(files: &str, given: &[String], program: &str, args: &[String]) -> Result<(), String> {
    // Held until the end: an update leaves this version here so long.
    let files = File::open(files).map_err(|e| format!("{files}: {e}"))?;
    files.lock_shared().map_err(|e| e.to_string())?;
    for path in given {
        is_the_persons(path)?;
    }
    where_it_stands_is_not_said().map_err(|e| format!("the filter: {e}"))?;
    let signals = Signals::block()?;
    adopt()?;
    let socket = std::env::var_os(START_VARIABLE).ok_or("nobody said where to listen")?;
    let listener = UnixListener::bind(&socket).map_err(|e| format!("{START}: {e}"))?;
    // SAFETY: a NUL-terminated string that sd_notify only reads.
    unsafe { sd_notify(1, c"READY=1".as_ptr()) };

    // Who started the sandbox: with it the app ends.
    let mut starter: Option<UnixStream> = None;
    let mut _ending: Option<UnixStream> = None;
    let mut started = false;
    // Asked to end: who was asked already.
    let mut asked: Option<Vec<c_int>> = None;
    loop {
        let wait = if started { -1 } else { FIRST_WITHIN };
        let from = starter.as_ref().map_or(-1, AsRawFd::as_raw_fd);
        let [said, signalled, left] = poll([listener.as_raw_fd(), signals.0, from], wait)?;
        if !(said || signalled || left) {
            return Err("nobody said what to start".into());
        }
        if said {
            match listener.accept().and_then(|(stream, _)| hear(stream)) {
                Ok((mut stream, launch)) if launch.lock => {
                    // Its processes end with this one.
                    locked(start(program, args, &launch)?, LOCKS_WITHIN)?;
                    let _ = stream.write_all(&[1]);
                }
                Ok((mut stream, launch)) => match start(program, args, &launch) {
                    Ok(_) => {
                        let _ = stream.write_all(&[1]);
                        if !started {
                            started = true;
                            starter = Some(stream);
                        }
                    }
                    Err(e) if !started => return Err(e),
                    // What runs already goes on.
                    Err(e) => {
                        eprintln!("{e}");
                        let _ = stream.write_all(&[0]);
                    }
                },
                Err(e) => eprintln!("{START}: {e}"),
            }
        }
        if left {
            // The write side stays open: its end tells the starter of ours.
            _ending = starter.take();
            asked.get_or_insert_default();
        }
        if signalled {
            if signals.take() == libc::SIGTERM {
                asked.get_or_insert_default();
            }
            if collect() && started {
                return Ok(());
            }
        }
        if let Some(asked) = &mut asked {
            end_children(asked)?;
        }
    }
}

/// Closes generic netlink to all that comes after: by it the kernel tells
/// every program which Wi-Fi networks are near and which one the computer is
/// in, and from that anybody finds the home on a map (ADR 0039 §4). An app in
/// a network of its own sees none, but a browser is in the computer's. The
/// rest of netlink stays: programs look there whether they are online.
///
/// systemd's filters know calls and address families, not protocols. And
/// `io_uring`, which makes sockets past a filter, `beize-sandbox.conf` closes.
///
/// Where the app may still gain rights (`pair`), the kernel takes a filter only
/// from somebody with `CAP_SYS_ADMIN`: beize-appsd gives that to this process,
/// for the user namespace of the pair, and here it ends.
fn where_it_stands_is_not_said() -> std::io::Result<()> {
    const LOAD: u32 = libc::BPF_LD | libc::BPF_W | libc::BPF_ABS;
    const IS: u32 = libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K;
    const ANSWER: u32 = libc::BPF_RET | libc::BPF_K;
    // In `struct seccomp_data`: the call, and its first and third argument.
    // Of those the kernel, too, takes only the lower half.
    const CALL: u32 = 0;
    const FAMILY: u32 = 16;
    const PROTOCOL: u32 = 32;
    let step = |code: u32, k: u32, otherwise: u8| libc::sock_filter {
        code: code as u16,
        jt: 0,
        jf: otherwise,
        k,
    };
    let mut steps = [
        step(LOAD, CALL, 0),
        step(IS, libc::SYS_socket as u32, 5),
        step(LOAD, FAMILY, 0),
        step(IS, libc::AF_NETLINK.cast_unsigned(), 3),
        step(LOAD, PROTOCOL, 0),
        step(IS, libc::NETLINK_GENERIC.cast_unsigned(), 1),
        // As a kernel without it says.
        step(
            ANSWER,
            libc::SECCOMP_RET_ERRNO | libc::EPROTONOSUPPORT.cast_unsigned(),
            0,
        ),
        step(ANSWER, libc::SECCOMP_RET_ALLOW, 0),
    ];
    let filter = libc::sock_fprog {
        len: steps.len() as u16,
        filter: steps.as_mut_ptr(),
    };
    // SAFETY: the kernel copies the steps, which live until after the call.
    let done = unsafe {
        libc::syscall(
            libc::SYS_seccomp,
            libc::SECCOMP_SET_MODE_FILTER,
            0,
            &raw const filter,
        )
    };
    if done != 0 {
        return Err(std::io::Error::last_os_error());
    }
    for right in [CapabilitySet::SYS_ADMIN, CapabilitySet::SETPCAP] {
        if thread::capability_is_in_bounding_set(right)? {
            thread::remove_capability_from_bounding_set(right)?;
        }
    }
    thread::clear_ambient_capability_set()?;
    let none = CapabilitySet::empty();
    thread::set_capabilities(
        None,
        CapabilitySets {
            effective: none,
            permitted: none,
            inheritable: none,
        },
    )?;
    Ok(())
}

/// What loses its parent becomes ours, also where the sandbox has no list of
/// processes of its own (`pair`) and this is not its first.
fn adopt() -> Result<(), String> {
    // SAFETY: sets one attribute of this process.
    match unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) } {
        0 => Ok(()),
        _ => Err(format!("prctl: {}", std::io::Error::last_os_error())),
    }
}

/// Asks the app to end: its first processes, which end theirs – a browser
/// whose pages all end at once takes that for a crash. What lost its parent
/// became ours, an app that started itself anew too. Each once, though the
/// sandbox may be asked by its starter and by systemd: a second SIGTERM kills
/// Chromium while it still writes down what was open.
fn end_children(asked: &mut Vec<c_int>) -> Result<(), String> {
    let own = std::process::id().cast_signed();
    let processes = std::fs::read_dir("/proc").map_err(|e| format!("/proc: {e}"))?;
    let pids = processes
        .flatten()
        .filter_map(|p| p.file_name().to_str()?.parse::<c_int>().ok());
    for pid in pids {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        if parent(&stat) == Some(own) && !asked.contains(&pid) {
            asked.push(pid);
            // SAFETY: a child not yet collected: its PID is its own.
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
    }
    Ok(())
}

/// The parent in a `/proc/<pid>/stat`: the second word after the name, which
/// stands in brackets and may hold any.
fn parent(stat: &str) -> Option<c_int> {
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// What lies at `path`, step by step: a link on the way is no directory.
/// Not `openat2`, which `RestrictSUIDSGID=` keeps from the sandbox.
fn without_links(path: &str) -> rustix::io::Result<OwnedFd> {
    let flags = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut there = openat(CWD, "/", flags, Mode::empty())?;
    for part in path.split('/').filter(|part| !part.is_empty()) {
        there = openat(&there, part, flags, Mode::empty())?;
    }
    Ok(there)
}

/// Something is mounted at `path` itself, not where a link there leads, and
/// it is the person's own. After a `-` nothing need be mounted, as systemd
/// has it.
fn is_the_persons(path: &str) -> Result<(), String> {
    let (path, may_miss) = match path.strip_prefix('-') {
        Some(path) => (path, true),
        None => (path, false),
    };
    let found = without_links(path)
        .and_then(|there| statx(&there, c"", AtFlags::EMPTY_PATH, StatxFlags::UID))
        .map_err(|e| format!("{path}: {e}"))?;
    if !may_miss && !found.stx_attributes.contains(StatxAttributes::MOUNT_ROOT) {
        return Err(format!("{path}: nothing was mounted there"));
    }
    if found.stx_uid != rustix::process::getuid().as_raw() {
        return Err(format!("{path} is not this person's"));
    }
    Ok(())
}

fn hear(mut stream: UnixStream) -> std::io::Result<(UnixStream, Launch)> {
    stream.set_read_timeout(Some(SAID_WITHIN))?;
    let launch = Launch::read(&mut stream)?;
    Ok((stream, launch))
}

/// Until the start that tells the app to lock has ended well: it has told it.
/// An app that could not be told is not left open behind a locked desktop.
/// One that hangs was told, and reads it when it goes on.
///
/// `within` is time in which it could run. The clock goes on while systemd
/// holds the person's programs still for a sleep, and falling asleep alone
/// took 6.5 s: by the clock 1Password was ended on waking (0.5.162).
fn locked(teller: c_int, within: Duration) -> Result<(), String> {
    const LOOK: Duration = Duration::from_millis(20);
    for _ in 0..within.as_millis() / LOOK.as_millis() {
        let mut status = 0;
        // SAFETY: a valid out pointer, and a child nobody else waits for.
        match unsafe { libc::waitpid(teller, &mut status, libc::WNOHANG) } {
            0 => std::thread::sleep(LOOK),
            ended
                if ended == teller && libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0 =>
            {
                return Ok(());
            }
            _ => {
                return Err(format!(
                    "the app did not lock (status {status}): it is ended"
                ));
            }
        }
    }
    Err("the app could not be told to lock: it is ended".into())
}

/// Starts it; its process.
fn start(program: &str, args: &[String], launch: &Launch) -> Result<c_int, String> {
    let mut command = Command::new(program);
    command.args(args).args(&launch.args);
    command.env_remove(START_VARIABLE);
    if std::env::var_os(QUIET_VARIABLE).is_some() {
        command.stdout(Stdio::null()).stderr(Stdio::null());
    }
    // GTK's own way to name a theme and its dark side.
    command.env(
        "GTK_THEME",
        if launch.dark { "Beize:dark" } else { "Beize" },
    );
    if launch.token.is_empty() {
        command.env_remove("XDG_ACTIVATION_TOKEN");
    } else {
        command.env("XDG_ACTIVATION_TOKEN", &launch.token);
    }
    // SAFETY: between fork and exec only a signal set on the stack is filled
    // in and set, both allowed there.
    unsafe {
        command.pre_exec(|| {
            let mut none = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            match libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut()) {
                0 => Ok(()),
                _ => Err(std::io::Error::last_os_error()),
            }
        });
    }
    // Collected by `collect` with all the others, not through its handle.
    command
        .spawn()
        .map(|child| child.id().cast_signed())
        .map_err(|e| format!("{program}: {e}"))
}

/// Collects every process that ended; whether none is left.
fn collect() -> bool {
    loop {
        let mut status = 0;
        // SAFETY: a valid out pointer; no other thread waits for children.
        match unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) } {
            0 => return false,
            -1 => return true,
            ended => {
                if libc::WIFSIGNALED(status) && libc::WTERMSIG(status) != libc::SIGTERM {
                    eprintln!("process {ended} ended by signal {}", libc::WTERMSIG(status));
                }
            }
        }
    }
}

/// SIGTERM and SIGCHLD as a descriptor. Blocked for that, they would stay so
/// in every child (`start` gives them back).
struct Signals(c_int);

impl Signals {
    fn block() -> Result<Signals, String> {
        // SAFETY: a signal set filled in before it is used; both calls read
        // it only.
        let fd = unsafe {
            let mut set = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGTERM);
            libc::sigaddset(&mut set, libc::SIGCHLD);
            libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
            libc::signalfd(-1, &set, libc::SFD_CLOEXEC)
        };
        if fd < 0 {
            return Err(format!("signalfd: {}", std::io::Error::last_os_error()));
        }
        Ok(Signals(fd))
    }

    /// The signal that came; 0 if reading it failed.
    fn take(&self) -> c_int {
        // SAFETY: plain data the kernel fills in, of the size it is told.
        unsafe {
            let mut info: libc::signalfd_siginfo = std::mem::zeroed();
            let size = size_of::<libc::signalfd_siginfo>();
            let read = libc::read(self.0, (&raw mut info).cast(), size);
            if usize::try_from(read) == Ok(size) {
                info.ssi_signo as c_int
            } else {
                0
            }
        }
    }
}

/// Waits for any, at most `wait` ms (-1: for good); which came.
fn poll(fds: [c_int; 3], wait: c_int) -> Result<[bool; 3], String> {
    let mut polled = fds.map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    // SAFETY: three entries, alive during the call.
    if unsafe { libc::poll(polled.as_mut_ptr(), 3, wait) } < 0 {
        return Err(format!("poll: {}", std::io::Error::last_os_error()));
    }
    Ok(polled.map(|p| p.revents != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_pose_as_a_parent() {
        assert_eq!(parent("7 (brave) S 1 7 7 0"), Some(1));
        assert_eq!(parent("8 (x) S 1 (y) S 7 8 8 0"), Some(7));
        assert_eq!(parent(""), None);
    }

    /// Runs only as a process of its own, held still by the test below.
    #[test]
    #[ignore = "started by a_sleep_is_no_time_to_lock_in"]
    fn waits_for_a_lock() {
        let reads = ["-c", "read _"].map(String::from);
        let teller = start("sh", &reads, &Launch::default()).unwrap();
        println!("WAITS");
        locked(teller, Duration::from_millis(600)).unwrap();
    }

    #[test]
    fn a_sleep_is_no_time_to_lock_in() {
        use std::io::{BufRead, BufReader};
        let run = |held: Duration, tell: bool| {
            let mut waits = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    "--nocapture",
                    "tests::waits_for_a_lock",
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let mut said = BufReader::new(waits.stdout.take().unwrap());
            let mut line = String::new();
            while !line.contains("WAITS") {
                line.clear();
                assert_ne!(said.read_line(&mut line).unwrap(), 0);
            }
            let id = waits.id() as c_int;
            if !held.is_zero() {
                // SAFETY: signals to a child not yet waited for.
                unsafe { libc::kill(id, libc::SIGSTOP) };
                std::thread::sleep(held);
                // SAFETY: as above.
                unsafe { libc::kill(id, libc::SIGCONT) };
                // It looks at once; the app answers a moment later.
                std::thread::sleep(Duration::from_millis(100));
            }
            let mut teller = waits.stdin.take().unwrap();
            if tell {
                teller.write_all(b"\n").unwrap();
            }
            let told = waits.wait().unwrap().success();
            // Whoever was never told reads until this end closes.
            drop(teller);
            told
        };
        assert!(
            run(Duration::from_millis(1500), true),
            "held still, then told"
        );
        assert!(!run(Duration::ZERO, false), "never told");
    }
}

//! `beize-app-init` – the first process of an app's sandbox (ADR 0039 §3),
//! PID 1 of its own process list. It starts the app, and starts it again in
//! the same sandbox when the person opens it once more or a link in it: two
//! sandboxes over one profile would each take it for theirs. It collects
//! what ends, as every PID 1 must, and ends with the last process.
//!
//! Before anything of the app runs it looks at what the sandbox was given:
//! home, runtime directory and Downloads must be the person's. systemd
//! follows links in their paths as root, and the person could have changed
//! one of them meanwhile.

use std::ffi::c_int;
use std::fs::File;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use beize_apps::place::{Launch, START};

/// Who starts the sandbox says at once what to start in it.
const FIRST_WITHIN: c_int = 30_000;
/// A start is said in one breath.
const SAID_WITHIN: Duration = Duration::from_secs(2);

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_notify(unset_environment: c_int, state: *const std::ffi::c_char) -> c_int;
}

fn main() -> ExitCode {
    let command: Vec<String> = std::env::args().skip(1).collect();
    let [files, program, args @ ..] = &command[..] else {
        eprintln!("usage: beize-app-init <the app's files> <program> [arguments]");
        return ExitCode::from(2);
    };
    match run(files, program, args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run(files: &str, program: &str, args: &[String]) -> Result<(), String> {
    // Held until the end: an update leaves this version here so long.
    let files = File::open(files).map_err(|e| format!("{files}: {e}"))?;
    files.lock_shared().map_err(|e| e.to_string())?;
    let place = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .ok_or_else(|| format!("{name} is not set"))
    };
    let (home, runtime) = (place("HOME")?, place("XDG_RUNTIME_DIR")?);
    for path in [&home, &runtime, &home.join("Downloads")] {
        belongs_to_person(path)?;
    }
    let signals = Signals::block()?;
    let socket = runtime.join(START);
    // Left by a sandbox that ended before this one.
    let _ = std::fs::remove_file(&socket);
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
                Ok((mut stream, launch)) => {
                    start(program, args, &launch)?;
                    let _ = stream.write_all(&[1]);
                    if !started {
                        started = true;
                        starter = Some(stream);
                    }
                }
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

/// Asks the app to end: its first processes, which end theirs – a browser
/// whose pages all end at once takes that for a crash. What lost its parent
/// became ours, an app that started itself anew too. Each once, though the
/// sandbox may be asked by its starter and by systemd: a second SIGTERM kills
/// Chromium while it still writes down what was open.
fn end_children(asked: &mut Vec<c_int>) -> Result<(), String> {
    let processes = std::fs::read_dir("/proc").map_err(|e| format!("/proc: {e}"))?;
    let pids = processes
        .flatten()
        .filter_map(|p| p.file_name().to_str()?.parse::<c_int>().ok());
    for pid in pids {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        if parent(&stat) == Some(1) && !asked.contains(&pid) {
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

/// `path` as the sandbox has it is the person's own.
fn belongs_to_person(path: &Path) -> Result<(), String> {
    // SAFETY: always succeeds.
    let person = unsafe { libc::getuid() };
    match std::fs::metadata(path) {
        Ok(found) if found.uid() == person && found.is_dir() => Ok(()),
        Ok(_) => Err(format!("{} is not this person's", path.display())),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn hear(mut stream: UnixStream) -> std::io::Result<(UnixStream, Launch)> {
    stream.set_read_timeout(Some(SAID_WITHIN))?;
    let launch = Launch::read(&mut stream)?;
    Ok((stream, launch))
}

fn start(program: &str, args: &[String], launch: &Launch) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args).args(&launch.args);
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
        .map(drop)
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
}

//! Who connected on the session socket (ADR 0036 §1.4) or the one to unlock
//! (§1.5): a user's compositor, shell or lock screen, not just any process
//! of that user. The kernel names the
//! caller as a pidfd (`SO_PEERPIDFD`) and the pidfd its cgroup
//! (`PIDFD_GET_INFO`), with no race against a pid that comes back – as the
//! compositor knows its shell (os/beize-compositor/src/trust.rs). They
//! run in the user's service manager, in `session.slice`; a cgroup's id is
//! the inode of its directory.
//!
//! The user's own processes could move into those cgroups (the service
//! manager's subtree is delegated to the user): what they could then say
//! is only ever about their own session – no more than logind lets them
//! do anyway. Others' sessions stay out of reach: the uid is the kernel's.

use std::ffi::{c_int, c_ulong, c_void};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

const SOL_SOCKET: c_int = 1;
const SO_PEERPIDFD: c_int = 77;

unsafe extern "C" {
    fn getsockopt(fd: c_int, level: c_int, name: c_int, value: *mut c_void, len: *mut u32)
    -> c_int;
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
}

/// `struct pidfd_info` as first published (`PIDFD_INFO_SIZE_VER0`, Linux
/// 6.13; linux/pidfd.h).
#[repr(C)]
#[derive(Default)]
struct PidfdInfo {
    mask: u64,
    cgroupid: u64,
    pid: u32,
    tgid: u32,
    ppid: u32,
    ruid: u32,
    rgid: u32,
    euid: u32,
    egid: u32,
    suid: u32,
    sgid: u32,
    fsuid: u32,
    fsgid: u32,
    exit_code: i32,
}

const _: () = assert!(size_of::<PidfdInfo>() == 64);
const PIDFD_INFO_CGROUPID: u64 = 1 << 2;
/// `_IOWR(0xFF, 11, struct pidfd_info)`.
const PIDFD_GET_INFO: c_ulong =
    (3 << 30) | ((size_of::<PidfdInfo>() as c_ulong) << 16) | (0xff << 8) | 11;

/// The compositor's unit, in every session.
pub const COMPOSITOR: &str = "beize-compositor.service";
/// The desktop's shell, whose Beize menu logs out.
pub const SHELL: &str = "beize-shell.service";
/// The lock screen, which alone unlocks.
pub const LOCK: &str = "beize-lock.service";

/// Whether the caller at the other end of `stream` runs in one of `units`
/// of `uid`'s service manager. Any doubt says no.
pub fn runs_in(stream: &UnixStream, uid: u32, units: &[&str]) -> bool {
    let Some(peer) = cgroup_of(stream) else {
        return false;
    };
    units.iter().any(|unit| {
        std::fs::metadata(cgroup(uid, unit)).is_ok_and(|directory| directory.ino() == peer)
    })
}

/// A unit's cgroup directory in `uid`'s service manager.
fn cgroup(uid: u32, unit: &str) -> PathBuf {
    PathBuf::from(format!(
        "/sys/fs/cgroup/user.slice/user-{uid}.slice/user@{uid}.service/session.slice/{unit}"
    ))
}

fn cgroup_of(stream: &UnixStream) -> Option<u64> {
    let mut fd: c_int = -1;
    let mut len = size_of::<c_int>() as u32;
    // SAFETY: value and len point to an int and its size; on success the
    // kernel put a new file descriptor there.
    let r = unsafe {
        getsockopt(
            stream.as_raw_fd(),
            SOL_SOCKET,
            SO_PEERPIDFD,
            (&raw mut fd).cast(),
            &mut len,
        )
    };
    if r != 0 || fd < 0 {
        return None;
    }
    // SAFETY: a new descriptor of ours.
    let pidfd = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut info = PidfdInfo {
        mask: PIDFD_INFO_CGROUPID,
        ..PidfdInfo::default()
    };
    // SAFETY: a pidfd and a struct of the size the opcode names.
    let r = unsafe { ioctl(pidfd.as_raw_fd(), PIDFD_GET_INFO, &raw mut info) };
    (r == 0 && info.mask & PIDFD_INFO_CGROUPID != 0).then_some(info.cgroupid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_opcode_is_the_kernels() {
        // linux/pidfd.h: _IOWR(PIDFS_IOCTL_MAGIC, 11, struct pidfd_info).
        assert_eq!(PIDFD_GET_INFO, 0xc040_ff0b);
        assert_eq!(
            cgroup(1000, COMPOSITOR),
            PathBuf::from(
                "/sys/fs/cgroup/user.slice/user-1000.slice/user@1000.service/session.slice/\
                 beize-compositor.service"
            )
        );
    }

    #[test]
    fn a_stranger_is_no_compositor() {
        let (a, _b) = UnixStream::pair().unwrap();
        // This test is neither the compositor nor the shell of uid 1000.
        assert!(!runs_in(&a, 1000, &[COMPOSITOR, SHELL]));
    }
}

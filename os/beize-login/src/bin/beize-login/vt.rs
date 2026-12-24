//! The virtual terminals: each session has its own (logind requires one on
//! seat0), the greeter VT 1. Switching between them is only a change of
//! who owns the GPU (logind), invisible as long as the VT switched to is in
//! graphics mode: the console never draws on it. So a VT is put into
//! graphics mode before it is switched to (as GDM's `jump_to_vt`), and
//! back into text mode before switching away from one whose session never
//! took it over – a VT in graphics mode that no one controls cannot be
//! left (the kernel ignores the switch).

use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;

use std::ffi::{c_int, c_ulong};

const VT_GETSTATE: c_ulong = 0x5603;
const VT_ACTIVATE: c_ulong = 0x5606;
const VT_WAITACTIVE: c_ulong = 0x5607;
const KDSETMODE: c_ulong = 0x4B3A;
const KD_TEXT: c_ulong = 0x00;
const KD_GRAPHICS: c_ulong = 0x01;
const O_NOCTTY: c_int = 0o400;

/// The greeter's VT.
pub const GREETER: u32 = 1;
/// The highest VT VT_GETSTATE reports on (16 bits, VT 0 is "current"): the
/// start's light is in front there, so that the greeter's session on its VT
/// comes to be behind it. In text mode, for text ends the light; nothing
/// writes there, and logind starts no login there (NAutoVTs=0).
pub const SPLASH: u32 = 15;
/// The highest VT for sessions.
const LAST: u32 = SPLASH - 1;

#[repr(C)]
#[derive(Default)]
struct VtStat {
    active: u16,
    signal: u16,
    state: u16,
}

unsafe extern "C" {
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
}

fn open(path: &str) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(O_NOCTTY)
        .open(path)
}

fn check(r: c_int) -> io::Result<()> {
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// The lowest VT from 2 on that no one has open and that is not in
/// `taken` (the sessions' VTs, which nothing may hold open).
pub fn free(taken: &[u32]) -> io::Result<u32> {
    let console = open("/dev/tty0")?;
    let mut stat = VtStat::default();
    // SAFETY: an open console and a struct vt_stat to fill.
    check(unsafe { ioctl(console.as_raw_fd(), VT_GETSTATE, &mut stat) })?;
    (GREETER + 1..=LAST)
        .find(|vt| stat.state & (1 << vt) == 0 && !taken.contains(vt))
        .ok_or_else(|| io::Error::other("no VT free"))
}

/// The VT in front.
pub fn active() -> io::Result<u32> {
    let console = open("/dev/tty0")?;
    let mut stat = VtStat::default();
    // SAFETY: an open console and a struct vt_stat to fill.
    check(unsafe { ioctl(console.as_raw_fd(), VT_GETSTATE, &mut stat) })?;
    Ok(u32::from(stat.active))
}

/// Puts `vt` into graphics mode: the console stops drawing on it.
pub fn graphics(vt: u32) -> io::Result<()> {
    mode(vt, KD_GRAPHICS)
}

/// Puts `vt` back into text mode, so that it can be left again.
pub fn text(vt: u32) -> io::Result<()> {
    mode(vt, KD_TEXT)
}

fn mode(vt: u32, mode: c_ulong) -> io::Result<()> {
    let tty = open(&format!("/dev/tty{vt}"))?;
    // SAFETY: an open VT and one of the modes KDSETMODE takes.
    check(unsafe { ioctl(tty.as_raw_fd(), KDSETMODE, mode) })
}

/// Switches to `vt`; logind follows and hands the GPU to its session.
pub fn activate(vt: u32) -> io::Result<()> {
    let console = open("/dev/tty0")?;
    // SAFETY: an open console and a VT number.
    check(unsafe { ioctl(console.as_raw_fd(), VT_ACTIVATE, c_ulong::from(vt)) })
}

/// Switches to `vt`, which no one controls and so no one holds up, and
/// returns once it is in front.
pub fn to_front(vt: u32) -> io::Result<()> {
    activate(vt)?;
    let console = open("/dev/tty0")?;
    // SAFETY: an open console and a VT number.
    check(unsafe { ioctl(console.as_raw_fd(), VT_WAITACTIVE, c_ulong::from(vt)) })
}

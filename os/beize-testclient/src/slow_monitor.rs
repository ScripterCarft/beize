//! `libbeize_slow_monitor.so`, for the smoke test only (bz's test medium):
//! preloaded into systemd-rfkill, it holds back each udev monitor it opens
//! (a netlink socket) by `HOLD`. With a udev rule that keeps udevd busy with
//! an rfkill device for a shorter time, udevd is always done – and has said
//! so – before systemd-rfkill listens: the window in which
//! `device_wait_for_initialization()` waited for good, before Beize's
//! systemd patch 0004, is then hit every time instead of now and then.

use std::ffi::{c_char, c_int, c_void};
use std::time::Duration;

const AF_NETLINK: c_int = 16;

/// Longer than the udev rule's `sleep 2`.
const HOLD: Duration = Duration::from_secs(3);

/// glibc's RTLD_NEXT: the next object's symbol, the real one.
const RTLD_NEXT: *mut c_void = -1isize as *mut c_void;

unsafe extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

type Socket = unsafe extern "C" fn(c_int, c_int, c_int) -> c_int;

/// socket(2), a netlink one late.
///
/// # Safety
/// As socket(2): called by the C library's callers with its arguments.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int {
    if domain == AF_NETLINK {
        eprintln!(
            "beize-slow-monitor: the udev monitor waits {} s",
            HOLD.as_secs()
        );
        std::thread::sleep(HOLD);
    }
    // SAFETY: a NUL-terminated name; RTLD_NEXT asks the objects after this one.
    let real = unsafe { dlsym(RTLD_NEXT, c"socket".as_ptr()) };
    if real.is_null() {
        return -1;
    }
    // SAFETY: glibc's socket has exactly this signature.
    let real: Socket = unsafe { std::mem::transmute::<*mut c_void, Socket>(real) };
    // SAFETY: the caller's arguments, passed on unchanged.
    unsafe { real(domain, kind, protocol) }
}

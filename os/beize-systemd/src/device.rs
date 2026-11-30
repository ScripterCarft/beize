//! udev's events, as libudev's monitor gives them to GNOME (gudev) and
//! upower: sd-device's monitor on udev's netlink group, so a device comes
//! with its driver bound and its rules applied. Only a socket in the main
//! network namespace hears them (sd-device's `device-monitor.c` says so);
//! a unit using it has no `PrivateNetwork=`. The caller waits on `fd` in
//! its own loop and calls `take` when it is readable – no sd-event.

use std::ffi::{CString, c_char, c_int, c_void};
use std::os::fd::{BorrowedFd, RawFd};
use std::ptr;

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_device_monitor_new(ret: *mut *mut c_void) -> c_int;
    fn sd_device_monitor_unref(m: *mut c_void) -> *mut c_void;
    fn sd_device_monitor_get_fd(m: *mut c_void) -> c_int;
    fn sd_device_monitor_filter_add_match_subsystem_devtype(
        m: *mut c_void,
        subsystem: *const c_char,
        devtype: *const c_char,
    ) -> c_int;
    fn sd_device_monitor_filter_update(m: *mut c_void) -> c_int;
    fn sd_device_monitor_receive(m: *mut c_void, ret: *mut *mut c_void) -> c_int;
    fn sd_device_unref(d: *mut c_void) -> *mut c_void;
}

/// udev's events for some subsystems: its fd becomes readable when one
/// came, then `take` what came.
pub struct Monitor {
    monitor: *mut c_void,
    fd: RawFd,
}

impl Monitor {
    /// Hears udev's events for the devices of `subsystems` (each event,
    /// `add`, `remove`, `bind`, `unbind`, `change`).
    pub fn new(subsystems: &[&str]) -> Result<Monitor, String> {
        let mut monitor = ptr::null_mut();
        // SAFETY: `monitor` is a valid out-pointer; on success it holds a
        // reference this struct owns and drops.
        let r = unsafe { sd_device_monitor_new(&mut monitor) };
        if r < 0 {
            return Err(errno("sd_device_monitor_new", r));
        }
        // From here on dropped on every path.
        let mut made = Monitor { monitor, fd: -1 };
        for subsystem in subsystems {
            let subsystem = CString::new(*subsystem).map_err(|e| e.to_string())?;
            // SAFETY: the monitor is alive; the string outlives the call
            // (sd-device copies it); a null devtype matches any.
            let r = unsafe {
                sd_device_monitor_filter_add_match_subsystem_devtype(
                    made.monitor,
                    subsystem.as_ptr(),
                    ptr::null(),
                )
            };
            if r < 0 {
                return Err(errno("adding a subsystem to the device monitor", r));
            }
        }
        // The kernel filters by the matches (a BPF program on the socket),
        // as `sd_device_monitor_start` does before it reads.
        // SAFETY: the monitor is alive.
        let r = unsafe { sd_device_monitor_filter_update(made.monitor) };
        if r < 0 {
            return Err(errno("sd_device_monitor_filter_update", r));
        }
        // SAFETY: the monitor is alive; the fd stays its own.
        let fd = unsafe { sd_device_monitor_get_fd(made.monitor) };
        if fd < 0 {
            return Err(errno("sd_device_monitor_get_fd", fd));
        }
        made.fd = fd;
        Ok(made)
    }

    /// Readable when an event came.
    pub fn fd(&self) -> BorrowedFd<'_> {
        // SAFETY: the fd is the monitor's socket, open while `self` lives.
        unsafe { BorrowedFd::borrow_raw(self.fd) }
    }

    /// Takes every event that came, so the fd waits again; whether one was
    /// a device of the subsystems asked for.
    pub fn take(&self) -> bool {
        let mut any = false;
        loop {
            let mut device = ptr::null_mut();
            // SAFETY: the monitor is alive; `device` is a valid out-pointer,
            // its reference dropped below.
            let r = unsafe { sd_device_monitor_receive(self.monitor, &mut device) };
            if !device.is_null() {
                any = true;
                // SAFETY: the reference `receive` gave, dropped once.
                unsafe { sd_device_unref(device) };
            }
            // 0 is a device the filter does not pass: there may be more. A
            // negative value is EAGAIN once all are read, or a message
            // read and ignored (another sender, malformed; also EAGAIN),
            // or an error such as ENOBUFS. Each has read its datagram: if
            // more wait, the fd is still readable and the next turn takes
            // them.
            if r < 0 {
                return any;
            }
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // SAFETY: the reference `new` took, dropped once; it closes the fd.
        unsafe { sd_device_monitor_unref(self.monitor) };
    }
}

fn errno(what: &str, r: c_int) -> String {
    format!("{what}: {}", std::io::Error::from_raw_os_error(-r))
}

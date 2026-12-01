//! libpulse on the shell's own loop: `pa_mainloop_api` – what libpulse asks
//! of a main loop – over `turn()`, as libpulse's `pa_glib_mainloop` gives it
//! GNOME's and KDE's shells their GLib loop (`glib-mainloop.c`). No thread:
//! libpulse's file descriptors are watches of the shell's `dispatch`, its
//! timers the dispatch's timeout, its deferred calls run once per turn.
//!
//! libpulse creates and frees its events from within their own callbacks: an
//! event freed is only marked dead and goes, with its destroy callback,
//! after the turn (as `glib-mainloop.c` cleans up its dead events).

use std::ffi::{c_int, c_void};
use std::os::fd::RawFd;
use std::time::{Duration, Instant};

/// `PA_IO_EVENT_*` (`mainloop-api.h`).
const IO_INPUT: c_int = 1;
const IO_OUTPUT: c_int = 2;
/// `PA_TIMEVAL_RTCLOCK` (`timeval.h`): a time on the monotonic clock, not
/// the wall clock, marked in `tv_usec`. libpulse sets it only for its own
/// main loop; read either way.
const TIMEVAL_RTCLOCK: i64 = 1 << 30;

type IoCb = unsafe extern "C" fn(*mut Api, *mut IoEvent, c_int, c_int, *mut c_void);
type IoDestroyCb = unsafe extern "C" fn(*mut Api, *mut IoEvent, *mut c_void);
type TimeCb = unsafe extern "C" fn(*mut Api, *mut TimeEvent, *const libc::timeval, *mut c_void);
type TimeDestroyCb = unsafe extern "C" fn(*mut Api, *mut TimeEvent, *mut c_void);
type DeferCb = unsafe extern "C" fn(*mut Api, *mut DeferEvent, *mut c_void);
type DeferDestroyCb = unsafe extern "C" fn(*mut Api, *mut DeferEvent, *mut c_void);

/// `pa_mainloop_api`, field by field.
#[repr(C)]
pub struct Api {
    userdata: *mut c_void,
    io_new: unsafe extern "C" fn(*mut Api, c_int, c_int, IoCb, *mut c_void) -> *mut IoEvent,
    io_enable: unsafe extern "C" fn(*mut IoEvent, c_int),
    io_free: unsafe extern "C" fn(*mut IoEvent),
    io_set_destroy: unsafe extern "C" fn(*mut IoEvent, Option<IoDestroyCb>),
    time_new:
        unsafe extern "C" fn(*mut Api, *const libc::timeval, TimeCb, *mut c_void) -> *mut TimeEvent,
    time_restart: unsafe extern "C" fn(*mut TimeEvent, *const libc::timeval),
    time_free: unsafe extern "C" fn(*mut TimeEvent),
    time_set_destroy: unsafe extern "C" fn(*mut TimeEvent, Option<TimeDestroyCb>),
    defer_new: unsafe extern "C" fn(*mut Api, DeferCb, *mut c_void) -> *mut DeferEvent,
    defer_enable: unsafe extern "C" fn(*mut DeferEvent, c_int),
    defer_free: unsafe extern "C" fn(*mut DeferEvent),
    defer_set_destroy: unsafe extern "C" fn(*mut DeferEvent, Option<DeferDestroyCb>),
    quit: unsafe extern "C" fn(*mut Api, c_int),
}

pub struct IoEvent {
    fd: RawFd,
    events: c_int,
    cb: IoCb,
    userdata: *mut c_void,
    destroy: Option<IoDestroyCb>,
    dead: bool,
}

pub struct TimeEvent {
    /// When it fires; `None` while disabled.
    at: Option<Instant>,
    /// The time as libpulse gave it, handed back to its callback.
    tv: libc::timeval,
    cb: TimeCb,
    userdata: *mut c_void,
    destroy: Option<TimeDestroyCb>,
    dead: bool,
}

pub struct DeferEvent {
    enabled: bool,
    cb: DeferCb,
    userdata: *mut c_void,
    destroy: Option<DeferDestroyCb>,
    dead: bool,
}

/// The events libpulse made, each a box this owns, by its pointer.
#[derive(Default)]
struct Events {
    io: Vec<*mut IoEvent>,
    time: Vec<*mut TimeEvent>,
    defer: Vec<*mut DeferEvent>,
}

/// What a watch of `watches` waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Read,
    Write,
}

/// The main loop: its `Api` stays where it is (libpulse keeps the pointer)
/// as long as this lives; drop it only after libpulse's context.
pub struct Mainloop {
    api: Box<Api>,
    events: Box<Events>,
    /// The watches of the last `watches`: which event, for what.
    watched: Vec<(*mut IoEvent, Wait)>,
}

impl Mainloop {
    pub fn new() -> Mainloop {
        let mut events = Box::<Events>::default();
        let api = Box::new(Api {
            userdata: (&raw mut *events).cast(),
            io_new,
            io_enable,
            io_free,
            io_set_destroy,
            time_new,
            time_restart,
            time_free,
            time_set_destroy,
            defer_new,
            defer_enable,
            defer_free,
            defer_set_destroy,
            quit,
        });
        Mainloop {
            api,
            events,
            watched: Vec::new(),
        }
    }

    /// What libpulse is given as its main loop.
    pub fn api(&mut self) -> *mut c_void {
        (&raw mut *self.api).cast()
    }

    /// The descriptors to wait on this turn, each for reading or writing.
    pub fn watches(&mut self) -> Vec<(RawFd, Wait)> {
        self.watched.clear();
        for &e in &self.events.io {
            // SAFETY: every pointer in `io` is a live box this owns.
            let event = unsafe { &*e };
            if event.dead {
                continue;
            }
            if event.events & IO_INPUT != 0 {
                self.watched.push((e, Wait::Read));
            }
            if event.events & IO_OUTPUT != 0 {
                self.watched.push((e, Wait::Write));
            }
        }
        self.watched
            .iter()
            // SAFETY: as above.
            .map(|&(e, wait)| (unsafe { (*e).fd }, wait))
            .collect()
    }

    /// How long the turn may wait: not at all with a deferred call due,
    /// else until the next timer; `None` without either.
    pub fn timeout(&self) -> Option<Duration> {
        // SAFETY: every pointer is a live box this owns.
        let defer = self
            .events
            .defer
            .iter()
            .any(|&e| unsafe { !(*e).dead && (*e).enabled });
        if defer {
            return Some(Duration::ZERO);
        }
        let now = Instant::now();
        self.events
            .time
            .iter()
            // SAFETY: as above.
            .filter_map(|&e| unsafe { (!(*e).dead).then_some((*e).at).flatten() })
            .min()
            .map(|at| at.saturating_duration_since(now))
    }

    /// After the turn's wait: the descriptors of `watches` that are ready,
    /// by their index there, then the timers due, then the deferred calls.
    pub fn dispatch(&mut self, ready: &[usize]) {
        let api = &raw mut *self.api;
        // Read and write of one descriptor in one callback.
        let mut fired: Vec<(*mut IoEvent, c_int)> = Vec::new();
        for &i in ready {
            let Some(&(e, wait)) = self.watched.get(i) else {
                continue;
            };
            let flag = match wait {
                Wait::Read => IO_INPUT,
                Wait::Write => IO_OUTPUT,
            };
            match fired.iter_mut().find(|(f, _)| *f == e) {
                Some((_, flags)) => *flags |= flag,
                None => fired.push((e, flag)),
            }
        }
        self.watched.clear();
        for (e, flags) in fired {
            // SAFETY: the event is a live box (freed ones stay until
            // `clean`); libpulse is called as its API says.
            unsafe {
                if !(*e).dead {
                    ((*e).cb)(api, e, (*e).fd, flags, (*e).userdata);
                }
            }
        }
        let now = Instant::now();
        let due: Vec<*mut TimeEvent> = self
            .events
            .time
            .iter()
            .copied()
            // SAFETY: as above.
            .filter(|&e| unsafe { !(*e).dead && (*e).at.is_some_and(|at| at <= now) })
            .collect();
        for e in due {
            // SAFETY: as above. A timer fires once, until restarted.
            unsafe {
                if !(*e).dead && (*e).at.is_some() {
                    (*e).at = None;
                    let tv = (*e).tv;
                    ((*e).cb)(api, e, &tv, (*e).userdata);
                }
            }
        }
        let defer: Vec<*mut DeferEvent> = self.events.defer.clone();
        for e in defer {
            // SAFETY: as above.
            unsafe {
                if !(*e).dead && (*e).enabled {
                    ((*e).cb)(api, e, (*e).userdata);
                }
            }
        }
        self.clean();
    }

    /// The events freed during the turn go, with their destroy callbacks.
    fn clean(&mut self) {
        let api = &raw mut *self.api;
        let events = &mut *self.events;
        events.io.retain(|&e| {
            // SAFETY: a box this owns; a dead one libpulse no longer uses,
            // dropped here once, after its destroy callback.
            unsafe {
                if !(*e).dead {
                    return true;
                }
                let event = Box::from_raw(e);
                if let Some(destroy) = event.destroy {
                    destroy(api, e, event.userdata);
                }
            }
            false
        });
        events.time.retain(|&e| {
            // SAFETY: as the IO events'.
            unsafe {
                if !(*e).dead {
                    return true;
                }
                let event = Box::from_raw(e);
                if let Some(destroy) = event.destroy {
                    destroy(api, e, event.userdata);
                }
            }
            false
        });
        events.defer.retain(|&e| {
            // SAFETY: as the IO events'.
            unsafe {
                if !(*e).dead {
                    return true;
                }
                let event = Box::from_raw(e);
                if let Some(destroy) = event.destroy {
                    destroy(api, e, event.userdata);
                }
            }
            false
        });
    }
}

impl Drop for Mainloop {
    /// Every event goes, as `pa_glib_mainloop_free` frees them: the context
    /// that made them is gone before.
    fn drop(&mut self) {
        // SAFETY: the boxes this owns; marking them dead lets `clean` drop
        // each once.
        unsafe {
            for &e in &self.events.io {
                (*e).dead = true;
            }
            for &e in &self.events.time {
                (*e).dead = true;
            }
            for &e in &self.events.defer {
                (*e).dead = true;
            }
        }
        self.clean();
    }
}

/// The events of the main loop `a` belongs to.
///
/// # Safety
/// `a` is the `Api` of a live `Mainloop`.
unsafe fn events<'a>(a: *mut Api) -> &'a mut Events {
    // SAFETY: the caller's; `userdata` points at the loop's `Events`.
    unsafe { &mut *(*a).userdata.cast::<Events>() }
}

/// When `tv` is, on the monotonic clock (`Instant`).
///
/// # Safety
/// `tv` is null or a valid `timeval`.
unsafe fn instant(tv: *const libc::timeval) -> (Option<Instant>, libc::timeval) {
    let zero = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    if tv.is_null() {
        return (None, zero);
    }
    // SAFETY: the caller's.
    let given = unsafe { *tv };
    let monotonic = given.tv_usec & TIMEVAL_RTCLOCK != 0;
    let at = given.tv_sec as i128 * 1_000_000 + (given.tv_usec & !TIMEVAL_RTCLOCK) as i128;
    let clock = if monotonic {
        rustix::time::ClockId::Monotonic
    } else {
        rustix::time::ClockId::Realtime
    };
    let now = rustix::time::clock_gettime(clock);
    let now = now.tv_sec as i128 * 1_000_000 + now.tv_nsec as i128 / 1000;
    let ahead = u64::try_from((at - now).max(0)).unwrap_or(u64::MAX);
    (Some(Instant::now() + Duration::from_micros(ahead)), given)
}

unsafe extern "C" fn io_new(
    a: *mut Api,
    fd: c_int,
    events: c_int,
    cb: IoCb,
    userdata: *mut c_void,
) -> *mut IoEvent {
    let e = Box::into_raw(Box::new(IoEvent {
        fd,
        events,
        cb,
        userdata,
        destroy: None,
        dead: false,
    }));
    // SAFETY: libpulse calls this with the API it was given.
    unsafe { self::events(a) }.io.push(e);
    e
}

unsafe extern "C" fn io_enable(e: *mut IoEvent, events: c_int) {
    // SAFETY: libpulse passes an event `io_new` made, not yet freed.
    unsafe { (*e).events = events };
}

unsafe extern "C" fn io_free(e: *mut IoEvent) {
    // SAFETY: as `io_enable`; it goes after the turn (`clean`).
    unsafe { (*e).dead = true };
}

unsafe extern "C" fn io_set_destroy(e: *mut IoEvent, cb: Option<IoDestroyCb>) {
    // SAFETY: as `io_enable`.
    unsafe { (*e).destroy = cb };
}

unsafe extern "C" fn time_new(
    a: *mut Api,
    tv: *const libc::timeval,
    cb: TimeCb,
    userdata: *mut c_void,
) -> *mut TimeEvent {
    // SAFETY: libpulse passes null or a valid time.
    let (at, tv) = unsafe { instant(tv) };
    let e = Box::into_raw(Box::new(TimeEvent {
        at,
        tv,
        cb,
        userdata,
        destroy: None,
        dead: false,
    }));
    // SAFETY: libpulse calls this with the API it was given.
    unsafe { events(a) }.time.push(e);
    e
}

unsafe extern "C" fn time_restart(e: *mut TimeEvent, tv: *const libc::timeval) {
    // SAFETY: an event `time_new` made, not yet freed; a valid time or null
    // (disabled).
    unsafe {
        let (at, tv) = instant(tv);
        (*e).at = at;
        (*e).tv = tv;
    }
}

unsafe extern "C" fn time_free(e: *mut TimeEvent) {
    // SAFETY: as `time_restart`; it goes after the turn.
    unsafe { (*e).dead = true };
}

unsafe extern "C" fn time_set_destroy(e: *mut TimeEvent, cb: Option<TimeDestroyCb>) {
    // SAFETY: as `time_restart`.
    unsafe { (*e).destroy = cb };
}

unsafe extern "C" fn defer_new(a: *mut Api, cb: DeferCb, userdata: *mut c_void) -> *mut DeferEvent {
    let e = Box::into_raw(Box::new(DeferEvent {
        enabled: true,
        cb,
        userdata,
        destroy: None,
        dead: false,
    }));
    // SAFETY: libpulse calls this with the API it was given.
    unsafe { events(a) }.defer.push(e);
    e
}

unsafe extern "C" fn defer_enable(e: *mut DeferEvent, b: c_int) {
    // SAFETY: an event `defer_new` made, not yet freed.
    unsafe { (*e).enabled = b != 0 };
}

unsafe extern "C" fn defer_free(e: *mut DeferEvent) {
    // SAFETY: as `defer_enable`; it goes after the turn.
    unsafe { (*e).dead = true };
}

unsafe extern "C" fn defer_set_destroy(e: *mut DeferEvent, cb: Option<DeferDestroyCb>) {
    // SAFETY: as `defer_enable`.
    unsafe { (*e).destroy = cb };
}

/// Only for a loop libpulse runs itself (`pa_mainloop_run`); the shell's
/// never ends by libpulse.
unsafe extern "C" fn quit(_: *mut Api, _: c_int) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::ptr;

    thread_local! {
        static CALLS: Cell<u32> = const { Cell::new(0) };
        static DESTROYED: Cell<u32> = const { Cell::new(0) };
    }

    unsafe extern "C" fn count_io(
        _: *mut Api,
        e: *mut IoEvent,
        _: c_int,
        flags: c_int,
        _: *mut c_void,
    ) {
        CALLS.set(CALLS.get() + flags as u32);
        // An event freed from its own callback stays until the turn ends.
        // SAFETY: the event is alive in its callback.
        unsafe { io_free(e) };
    }

    unsafe extern "C" fn count_time(
        _: *mut Api,
        _: *mut TimeEvent,
        _: *const libc::timeval,
        _: *mut c_void,
    ) {
        CALLS.set(CALLS.get() + 100);
    }

    unsafe extern "C" fn count_defer(_: *mut Api, e: *mut DeferEvent, _: *mut c_void) {
        CALLS.set(CALLS.get() + 1000);
        // SAFETY: the event is alive in its callback.
        unsafe { defer_enable(e, 0) };
    }

    unsafe extern "C" fn destroyed(_: *mut Api, _: *mut IoEvent, _: *mut c_void) {
        DESTROYED.set(DESTROYED.get() + 1);
    }

    /// What libpulse does with a loop: an IO event for reading and writing
    /// that frees itself when called, a timer due now, a deferred call
    /// that disables itself.
    #[test]
    fn runs_libpulses_events() {
        let mut lp = Mainloop::new();
        let api = lp.api().cast::<Api>();
        // SAFETY: as libpulse would call the API.
        unsafe {
            let io = io_new(api, 7, IO_INPUT | IO_OUTPUT, count_io, ptr::null_mut());
            io_set_destroy(io, Some(destroyed));
            let now = libc::timeval {
                tv_sec: 0,
                tv_usec: 0,
            };
            let t = time_new(api, &now, count_time, ptr::null_mut());
            let _ = t;
            let _ = defer_new(api, count_defer, ptr::null_mut());
        }
        assert_eq!(lp.timeout(), Some(Duration::ZERO), "a deferred call is due");
        let watches = lp.watches();
        assert_eq!(watches, [(7, Wait::Read), (7, Wait::Write)]);
        lp.dispatch(&[0, 1]);
        // Read and write in one call (1 + 2), the timer once (100), the
        // deferred call once (1000); the freed IO event destroyed.
        assert_eq!(CALLS.get(), 1103);
        assert_eq!(DESTROYED.get(), 1);
        assert!(lp.watches().is_empty());
        assert_eq!(
            lp.timeout(),
            None,
            "the timer fired, the deferred call is off"
        );
        lp.dispatch(&[]);
        assert_eq!(CALLS.get(), 1103);
    }

    /// A timer in the future: the turn waits until then.
    #[test]
    fn waits_for_the_next_timer() {
        let mut lp = Mainloop::new();
        let api = lp.api().cast::<Api>();
        let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
        let in_a_second = libc::timeval {
            tv_sec: now.tv_sec + 1,
            tv_usec: (now.tv_nsec / 1000) as i64 | TIMEVAL_RTCLOCK,
        };
        // SAFETY: as libpulse would call the API.
        let t = unsafe { time_new(api, &in_a_second, count_time, ptr::null_mut()) };
        let wait = lp.timeout().unwrap();
        assert!(wait > Duration::from_millis(900) && wait <= Duration::from_secs(1));
        // SAFETY: as above; null disables it.
        unsafe { time_restart(t, ptr::null()) };
        assert_eq!(lp.timeout(), None);
    }
}

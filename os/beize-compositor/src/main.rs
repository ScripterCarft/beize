//! `beize-compositor` – Beize's compositor (ADR 0027). Runs as the logged-in
//! user, never as root: logind opens the GPU and input devices for it
//! (libseat). Its parts:
//!
//! - `gpu`, `output`: the GPU, the screen and Beize's own frame loop with
//!   the Vulkan renderer (`render`, §7); it draws only what changed, just
//!   before the vblank (`schedule`), and measures itself (`pacing`).
//! - `state`: the Wayland protocols and when the screen is drawn;
//!   `scene` what a frame shows, front to back, and its live glass;
//!   `shell`: windows (xdg-shell), `windows` their places, `decorations`
//!   the frames of other apps' windows (xdg-decoration), `corners` round
//!   corners and shadows of all; `layers`: the
//!   panels of Beize's shell (wlr-layer-shell), which only the shell may
//!   draw (`trust`).
//! - `input`, `keyboard`, `cursor`: libinput, the layout localed set, the
//!   pointer on the cursor plane.
//! - `opening`: the desktop appears in one piece, once the shell is ready.
//! - `activation`: windows that ask to become active (xdg-activation).
//! - `apps`: apps in the user's service manager (the terminal).
//! - `login`: the greeter's session (ADR 0036) and telling beize-login
//!   that the screen shows.
//!
//! Clients connect on `$XDG_RUNTIME_DIR/wayland-0`. It runs as
//! `beize-compositor.service`, which beize-session starts.

mod activation;
mod animation;
mod app_keys;
mod app_menu;
mod apps;
mod backdrop;
mod content;
mod corners;
mod cursor;
mod decorations;
mod error;
mod forward;
mod genie;
mod glass;
mod gpu;
mod gpu_events;
mod hold;
mod idle;
mod input;
mod keyboard;
mod layers;
mod light;
mod lock;
mod log;
mod login;
mod miniature;
mod opening;
mod output;
mod pacing;
mod render;
mod sandbox;
mod scale;
mod scene;
mod schedule;
mod screenshot;
mod shell;
mod shell_v1;
mod sources;
mod state;
mod switcher;
mod syncobj;
mod timing;
mod trust;
mod windows;

use std::ffi::{CString, c_char, c_int};
use std::process::ExitCode;

use smithay::backend::libinput::{LibinputInputBackend, LibinputSessionInterface};
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::session::{Event as SessionEvent, Session};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{EventLoop, Interest, Mode, PostAction};
use smithay::reexports::input::Libinput;
use smithay::reexports::wayland_server::Display;
use smithay::wayland::socket::ListeningSocketSource;
use tracing::{error, info, warn};

use crate::error::{Context, Result, error};
use state::State;

/// The socket clients connect on: a fixed name, as mutter's and KWin's,
/// since each user has one compositor; beize-session tells the user's
/// service manager the same as WAYLAND_DISPLAY.
const SOCKET: &str = "wayland-0";

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_notify(unset_environment: c_int, state: *const c_char) -> c_int;
    fn sd_watchdog_enabled(unset_environment: c_int, usec: *mut u64) -> c_int;
}

/// Tells systemd the desktop can start (Type=notify): beize-session.target
/// becomes active, the shell starts. Once the first screen is taken
/// (`State::first_screen`); started by hand, there is no one to tell.
pub(crate) fn notify_ready() {
    READY.store(true, std::sync::atomic::Ordering::Relaxed);
    // SAFETY: a NUL-terminated string that sd_notify only reads.
    let r = unsafe { sd_notify(0, c"READY=1".as_ptr()) };
    if r < 0 {
        warn!(
            "telling systemd it is ready: {}",
            std::io::Error::from_raw_os_error(-r)
        );
    }
}

/// It told systemd it is ready (`notify_ready`).
static READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How long a start may go without its loop beating (`watchdog`): the
/// unit's TimeoutStartSec=, the same 60 s.
const START_BOUND_USEC: u64 = 60_000_000;

/// Tells systemd the event loop runs (`WatchdogSec=`), at half its
/// interval, from the loop itself: a compositor that hangs – the desktop
/// frozen before or after it showed – is ended by systemd, its session
/// with it, and beize-login brings the greeter back (ADR 0036 §1.4).
///
/// systemd watches only from READY=1 on (`service.c`,
/// `SERVICE_STATE_WITH_WATCHDOG`); before, while it waits for a screen or
/// for its session to become active, as long as that takes, the loop
/// extends its start timeout instead (`EXTEND_TIMEOUT_USEC`, sd_notify(3):
/// for a start that is slow but alive). A loop stuck before its first
/// frame then ends as one stuck after it. Not every step of the start
/// beats, though: opening the GPU builds its pipelines in one go, which a
/// cold shader cache on an old PC may take long for – the start's bound is
/// ADR 0036's for that (§1.1, 60 s), the unit's TimeoutStartSec=.
fn watchdog(handle: &smithay::reexports::calloop::LoopHandle<'static, State>) -> Result<()> {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    let mut usec = 0u64;
    // SAFETY: a valid out pointer.
    if unsafe { sd_watchdog_enabled(0, &mut usec) } <= 0 || usec == 0 {
        return Ok(());
    }
    let every = std::time::Duration::from_micros(usec / 2);
    // From each beat on: the start's bound again.
    let extend = CString::new(format!("EXTEND_TIMEOUT_USEC={START_BOUND_USEC}"))
        .map_err(|e| error(format!("the start timeout's extension: {e}")))?;
    let beat = move || {
        // SAFETY: NUL-terminated strings that sd_notify only reads.
        unsafe {
            if READY.load(std::sync::atomic::Ordering::Relaxed) {
                sd_notify(0, c"WATCHDOG=1".as_ptr());
            } else {
                sd_notify(0, extend.as_ptr());
            }
        }
    };
    beat();
    handle
        .insert_source(Timer::from_duration(every), move |_, _, _| {
            beat();
            TimeoutAction::ToDuration(every)
        })
        .map_err(|e| error(format!("the watchdog's timer: {}", e.error)))?;
    Ok(())
}

fn main() -> ExitCode {
    log::init();
    // `beize-compositor-check.service`: part of what makes a start good.
    let result = if std::env::args().nth(1).as_deref() == Some("--check") {
        gpu::check()
    } else {
        run()
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            error!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// libinput says that the kernel dropped input it was not read in time
/// (SYN_DROPPED: keys typed are gone) only as information, and by default
/// it speaks of errors alone: lost keys left no trace (17.12.).
fn say_lost_input(libinput: &Libinput) {
    use smithay::reexports::input::{AsRaw, ffi};
    // SAFETY: a live context; the priority is one of libinput's.
    unsafe {
        ffi::libinput_log_set_priority(
            libinput.as_raw_mut(),
            ffi::libinput_log_priority_LIBINPUT_LOG_PRIORITY_INFO,
        );
    }
}

fn run() -> Result<()> {
    let mut event_loop: EventLoop<State> = EventLoop::try_new().context("event loop")?;
    let handle = event_loop.handle();
    watchdog(&handle)?;
    info!("starting");
    let (session, session_events) =
        LibSeatSession::new().context("the logind session (libseat)")?;

    let libinput =
        Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(session.clone().into());
    say_lost_input(&libinput);
    handle
        .insert_source(
            LibinputInputBackend::new(libinput.clone()),
            |event, _, state| input::handle(state, event),
        )
        .map_err(|e| error(format!("input events: {}", e.error)))?;

    let display: Display<State> = Display::new().context("Wayland display")?;
    // What a client has not read yet, before it is cut off: the default,
    // 4 KiB, is half a second of a fast mouse over an app that hangs, which
    // then was gone with its work. 1 MiB, as KWin, Mutter and Sway.
    display.handle().set_default_max_buffer_size(1 << 20);
    let mut state = State::new(
        display.handle(),
        handle.clone(),
        event_loop.get_signal(),
        session,
        libinput,
    )?;
    lock::follow_logind(&handle);
    handle
        .insert_source(
            Generic::new(display, Interest::READ, Mode::Level),
            |_, display, state| {
                // SAFETY: the display is only borrowed here, never moved or
                // dropped while the source holds it.
                unsafe { display.get_mut() }
                    .dispatch_clients(state)
                    .map_err(std::io::Error::other)?;
                state.keep_clipboard();
                Ok(PostAction::Continue)
            },
        )
        .map_err(|e| error(format!("Wayland events: {}", e.error)))?;
    let socket = ListeningSocketSource::with_name(SOCKET).context("Wayland socket")?;
    info!(
        "clients connect on {}",
        socket.socket_name().to_string_lossy()
    );
    handle
        .insert_source(socket, |stream, _, state| {
            state::insert_client(state, stream, None);
        })
        .map_err(|e| error(format!("Wayland socket: {}", e.error)))?;

    match keyboard::Watch::new() {
        Ok(watch) => {
            handle
                .insert_source(
                    Generic::new(watch, Interest::READ, Mode::Level),
                    |_, watch, state| {
                        if watch.changed() {
                            state.reload_layout();
                        }
                        Ok(PostAction::Continue)
                    },
                )
                .map_err(|e| error(format!("layout changes: {}", e.error)))?;
        }
        Err(e) => warn!("layout changes are not followed: {e}"),
    }

    match app_keys::Watch::new() {
        Ok(watch) => {
            handle
                .insert_source(
                    Generic::new(watch, Interest::READ, Mode::Level),
                    |_, watch, state| {
                        if watch.changed() {
                            state.app_keys = app_keys::AppKeys::read();
                        }
                        Ok(PostAction::Continue)
                    },
                )
                .map_err(|e| error(format!("the apps' keys: {}", e.error)))?;
        }
        Err(e) => warn!("the apps' keys are not followed: {e}"),
    }

    handle
        .insert_source(session_events, |event, _, state| match event {
            SessionEvent::PauseSession => {
                info!("session paused");
                state.pause();
            }
            SessionEvent::ActivateSession => {
                info!("session active");
                if let Err(e) = state.activate() {
                    state.fail(e);
                }
            }
        })
        .map_err(|e| error(format!("session events: {}", e.error)))?;

    state.lock_if_slept();
    if state.session.is_active() {
        state.activate()?;
    } else {
        // Not in front – a sign-in: beize-login switches once the desktop
        // is prepared (ADR 0036 §1.4). The input devices are the session's
        // in front until then: `activate` takes them.
        info!("the session is not in front: preparing");
        state.start(false)?;
    }
    event_loop
        .run(None, &mut state, |state| {
            state.popup_grab_ended();
            input::follow_pointer(state);
            // Changes are drawn at their vblank's deadline (`State::changed`);
            // the clients hear everything before we sleep.
            if let Err(e) = state.display.flush_clients() {
                warn!("sending to clients: {e}");
            }
        })
        .context("event loop")?;
    state.failure().map_or(Ok(()), Err)
}

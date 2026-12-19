//! `--paced pointer`, `--paced window`: `FRAMES` commits at once, each waiting
//! for the one before it to show (wp_fifo) – on the pointer's image, or on the
//! window, which the test opens while another session has the screen. All of
//! them must come through; one line at the end: how many were answered with
//! "frame done", how many showed.

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::WlBuffer,
    wl_callback::{self, WlCallback},
    wl_compositor::WlCompositor,
    wl_pointer::{self, WlPointer},
    wl_registry::WlRegistry,
    wl_seat::WlSeat,
    wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::wp::fifo::v1::client::{
    wp_fifo_manager_v1::WpFifoManagerV1, wp_fifo_v1::WpFifoV1,
};
use wayland_protocols::wp::presentation_time::client::{
    wp_presentation::WpPresentation,
    wp_presentation_feedback::{self, WpPresentationFeedback},
};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::XdgToplevel,
    xdg_wm_base::{self, XdgWmBase},
};

const FRAMES: u32 = 5;
/// In the background a frame is let go each second.
const AT_MOST: Duration = Duration::from_secs(15);
const WINDOW: i32 = 300;
const POINTER: i32 = 32;

#[derive(Default)]
struct App {
    configured: bool,
    /// The serial of the pointer's enter.
    entered: Option<u32>,
    done: u32,
    shown: u32,
    discarded: u32,
}

fn bind<I>(globals: &GlobalList, qh: &QueueHandle<App>, version: u32) -> Result<I, String>
where
    I: wayland_client::Proxy + 'static,
    App: Dispatch<I, ()>,
{
    globals
        .bind(qh, 1..=version, ())
        .map_err(|e| format!("no {}: {e}", I::interface().name))
}

fn buffer(shm: &WlShm, qh: &QueueHandle<App>, size: i32) -> Result<WlBuffer, String> {
    let fd = rustix::fs::memfd_create("beize-testclient", rustix::fs::MemfdFlags::CLOEXEC)
        .map_err(|e| format!("memfd: {e}"))?;
    let file = File::from(fd);
    let pixels = vec![0xffu8; (size * size * 4) as usize];
    file.write_all_at(&pixels, 0)
        .map_err(|e| format!("writing the buffer: {e}"))?;
    let pool: WlShmPool = shm.create_pool(file.as_fd(), size * size * 4, qh, ());
    let buffer = pool.create_buffer(0, size, size, size * 4, wl_shm::Format::Xrgb8888, qh, ());
    pool.destroy();
    Ok(buffer)
}

/// Handles events until `until` holds; false at the deadline.
fn wait(
    queue: &mut EventQueue<App>,
    app: &mut App,
    deadline: Instant,
    until: impl Fn(&App) -> bool,
) -> Result<bool, String> {
    loop {
        queue
            .dispatch_pending(app)
            .map_err(|e| format!("dispatching: {e}"))?;
        if until(app) {
            return Ok(true);
        }
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            return Ok(false);
        };
        queue.flush().map_err(|e| format!("sending: {e}"))?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let fd = guard.connection_fd();
        let mut fds = [PollFd::new(&fd, PollFlags::IN)];
        let left = Timespec::try_from(left).map_err(|e| e.to_string())?;
        if poll(&mut fds, Some(&left)).map_err(|e| format!("poll: {e}"))? > 0 {
            match guard.read() {
                Ok(_) => {}
                // Nothing to read after all (`dispatch` in main.rs).
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(format!("reading: {e}")),
            }
        }
    }
}

pub fn run(what: &str) -> Result<(), String> {
    let pointer = match what {
        "pointer" => true,
        "window" => false,
        other => return Err(format!("--paced: pointer or window, not {other}")),
    };
    let connection = Connection::connect_to_env().map_err(|e| format!("connecting: {e}"))?;
    let (globals, mut queue) =
        registry_queue_init::<App>(&connection).map_err(|e| format!("registry: {e}"))?;
    let qh = queue.handle();
    let compositor: WlCompositor = bind(&globals, &qh, 4)?;
    let shm: WlShm = bind(&globals, &qh, 1)?;
    let wm_base: XdgWmBase = bind(&globals, &qh, 1)?;
    let seat: WlSeat = bind(&globals, &qh, 5)?;
    let fifos: WpFifoManagerV1 = bind(&globals, &qh, 1)?;
    let presentation: WpPresentation = bind(&globals, &qh, 1)?;
    let mut app = App::default();

    let window = compositor.create_surface(&qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&window, &qh, ());
    let toplevel = xdg_surface.get_toplevel(&qh, ());
    toplevel.set_app_id(format!("beize-paced-{what}"));
    window.commit();
    let deadline = Instant::now() + AT_MOST;
    if !wait(&mut queue, &mut app, deadline, |a| a.configured)? {
        return Err("no configure".into());
    }
    let window_buffer = buffer(&shm, &qh, WINDOW)?;
    let (surface, shows, size) = if pointer {
        window.attach(Some(&window_buffer), 0, 0);
        window.commit();
        let wl_pointer = seat.get_pointer(&qh, ());
        println!("paced waits for the pointer");
        if !wait(&mut queue, &mut app, deadline, |a| a.entered.is_some())? {
            return Err("the pointer did not come".into());
        }
        let image = compositor.create_surface(&qh, ());
        wl_pointer.set_cursor(app.entered.unwrap_or(0), Some(&image), 0, 0);
        (image, buffer(&shm, &qh, POINTER)?, POINTER)
    } else {
        (window, window_buffer, WINDOW)
    };
    let fifo: WpFifoV1 = fifos.get_fifo(&surface, &qh, ());
    for _ in 0..FRAMES {
        surface.attach(Some(&shows), 0, 0);
        surface.damage_buffer(0, 0, size, size);
        fifo.wait_barrier();
        fifo.set_barrier();
        surface.frame(&qh, ());
        presentation.feedback(&surface, &qh, ());
        surface.commit();
    }
    // Who hears of a window's last frame that nobody sees? Nobody.
    let deadline = Instant::now() + AT_MOST;
    wait(&mut queue, &mut app, deadline, |a| {
        a.done == FRAMES && (!pointer || a.shown + a.discarded == FRAMES)
    })?;
    println!(
        "paced {what}: {} of {FRAMES} done, {} shown",
        app.done, app.shown
    );
    Ok(())
}

impl Dispatch<WlRegistry, GlobalListContents> for App {
    fn event(
        _: &mut App,
        _: &WlRegistry,
        _: <WlRegistry as wayland_client::Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}

impl Dispatch<XdgWmBase, ()> for App {
    fn event(
        _: &mut App,
        wm_base: &XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, ()> for App {
    fn event(
        app: &mut App,
        surface: &XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
            app.configured = true;
        }
    }
}

impl Dispatch<WlPointer, ()> for App {
    fn event(
        app: &mut App,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let wl_pointer::Event::Enter { serial, .. } = event {
            app.entered = Some(serial);
        }
    }
}

impl Dispatch<WlCallback, ()> for App {
    fn event(
        app: &mut App,
        _: &WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            app.done += 1;
        }
    }
}

impl Dispatch<WpPresentationFeedback, ()> for App {
    fn event(
        app: &mut App,
        _: &WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        match event {
            wp_presentation_feedback::Event::Presented { .. } => app.shown += 1,
            wp_presentation_feedback::Event::Discarded => app.discarded += 1,
            _ => {}
        }
    }
}

delegate_noop!(App: ignore WlCompositor);
delegate_noop!(App: ignore WlSurface);
delegate_noop!(App: ignore WlSeat);
delegate_noop!(App: ignore WlShm);
delegate_noop!(App: ignore WlShmPool);
delegate_noop!(App: ignore WlBuffer);
delegate_noop!(App: ignore XdgToplevel);
delegate_noop!(App: ignore WpFifoManagerV1);
delegate_noop!(App: ignore WpFifoV1);
delegate_noop!(App: ignore WpPresentation);

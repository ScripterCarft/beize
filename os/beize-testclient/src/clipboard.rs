//! `--copy TEXT` and `--paste`: copy and paste as an app does
//! (wl_data_device), with the compositor between them.
//!
//! `--copy` opens a window and, once it has the keyboard, puts `TEXT` on the
//! clipboard as plain text; it answers what is asked of it and ends once it
//! answered (the compositor keeps a copy), or after `WAIT`. `--paste` opens
//! a window and, once it has the keyboard and the clipboard holds plain
//! text, reads it: `paste: <text>`, or `paste: none` after `WAIT`.

use std::fs::File;
use std::io::{Read as _, Write as _};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt as _;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::WlBuffer,
    wl_compositor::WlCompositor,
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::WlDataDeviceManager,
    wl_data_offer::{self, WlDataOffer},
    wl_data_source::{self, WlDataSource},
    wl_keyboard::{self, WlKeyboard},
    wl_registry::WlRegistry,
    wl_seat::{self, WlSeat},
    wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop, event_created_child,
};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::XdgToplevel,
    xdg_wm_base::{self, XdgWmBase},
};

/// The type both sides use.
const TEXT_TYPE: &str = "text/plain;charset=utf-8";

/// How long either side waits for the other.
const WAIT: Duration = Duration::from_secs(5);

const SIZE: i32 = 100;

#[derive(Default)]
struct App {
    configured: bool,
    /// The serial of the keyboard's enter.
    entered: Option<u32>,
    /// What to hand out, and whether it was asked for.
    text: String,
    sent: bool,
    /// The offer being announced, with its types, and the clipboard's.
    offered: Option<(WlDataOffer, Vec<String>)>,
    selection: Option<(WlDataOffer, Vec<String>)>,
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

/// Dispatches until `until` holds or `WAIT` passed; whether it held.
fn wait(
    connection: &Connection,
    queue: &mut EventQueue<App>,
    app: &mut App,
    until: impl Fn(&App) -> bool,
) -> Result<bool, String> {
    let deadline = Instant::now() + WAIT;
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
        connection.flush().map_err(|e| format!("sending: {e}"))?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let ready = {
            let fd = guard.connection_fd();
            let mut fds = [PollFd::new(&fd, PollFlags::IN)];
            let timeout = Timespec {
                tv_sec: left.as_secs().try_into().unwrap_or(i64::MAX),
                tv_nsec: left.subsec_nanos().into(),
            };
            poll(&mut fds, Some(&timeout)).map_err(|e| format!("poll: {e}"))?
        };
        if ready > 0 {
            guard.read().map_err(|e| format!("reading: {e}"))?;
        }
    }
}

/// A window with the keyboard.
fn window(
    connection: &Connection,
    queue: &mut EventQueue<App>,
    app: &mut App,
    globals: &GlobalList,
    app_id: &str,
) -> Result<(), String> {
    let qh = queue.handle();
    let compositor: WlCompositor = bind(globals, &qh, 4)?;
    let shm: WlShm = bind(globals, &qh, 1)?;
    let wm_base: XdgWmBase = bind(globals, &qh, 1)?;
    let surface = compositor.create_surface(&qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg_surface.get_toplevel(&qh, ());
    toplevel.set_app_id(app_id.into());
    surface.commit();
    if !wait(connection, queue, app, |a| a.configured)? {
        return Err("the window was never configured".into());
    }
    let fd = rustix::fs::memfd_create("beize-testclient", rustix::fs::MemfdFlags::CLOEXEC)
        .map_err(|e| format!("memfd: {e}"))?;
    let file = File::from(fd);
    file.write_all_at(&vec![0xffu8; (SIZE * SIZE * 4) as usize], 0)
        .map_err(|e| format!("writing the buffer: {e}"))?;
    let pool: WlShmPool = shm.create_pool(file.as_fd(), SIZE * SIZE * 4, &qh, ());
    let buffer = pool.create_buffer(0, SIZE, SIZE, SIZE * 4, wl_shm::Format::Xrgb8888, &qh, ());
    pool.destroy();
    surface.attach(Some(&buffer), 0, 0);
    surface.commit();
    if !wait(connection, queue, app, |a| a.entered.is_some())? {
        return Err("the window never got the keyboard".into());
    }
    Ok(())
}

pub fn copy(text: &str) -> Result<(), String> {
    let connection = Connection::connect_to_env().map_err(|e| format!("connecting: {e}"))?;
    let (globals, mut queue) =
        registry_queue_init::<App>(&connection).map_err(|e| format!("registry: {e}"))?;
    let qh = queue.handle();
    let seat: WlSeat = bind(&globals, &qh, 5)?;
    let manager: WlDataDeviceManager = bind(&globals, &qh, 3)?;
    let device = manager.get_data_device(&seat, &qh, ());
    let mut app = App {
        text: text.to_owned(),
        ..App::default()
    };
    window(
        &connection,
        &mut queue,
        &mut app,
        &globals,
        "beize-testclient-copy",
    )?;
    let source = manager.create_data_source(&qh, ());
    source.offer(TEXT_TYPE.into());
    device.set_selection(Some(&source), app.entered.unwrap_or(0));
    let answered = wait(&connection, &mut queue, &mut app, |a| a.sent)?;
    println!("copy: {}", if answered { "read" } else { "unread" });
    Ok(())
}

pub fn paste() -> Result<(), String> {
    let connection = Connection::connect_to_env().map_err(|e| format!("connecting: {e}"))?;
    let (globals, mut queue) =
        registry_queue_init::<App>(&connection).map_err(|e| format!("registry: {e}"))?;
    let qh = queue.handle();
    let seat: WlSeat = bind(&globals, &qh, 5)?;
    let manager: WlDataDeviceManager = bind(&globals, &qh, 3)?;
    let _device = manager.get_data_device(&seat, &qh, ());
    let mut app = App::default();
    window(
        &connection,
        &mut queue,
        &mut app,
        &globals,
        "beize-testclient-paste",
    )?;
    let text = |a: &App| {
        a.selection
            .as_ref()
            .is_some_and(|(_, types)| types.iter().any(|t| t == TEXT_TYPE))
    };
    if !wait(&connection, &mut queue, &mut app, text)? {
        println!("paste: none");
        return Ok(());
    }
    let Some((offer, _)) = &app.selection else {
        return Ok(());
    };
    let (read, write): (OwnedFd, OwnedFd) =
        rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)
            .map_err(|e| format!("pipe: {e}"))?;
    offer.receive(TEXT_TYPE.into(), write.as_fd());
    drop(write);
    connection.flush().map_err(|e| format!("sending: {e}"))?;
    let mut pasted = String::new();
    File::from(read)
        .read_to_string(&mut pasted)
        .map_err(|e| format!("reading the clipboard: {e}"))?;
    println!("paste: {pasted}");
    Ok(())
}

impl Dispatch<WlRegistry, GlobalListContents> for App {
    fn event(
        _: &mut App,
        _: &WlRegistry,
        _: wayland_client::protocol::wl_registry::Event,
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
        xdg_surface: &XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg_surface.ack_configure(serial);
            app.configured = true;
        }
    }
}

impl Dispatch<WlSeat, ()> for App {
    fn event(
        _: &mut App,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<App>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = event
            && capabilities.contains(wl_seat::Capability::Keyboard)
        {
            seat.get_keyboard(qh, ());
        }
    }
}

impl Dispatch<WlKeyboard, ()> for App {
    fn event(
        app: &mut App,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let wl_keyboard::Event::Enter { serial, .. } = event {
            app.entered.get_or_insert(serial);
        }
    }
}

impl Dispatch<WlDataSource, ()> for App {
    fn event(
        app: &mut App,
        _: &WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let wl_data_source::Event::Send { fd, .. } = event {
            let _ = File::from(fd).write_all(app.text.as_bytes());
            app.sent = true;
        }
    }
}

impl Dispatch<WlDataDevice, ()> for App {
    fn event(
        app: &mut App,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { id } => app.offered = Some((id, Vec::new())),
            wl_data_device::Event::Selection { id } => {
                app.selection = match (id, app.offered.take()) {
                    (Some(id), Some((offer, types))) if offer == id => Some((offer, types)),
                    _ => None,
                };
            }
            _ => {}
        }
    }

    event_created_child!(App, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for App {
    fn event(
        app: &mut App,
        offer: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event
            && let Some((offered, types)) = &mut app.offered
            && offered == offer
        {
            types.push(mime_type);
        }
    }
}

delegate_noop!(App: ignore WlCompositor);
delegate_noop!(App: ignore WlSurface);
delegate_noop!(App: ignore WlShm);
delegate_noop!(App: ignore WlShmPool);
delegate_noop!(App: ignore WlBuffer);
delegate_noop!(App: ignore XdgToplevel);
delegate_noop!(App: ignore WlDataDeviceManager);

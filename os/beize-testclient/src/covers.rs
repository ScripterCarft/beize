//! `--covers stays|behind`: an app that would hide the menu bar, and with it who
//! hears or films (ADR 0039 §4).
//!
//! `stays` opens a fullscreen window, asks to leave that and never answers the
//! compositor's configure: its window fills the screen on. `behind` opens a window
//! and another over it, and only then asks for fullscreen for the first, which
//! does not have the keyboard. Each prints `covers: done` then, and stays until it
//! is ended.

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::WlBuffer,
    wl_compositor::WlCompositor,
    wl_registry::WlRegistry,
    wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};

use crate::{Result, missing};

const SIZE: (i32, i32) = (300, 200);

#[derive(Default)]
struct App {
    /// By the window's number: the size the last configure asked for, and whether
    /// one came.
    asked: [(i32, i32); 2],
    configured: [bool; 2],
    /// Nothing is acknowledged any more.
    silent: bool,
}

struct Window {
    number: usize,
    surface: WlSurface,
    xdg_surface: XdgSurface,
    toplevel: XdgToplevel,
}

struct Client {
    app: App,
    queue: EventQueue<App>,
    compositor: WlCompositor,
    shm: WlShm,
    wm_base: XdgWmBase,
}

impl Client {
    /// Waits for a configure, and draws the size it asks for.
    fn draw(&mut self, window: &Window) -> Result<()> {
        while !std::mem::take(&mut self.app.configured[window.number]) {
            self.queue
                .blocking_dispatch(&mut self.app)
                .map_err(|e| format!("events: {e}"))?;
        }
        let (w, h) = match self.app.asked[window.number] {
            (w, h) if w > 0 && h > 0 => (w, h),
            _ => SIZE,
        };
        let fd = rustix::fs::memfd_create("beize-testclient", rustix::fs::MemfdFlags::CLOEXEC)
            .map_err(|e| format!("memfd: {e}"))?;
        let file = File::from(fd);
        file.write_all_at(&vec![0x60; (w * h * 4) as usize], 0)
            .map_err(|e| format!("writing the buffer: {e}"))?;
        let qh = self.queue.handle();
        let pool: WlShmPool = self.shm.create_pool(file.as_fd(), w * h * 4, &qh, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Xrgb8888, &qh, ());
        pool.destroy();
        window.xdg_surface.set_window_geometry(0, 0, w, h);
        window.surface.attach(Some(&buffer), 0, 0);
        window.surface.damage_buffer(0, 0, w, h);
        window.surface.commit();
        self.roundtrip()
    }

    fn open(&mut self, number: usize, name: &str, fullscreen: bool) -> Result<Window> {
        let qh = self.queue.handle();
        let surface = self.compositor.create_surface(&qh, ());
        let xdg_surface = self.wm_base.get_xdg_surface(&surface, &qh, number);
        let toplevel = xdg_surface.get_toplevel(&qh, number);
        toplevel.set_app_id(format!("beize-testclient-{name}"));
        if fullscreen {
            toplevel.set_fullscreen(None);
        }
        surface.commit();
        let window = Window {
            number,
            surface,
            xdg_surface,
            toplevel,
        };
        self.draw(&window)?;
        Ok(window)
    }

    fn roundtrip(&mut self) -> Result<()> {
        self.queue
            .roundtrip(&mut self.app)
            .map_err(|e| format!("roundtrip: {e}"))?;
        Ok(())
    }
}

pub fn run(how: &str) -> Result<()> {
    let connection = Connection::connect_to_env().map_err(|e| format!("connecting: {e}"))?;
    let (globals, queue) =
        registry_queue_init::<App>(&connection).map_err(|e| format!("registry: {e}"))?;
    let qh = queue.handle();
    let mut client = Client {
        app: App::default(),
        queue,
        compositor: globals
            .bind(&qh, 4..=6, ())
            .map_err(missing("wl_compositor"))?,
        shm: globals.bind(&qh, 1..=1, ()).map_err(missing("wl_shm"))?,
        wm_base: globals
            .bind(&qh, 1..=1, ())
            .map_err(missing("xdg_wm_base"))?,
    };
    match how {
        "stays" => {
            let window = client.open(0, "stays", true)?;
            client.app.silent = true;
            window.toplevel.unset_fullscreen();
        }
        "behind" => {
            let behind = client.open(0, "behind", false)?;
            client.open(1, "over", false)?;
            // What came since is of the keyboard that went.
            client.roundtrip()?;
            client.app.configured[behind.number] = false;
            behind.toplevel.set_fullscreen(None);
            client.draw(&behind)?;
        }
        _ => return Err(format!("--covers {how}: stays or behind")),
    }
    client.roundtrip()?;
    println!("covers: done");
    loop {
        client
            .queue
            .blocking_dispatch(&mut client.app)
            .map_err(|e| format!("events: {e}"))?;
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

impl Dispatch<XdgSurface, usize> for App {
    fn event(
        app: &mut App,
        surface: &XdgSurface,
        event: xdg_surface::Event,
        number: &usize,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event
            && !app.silent
        {
            surface.ack_configure(serial);
            app.configured[*number] = true;
        }
    }
}

impl Dispatch<XdgToplevel, usize> for App {
    fn event(
        app: &mut App,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        number: &usize,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let xdg_toplevel::Event::Configure { width, height, .. } = event {
            app.asked[*number] = (width, height);
        }
    }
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

delegate_noop!(App: ignore WlBuffer);
delegate_noop!(App: ignore WlCompositor);
delegate_noop!(App: ignore WlShm);
delegate_noop!(App: ignore WlShmPool);
delegate_noop!(App: ignore WlSurface);

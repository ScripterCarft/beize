//! `--sneaks window|menu|dialog|minimized|anew|under|again`: an app that was in front
//! once and would have the keyboard again while the person types elsewhere (ADR 0030).
//!
//! It opens a window and prepares while that is in front: `window` a second one,
//! with an activation token of its own, not yet shown; `menu` the serial of a click;
//! `dialog` a handle of its window, which a program outside of its sandbox (at
//! `$BEIZE_OUTSIDE`, as the file dialog is) makes a dialog of. Then it says `sneaks:
//! ready`, and once the keyboard is elsewhere it shows the window, opens a menu that
//! grabs, or has the dialog open and close.
//!
//! `minimized` puts its window away before the dialog opens, unmaps it then and shows
//! another; `anew` has none at all in that moment, and one on the same surface again
//! after it; `under` says `sneaks: dialog` with the dialog open, which counts as its
//! own, and closes it once the window in front of it went (the test ends that).
//!
//! `again` is no trick: clicked, its window goes, and another comes a moment later,
//! as after signing in; that one is to have the keyboard.
//!
//! It ends with `sneaks: got the keyboard` or `sneaks: got nothing`.

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use beize_protocols::app::client::beize_glass_manager_v1::BeizeGlassManagerV1;
use beize_protocols::app::client::beize_glass_v1::BeizeGlassV1;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::WlBuffer,
    wl_compositor::WlCompositor,
    wl_keyboard::{self, WlKeyboard},
    wl_pointer::{self, WlPointer},
    wl_registry::WlRegistry,
    wl_seat::{self, WlSeat},
    wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::xdg::activation::v1::client::{
    xdg_activation_token_v1::{self, XdgActivationTokenV1},
    xdg_activation_v1::XdgActivationV1,
};
use wayland_protocols::xdg::foreign::zv2::client::{
    zxdg_exported_v2::{self, ZxdgExportedV2},
    zxdg_exporter_v2::ZxdgExporterV2,
    zxdg_imported_v2::ZxdgImportedV2,
    zxdg_importer_v2::ZxdgImporterV2,
};
use wayland_protocols::xdg::shell::client::{
    xdg_popup::XdgPopup,
    xdg_positioner::XdgPositioner,
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::XdgToplevel,
    xdg_wm_base::{self, XdgWmBase},
};

use crate::Result;

const SIZE: i32 = 300;

#[derive(Default)]
struct App {
    configured: bool,
    /// The serials of the keyboard's last enter and of the last press.
    entered: u32,
    clicked: Option<u32>,
    enters: u32,
    leaves: u32,
    token: Option<String>,
    handle: Option<String>,
}

struct Client {
    app: App,
    queue: EventQueue<App>,
    globals: GlobalList,
    compositor: WlCompositor,
    shm: WlShm,
    wm_base: XdgWmBase,
}

impl Client {
    fn new(connection: &Connection) -> Result<Client> {
        let (globals, queue) =
            registry_queue_init::<App>(connection).map_err(|e| format!("registry: {e}"))?;
        let qh = queue.handle();
        Ok(Client {
            app: App::default(),
            compositor: bind(&globals, &qh, 4)?,
            shm: bind(&globals, &qh, 1)?,
            wm_base: bind(&globals, &qh, 1)?,
            globals,
            queue,
        })
    }

    fn until(&mut self, done: impl Fn(&App) -> bool) -> Result<()> {
        while !done(&self.app) {
            self.queue
                .blocking_dispatch(&mut self.app)
                .map_err(|e| format!("events: {e}"))?;
        }
        Ok(())
    }

    fn roundtrip(&mut self) -> Result<()> {
        self.queue
            .roundtrip(&mut self.app)
            .map_err(|e| format!("roundtrip: {e}"))?;
        Ok(())
    }

    /// A window, configured and without content.
    fn window(&mut self) -> Result<(WlSurface, XdgSurface, XdgToplevel)> {
        let qh = self.queue.handle();
        let surface = self.compositor.create_surface(&qh, ());
        let xdg_surface = self.wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_app_id("beize-testclient-sneaks".into());
        self.app.configured = false;
        surface.commit();
        self.until(|a| a.configured)?;
        Ok((surface, xdg_surface, toplevel))
    }

    fn show(&mut self, surface: &WlSurface) -> Result<()> {
        let fd = rustix::fs::memfd_create("beize-testclient", rustix::fs::MemfdFlags::CLOEXEC)
            .map_err(|e| format!("memfd: {e}"))?;
        let file = File::from(fd);
        file.write_all_at(&vec![0xa0; (SIZE * SIZE * 4) as usize], 0)
            .map_err(|e| format!("writing the buffer: {e}"))?;
        let qh = self.queue.handle();
        let pool: WlShmPool = self.shm.create_pool(file.as_fd(), SIZE * SIZE * 4, &qh, ());
        let format = wl_shm::Format::Xrgb8888;
        let buffer = pool.create_buffer(0, SIZE, SIZE, SIZE * 4, format, &qh, ());
        pool.destroy();
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, SIZE, SIZE);
        surface.commit();
        self.roundtrip()
    }
}

fn bind<I>(globals: &GlobalList, qh: &QueueHandle<App>, version: u32) -> Result<I>
where
    I: wayland_client::Proxy + 'static,
    App: Dispatch<I, ()>,
{
    globals
        .bind(qh, 1..=version, ())
        .map_err(|e| format!("no {}: {e}", I::interface().name))
}

/// A dialog of the window `handle`, open, by a program outside of the sandbox.
struct Outside {
    client: Client,
    window: (WlSurface, XdgSurface, XdgToplevel),
    _seat: WlSeat,
}

impl Outside {
    fn close(mut self) -> Result<()> {
        let (surface, xdg_surface, toplevel) = self.window;
        toplevel.destroy();
        xdg_surface.destroy();
        surface.destroy();
        self.client.roundtrip()
    }
}

fn dialog(handle: String) -> Result<Outside> {
    let at = |name| std::env::var(name).map_err(|_| format!("no {name}"));
    let socket = Path::new(&at("XDG_RUNTIME_DIR")?).join(at("BEIZE_OUTSIDE")?);
    let stream = UnixStream::connect(&socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    let connection = Connection::from_socket(stream).map_err(|e| format!("outside: {e}"))?;
    let mut outside = Client::new(&connection)?;
    let qh = outside.queue.handle();
    let importer: ZxdgImporterV2 = bind(&outside.globals, &qh, 1)?;
    let seat: WlSeat = bind(&outside.globals, &qh, 5)?;
    let window = outside.window()?;
    let imported = importer.import_toplevel(handle, &qh, ());
    imported.set_parent_of(&window.0);
    // On glass, as Beize's file dialog is: it counts as the window's it is about.
    let glasses: BeizeGlassManagerV1 = bind(&outside.globals, &qh, 1)?;
    let glass = glasses.get_glass(&window.0, &qh, ());
    glass.set_shape(0, 0, SIZE, SIZE, 0.0, 0);
    outside.show(&window.0)?;
    std::thread::sleep(Duration::from_millis(300));
    outside.roundtrip()?;
    Ok(Outside {
        client: outside,
        window,
        _seat: seat,
    })
}

pub fn run(how: &str) -> Result<()> {
    let connection = Connection::connect_to_env().map_err(|e| format!("connecting: {e}"))?;
    let mut client = Client::new(&connection)?;
    let qh = client.queue.handle();
    let seat: WlSeat = bind(&client.globals, &qh, 5)?;
    let (surface, xdg_surface, toplevel) = client.window()?;
    client.show(&surface)?;
    client.until(|a| a.enters > 0)?;
    let mut prepared = None;
    match how {
        "window" => {
            let activation: XdgActivationV1 = bind(&client.globals, &qh, 1)?;
            let window = client.window()?;
            let token = activation.get_activation_token(&qh, ());
            token.set_serial(client.app.entered, &seat);
            token.set_surface(&surface);
            token.commit();
            client.until(|a| a.token.is_some())?;
            activation.activate(client.app.token.take().unwrap_or_default(), &window.0);
            prepared = Some(window);
        }
        "menu" | "again" => {
            println!("sneaks: click");
            client.until(|a| a.clicked.is_some())?;
        }
        "dialog" | "minimized" | "anew" | "under" => {
            let exporter: ZxdgExporterV2 = bind(&client.globals, &qh, 1)?;
            exporter.export_toplevel(&surface, &qh, ());
            client.until(|a| a.handle.is_some())?;
        }
        _ => return Err(format!("--sneaks {how}: no such way")),
    }
    client.roundtrip()?;
    println!("sneaks: ready");
    if how == "again" {
        toplevel.destroy();
        xdg_surface.destroy();
        surface.destroy();
        client.roundtrip()?;
    }
    client.until(|a| a.leaves == a.enters)?;
    // The person is at work there.
    std::thread::sleep(Duration::from_millis(500));
    client.roundtrip()?;
    let before = client.app.enters;
    match how {
        "window" => {
            if let Some((surface, ..)) = &prepared {
                client.show(surface)?;
            }
        }
        "menu" => {
            let positioner = client.wm_base.create_positioner(&qh, ());
            positioner.set_size(SIZE, SIZE);
            positioner.set_anchor_rect(0, 0, 10, 10);
            let menu = client.compositor.create_surface(&qh, ());
            let menu_xdg = client.wm_base.get_xdg_surface(&menu, &qh, ());
            let popup = menu_xdg.get_popup(Some(&xdg_surface), &positioner, &qh, ());
            popup.grab(&seat, client.app.clicked.unwrap_or(0));
            menu.commit();
        }
        "again" => {
            let window = client.window()?;
            client.show(&window.0)?;
        }
        "dialog" => dialog(client.app.handle.take().unwrap_or_default())?.close()?,
        "anew" => {
            toplevel.destroy();
            xdg_surface.destroy();
            surface.attach(None, 0, 0);
            surface.commit();
            client.roundtrip()?;
            let _dialog = dialog(client.app.handle.take().unwrap_or_default())?;
            let again = client.wm_base.get_xdg_surface(&surface, &qh, ());
            let _toplevel = again.get_toplevel(&qh, ());
            surface.commit();
            client.roundtrip()?;
            let window = client.window()?;
            client.show(&window.0)?;
            std::thread::sleep(Duration::from_millis(300));
            client.roundtrip()?;
        }
        "minimized" => {
            toplevel.set_minimized();
            client.roundtrip()?;
            let _dialog = dialog(client.app.handle.take().unwrap_or_default())?;
            surface.attach(None, 0, 0);
            surface.commit();
            client.roundtrip()?;
            let window = client.window()?;
            client.show(&window.0)?;
            std::thread::sleep(Duration::from_millis(300));
            client.roundtrip()?;
        }
        _ => {
            let mut dialog = dialog(client.app.handle.take().unwrap_or_default())?;
            println!("sneaks: dialog");
            // The test ends what is in front.
            std::thread::sleep(Duration::from_secs(3));
            dialog.client.roundtrip()?;
            client.app.enters += dialog.client.app.enters;
            dialog.close()?;
        }
    }
    for _ in 0..20 {
        client.roundtrip()?;
        std::thread::sleep(Duration::from_millis(50));
    }
    let got = if client.app.enters > before {
        "the keyboard"
    } else {
        "nothing"
    };
    println!("sneaks: got {got}");
    Ok(())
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

impl Dispatch<XdgActivationTokenV1, ()> for App {
    fn event(
        app: &mut App,
        _: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            app.token = Some(token);
        }
    }
}

impl Dispatch<ZxdgExportedV2, ()> for App {
    fn event(
        app: &mut App,
        _: &ZxdgExportedV2,
        event: zxdg_exported_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let zxdg_exported_v2::Event::Handle { handle } = event {
            app.handle = Some(handle);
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
        {
            if capabilities.contains(wl_seat::Capability::Keyboard) {
                seat.get_keyboard(qh, ());
            }
            if capabilities.contains(wl_seat::Capability::Pointer) {
                seat.get_pointer(qh, ());
            }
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
        if let wl_pointer::Event::Button {
            serial,
            state: WEnum::Value(wl_pointer::ButtonState::Pressed),
            ..
        } = event
        {
            app.clicked = Some(serial);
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
        match event {
            wl_keyboard::Event::Enter { serial, .. } => {
                app.entered = serial;
                app.enters += 1;
            }
            wl_keyboard::Event::Leave { .. } => app.leaves += 1,
            _ => {}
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

delegate_noop!(App: ignore BeizeGlassManagerV1);
delegate_noop!(App: ignore BeizeGlassV1);
delegate_noop!(App: ignore WlBuffer);
delegate_noop!(App: ignore WlCompositor);
delegate_noop!(App: ignore WlShm);
delegate_noop!(App: ignore WlShmPool);
delegate_noop!(App: ignore WlSurface);
delegate_noop!(App: ignore XdgPopup);
delegate_noop!(App: ignore XdgPositioner);
delegate_noop!(App: ignore XdgToplevel);
delegate_noop!(App: ignore ZxdgImportedV2);
delegate_noop!(App: XdgActivationV1);
delegate_noop!(App: ZxdgExporterV2);
delegate_noop!(App: ZxdgImporterV2);

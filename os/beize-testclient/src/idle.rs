//! `--idle MS`: hears, as a password manager that locks does, when nobody
//! used the computer for `MS` (ext-idle-notify-v1): `idle: idled`, then
//! `idle: resumed`, and ends.

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry::WlRegistry, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{Event, ExtIdleNotificationV1},
    ext_idle_notifier_v1::ExtIdleNotifierV1,
};

use crate::{Result, missing};

#[derive(Default)]
struct App {
    resumed: bool,
}

pub fn run(after: u32) -> Result<()> {
    let connection = Connection::connect_to_env().map_err(|e| format!("connecting: {e}"))?;
    let (globals, mut queue) =
        registry_queue_init::<App>(&connection).map_err(|e| format!("registry: {e}"))?;
    let qh = queue.handle();
    let seat: WlSeat = globals.bind(&qh, 1..=1, ()).map_err(missing("wl_seat"))?;
    let notifier: ExtIdleNotifierV1 = globals
        .bind(&qh, 1..=1, ())
        .map_err(missing("ext_idle_notifier_v1"))?;
    let _notification = notifier.get_idle_notification(after, &seat, &qh, ());
    let mut app = App::default();
    while !app.resumed {
        queue
            .blocking_dispatch(&mut app)
            .map_err(|e| format!("events: {e}"))?;
    }
    Ok(())
}

impl Dispatch<ExtIdleNotificationV1, ()> for App {
    fn event(
        app: &mut Self,
        _: &ExtIdleNotificationV1,
        event: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            Event::Idled => println!("idle: idled"),
            Event::Resumed => {
                println!("idle: resumed");
                app.resumed = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for App {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wayland_client::protocol::wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(App: ignore WlSeat);
delegate_noop!(App: ExtIdleNotifierV1);

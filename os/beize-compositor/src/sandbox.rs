//! Apps in a sandbox (ADR 0039 §3): `wp_security_context_v1`. The sandbox's
//! starter (`beize-app`) hands over a socket and says which app comes through
//! it; whoever connects there is that app, whatever its windows call
//! themselves (`windows::named`): no app can pass for another in the dock or
//! in Alt+Tab. It sees less than others: not this protocol itself, as that
//! asks.

use std::os::unix::net::UnixStream;
use std::sync::Arc;

use smithay::wayland::security_context::{
    SecurityContext, SecurityContextHandler, SecurityContextListenerSource, SecurityContextState,
};
use smithay::wayland::selection::ext_data_control::{DataControlHandler, DataControlState};
use smithay::{delegate_ext_data_control, delegate_security_context};
use tracing::{info, warn};
use wayland_server::DisplayHandle;

use crate::state::{ClientState, State};

/// An app's id is as long as its recipe's name; a stranger's may be more.
const LONGEST: usize = 128;

pub fn offer(display: &DisplayHandle) -> SecurityContextState {
    SecurityContextState::new::<State, _>(display, |client| {
        client
            .get_data::<ClientState>()
            .is_some_and(|data| data.sandboxed.is_none())
    })
}

impl SecurityContextHandler for State {
    fn context_created(&mut self, source: SecurityContextListenerSource, context: SecurityContext) {
        let mut app = context.app_id.unwrap_or_default();
        app.retain(|c| !c.is_control());
        app.truncate(app.floor_char_boundary(LONGEST));
        info!("a sandbox for {app} connects");
        let app: Arc<str> = app.into();
        let inserted = self.handle.insert_source(source, move |stream, (), state| {
            state.sandboxed_connects(stream, app.clone());
        });
        if let Err(e) = inserted {
            warn!("a sandbox cannot connect: {}", e.error);
        }
    }
}

impl State {
    fn sandboxed_connects(&mut self, stream: UnixStream, app: Arc<str>) {
        let clipboard = self.app_keys.has_clipboard(&app)
            && crate::trust::in_sandbox(&stream, &app).unwrap_or_else(|e| {
                warn!("whether a client is in {app}'s sandbox: {e}");
                false
            });
        if clipboard {
            info!("{app} may use the clipboard at any time");
        }
        let app = Sandboxed { app, clipboard };
        if let Some(client) = crate::state::insert_client(self, stream, Some(app.clone())) {
            let display = self.display.backend_handle();
            self.sandboxes
                .retain(|(c, _)| display.get_client_data(c.clone()).is_ok());
            self.sandboxes.push((client, app.app));
        }
    }

    /// The desktop locks: the apps that lock with it, if they are open.
    pub fn lock_apps(&self) {
        let display = self.display.backend_handle();
        let mut open: Vec<&Arc<str>> = self
            .sandboxes
            .iter()
            .filter(|(c, app)| {
                self.app_keys.locks(app) && display.get_client_data(c.clone()).is_ok()
            })
            .map(|(_, app)| app)
            .collect();
        open.dedup();
        for app in open {
            info!("{app} locks too");
            crate::app_keys::AppKeys::run(app, crate::app_keys::LOCK);
        }
    }
}

/// Which app's sandbox a client is in.
#[derive(Clone, Debug)]
pub struct Sandboxed {
    pub app: Arc<str>,
    /// It may use the clipboard without a window in front, and see it.
    pub clipboard: bool,
}

/// ext-data-control-v1: whoever has it reads all that is copied, whenever.
/// So it exists only for an app whose recipe names the right (1Password,
/// which takes a password off the clipboard again).
pub fn offer_clipboard(display: &DisplayHandle) -> DataControlState {
    DataControlState::new::<State, _>(display, None, |client| {
        client
            .get_data::<ClientState>()
            .and_then(|data| data.sandboxed.as_ref())
            .is_some_and(|sandboxed| sandboxed.clipboard)
    })
}

impl DataControlHandler for State {
    fn data_control_state(&self) -> &DataControlState {
        &self.data_control
    }
}

delegate_ext_data_control!(State);
delegate_security_context!(State);

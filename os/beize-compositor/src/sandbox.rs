//! Apps in a sandbox (ADR 0039 §3): `wp_security_context_v1`. The sandbox's
//! starter (`beize-app`) hands over a socket and says which app comes through
//! it; whoever connects there is that app, whatever its windows call
//! themselves (`windows::named`): no app can pass for another in the dock or
//! in Alt+Tab. It sees less than others: not this protocol itself, as that
//! asks.

use std::sync::Arc;

use smithay::delegate_security_context;
use smithay::wayland::security_context::{
    SecurityContext, SecurityContextHandler, SecurityContextListenerSource, SecurityContextState,
};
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
            crate::state::insert_client(state, stream, Some(app.clone()));
        });
        if let Err(e) = inserted {
            warn!("a sandbox cannot connect: {}", e.error);
        }
    }
}

delegate_security_context!(State);

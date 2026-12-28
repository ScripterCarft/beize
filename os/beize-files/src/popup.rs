//! A button's menu, open on its window.

use beize_ui::menu::{Entry, Menu, Outcome};
use beize_ui::{Align, App, Appearance, Events, Popup, Rect, WindowId};
use tracing::warn;

pub struct Open {
    pub id: WindowId,
    menu: Menu,
    redraw: bool,
}

/// What an input did.
pub enum Said {
    Nothing,
    Closed,
    Chosen(usize),
}

impl Open {
    /// `entries` at the button `anchor` of the window `over`.
    pub fn new(
        app: &mut App,
        over: WindowId,
        anchor: Rect,
        above: bool,
        entries: Vec<Entry>,
    ) -> Option<Open> {
        let menu = Menu::new(entries);
        let popup = Popup {
            anchor: menu.anchor(anchor),
            size: menu.size(app.text()),
            align: Align::Left,
            above,
        };
        match app.popup(over, &popup) {
            Ok(id) => Some(Open {
                id,
                menu,
                redraw: false,
            }),
            Err(e) => {
                warn!("a menu: {e}");
                None
            }
        }
    }

    /// The menu is closed by whoever has it, unless it said nothing.
    pub fn input(&mut self, app: &App, events: &Events) -> Said {
        self.redraw |= events.configured;
        if events.closed {
            return Said::Closed;
        }
        let width = app.size(self.id).0;
        for input in &events.input {
            match self.menu.input(input, width) {
                Outcome::Changed => self.redraw = true,
                Outcome::Chosen(i) => return Said::Chosen(i),
                Outcome::Dismissed => return Said::Closed,
                Outcome::None | Outcome::Neighbour(_) => {}
            }
        }
        Said::Nothing
    }

    pub fn draw(
        &mut self,
        app: &mut App,
        appearance: Appearance,
        again: bool,
    ) -> Result<(), String> {
        self.redraw |= again;
        if !self.redraw || !app.ready(self.id) {
            return Ok(());
        }
        self.redraw = false;
        let size = app.size(self.id);
        app.set_glass(self.id, Some(Menu::glass(size)));
        let scene = self.menu.draw(app.text(), size, appearance);
        app.draw(self.id, &scene).map_err(|e| e.to_string())
    }

    /// For the test: where its rows are.
    pub fn places(&self, app: &App) -> String {
        self.menu.places_said(app.size(self.id).0)
    }
}

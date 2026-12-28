//! Who asks: the app as the dock has it.

use beize_systemd::desktop;
use beize_ui::dialog::Badge;
use beize_ui::{AppIcon, IconFiles, Over, Scene};

use crate::request::Request;

#[derive(Clone)]
pub struct Asker {
    /// Its name; empty for a program without a desktop file.
    pub name: String,
    pub icon: Option<Badge>,
    /// It runs closed in: it has what the person chooses and no more. What
    /// the dialog says of that holds only then.
    pub closed_in: bool,
    /// The window it asks from.
    over: Option<String>,
}

impl Asker {
    pub fn of(request: &Request) -> Asker {
        let entry = desktop::find(&request.app).map(|(_, entry)| entry);
        let files = entry.as_ref().and_then(|e| e.icon.as_deref());
        let files = files.and_then(|icon| IconFiles::new(desktop::icon(icon)));
        let own = AppIcon::of(&request.app).map(Badge::Own);
        Asker {
            name: entry
                .and_then(|e| e.name)
                .map(|name| beize_ui::text::title_line(&name))
                .unwrap_or_default(),
            icon: own.or_else(|| files.map(Badge::File)),
            closed_in: request.closed_in(),
            over: request.over.clone(),
        }
    }

    /// Where its first dialog lies.
    pub fn over(&self) -> Over<'_> {
        self.over.as_deref().map_or(Over::Nothing, Over::Foreign)
    }

    pub fn draw(&self, scene: &mut Scene, x: f32, y: f32, size: u32) {
        if let Some(icon) = &self.icon {
            icon.draw(scene, x, y, size);
        }
    }
}

//! What the shell knows of an app: its name and icon, from its desktop
//! file (`beize_systemd::desktop`, which starts it by it too). Without a
//! desktop file the id stands in for the name. Beize's own apps draw their
//! symbols themselves (`AppIcon`, ADR 0028 §8).

use beize_systemd::desktop;
use beize_ui::IconFiles;

/// What the shell knows of an app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct App {
    pub name: String,
    /// Its icon's files, PNG or SVG, each size the theme has: which is
    /// drawn depends on the pixels (`IconFiles::file`), so on the screen.
    pub icon: Option<IconFiles>,
}

/// The app `app_id`, as its desktop file has it.
pub fn app(app_id: &str) -> App {
    let entry = desktop::find(app_id)
        .map(|(_, entry)| entry)
        .unwrap_or_default();
    App {
        name: entry.name.unwrap_or_else(|| app_id.to_owned()),
        icon: entry
            .icon
            .and_then(|icon| IconFiles::new(desktop::icon(&icon))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_desktop_file_the_id_is_the_name() {
        assert_eq!(app("beize-no-such-app").name, "beize-no-such-app");
        assert_eq!(app("../etc/passwd").name, "../etc/passwd");
    }
}

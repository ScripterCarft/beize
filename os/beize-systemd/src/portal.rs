//! What `beize-app` and the file dialog (`beize-files`) both know of the
//! portals (ADR 0039 §4): the names a vendor's app has there, and where it
//! stands which folders an app keeps.

/// What the portals call the app `id`: with a dot, which they ask of a name.
/// The same stands in recipes/patches/xdg-desktop-portal/0002.
pub fn portal_id(id: &str) -> String {
    format!("{PREFIX}{id}")
}

/// The app a portal's name means: the vendor's, else the name itself.
pub fn app(portal_id: &str) -> &str {
    portal_id.strip_prefix(PREFIX).unwrap_or(portal_id)
}

const PREFIX: &str = "io.beize.app.";

/// The portals' permission store: its name, object and interface.
pub const PERMISSIONS: (&str, &str, &str) = (
    "org.freedesktop.impl.portal.PermissionStore",
    "/org/freedesktop/impl/portal/PermissionStore",
    "org.freedesktop.impl.portal.PermissionStore",
);
/// Its table of the folders an app has until the person takes them back: by
/// the folder's path, for the app, with [`KEPT`].
pub const KEPT_FOLDERS: &str = "beize-folders";
pub const KEPT: &str = "kept";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_there_and_back() {
        assert_eq!(app(&portal_id("brave-origin")), "brave-origin");
        assert_eq!(app("org.gnome.Maps"), "org.gnome.Maps");
        assert_eq!(app(""), "");
    }
}

//! Where an app of a person's keeps what is its own: its data in their home,
//! and its runtime directory, which holds the two sockets that reach into
//! its sandbox. `beize-app` makes them as the person, `beize-appsd` puts them
//! into the sandbox as its home and `$XDG_RUNTIME_DIR`, `beize-app-init`
//! checks there that both are the person's.
//!
//! The app can write in both. So nothing outside the sandbox takes a path in
//! them for what it was: the runtime directory is made anew for each sandbox,
//! and what only `beize-app` needs lies beside it.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use beize_systemd::portal::portal_id;

/// The app's connection to the compositor (`wp_security_context_v1`), in its
/// runtime directory: what it knows as `$WAYLAND_DISPLAY`.
pub const WAYLAND: &str = "wayland-0";
/// Where `beize-app-init` hears what to start: a [`Launch`] per connection,
/// answered with one byte, 1 if it started. The sandbox ends the app when the
/// first of them closes.
pub const START: &str = "beize-start";
/// Where `xdg-open` in the sandbox says which address to open: a [`Launch`],
/// answered as at [`START`]. `beize-app`, outside, opens it in the browser.
pub const LINKS: &str = "beize-links";
/// What an app sees in the place of what names the computer
/// (`beize-apps.tmpfiles`): `sys` and `proc`, with nothing in the files.
pub const HIDDEN: &str = "/run/beize-hidden";
/// What tells `xdg-open` that it is in a sandbox, and where that is.
pub const LINKS_VARIABLE: &str = "BEIZE_LINKS";
/// The session's bus as every app may use it, in its runtime directory: the
/// portal and the notifications, nothing else ([`PORTAL`]).
pub const SESSION_BUS: &str = "bus";
/// What an app may ask xdg-desktop-portal for, as `xdg-dbus-proxy` takes it:
/// only what Beize answers. The rest does not exist for it. The shell shows its
/// notifications (ADR 0040) and tells it alone what became of them: that needs
/// no rule.
pub const PORTAL: [&str; 11] = [
    "--call=org.freedesktop.portal.Desktop=org.freedesktop.portal.FileChooser.*\
     @/org/freedesktop/portal/desktop",
    "--call=org.freedesktop.portal.Desktop=org.freedesktop.portal.Request.Close\
     @/org/freedesktop/portal/desktop/request/*",
    "--call=org.freedesktop.portal.Desktop=org.freedesktop.DBus.Properties.Get\
     @/org/freedesktop/portal/desktop",
    "--call=org.freedesktop.portal.Desktop=org.freedesktop.DBus.Properties.GetAll\
     @/org/freedesktop/portal/desktop",
    "--call=org.freedesktop.portal.Desktop=org.freedesktop.DBus.Introspectable.Introspect\
     @/org/freedesktop/portal/desktop",
    "--call=org.freedesktop.portal.Desktop=org.freedesktop.DBus.Peer.Ping",
    "--broadcast=org.freedesktop.portal.Desktop=org.freedesktop.portal.Request.Response\
     @/org/freedesktop/portal/desktop/request/*",
    "--call=org.freedesktop.Notifications=org.freedesktop.Notifications.Notify\
     @/org/freedesktop/Notifications",
    "--call=org.freedesktop.Notifications=org.freedesktop.Notifications.CloseNotification\
     @/org/freedesktop/Notifications",
    "--call=org.freedesktop.Notifications=org.freedesktop.Notifications.GetCapabilities\
     @/org/freedesktop/Notifications",
    "--call=org.freedesktop.Notifications=org.freedesktop.Notifications.GetServerInformation\
     @/org/freedesktop/Notifications",
];
/// And that of an app that may ask for the camera: whether there is one, and the
/// connection to PipeWire on which it sees it.
pub const CAMERA: &str = "--call=org.freedesktop.portal.Desktop=\
                          org.freedesktop.portal.Camera.*@/org/freedesktop/portal/desktop";
/// The files the person chose for the app, in its runtime directory; outside
/// those for all apps, in the person's, where `beize-app-documents` mounts
/// them.
pub const DOCUMENTS: &str = "doc";
/// Where that listens.
pub const MOUNTS: &str = "/run/beize-apps/documents";
/// The system's bus as the app may use it (`recipe`, `system_bus`): where the
/// app finds it. A program can answer there as polkit, so 1Password takes no
/// bus from a directory that is not root's; it lies where the real one does.
pub const SYSTEM_BUS: &str = "/run/dbus/system_bus_socket";
/// Where the sockets of both lie outside: `/run/beize` lets in only root.
pub const BUSES: &str = "beize/bus";
/// Where the socket of each app's sound server lies outside, below `/run`.
pub const SOUND: &str = "beize/sound";
/// Where PipeWire listens to these servers, in the person's runtime directory:
/// who speaks there is an app (system/usr/share/pipewire/pipewire.conf.d).
pub const PIPEWIRE: &str = "pipewire-apps";
/// The same for one that may ask for the microphone. By the socket and not by
/// what the server says: that would be up to whoever takes it over.
pub const PIPEWIRE_MICROPHONE: &str = "pipewire-apps-microphone";
/// What `beize-app-init` is called with to be such buses instead of an app's
/// first process, where it makes their sockets, and where it finds the
/// session's.
pub const BE_THE_BUS: &str = "--bus";
pub const BUS_INSIDE: &str = "/run/app-bus";
pub const BUS_OF_SESSION: &str = "session";
pub const BUS_OF_SYSTEM: &str = "system";
pub const SESSION_INSIDE: &str = "/run/session-bus";
/// What tells `beize-app-init` to throw away what the app prints.
pub const QUIET_VARIABLE: &str = "BEIZE_QUIET";
/// What tells `beize-app-init` where [`START`] is.
pub const START_VARIABLE: &str = "BEIZE_START";
/// Where [`open`] lies in the app's runtime directory: as `$XDG_RUNTIME_DIR`
/// for the app itself, under its name for the other.
pub const OPEN: &str = "open";

/// The app's part of the documents, below the person's runtime directory.
pub fn documents(runtime: &Path, id: &str) -> PathBuf {
    runtime.join(DOCUMENTS).join("by-app").join(portal_id(id))
}

/// The app's data, below the person's home.
pub fn data(home: &Path, id: &str) -> PathBuf {
    home.join(".local/share/beize-apps").join(id)
}

/// The app's runtime directory, below the person's.
pub fn runtime(runtime: &Path, id: &str) -> PathBuf {
    runtime.join("beize-apps").join(id)
}

/// Where an app keeps the sockets it opens for others (`pair`), below the
/// person's runtime directory: beside its own, which holds what reaches into
/// its sandbox. It stays while either of the two starts anew.
pub fn open(runtime: &Path, id: &str) -> PathBuf {
    runtime.join("beize-apps").join(format!("{id}.open"))
}

/// Held while `beize-app` starts the sandbox: two starts at once make one.
pub fn lock(runtime: &Path, id: &str) -> PathBuf {
    runtime.join("beize-apps").join(format!("{id}.lock"))
}

/// The scheme of `address`, `https` of a web page, if it is one a program can
/// be given: whole, without anything to quote, and no argument of its own.
/// Only an app that says it opens that scheme gets it (`desktop::opens`).
pub fn scheme(address: &str) -> Option<&str> {
    let (scheme, rest) = address.split_once(':')?;
    let letters = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    (scheme.starts_with(|c: char| c.is_ascii_lowercase())
        && scheme.bytes().all(letters)
        && !rest.trim_matches('/').is_empty()
        && rest.bytes().all(|b| b.is_ascii_graphic()))
    .then_some(scheme)
}

/// The most a start may say: addresses to open, no documents.
pub const MAX_LAUNCH: usize = 256 * 1024;

/// One start of the app, the first or another while it runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    /// The desktop locks, and the app with it: `args` are what it says so
    /// with. Answered once it did; an app that does not is ended.
    pub lock: bool,
    /// The desktop is dark.
    pub dark: bool,
    /// The activation token its window shows with; empty for none.
    pub token: String,
    pub args: Vec<String>,
}

impl Launch {
    /// Its length, then `open` or `lock`, `dark` or `light`, the token and the arguments, each
    /// ended by a NUL: none of them can hold one.
    pub fn write(&self, to: &mut impl Write) -> io::Result<()> {
        let bytes = self.to_bytes();
        if bytes.len() > MAX_LAUNCH {
            return Err(io::Error::other("too much to open at once"));
        }
        let length = u32::try_from(bytes.len()).map_err(io::Error::other)?;
        to.write_all(&length.to_le_bytes())?;
        to.write_all(&bytes)
    }

    pub fn read(from: &mut impl Read) -> io::Result<Launch> {
        let mut length = [0; 4];
        from.read_exact(&mut length)?;
        let length = usize::try_from(u32::from_le_bytes(length)).map_err(io::Error::other)?;
        if length > MAX_LAUNCH {
            return Err(io::Error::other("too much to open at once"));
        }
        let mut bytes = vec![0; length];
        from.read_exact(&mut bytes)?;
        Launch::parse(&bytes).ok_or_else(|| io::Error::other("nothing a start says"))
    }

    fn to_bytes(&self) -> Vec<u8> {
        let look = if self.dark { "dark" } else { "light" };
        let how = if self.lock { "lock" } else { "open" };
        let mut bytes = Vec::new();
        for text in [how, look, &self.token]
            .into_iter()
            .chain(self.args.iter().map(String::as_str))
        {
            bytes.extend(text.bytes().filter(|b| *b != 0));
            bytes.push(0);
        }
        bytes
    }

    fn parse(bytes: &[u8]) -> Option<Launch> {
        let mut texts = std::str::from_utf8(bytes)
            .ok()?
            .strip_suffix('\0')?
            .split('\0');
        let lock = match texts.next()? {
            "lock" => true,
            "open" => false,
            _ => return None,
        };
        let dark = match texts.next()? {
            "dark" => true,
            "light" => false,
            _ => return None,
        };
        Some(Launch {
            lock,
            dark,
            token: texts.next()?.to_owned(),
            args: texts.map(str::to_owned).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_whole_and_no_argument() {
        assert_eq!(scheme("https://example.org/?q=%20x#y"), Some("https"));
        assert_eq!(scheme("http://localhost:8080"), Some("http"));
        assert_eq!(scheme("onepassword://sso?code=1"), Some("onepassword"));
        for odd in [
            "https://",
            "https://example.org/a b",
            "https://example.org/\n--flag",
            "HTTPS://x",
            "/etc/passwd",
            "x-scheme-handler/https:x",
            "--profile=/tmp",
            "",
        ] {
            assert_eq!(scheme(odd), None, "{odd}");
        }
    }

    #[test]
    fn a_launch_arrives_as_it_was_sent() {
        for launch in [
            Launch::default(),
            Launch {
                lock: true,
                dark: true,
                token: "t-1".into(),
                args: vec!["https://example.org/ä b".into(), String::new()],
            },
        ] {
            let mut sent = Vec::new();
            launch.write(&mut sent).unwrap();
            assert_eq!(Launch::read(&mut sent.as_slice()).unwrap(), launch);
            sent.pop();
            assert!(Launch::read(&mut sent.as_slice()).is_err());
        }
        assert!(Launch::read(&mut [255u8; 8].as_slice()).is_err());
        // Nothing of ours.
        for odd in [
            &b""[..],
            b"open\0dark",
            b"open\0dark\0",
            b"open\0grey\0\0",
            b"shut\0dark\0\0",
            b"open\0dark\0\xff\0",
        ] {
            assert_eq!(Launch::parse(odd), None);
        }
    }
}

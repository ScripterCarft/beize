//! What an installed app has of the desktop that others do not. Keys that
//! belong to it wherever the keyboard is: 1Password's Ctrl+Shift+Space. That
//! it locks with the desktop, and the clipboard without a window in front.
//! On Windows any program takes such keys for itself; here
//! only an app's recipe in the signed `/usr` gives them, which `beize-appsd`
//! writes into its desktop file (ADR 0039 §7) – where only root writes, so
//! this looks nowhere else. What an app asks for while it runs will come with
//! the portal, and the person's answer.

use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use beize_systemd::desktop;
use rustix::fs::inotify;
use smithay::input::keyboard::{Keysym, ModifiersState, xkb};
use tracing::warn;

const DIR: &str = "/var/lib/beize/app-share/applications";

#[derive(Debug, PartialEq)]
struct Key {
    ctrl: bool,
    alt: bool,
    shift: bool,
    sym: Keysym,
    app: String,
    action: String,
}

#[derive(Default)]
pub struct AppKeys {
    keys: Vec<Key>,
    /// Apps with an action called [`LOCK`].
    lock: Vec<String>,
    /// Apps that may use the clipboard at any time (`X-Beize-Clipboard`).
    clipboard: Vec<String>,
    /// Apps whose new windows come to the front whoever is there
    /// (`X-Beize-Comes-Forward`).
    forward: Vec<String>,
}

/// The action that runs when the desktop locks.
pub const LOCK: &str = "lock";

impl AppKeys {
    pub fn read() -> AppKeys {
        let mut found = AppKeys::default();
        for file in std::fs::read_dir(DIR).into_iter().flatten().flatten() {
            let name = file.file_name();
            let Some(app) = name.to_str().and_then(|n| n.strip_suffix(".desktop")) else {
                continue;
            };
            match std::fs::read_to_string(file.path()) {
                Ok(text) => found.add(app, &text),
                Err(e) => warn!("{}: {e}", file.path().display()),
            }
        }
        found
    }

    fn add(&mut self, app: &str, text: &str) {
        self.keys.extend(of(app, text));
        if desktop::action(text, LOCK).is_some() {
            self.lock.push(app.to_owned());
        }
        if text.lines().any(|l| l == "X-Beize-Clipboard=true") {
            self.clipboard.push(app.to_owned());
        }
        if text.lines().any(|l| l == "X-Beize-Comes-Forward=true") {
            self.forward.push(app.to_owned());
        }
    }

    /// Runs the app's action, as the file says that root wrote.
    pub fn run(app: &str, action: &str) {
        let file = std::path::Path::new(DIR).join(format!("{app}.desktop"));
        beize_systemd::apps::start_action(file, app, action);
    }

    pub fn locks(&self, app: &str) -> bool {
        self.lock.iter().any(|a| a == app)
    }

    pub fn has_clipboard(&self, app: &str) -> bool {
        self.clipboard.iter().any(|a| a == app)
    }

    pub fn comes_forward(&self, app: &str) -> bool {
        self.forward.iter().any(|a| a == app)
    }

    /// The app and its action these keys belong to; the letter as a Latin
    /// layout has it.
    pub fn find(&self, held: &ModifiersState, latin: Option<Keysym>) -> Option<(String, String)> {
        let key = self.keys.iter().find(|k| {
            Some(k.sym) == latin
                && (k.ctrl, k.alt, k.shift, false) == (held.ctrl, held.alt, held.shift, held.logo)
        })?;
        Some((key.app.clone(), key.action.clone()))
    }
}

/// The keys the desktop file `text` of `app` gives its actions.
fn of(app: &str, text: &str) -> Vec<Key> {
    desktop::actions(text)
        .filter_map(|id| {
            let keys = desktop::action(text, id)?.keys?;
            let key = parse(app, id, &keys);
            if key.is_none() {
                warn!("{app}: {keys:?} are no keys for an app");
            }
            key
        })
        .collect()
}

/// `Ctrl+Shift+Space`. Not without Ctrl or Alt, which would take a letter
/// from every text, and not with Super, which is the shell's.
fn parse(app: &str, action: &str, keys: &str) -> Option<Key> {
    let mut parts: Vec<&str> = keys.split('+').collect();
    let sym = xkb::keysym_from_name(parts.pop()?, xkb::KEYSYM_CASE_INSENSITIVE);
    let mut held = |name: &str| {
        let at = parts.iter().position(|p| *p == name);
        at.map(|at| parts.swap_remove(at)).is_some()
    };
    let (ctrl, alt, shift) = (held("Ctrl"), held("Alt"), held("Shift"));
    (parts.is_empty() && (ctrl || alt) && sym != Keysym::NoSymbol).then(|| Key {
        ctrl,
        alt,
        shift,
        sym,
        app: app.to_owned(),
        action: action.to_owned(),
    })
}

/// Says when an app came or went.
pub struct Watch(OwnedFd);

impl Watch {
    pub fn new() -> rustix::io::Result<Watch> {
        use inotify::{CreateFlags, WatchFlags};
        let fd = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?;
        let what = WatchFlags::MOVED_TO | WatchFlags::DELETE | WatchFlags::ONLYDIR;
        inotify::add_watch(&fd, DIR, what)?;
        Ok(Watch(fd))
    }

    /// Reads what is pending; true if there was something.
    pub fn changed(&self) -> bool {
        let mut buffer = [std::mem::MaybeUninit::uninit(); 4096];
        let mut events = inotify::Reader::new(&self.0, &mut buffer);
        let mut any = false;
        while events.next().is_ok() {
            any = true;
        }
        any
    }
}

impl AsFd for Watch {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "[Desktop Entry]\nName=App\nExec=app\n\n[Desktop Action quick]\n\
                        Name=Quick\nExec=app --quick\nX-KDE-Shortcuts=Ctrl+Shift+Space\n";

    #[test]
    fn an_apps_keys_are_its_own_with_exactly_these_modifiers() {
        let mut keys = AppKeys::default();
        keys.add("app", FILE);
        assert!(!keys.locks("app") && !keys.has_clipboard("app") && !keys.comes_forward("app"));
        let more = "[Desktop Entry]\nX-Beize-Clipboard=true\nX-Beize-Comes-Forward=true\n[Desktop Action lock]\nExec=x --lock\n";
        keys.add("other", more);
        assert!(keys.locks("other") && keys.has_clipboard("other") && keys.comes_forward("other"));
        assert!(!keys.locks("app") && !keys.has_clipboard("app"));
        let held = |ctrl, shift, logo| ModifiersState {
            ctrl,
            shift,
            logo,
            ..ModifiersState::default()
        };
        let quick = Some(("app".to_owned(), "quick".to_owned()));
        let space = Some(Keysym::space);
        assert_eq!(keys.find(&held(true, true, false), space), quick);
        assert_eq!(keys.find(&held(true, false, false), space), None);
        assert_eq!(keys.find(&held(true, true, true), space), None);
        assert_eq!(keys.find(&held(true, true, false), Some(Keysym::a)), None);
    }

    #[test]
    fn no_app_takes_a_plain_key_or_super() {
        for keys in [
            "Space",
            "Shift+A",
            "Super+A",
            "Meta+Ctrl+A",
            "Ctrl+",
            "Ctrl+Nokey",
            "",
        ] {
            assert_eq!(parse("app", "quick", keys), None, "{keys}");
        }
        assert!(parse("app", "quick", "Alt+F2").is_some());
    }
}

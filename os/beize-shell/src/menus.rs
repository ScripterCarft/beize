//! The menus' entries and what they do: the Beize menu and its
//! confirmations, the app's name menu, Window and Move & Resize, the app's
//! own menus; starting apps and acting through logind.

use std::io::{Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;

use super::*;

/// The Beize menu, as macOS' Apple menu has these: Beize itself, the
/// computer's state, then the user's session. Log Out names the user, as
/// macOS does. A version that waits changes Restart's words and gives it a
/// dot, so that the bar's leads there; what else the bar's stands for is said
/// beside About Beize, where one reads more (macOS has its "1 update" there).
pub(super) fn beize_menu_entries(updates: &Status) -> Vec<Entry> {
    let mut about = Entry::item("About Beize");
    if updates.ready.is_none() && updates.wants_attention() {
        about = about.shortcut("Update failed");
    }
    let restart = match updates.ready {
        Some(_) => Entry::item("Update and Restart…").dot(),
        None => Entry::item("Restart…"),
    };
    vec![
        about,
        Entry::Separator,
        Entry::item("Sleep"),
        restart,
        Entry::item("Shut Down…"),
        Entry::Separator,
        Entry::item("Lock Screen"),
        Entry::item(format!("Log Out {}…", user_name())),
    ]
}

/// The command of the Beize menu's entry `i` (`beize_menu_entries`).
pub(super) fn command_at(i: usize) -> Option<Command> {
    match i {
        0 => Some(Command::About),
        2 => Some(Command::Power(Power::Sleep)),
        3 => Some(Command::Power(Power::Restart)),
        4 => Some(Command::Power(Power::ShutDown)),
        6 => Some(Command::Lock),
        7 => Some(Command::LogOut),
        _ => None,
    }
}

/// What asks before `command` happens; a restart into the version `ready`
/// names it.
pub(super) fn confirmation(command: Command, ready: Option<&str>) -> Dialog {
    let update = ready.map(|version| format!("Update to Beize {version} and restart?"));
    let (title, action) = match command {
        Command::Power(Power::Restart) if update.is_some() => {
            (update.as_deref().unwrap_or_default(), "Restart")
        }
        Command::Power(Power::Restart) => ("Restart this computer?", "Restart"),
        Command::Power(_) => ("Shut down this computer?", "Shut Down"),
        Command::Lock => ("Lock the screen?", "Lock"),
        Command::LogOut => ("Log out?", "Log Out"),
        // Asks nothing (`updates::dialog`).
        Command::About => ("About Beize", "OK"),
    };
    Dialog::new(title, "Unsaved work may be lost.", action)
}

/// Opens `dialog` in place of any open, for `command` if it confirms one.
pub(super) fn show_dialog(
    app: &mut App,
    asking: &mut Option<(WindowId, Dialog, Option<Command>)>,
    dialog: Dialog,
    command: Option<Command>,
) -> bool {
    if let Some((id, ..)) = asking.take() {
        app.close(id);
    }
    let overlay = Overlay {
        namespace: "confirmation",
        size: dialog.size(app.text()),
        keyboard: true,
        at: Place::Centre,
    };
    match app.overlay(&overlay) {
        Ok(id) => {
            app.mark_dialog(id);
            *asking = Some((id, dialog, command));
            true
        }
        Err(e) => {
            warn!("a dialog: {e}");
            false
        }
    }
}

/// The system, as an app's About names it.
pub(super) fn system_name() -> String {
    os_release("PRETTY_NAME").unwrap_or_else(|| "Beize".to_owned())
}

/// What the running system's os-release says for `key`.
pub(super) fn os_release(key: &str) -> Option<String> {
    let text = std::fs::read_to_string("/usr/lib/os-release").ok()?;
    text.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
        .map(|value| value.trim_matches('"').to_owned())
}

/// The active app's menu by its name, the system's for every app (ADR 0028 §3),
/// as macOS': about it, hiding, quitting. Hiding is a state of its own (the
/// compositor's): Show All brings hidden apps back, not minimized windows.
pub(super) fn app_name_menu(
    window: &beize_ui::DesktopWindow,
    windows: &[beize_ui::DesktopWindow],
    names: &mut impl FnMut(&str) -> apps::App,
) -> (Vec<Entry>, Vec<Option<dock::Command>>) {
    let name = match names(&window.app_id).name {
        name if !name.is_empty() => name,
        _ if !window.title.is_empty() => window.title.clone(),
        _ => "App".to_owned(),
    };
    // A window whose app named none is an app of its own.
    let same_app = |w: &beize_ui::DesktopWindow| {
        w.id == window.id || (!w.app_id.is_empty() && w.app_id == window.app_id)
    };
    // One window of each app: the compositor hides and shows its app
    // whole, keeping its windows' order.
    let one_each = |keep: &dyn Fn(&beize_ui::DesktopWindow) -> bool| -> Vec<_> {
        let mut apps: Vec<&str> = Vec::new();
        windows
            .iter()
            .filter(|w| keep(w))
            .filter(|w| {
                let first = w.app_id.is_empty() || !apps.contains(&w.app_id.as_str());
                apps.push(&w.app_id);
                first
            })
            .map(|w| w.id)
            .collect()
    };
    let others = one_each(&|w| !same_app(w) && !w.minimized && !w.hidden);
    let hidden = one_each(&|w| w.hidden);
    let any_hidden = !hidden.is_empty();
    // The window in use stays in front of those that come back.
    let show_all = hidden.into_iter().chain([window.id]).collect();
    let all_own = windows
        .iter()
        .filter(|w| same_app(w))
        .map(|w| w.id)
        .collect();
    let entries = vec![
        Entry::item(format!("About {name}")),
        Entry::Separator,
        Entry::item(format!("Hide {name}")),
        Entry::item("Hide Others").enabled(!others.is_empty()),
        Entry::item("Show All").enabled(any_hidden),
        Entry::Separator,
        Entry::item(format!("Quit {name}")),
    ];
    let commands = vec![
        Some(dock::Command::About(name)),
        None,
        Some(dock::Command::Hide(vec![window.id])),
        Some(dock::Command::Hide(others)),
        Some(dock::Command::Show(show_all)),
        None,
        Some(dock::Command::Quit(window.app_id.clone(), all_own)),
    ];
    (entries, commands)
}

/// The Window menu, the system's for every app, as macOS': the active window's,
/// then its app's windows to the front; the group with a symbol last, as Apple's
/// HIG has symbols for a whole group or none.
pub(super) fn window_menu(
    window: &beize_ui::DesktopWindow,
    dock: &Dock,
) -> (Vec<Entry>, Vec<Option<dock::Command>>) {
    let own = if window.app_id.is_empty() {
        vec![window.id]
    } else {
        dock.front_to_top(&window.app_id)
    };
    let entries = vec![
        Entry::item("Minimize"),
        Entry::item("Zoom"),
        Entry::item("Bring All to Front"),
        Entry::Separator,
        Entry::item("Move & Resize").symbol("square-half").submenu(),
    ];
    let commands = vec![
        Some(dock::Command::Minimize(vec![window.id])),
        Some(dock::Command::Zoom(window.id)),
        Some(dock::Command::Show(own)),
        None,
        None,
    ];
    (entries, commands)
}

/// Who hears the microphone or films, each with what ends it for now and from
/// then on (the dock's menu lets it again).
pub(super) fn in_use_menu(
    in_use: &questions::InUse,
    names: &mut dyn FnMut(&str) -> apps::App,
) -> (Vec<Entry>, Vec<Option<dock::Command>>) {
    let (mut entries, mut commands) = (Vec::new(), Vec::new());
    for (id, right) in in_use.iter() {
        if !entries.is_empty() {
            entries.push(Entry::Separator);
            commands.push(None);
        }
        let name = names(id).name;
        entries.push(Entry::item(format!("{name} is using the {}", right.name())).enabled(false));
        commands.push(None);
        entries.push(Entry::item("Stop and Don\u{2019}t Allow"));
        commands.push(Some(dock::Command::May(id.clone(), *right, false)));
    }
    (entries, commands)
}

/// Move & Resize's menu.
pub(super) fn move_and_resize_menu(
    window: beize_ui::DesktopWindowId,
) -> (Vec<Entry>, Vec<Option<dock::Command>>) {
    let entries = vec![
        Entry::item("Left").shortcut("Super+Left"),
        Entry::item("Right").shortcut("Super+Right"),
        Entry::item("Return to Previous Size"),
    ];
    let to = |place| Some(dock::Command::MoveTo(window, place));
    let commands = vec![
        to(DesktopPlace::Left),
        to(DesktopPlace::Right),
        to(DesktopPlace::Previous),
    ];
    (entries, commands)
}

/// A menu an app describes, with each entry's command.
pub(super) fn app_menu_commands(
    window: beize_ui::DesktopWindowId,
    menu: &beize_ui::menu::AppMenu,
) -> (Vec<Entry>, Vec<Option<dock::Command>>) {
    let entries = menu
        .entries
        .iter()
        .map(|(entry, _)| entry.clone())
        .collect();
    let commands = menu
        .entries
        .iter()
        .map(|(entry, id)| match entry {
            Entry::Item(_) => Some(dock::Command::App(window, *id)),
            Entry::Separator => None,
        })
        .collect();
    (entries, commands)
}

/// What logind lets the Beize menu do now, for the journal: polkit's
/// answer for this session ("yes" without a password).
pub(super) fn may() -> String {
    [
        ("sleep", Power::Sleep),
        ("restart", Power::Restart),
        ("shut down", Power::ShutDown),
    ]
    .iter()
    .map(|(name, power)| {
        let answer = login::can(*power).unwrap_or_else(|e| format!("({e})"));
        format!("{name} {answer}")
    })
    .collect::<Vec<_>>()
    .join(", ")
}

/// Starts the app `app_id` from the dock (`dock`): with an activation
/// token for the click, which its first window shows with and grows out of
/// the app's symbol (ADR 0032 §4); the app starts once the token is made,
/// after the next dispatch. Where the compositor makes none, at once.
pub(super) fn start(app: &mut App, dock: WindowId, app_id: &str) {
    if !app.ask_activation_token(dock, app_id) {
        beize_systemd::apps::start(app_id, None);
    }
}

/// What the Beize menu chose and could not be done, told by the threads that
/// tried (`choose`): a byte each on a pipe the shell's loop waits for.
pub(super) struct Refused {
    heard: UnixStream,
    says: Arc<UnixStream>,
}

impl Refused {
    pub(super) fn new() -> std::io::Result<Refused> {
        let (heard, says) = UnixStream::pair()?;
        heard.set_nonblocking(true)?;
        Ok(Refused {
            heard,
            says: Arc::new(says),
        })
    }

    pub(super) fn fd(&self) -> BorrowedFd<'_> {
        self.heard.as_fd()
    }

    /// The last that was refused since this was asked.
    pub(super) fn take(&self) -> Option<Command> {
        let mut told = [0u8; 16];
        let n = (&self.heard).read(&mut told).unwrap_or(0);
        told[..n].iter().rev().find_map(|&b| command_at(b.into()))
    }
}

/// Says that `command` could not be done, in the greeter's and the lock
/// screen's words.
pub(super) fn refusal(command: Command) -> Dialog {
    let what = match command {
        Command::Power(Power::Sleep) => "sleep",
        Command::Power(Power::Restart) => "restart",
        Command::Power(Power::ShutDown) => "shut down",
        Command::Lock => "lock the screen",
        Command::LogOut => "log you out",
        Command::About => "say more",
    };
    Dialog::info(
        format!("Beize can't {what} right now."),
        "Something may be keeping it from that. Try again in a moment.",
    )
}

/// Does what the Beize menu chose; what could not be done goes to `refused`.
/// With `update` a restart comes back to Beize, whichever system the firmware
/// would start by itself (ADR 0020).
pub(super) fn choose(command: Option<Command>, update: bool, refused: &Refused) {
    let Some(command) = command else {
        return;
    };
    info!("Beize menu: {command:?}");
    let says = refused.says.clone();
    on_the_side(move || {
        let done = match command {
            Command::Power(power) => {
                if update
                    && power == Power::Restart
                    && let Err(e) = beize_update_client::come_back()
                {
                    warn!("Beize may not be what starts next: {e}");
                }
                login::power(power)
            }
            // The compositor's (`App::lock`).
            Command::Lock => Ok(()),
            Command::LogOut => login::log_out(),
            Command::About => Ok(()),
        };
        if let Err(e) = done {
            warn!("{command:?}: {e}");
            let place = (0..u8::MAX.into()).find(|&i| command_at(i) == Some(command));
            let told = place.and_then(|i| u8::try_from(i).ok());
            if let Some(Err(e)) = told.map(|i| (&*says).write_all(&[i])) {
                warn!("telling that it failed: {e}");
            }
        }
    });
}

/// A call that waits for another service, on a thread of its own with its own
/// bus connection: logind or polkit may take up to sd-bus' 25 s to answer, and
/// the bar and dock must go on meanwhile (`beize_systemd::apps::start` too).
pub(super) fn on_the_side(job: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().spawn(job) {
        warn!("starting a thread: {e}");
    }
}

/// The user's name as the account has it (its full name, else the login),
/// as macOS names the user in "Log Out".
pub(super) fn user_name() -> String {
    // SAFETY: getpwuid's entry is read at once, before any other call to it
    // (only this thread calls it; `on_the_side` does not).
    unsafe {
        let entry = libc::getpwuid(libc::getuid());
        if entry.is_null() {
            return String::new();
        }
        let field = |p: *const libc::c_char| {
            (!p.is_null()).then(|| std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned())
        };
        let full = field((*entry).pw_gecos)
            .and_then(|g| g.split(',').next().map(str::to_owned))
            .filter(|g| !g.is_empty());
        full.or_else(|| field((*entry).pw_name)).unwrap_or_default()
    }
}

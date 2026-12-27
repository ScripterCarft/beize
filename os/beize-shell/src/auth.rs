//! The authentication dialog (ADR 0031): the shell as polkit's agent for the
//! user's session (`beize_systemd::polkit`), as GNOME Shell is. An action
//! that needs the user's password opens `beize_ui::dialog` with a field on an
//! overlay that holds the keyboard; the password goes to polkit's helper and
//! nowhere else. One request at a time, the others wait (GNOME).
//!
//! The dialog names the app that asks, from the unit of the process the
//! action is for (`polkit.subject-pid`; apps run as `app-<id>@….service`,
//! `beize_systemd::apps`), with its name and icon as the dock has them, and
//! says what it wants from the action's message, macOS 26's way: "Terminal
//! wants to manage system services or other units." A wrong password empties
//! the field and says so (GNOME's words); the next attempt is a new
//! conversation with the helper, as libpolkit-agent-1 starts one.

use std::collections::VecDeque;
use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;

use beize_systemd::polkit::{self, Agent, Answer, Event, Helper, Identity, Request, Said};
use beize_ui::Watch;
use beize_ui::dialog::{self, Badge, Dialog, Note, Symbol};
use beize_ui::field::Field;
use beize_ui::input::Pointer;
use beize_ui::menu::{self, Entry, Mark, Menu};
use beize_ui::{Align, App, AppIcon, Appearance, Events, IconFiles, Overlay, Popup, WindowId};
use beize_varlink::retry::Retry;
use tracing::{info, warn};
use zeroize::Zeroizing;

use crate::apps;

/// The lock above the dialog's title (recipes/fluent-emoji.toml).
const LOCK: &str = "/usr/share/beize/images/locked.png";
/// The longest paste read: more than a field takes is cut off anyway.
const PASTE_BYTES: usize = 4096;
const TRY_AGAIN: &str = "Sorry, that didn't work. Please try again.";

/// The request on screen.
struct Asking {
    request: Request,
    /// The login name the helper authenticates.
    user: String,
    /// All who may, if the user is not one of them and there are several:
    /// one is chosen in the dialog.
    others: Vec<String>,
    /// The menu they are chosen in, while it is open.
    menu: Option<(WindowId, Menu, bool)>,
    window: WindowId,
    dialog: Dialog,
    /// The conversation with the helper of this attempt.
    helper: Option<Helper>,
    /// PAM asked, and waits for the answer.
    asked: bool,
    /// PAM asked at least once in this attempt: only then is a failure the
    /// user's, worth another attempt.
    prompted: bool,
    /// The user's answer, given before PAM asked for it.
    answer: Option<Zeroizing<String>>,
    /// PAM said what went wrong in this attempt.
    pam_error: bool,
    redraw: bool,
    /// A paste on its way: the clipboard's pipe and what came so far.
    paste: Option<(OwnedFd, Zeroizing<Vec<u8>>)>,
}

/// The agent, the request on screen and those that wait.
pub struct Auth {
    /// None while the system bus or polkitd fails; asked again by [`Retry`].
    /// Without one, actions that need a password are declined, which the log
    /// says.
    agent: Option<Agent>,
    retry: Retry,
    waiting: VecDeque<Request>,
    asking: Option<Asking>,
}

/// What `Auth::watches` gave, by place: to find them in `ready`.
pub struct Watched {
    /// The bus: to read, and to write while a message waits.
    pub agent: Vec<usize>,
    pub helper: Option<usize>,
    pub paste: Option<usize>,
}

impl Auth {
    pub fn new() -> Auth {
        let mut auth = Auth {
            agent: None,
            retry: Retry::new(),
            waiting: VecDeque::new(),
            asking: None,
        };
        auth.connect();
        auth
    }

    /// The agent, if there is none and it is time to ask again.
    fn connect(&mut self) {
        if self.agent.is_some() || !self.retry.due() {
            return;
        }
        match Agent::new() {
            Ok(agent) => {
                self.agent = Some(agent);
                self.retry.began();
            }
            Err(e) => warn!("no polkit agent: {e}{}", self.retry.failed()),
        }
    }

    /// Tells polkitd what became of the request with `cookie`.
    fn answer(&mut self, cookie: &str, answer: Answer) {
        if let Some(agent) = &mut self.agent {
            agent.answer(cookie, answer);
        }
    }

    /// No one waits for an answer any more: the dialog goes, and what waits.
    fn forget(&mut self, app: &mut App) {
        self.waiting.clear();
        if let Some(asking) = self.asking.take() {
            if let Some((menu, ..)) = asking.menu {
                app.close(menu);
            }
            app.close(asking.window);
        }
    }

    /// The dialog's window, while it shows.
    pub fn window(&self) -> Option<WindowId> {
        self.asking.as_ref().map(|a| a.window)
    }

    /// The menu of who may answer, while it shows.
    pub fn menu(&self) -> Option<WindowId> {
        Some(self.asking.as_ref()?.menu.as_ref()?.0)
    }

    /// What happened to that menu: another one chosen begins the
    /// conversation with the helper anew, for them.
    pub fn menu_input(&mut self, app: &mut App, events: Events) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        let Some((id, menu, redraw)) = &mut asking.menu else {
            return;
        };
        *redraw |= events.configured;
        let width = app.size(*id).0;
        let mut close = events.closed;
        let mut chosen = None;
        for input in &events.input {
            match menu.input(input, width) {
                menu::Outcome::Changed => *redraw = true,
                menu::Outcome::Chosen(i) => {
                    chosen = asking.others.get(i).cloned();
                    close = true;
                }
                menu::Outcome::Dismissed => close = true,
                menu::Outcome::None | menu::Outcome::Neighbour(_) => {}
            }
        }
        if close {
            app.close(*id);
            asking.menu = None;
        }
        let Some(user) = chosen.filter(|user| *user != asking.user) else {
            return;
        };
        info!("authentication: as {user}");
        asking.dialog.set_who(user.clone());
        asking.user = user;
        note(app, asking, None);
        asking.asked = false;
        asking.prompted = false;
        asking.answer = None;
        asking.pam_error = false;
        asking.helper = Helper::start(&asking.user, &asking.request.cookie)
            .inspect_err(|e| warn!("polkit's helper: {e}"))
            .ok();
        if asking.helper.is_none() {
            self.close(app, Answer::Cancelled);
        }
    }

    /// What to wait on, after `first` others: the bus, the helper, a paste.
    pub fn watches(&self, first: usize) -> (Vec<Watch<'_>>, Watched) {
        let mut fds = Vec::new();
        let mut watched = Watched {
            agent: Vec::new(),
            helper: None,
            paste: None,
        };
        if let Some((agent, bus)) = self.agent.as_ref().and_then(|a| Some((a, a.fd()?))) {
            watched.agent.push(first + fds.len());
            fds.push(Watch::Read(bus));
            if agent.wants_write() {
                watched.agent.push(first + fds.len());
                fds.push(Watch::Write(bus));
            }
        }
        if let Some(asking) = &self.asking {
            if let Some(helper) = &asking.helper {
                watched.helper = Some(first + fds.len());
                fds.push(Watch::Read(helper.fd()));
            }
            if let Some((pipe, _)) = &asking.paste {
                watched.paste = Some(first + fds.len());
                fds.push(Watch::Read(pipe.as_fd()));
            }
        }
        (fds, watched)
    }

    /// When the agent's bus must be looked at even if nothing arrives, or
    /// asked for again.
    pub fn timeout(&self) -> Option<std::time::Duration> {
        match &self.agent {
            Some(agent) => agent.timeout(),
            None => self.retry.timeout(),
        }
    }

    /// Handles what happened: polkitd's calls, the helper's lines, a paste,
    /// and the dialog's input in `events`.
    pub fn handle(
        &mut self,
        app: &mut App,
        ready: &[usize],
        watched: &Watched,
        events: Option<Events>,
        names: &mut impl FnMut(&str) -> apps::App,
    ) {
        self.connect();
        if let Some(agent) = &mut self.agent {
            // A timeout that ran out wakes no fd: the agent is looked at then
            // too (sd-bus has messages read already, or a call timed out).
            let due = agent.timeout().is_some_and(|t| t.is_zero());
            let woken = watched.agent.is_empty() || watched.agent.iter().any(|i| ready.contains(i));
            match if due || woken {
                agent.process()
            } else {
                Ok(Vec::new())
            } {
                Ok(events) => {
                    for event in events {
                        match event {
                            Event::Begin(request) => {
                                info!("polkit asks: {}", request.action);
                                self.waiting.push_back(request);
                            }
                            Event::Cancel(cookie) => self.cancelled(app, &cookie),
                            Event::Registered => {
                                self.retry.answered();
                                let session = self.agent.as_ref().map_or("", Agent::session);
                                info!("polkit agent for session {session}");
                            }
                            Event::Gone => {
                                info!("polkit ended");
                                self.forget(app);
                            }
                        }
                    }
                }
                Err(e) => {
                    let worked = !self.retry.failing();
                    let again = self.retry.ended(worked).err().unwrap_or_default();
                    warn!("polkit agent ends: {e}{again}");
                    self.agent = None;
                    self.forget(app);
                }
            }
        }
        if watched.helper.is_some_and(|i| ready.contains(&i)) {
            self.helper_said(app);
        }
        if watched.paste.is_some_and(|i| ready.contains(&i)) {
            self.receive_paste();
        }
        if let Some(events) = events {
            self.input(app, events);
        }
        if self.asking.is_none() {
            self.next(app, names);
        }
        if let Some(asking) = &mut self.asking
            && asking.dialog.set_caps_lock(app.modifiers().caps_lock)
        {
            asking.redraw = true;
        }
    }

    /// The dialog drawn, if it waits to be.
    pub fn draw(&mut self, app: &mut App, appearance: Appearance) -> Result<(), String> {
        let Some(asking) = &mut self.asking else {
            return Ok(());
        };
        if let Some((id, menu, redraw)) = &mut asking.menu
            && *redraw
            && app.ready(*id)
        {
            *redraw = false;
            let size = app.size(*id);
            app.set_glass(*id, Some(Menu::glass(size)));
            let scene = menu.draw(app.text(), size, appearance);
            app.draw(*id, &scene).map_err(|e| e.to_string())?;
        }
        if !(asking.redraw && app.ready(asking.window)) {
            return Ok(());
        }
        asking.redraw = false;
        let size = app.size(asking.window);
        app.set_glass(asking.window, Some(Dialog::glass(size)));
        let scene = asking.dialog.draw(app.text(), size, appearance);
        app.draw(asking.window, &scene).map_err(|e| e.to_string())
    }

    /// Draws again in the new appearance.
    pub fn appearance_changed(&mut self) {
        if let Some(asking) = &mut self.asking {
            asking.redraw = true;
            if let Some((_, _, redraw)) = &mut asking.menu {
                *redraw = true;
            }
        }
    }

    /// The next request that waits, on screen; one that cannot be asked is
    /// declined.
    fn next(&mut self, app: &mut App, names: &mut impl FnMut(&str) -> apps::App) {
        while self.asking.is_none() {
            let Some(request) = self.waiting.pop_front() else {
                return;
            };
            let (action, cookie) = (request.action.clone(), request.cookie.clone());
            match open(app, request, names) {
                Ok(asking) => self.asking = Some(asking),
                Err(e) => {
                    warn!("authentication for {action} declined: {e}");
                    self.answer(&cookie, Answer::Cancelled);
                }
            }
        }
    }

    /// polkitd no longer waits for `cookie`.
    fn cancelled(&mut self, app: &mut App, cookie: &str) {
        if self
            .asking
            .as_ref()
            .is_some_and(|a| a.request.cookie == cookie)
        {
            info!("authentication cancelled by polkit");
            self.close(app, Answer::Cancelled);
        } else if let Some(i) = self.waiting.iter().position(|r| r.cookie == cookie) {
            self.waiting.remove(i);
            self.answer(cookie, Answer::Cancelled);
        }
    }

    /// Answers the request on screen and closes its dialog.
    fn close(&mut self, app: &mut App, answer: Answer) {
        if let Some(asking) = self.asking.take() {
            if let Some((menu, ..)) = asking.menu {
                app.close(menu);
            }
            app.close(asking.window);
            self.answer(&asking.request.cookie, answer);
            // The helper's conversation ends with its socket.
        }
    }

    fn helper_said(&mut self, app: &mut App) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        let said = asking.helper.as_mut().map(Helper::read).unwrap_or_default();
        for said in said {
            match said {
                Said::Ask { prompt, echo } => {
                    asking.asked = true;
                    asking.prompted = true;
                    asking.dialog.set_prompt(&prompt, echo);
                    asking.redraw = true;
                    match asking.answer.take() {
                        Some(answer) => send(asking, &answer),
                        // Asked again in the same conversation (another
                        // factor): the field takes the answer, as GNOME's.
                        None => asking.dialog.set_busy(false),
                    }
                }
                Said::Error(text) => {
                    asking.pam_error = true;
                    note(app, asking, Some((text, true)));
                }
                Said::Info(text) => note(app, asking, Some((text, false))),
                Said::Done(true) => {
                    info!("authentication: allowed");
                    self.close(app, Answer::Done);
                    return;
                }
                Said::Done(false) if !asking.prompted => {
                    // The helper failed before PAM asked anything: another
                    // attempt would fail alike, at once and again
                    // (pkttyagent never retries).
                    warn!("authentication: polkit's helper failed before asking; declined");
                    self.close(app, Answer::Cancelled);
                    return;
                }
                Said::Done(false) => {
                    info!("authentication: failed");
                    // With PAM's verdict, after its wait, as macOS shakes.
                    app.shake(asking.window);
                    if !asking.pam_error {
                        note(app, asking, Some((TRY_AGAIN.to_owned(), true)));
                    }
                    // A new attempt, as GNOME's dialog starts one.
                    asking.dialog.set_busy(false);
                    // The field has the keys again, whatever Tab picked.
                    asking.dialog.focus_field();
                    asking.redraw = true;
                    asking.asked = false;
                    asking.prompted = false;
                    asking.answer = None;
                    asking.pam_error = false;
                    asking.helper = match Helper::start(&asking.user, &asking.request.cookie) {
                        Ok(helper) => Some(helper),
                        Err(e) => {
                            warn!("polkit's helper: {e}");
                            None
                        }
                    };
                    if asking.helper.is_none() {
                        self.close(app, Answer::Cancelled);
                        return;
                    }
                    break;
                }
            }
        }
    }

    fn input(&mut self, app: &mut App, events: Events) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        asking.redraw |= events.configured;
        if events.closed {
            info!("authentication: dismissed");
            self.close(app, Answer::Cancelled);
            return;
        }
        let size = app.size(asking.window);
        for mut input in events.input {
            // A press in the dialog closes the open menu and does no more, as
            // everywhere: the compositor leaves the menu to its own app.
            if let beize_ui::Input::Pointer(Pointer::Button { pressed: true, .. }) = &input
                && let Some((menu, ..)) = asking.menu.take()
            {
                app.close(menu);
                continue;
            }
            let outcome = asking.dialog.input(&input, size);
            // What a key typed, a character of the password perhaps: gone
            // with the key, not left in freed memory.
            if let beize_ui::Input::Key(key) = &mut input
                && let Some(text) = key.text.take()
            {
                drop(Zeroizing::new(text));
            }
            match outcome {
                dialog::Outcome::None => {}
                dialog::Outcome::Changed => asking.redraw = true,
                dialog::Outcome::Paste => match app.paste() {
                    Ok(Some(pipe)) => {
                        asking.paste =
                            Some((pipe, Zeroizing::new(Vec::with_capacity(PASTE_BYTES))));
                    }
                    Ok(None) => {}
                    Err(e) => warn!("pasting: {e}"),
                },
                dialog::Outcome::Choose => choose(app, asking),
                dialog::Outcome::Confirmed => {
                    let answer = asking.dialog.take_answer().unwrap_or_default();
                    asking.dialog.set_busy(true);
                    asking.redraw = true;
                    if asking.asked {
                        send(asking, &answer);
                    } else {
                        asking.answer = Some(answer);
                    }
                }
                dialog::Outcome::Cancelled => {
                    info!("authentication: cancelled");
                    self.close(app, Answer::Cancelled);
                    return;
                }
            }
        }
    }

    /// Reads what the clipboard sent; once all is there, into the field.
    fn receive_paste(&mut self) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        let Some((pipe, text)) = &mut asking.paste else {
            return;
        };
        let mut chunk = Zeroizing::new([0u8; 512]);
        loop {
            match rustix::io::read(&*pipe, &mut chunk[..]) {
                Ok(0) => break,
                Ok(n) => {
                    let room = PASTE_BYTES - text.len();
                    text.extend_from_slice(&chunk[..n.min(room)]);
                    // A source that never ends gives no more than fits.
                    if text.len() == PASTE_BYTES {
                        break;
                    }
                }
                Err(rustix::io::Errno::AGAIN) => return,
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => {
                    warn!("reading the clipboard: {e}");
                    asking.paste = None;
                    return;
                }
            }
        }
        if let Some((_, text)) = asking.paste.take() {
            let pasted = Zeroizing::new(String::from_utf8_lossy(&text).into_owned());
            if asking.dialog.paste(&pasted) == dialog::Outcome::Changed {
                asking.redraw = true;
            }
        }
    }
}

/// The menu of all who may answer, below the row that names one.
fn choose(app: &mut App, asking: &mut Asking) {
    let Some(anchor) = asking.dialog.chooser().filter(|_| asking.menu.is_none()) else {
        return;
    };
    let entries = asking.others.iter().map(|name| {
        let entry = Entry::item(name);
        if *name == asking.user {
            entry.mark(Mark::Check)
        } else {
            entry
        }
    });
    let menu = Menu::new(entries.collect());
    let popup = Popup {
        anchor,
        size: menu.size(app.text()),
        align: Align::Left,
        above: false,
    };
    match app.popup(asking.window, &popup) {
        Ok(id) => {
            info!("authentication: who may");
            asking.menu = Some((id, menu, false));
        }
        Err(e) => warn!("the menu of who may authenticate: {e}"),
    }
}

/// The answer to the helper; the dialog waits for its verdict.
fn send(asking: &mut Asking, answer: &str) {
    asking.asked = false;
    if let Some(helper) = &mut asking.helper
        && let Err(e) = helper.answer(answer)
    {
        warn!("polkit's helper: {e}");
    }
}

/// The note below the field, the dialog's height with it.
fn note(app: &mut App, asking: &mut Asking, note: Option<(String, bool)>) {
    asking
        .dialog
        .set_note(note.map(|(text, error)| Note { text, error }));
    let size = asking.dialog.size(app.text());
    app.set_panel_size(asking.window, size);
    asking.redraw = true;
}

/// The dialog for `request`, its conversation with the helper begun.
fn open(
    app: &mut App,
    request: Request,
    names: &mut impl FnMut(&str) -> apps::App,
) -> Result<Asking, String> {
    let own = polkit::own_uid();
    let who = may(&request.identities, own);
    let own = who == [own];
    let others: Vec<String> = who.into_iter().filter_map(login).collect();
    let Some(user) = others.first().cloned() else {
        return Err("no user polkit names has a login".into());
    };
    let helper = match Helper::start(&user, &request.cookie) {
        Ok(helper) => helper,
        Err(e) => return Err(format!("polkit's helper: {e}")),
    };
    let asker_id = request
        .subject_pid()
        .and_then(polkit::unit)
        .and_then(|unit| app_id(&unit));
    let asker = asker_id
        .as_deref()
        .map(&mut *names)
        .filter(|a| !a.name.is_empty());
    let title = asker
        .as_ref()
        .map_or("Authentication Required".to_owned(), |a| a.name.clone());
    let what = wants(asker.as_ref().map(|a| a.name.as_str()), &request.message);
    let how = if own {
        "Enter your password to allow this.".to_owned()
    } else if others.len() > 1 {
        "Enter the password of one of these administrators to allow this.".to_owned()
    } else {
        format!("Enter the password of {user} to allow this.")
    };
    // The app's icon as the dock shows it, scaled to the badge.
    let badge = asker.as_ref().and_then(|a| {
        let own = asker_id.as_deref().and_then(AppIcon::of).map(Badge::Own);
        own.or_else(|| a.icon.clone().map(Badge::File))
    });
    info!("authentication: {title} | {what} | {how}");
    // For the test: which badge the lock carries.
    match &badge {
        Some(Badge::Own(icon)) => info!("authentication badge: {}", icon.motif),
        Some(Badge::File(files)) => info!("authentication badge: {files}"),
        None => info!("authentication badge: none"),
    }
    let mut dialog = Dialog::new(title, what, "Allow")
        .with_line(how)
        .with_symbol(Symbol {
            image: IconFiles::one(PathBuf::from(LOCK)),
            badge,
        })
        .with_field(Field::password());
    if others.len() > 1 {
        dialog.set_who(user.clone());
    }
    let overlay = Overlay {
        namespace: "authentication",
        size: dialog.size(app.text()),
        keyboard: true,
        right: None,
    };
    let window = match app.overlay(&overlay) {
        Ok(window) => window,
        Err(e) => return Err(format!("its window: {e}")),
    };
    app.mark_dialog(window);
    Ok(Asking {
        request,
        user,
        others,
        menu: None,
        window,
        dialog,
        helper: Some(helper),
        asked: false,
        prompted: false,
        answer: None,
        pam_error: false,
        redraw: false,
        paste: None,
    })
}

/// Who may authenticate: the user alone, if polkit names them (the owner is in
/// `wheel`), else everyone it names.
fn may(identities: &[Identity], own: u32) -> Vec<u32> {
    let users: Vec<u32> = identities
        .iter()
        .filter_map(|i| match i {
            Identity::User(uid) => Some(*uid),
            _ => None,
        })
        .collect();
    if users.contains(&own) {
        vec![own]
    } else {
        users
    }
}

/// The login name of `uid`.
fn login(uid: u32) -> Option<String> {
    // SAFETY: `passwd` is plain data (pointers and integers); all zero is
    // valid for it, and getpwuid_r fills it in.
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buffer = vec![0 as libc::c_char; 4096];
    let mut found = std::ptr::null_mut();
    // SAFETY: valid pointers to an entry, a buffer of its length and the
    // result; the entry's strings point into the buffer, read before it goes.
    let r = unsafe {
        libc::getpwuid_r(
            uid,
            &mut entry,
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        )
    };
    if r != 0 || found.is_null() || entry.pw_name.is_null() {
        return None;
    }
    // SAFETY: set by getpwuid_r, NUL-terminated, in `buffer`.
    let name = unsafe { std::ffi::CStr::from_ptr(entry.pw_name) };
    Some(name.to_string_lossy().into_owned())
}

/// The app of a unit: `app-<id>@<random>.service` as Beize starts apps
/// (systemd's desktop integration), or `app-<id>@<uid>.service`, the sandbox of
/// one from its vendor; its id unescaped
/// as `systemd-escape` escaped it.
fn app_id(unit: &str) -> Option<String> {
    let name = unit.strip_prefix("app-")?;
    let (escaped, _) = name.split_once('@')?;
    let mut bytes = Vec::with_capacity(escaped.len());
    let mut rest = escaped.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        match (b, tail) {
            // Only `\xNN`, as systemd's unescaping takes it.
            (b'\\', tail) => {
                let [b'x', h, l, more @ ..] = tail else {
                    return None;
                };
                let hex = std::str::from_utf8(&[*h, *l]).ok()?.to_owned();
                bytes.push(u8::from_str_radix(&hex, 16).ok()?);
                rest = more;
            }
            (b'-', _) => {
                bytes.push(b'/');
                rest = tail;
            }
            _ => {
                bytes.push(b);
                rest = tail;
            }
        }
    }
    String::from_utf8(bytes).ok().filter(|id| !id.is_empty())
}

/// What the app wants, from the action's message: "Authentication is
/// required to …" and "… required for an application to …" become "<App>
/// wants to …" (133 of Beize's 134 actions); another stays as it is, and
/// so does every one without an app (VISION 4: people's words).
///
/// One message names what only systemd knows: run0 (and systemd-run)
/// start a transient unit, "start transient unit 'run-p1234-i5678.service'"
/// (systemd's `method_start_transient_unit`; its details hold nothing
/// more). What the user asked for is a command run as administrator – as
/// macOS' "Terminal wants to make changes" and Windows' UAC name it, in the
/// user's terms, not the service manager's.
fn wants(app: Option<&str>, message: &str) -> String {
    const TRANSIENT: &str = "Authentication is required to start transient unit ";
    let Some(app) = app else {
        return message.to_owned();
    };
    if message.starts_with(TRANSIENT) {
        return format!("{app} wants to run a command as administrator.");
    }
    let rest = message
        .strip_prefix("Authentication is required to ")
        .or_else(|| {
            const FOR_AN_APP: &str = "required for an application to ";
            message
                .find(FOR_AN_APP)
                .map(|i| &message[i + FOR_AN_APP.len()..])
        });
    match rest {
        Some(rest) => format!("{app} wants to {rest}"),
        None => message.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_the_app_wants() {
        assert_eq!(
            wants(
                Some("Terminal"),
                "Authentication is required to manage system services or other units."
            ),
            "Terminal wants to manage system services or other units."
        );
        assert_eq!(
            wants(
                Some("Sift"),
                "Authentication is required for an application to mount a file system image."
            ),
            "Sift wants to mount a file system image."
        );
        assert_eq!(
            wants(
                Some("Terminal"),
                "Authentication is required to start transient unit 'run-p812-i813.service'."
            ),
            "Terminal wants to run a command as administrator."
        );
        let other = "Explicit request is required to run programs as a non-logged-in user.";
        assert_eq!(wants(Some("Terminal"), other), other);
        let message = "Authentication is required to set the system time.";
        assert_eq!(wants(None, message), message);
    }

    #[test]
    fn finds_the_app_of_its_unit() {
        assert_eq!(
            app_id("app-beize\\x2dterminal@0123456789abcdef.service").as_deref(),
            Some("beize-terminal")
        );
        assert_eq!(
            app_id("app-org.gnome.Nautilus@1.service").as_deref(),
            Some("org.gnome.Nautilus")
        );
        assert_eq!(app_id("beize-shell.service"), None);
        assert_eq!(app_id("app-@1.service"), None);
        assert_eq!(app_id("app-x\\x2@1.service"), None);
    }

    #[test]
    fn the_user_authenticates_if_polkit_names_them() {
        let ids = [Identity::User(0), Identity::User(1000)];
        assert_eq!(may(&ids, 1000), [1000]);
        assert_eq!(may(&ids, 1001), [0, 1000]);
        assert!(may(&[Identity::Group(10)], 1000).is_empty());
    }
}

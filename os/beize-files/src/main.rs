//! `beize-files` – the file dialog (ADR 0039 §4): what a person sees when an
//! app asks for a file. xdg-desktop-portal asks it on the session's bus
//! (`org.freedesktop.impl.portal.FileChooser`), as every desktop's; it
//! answers with what the person chose, and the portal gives the app that and
//! nothing else.
//!
//! It is started by the first question and ends a while after the last. It
//! reads the person's files and changes none: the file an app saves, the app
//! writes, through the portal.

mod ahead;
mod app;
mod chooser;
mod dates;
mod folder;
mod pictures;
mod popup;
mod request;
mod save;
mod work;

use std::os::fd::{AsFd as _, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use beize_systemd::bus::{self, Bus, Incoming, Value};
use beize_systemd::portal::{KEPT, KEPT_FOLDERS, PERMISSIONS};
use beize_ui::dialog::{self, Dialog};
use beize_ui::watchdog::Watchdog;
use beize_ui::{App, Appearance, Events, Over, Watch, WindowId};
use tracing::{error, info, warn};

use crate::app::Asker;
use crate::chooser::{Chooser, Purpose};
use crate::folder::Home;
use crate::request::{Asked, Request, answer, nothing};
use crate::save::Save;
use crate::work::Work;

const NAME: &str = "org.freedesktop.impl.portal.desktop.beize";
const OBJECT: &str = "/org/freedesktop/portal/desktop";
const FILE_CHOOSER: &str = "org.freedesktop.impl.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.impl.portal.Request";
/// The bus itself.
const BUS: (&str, &str, &str) = (
    "org.freedesktop.DBus",
    "/org/freedesktop/DBus",
    "org.freedesktop.DBus",
);
/// Without a question it ends after this: the next one may come at once, as a
/// person tries again.
const IDLE: Duration = Duration::from_secs(60);
/// Questions at once. An app that asks without end opens no more windows.
const MOST: usize = 8;
/// The longest paste read: more than a field takes is cut off anyway.
const PASTE_BYTES: usize = 4096;

/// The answers to a question of the portal's.
const CANCELLED: u32 = 1;
const ENDED: u32 = 2;

/// One question on screen.
struct Ask {
    request: Request,
    asker: Asker,
    /// The portal's object for it, by which it takes it back.
    handle: String,
    call: Incoming,
    save: Option<Save>,
    chooser: Option<Chooser>,
    replace: Option<Replace>,
}

/// Whether to replace the file that is there.
struct Replace {
    window: WindowId,
    dialog: Dialog,
    path: PathBuf,
    redraw: bool,
}

/// What the person chose: the paths, and whether the app keeps a folder.
enum Answer {
    Nothing(u32),
    Chosen(Vec<PathBuf>, bool),
}

struct Desk {
    app: App,
    bus: Bus,
    work: Work,
    home: Home,
    asks: Vec<Ask>,
    /// The clipboard on its way to a question's window.
    paste: Option<(OwnedFd, Vec<u8>, WindowId)>,
    /// Since when there is no question.
    idle: Instant,
    /// It is about to end: what is asked now gets no dialog.
    ending: bool,
    watchdog: Watchdog,
    appearance: Appearance,
}

fn main() -> ExitCode {
    beize_ui::log::init("BEIZE_FILES_LOG");
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            error!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let home = std::env::var_os("HOME").ok_or("no HOME")?;
    let home = Home::new(Path::new(&home)).ok_or("no home")?;
    // The windows before the name: the portal asks once that is there.
    let app = App::connect().map_err(|e| e.to_string())?;
    let mut bus = Bus::session()?;
    bus.export(OBJECT, FILE_CHOOSER)?;
    take_name(&bus)?;
    let appearance = app.appearance();
    let work = Work::new().map_err(|e| e.to_string())?;
    let mut desk = Desk {
        app,
        bus,
        work,
        home,
        asks: Vec::new(),
        paste: None,
        idle: Instant::now(),
        ending: false,
        watchdog: Watchdog::new(),
        appearance,
    };
    loop {
        desk.turn()?;
        if desk.asks.is_empty() && desk.idle.elapsed() >= IDLE {
            // systemd ends it once the name is gone. A question on its way
            // still comes here and hears that nothing was chosen; the next
            // one starts it anew.
            desk.ending = true;
            let args = [Value::str(NAME)];
            let (to, path, interface) = BUS;
            desk.bus
                .call(to, path, interface, "ReleaseName", &args)
                .map_err(String::from)?;
            desk.calls()?;
            desk.bus.flush();
            info!("no question for {} s: it ends", IDLE.as_secs());
            return Ok(());
        }
    }
}

fn take_name(bus: &Bus) -> Result<(), String> {
    /// `DBUS_NAME_FLAG_DO_NOT_QUEUE`, and the answer that it is ours.
    const NOT_QUEUED: u32 = 4;
    const OURS: u64 = 1;
    let args = [Value::str(NAME), Value::U32(NOT_QUEUED)];
    let (to, path, interface) = BUS;
    let reply = bus
        .call(to, path, interface, "RequestName", &args)
        .map_err(String::from)?;
    match reply.first().and_then(Value::as_u64) {
        Some(OURS) => Ok(()),
        other => Err(format!("{NAME} is another's ({other:?})")),
    }
}

impl Desk {
    /// Waits for something to happen, and does what follows.
    fn turn(&mut self) -> Result<(), String> {
        let mut watches = Vec::new();
        if let Some(fd) = self.bus.fd() {
            watches.push(Watch::Read(fd));
            if self.bus.wants_write() {
                watches.push(Watch::Write(fd));
            }
        }
        watches.push(Watch::Read(self.work.fd()));
        if let Some((pipe, ..)) = &self.paste {
            watches.push(Watch::Read(pipe.as_fd()));
        }
        let idle = self
            .asks
            .is_empty()
            .then(|| IDLE.saturating_sub(self.idle.elapsed()));
        let choosers = self.asks.iter().filter_map(|a| a.chooser.as_ref());
        let timeout = choosers
            .filter_map(Chooser::wait)
            .chain(idle)
            .chain(self.bus.timeout())
            .min();
        let happened = self
            .app
            .dispatch(self.watchdog.wait(timeout), &watches)
            .map_err(|e| e.to_string())?;
        self.watchdog.beat();
        self.calls()?;
        for done in self.work.take() {
            let mut done = Some(done);
            for chooser in self.asks.iter_mut().filter_map(|a| a.chooser.as_mut()) {
                done = done.and_then(|done| chooser.done(done, &self.work));
            }
        }
        self.receive_paste();
        for (id, events) in happened.windows {
            self.window(id, events);
        }
        let appearance = self.app.appearance();
        let again = appearance != self.appearance;
        self.appearance = appearance;
        // One that cannot be drawn ends its own question, no other.
        for i in (0..self.asks.len()).rev() {
            let ask = &mut self.asks[i];
            if let Err(e) = ask.draw(&mut self.app, appearance, &self.work, again) {
                warn!("drawing the dialog: {e}");
                self.end(i, Answer::Nothing(ENDED));
            }
        }
        Ok(())
    }

    /// The portal's calls.
    fn calls(&mut self) -> Result<(), String> {
        for event in self.bus.process()? {
            let bus::Event::Call(call) = event else {
                continue;
            };
            if call.interface == REQUEST {
                let handle = call.path.clone();
                if call.member == "Close" {
                    if let Some(i) = self.asks.iter().position(|a| a.handle == handle) {
                        info!("the app took its question back");
                        self.end(i, Answer::Nothing(ENDED));
                    }
                    call.reply(&[]);
                }
                continue;
            }
            self.ask(call);
        }
        Ok(())
    }

    fn ask(&mut self, call: Incoming) {
        let request = Request::read(&call.member, &call.args);
        let handle = call.args.first().and_then(Value::as_str).map(str::to_owned);
        let (Some(request), Some(handle)) = (request, handle) else {
            call.fail(
                "org.freedesktop.DBus.Error.InvalidArgs",
                "No question of a file chooser",
            );
            return;
        };
        if self.ending || self.asks.len() >= MOST {
            warn!("no dialog now: declined");
            call.reply(&nothing(ENDED));
            return;
        }
        if let Err(e) = self.bus.export(&handle, REQUEST) {
            warn!("the question's object: {e}");
        }
        let asker = Asker::of(&request);
        let mut ask = Ask {
            request,
            asker,
            handle,
            call,
            save: None,
            chooser: None,
            replace: None,
        };
        match ask.open(&mut self.app, &self.work, &self.home) {
            Ok(()) => self.asks.push(ask),
            Err(e) => {
                warn!("the dialog's window: {e}");
                ask.call.reply(&nothing(ENDED));
            }
        }
    }

    fn window(&mut self, id: WindowId, events: Events) {
        let Some(i) = self.asks.iter().position(|ask| ask.owns(id)) else {
            return;
        };
        let mut paste = false;
        let ask = &mut self.asks[i];
        let answer = ask.handle(
            &mut self.app,
            id,
            events,
            &self.work,
            &self.home,
            &mut paste,
        );
        if paste {
            match self.app.paste() {
                Ok(Some(pipe)) => self.paste = Some((pipe, Vec::new(), id)),
                Ok(None) => {}
                Err(e) => warn!("pasting: {e}"),
            }
        }
        if let Some(answer) = answer {
            self.end(i, answer);
        }
    }

    /// Answers the question `i`, and its windows go.
    fn end(&mut self, i: usize, mut answer_: Answer) {
        let mut ask = self.asks.remove(i);
        if let Answer::Chosen(paths, _) = &answer_
            && !paths.iter().all(|path| self.home.is_itself(path))
        {
            warn!("what was chosen is another file by now: the app gets nothing");
            answer_ = Answer::Nothing(ENDED);
        }
        ask.close(&mut self.app);
        self.idle = Instant::now();
        let results = match answer_ {
            Answer::Nothing(why) => {
                info!("the dialog: nothing chosen");
                nothing(why)
            }
            Answer::Chosen(paths, keep) => {
                if ask.request.asked == Asked::Folder && ask.request.closed_in() {
                    let app = &ask.request.portal_app;
                    if !keep {
                        self.no_longer(app, &paths);
                    } else if let Err(e) = self.keep(app, &paths) {
                        // It has the folder until it closes, no longer.
                        warn!("keeping a folder: {e}");
                    }
                }
                info!("the dialog: {} chosen", paths.len());
                answer(&paths, ask.request.filters.get(ask.filter()))
            }
        };
        ask.call.reply(&results);
        // The answer goes before the next frame's work.
        self.bus.flush();
    }

    /// Writes down that the app has these folders until they are taken back
    /// (`beize-app` reads it before each start).
    fn keep(&self, app: &str, folders: &[PathBuf]) -> Result<(), String> {
        let (to, path, interface) = PERMISSIONS;
        for folder in folders {
            let folder = folder.to_str().ok_or("its name is no text")?;
            let args = [
                Value::str(KEPT_FOLDERS),
                Value::Bool(true),
                Value::str(folder),
                Value::str(app),
                Value::strs(&[KEPT.to_owned()]),
            ];
            self.bus
                .call(to, path, interface, "SetPermission", &args)
                .map_err(String::from)?;
            info!("the app keeps a folder");
        }
        Ok(())
    }

    /// Given only until it closes, a folder the app was to keep before is
    /// kept no longer: the last word counts.
    fn no_longer(&self, app: &str, folders: &[PathBuf]) {
        let (to, path, interface) = PERMISSIONS;
        for folder in folders.iter().filter_map(|f| f.to_str()) {
            let args = [
                Value::str(KEPT_FOLDERS),
                Value::str(folder),
                Value::str(app),
            ];
            // Mostly it was never kept: there is nothing to take back.
            let call = self
                .bus
                .call(to, path, interface, "DeletePermission", &args);
            if call.is_ok() {
                info!("the app keeps a folder no longer");
            }
        }
    }

    /// Reads what the clipboard sent; once all is there, into the field.
    fn receive_paste(&mut self) {
        let Some((pipe, text, _)) = &mut self.paste else {
            return;
        };
        let mut chunk = [0u8; 512];
        while text.len() < PASTE_BYTES {
            match rustix::io::read(&*pipe, &mut chunk) {
                Ok(0) => break,
                Ok(n) => text.extend_from_slice(&chunk[..n]),
                Err(rustix::io::Errno::AGAIN) => return,
                Err(rustix::io::Errno::INTR) => {}
                Err(e) => {
                    warn!("reading the clipboard: {e}");
                    self.paste = None;
                    return;
                }
            }
        }
        let Some((_, text, id)) = self.paste.take() else {
            return;
        };
        let text = String::from_utf8_lossy(&text);
        if let Some(ask) = self.asks.iter_mut().find(|ask| ask.owns(id)) {
            match (&mut ask.chooser, &mut ask.save) {
                (Some(chooser), _) => chooser.paste(&text, &self.work),
                (None, Some(save)) => save.paste(&text),
                (None, None) => {}
            }
        }
    }
}

impl Ask {
    fn filter(&self) -> usize {
        let chosen = self.chooser.as_ref().map(Chooser::filter);
        chosen.unwrap_or(self.request.filter)
    }

    /// Its first window.
    fn open(&mut self, app: &mut App, work: &Work, home: &Home) -> Result<(), String> {
        let folder = self.request.folder.clone();
        let purpose = match &self.request.asked {
            Asked::Open { several } => Purpose::Files { several: *several },
            Asked::Folder => Purpose::Folder,
            Asked::SaveAll { names } => Purpose::Place { files: names.len() },
            Asked::Save { name } => {
                let save = Save::open(app, home, &self.asker, name, folder.as_deref())?;
                self.save = Some(save);
                return Ok(());
            }
        };
        self.choose(app, work, home, purpose, folder.as_deref())
    }

    fn choose(
        &mut self,
        app: &mut App,
        work: &Work,
        home: &Home,
        purpose: Purpose,
        folder: Option<&Path>,
    ) -> Result<(), String> {
        // Over the dialog that asks for it, else over the app's window.
        let over = match &self.save {
            Some(save) => Over::Own(save.window),
            None => self.asker.over(),
        };
        let files = matches!(purpose, Purpose::Files { .. });
        let filters: &[_] = if files { &self.request.filters } else { &[] };
        self.chooser = Some(Chooser::open(
            app,
            work,
            home,
            (&self.asker, over),
            purpose,
            (filters, self.request.filter),
            folder,
            files && self.request.pictures(),
        )?);
        Ok(())
    }

    fn owns(&self, id: WindowId) -> bool {
        self.save.as_ref().is_some_and(|s| s.owns(id))
            || self.chooser.as_ref().is_some_and(|c| c.owns(id))
            || self.replace.as_ref().is_some_and(|r| r.window == id)
    }

    fn close(&mut self, app: &mut App) {
        if let Some(replace) = &self.replace {
            app.close(replace.window);
        }
        if let Some(chooser) = &mut self.chooser {
            chooser.close(app);
        }
        if let Some(save) = &mut self.save {
            save.close(app);
        }
    }

    fn handle(
        &mut self,
        app: &mut App,
        id: WindowId,
        events: Events,
        work: &Work,
        home: &Home,
        paste: &mut bool,
    ) -> Option<Answer> {
        if self.replace.as_ref().is_some_and(|r| r.window == id) {
            return self.replacing(app, events);
        }
        if self.chooser.as_ref().is_some_and(|c| c.owns(id)) {
            let chooser = self.chooser.as_mut()?;
            let verdict = chooser.handle(app, id, events, work, paste)?;
            // For a file to save it only said where.
            if let Some(save) = &mut self.save {
                if let chooser::Verdict::Chosen { paths, .. } = verdict
                    && let Some(folder) = paths.into_iter().next()
                {
                    save.set_folder(folder);
                }
                chooser.close(app);
                self.chooser = None;
                return None;
            }
            return Some(match verdict {
                chooser::Verdict::Cancelled => Answer::Nothing(CANCELLED),
                chooser::Verdict::Chosen { paths, keep } => match &self.request.asked {
                    Asked::SaveAll { names } => {
                        let folder = paths.first()?;
                        Answer::Chosen(request::free(folder, names), false)
                    }
                    _ => Answer::Chosen(paths, keep),
                },
            });
        }
        let save = self.save.as_mut()?;
        let verdict = save.handle(app, id, events, paste)?;
        // While it asks something else it answers nothing itself, but for
        // being closed.
        if (self.chooser.is_some() || self.replace.is_some())
            && !matches!(verdict, save::Verdict::Cancelled)
        {
            return None;
        }
        if let save::Verdict::Replace(path) = verdict {
            match Replace::open(app, save.window, path) {
                Ok(replace) => self.replace = Some(replace),
                Err(e) => {
                    warn!("the question whether to replace it: {e}");
                    return Some(Answer::Nothing(ENDED));
                }
            }
            return None;
        }
        match verdict {
            save::Verdict::Save(path) => Some(Answer::Chosen(vec![path], false)),
            save::Verdict::More => {
                let folder = save.folder.clone();
                let purpose = Purpose::Place { files: 0 };
                if let Err(e) = self.choose(app, work, home, purpose, Some(&folder)) {
                    warn!("the dialog's window: {e}");
                }
                None
            }
            _ => Some(Answer::Nothing(CANCELLED)),
        }
    }

    fn replacing(&mut self, app: &mut App, events: Events) -> Option<Answer> {
        let replace = self.replace.as_mut()?;
        replace.redraw |= events.configured;
        let size = app.size(replace.window);
        let mut answer = events.closed.then_some(false);
        for input in &events.input {
            match replace.dialog.input(input, size) {
                dialog::Outcome::Changed => replace.redraw = true,
                dialog::Outcome::Confirmed => answer = answer.or(Some(true)),
                dialog::Outcome::Cancelled => answer = answer.or(Some(false)),
                _ => {}
            }
        }
        if answer? {
            return Some(Answer::Chosen(vec![replace.path.clone()], false));
        }
        app.close(replace.window);
        self.replace = None;
        None
    }

    fn draw(
        &mut self,
        app: &mut App,
        appearance: Appearance,
        work: &Work,
        again: bool,
    ) -> Result<(), String> {
        if let Some(save) = &mut self.save {
            save.draw(app, appearance, again)?;
        }
        if let Some(chooser) = &mut self.chooser {
            chooser.draw(app, appearance, work, again)?;
        }
        if let Some(replace) = &mut self.replace {
            replace.redraw |= again;
            if replace.redraw && app.ready(replace.window) {
                replace.redraw = false;
                let size = app.size(replace.window);
                app.set_glass(replace.window, Some(Dialog::glass(size)));
                let scene = replace.dialog.draw(app.text(), size, appearance);
                app.draw(replace.window, &scene)
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}

impl Replace {
    fn open(app: &mut App, over: WindowId, path: PathBuf) -> Result<Replace, String> {
        let folder = path.parent().map(chooser::named).unwrap_or_default();
        let title = format!("Replace “{}”?", chooser::named(&path));
        let line = format!(
            "There is a file with this name in “{folder}”. What is in it now will be gone."
        );
        let dialog = Dialog::new(&title, line, "Replace").after_another();
        let size = dialog.size(app.text());
        let window = app
            .dialog(&title, "beize-files", size, Over::Own(over))
            .map_err(|e| e.to_string())?;
        info!("the dialog: replace a file?");
        Ok(Replace {
            window,
            dialog,
            path,
            redraw: false,
        })
    }
}

//! `beize-app` – apps from their vendors, on the console and for the dock
//! (ADR 0039).
//!
//! `beize-app run` is what an app's desktop file starts, as the person, in
//! their service manager: it asks `beize-appsd` for the app's sandbox, gives
//! the sandbox a connection to the compositor that is marked as the app's
//! (`wp_security_context_v1`), and stays until the app has ended. Logging out
//! ends it, and it the app, while the desktop is still there. If the app runs
//! already it only passes on what to open.
//!
//! As `xdg-open` it opens a web page in the browser, as every program on Linux
//! asks for it. An app in its sandbox reaches no other app: there it asks the
//! `beize-app run` outside, which stands by while the app runs.

use std::fs::{self, File};
use std::io::{ErrorKind, IsTerminal, Read, Seek, Write};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt, symlink};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use beize_apps::place::{self, Launch};
use beize_apps::recipe::CATALOG;
use beize_apps::{INTERFACE, Refused, SOCKET, documents, error, names, pair, valid_id};
use beize_systemd::apps::LINK_FROM;
use beize_systemd::bus::Bus;
use beize_varlink::client::call;
use beize_varlink::json::{self, Json, Object};
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::wp::security_context::v1::client::{
    wp_security_context_manager_v1::WpSecurityContextManagerV1,
    wp_security_context_v1::WpSecurityContextV1,
};
use wayland_protocols::xdg::activation::v1::client::{
    xdg_activation_token_v1::{self, XdgActivationTokenV1},
    xdg_activation_v1::XdgActivationV1,
};

const USAGE: &str = "\
usage: beize-app                      the apps, and which are installed
       beize-app info <app>           what it is and what it may
       beize-app install <app>
       beize-app update [<app>]       one, or all that are installed
       beize-app rollback <app>       the version before, until a newer one than this appears
       beize-app remove <app>         your data in it stays
       beize-app run <app> [files or addresses]
<app> is its name in the list, or as much of it as says which one: brave";

/// The desktop files of the installed apps (`beize-appsd`).
const INSTALLED: &str = "/var/lib/beize/app-share/applications";

/// Whose sandboxes these are, for the compositor.
const ENGINE: &str = "io.beize.Apps";

fn main() -> ExitCode {
    let mut args = std::env::args();
    let called = args.next().unwrap_or_default();
    let args: Vec<String> = args.collect();
    if Path::new(&called)
        .file_name()
        .is_some_and(|n| n == "xdg-open")
    {
        return match xdg_open(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err((code, reason)) => {
                eprintln!("xdg-open: {reason}");
                ExitCode::from(code)
            }
        };
    }
    let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
    let catalog = names::ids(Path::new(CATALOG), ".toml");
    // The shell's Tab: the command, the word so far, the one before it.
    if let ["complete", _, word, before] = args[..] {
        let installed = names::ids(Path::new(INSTALLED), ".desktop");
        for offer in names::offers(word, before, &catalog, &installed) {
            println!("{offer}");
        }
        return ExitCode::SUCCESS;
    }
    if let Some(id) = args.get(1).and_then(|typed| names::meant(typed, &catalog)) {
        args[1] = id;
    }
    let done = match args[..] {
        [] | ["list"] => list(),
        ["info", id] => info(id),
        ["install", id] => change("Install", id),
        ["update", id] => change("Update", id),
        ["update"] => return update_all(),
        ["rollback", id] => ask("Rollback", id).map(|answer| {
            println!(
                "{id} {} starts from now on, until a newer version than this one appears.",
                version(&answer)
            );
        }),
        ["remove", id] => ask("Remove", id).map(|_| {
            println!(
                "{id} is removed. Your data in it stays in {}.",
                place::data(Path::new("~"), id).display()
            );
        }),
        ["run", id, ref what @ ..] => run(id, what),
        // From its desktop file, when the desktop locks.
        ["lock", id, ref with @ ..] => lock(id, with),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(Refused(name, reason)) => {
            eprintln!("beize-app: {reason}");
            if name == error::NO_APP
                && let Some(id) = args
                    .get(1)
                    .and_then(|typed| names::nearest(typed, &catalog))
            {
                eprintln!("Did you mean {id}?");
            }
            ExitCode::FAILURE
        }
    }
}

fn ask(method: &str, id: &str) -> Result<Json, Refused> {
    let terminal = std::io::stdout().is_terminal();
    let mut shown = false;
    let params = format!("\"id\":{}", json::string(id));
    let answer = call(SOCKET, INTERFACE, method, &params, |p| {
        if terminal {
            shown = true;
            print!("\r\x1b[K{}", progress(id, &p));
            let _ = std::io::stdout().flush();
        }
    });
    if shown {
        print!("\r\x1b[K");
    }
    answer
}

fn progress(id: &str, params: &Object) -> String {
    let (have, size) = (
        params.unsigned("bytes").unwrap_or(0),
        params.unsigned("size").unwrap_or(0),
    );
    let version = params.str("version").unwrap_or("");
    if have < size {
        format!("Downloading {id} {version}: {} %", have * 100 / size)
    } else {
        format!("Installing {id} {version}")
    }
}

fn version(answer: &Json) -> String {
    answer
        .object()
        .object("parameters")
        .and_then(|p| p.str("version"))
        .unwrap_or("?")
        .to_owned()
}

fn change(method: &str, id: &str) -> Result<(), Refused> {
    match ask(method, id) {
        Ok(answer) => {
            println!("{id} {} is installed.", version(&answer));
            if method == "Install" {
                each(|app| {
                    if app.str("id") == Some(id) {
                        missing(app);
                    }
                })?;
            }
        }
        // That there is nothing newer is what one wants to hear.
        Err(Refused(error::NO_UPDATE, reason)) => println!("{reason}."),
        Err(refused) => return Err(refused),
    }
    Ok(())
}

/// Each app of the catalog, as `beize-appsd` tells it.
fn each(mut show: impl FnMut(&Object)) -> Result<(), Refused> {
    let answer = call(SOCKET, INTERFACE, "List", "", |_| ())?;
    let params = answer.object().object("parameters");
    for app in params.map(|p| p.objects("apps")).unwrap_or_default() {
        show(&app);
    }
    Ok(())
}

fn list() -> Result<(), Refused> {
    each(|app| {
        println!(
            "{:<20} {:<16} {}",
            app.str("id").unwrap_or("?"),
            app.str("version").unwrap_or("not installed"),
            app.str("summary").unwrap_or("")
        );
    })
}

/// What somebody who knows the app elsewhere would look for in vain.
fn missing(app: &Object) {
    let missing = app.strs("missing");
    if !missing.is_empty() {
        println!("Not in Beize yet:");
    }
    for what in missing {
        println!("  {what}");
    }
}

fn info(id: &str) -> Result<(), Refused> {
    let mut found = false;
    each(|app| {
        if app.str("id") != Some(id) {
            return;
        }
        found = true;
        let text = |name: &str| app.str(name).unwrap_or("none").to_owned();
        println!("{} by {}", text("name"), text("vendor"));
        println!("{}", text("summary"));
        println!("Installed: {}", text("version"));
        println!("The version before: {}", text("previous"));
        println!("It may use the internet, and:");
        for right in app.strs("rights") {
            println!("  {right}");
        }
        missing(app);
    })?;
    if found {
        Ok(())
    } else {
        Err(Refused(error::NO_APP, format!("Beize knows no app {id:?}")))
    }
}

/// Every installed app; one that fails does not stop the next. For the timer
/// a missing network is no failure: it comes again.
fn update_all() -> ExitCode {
    let mut installed = Vec::new();
    if let Err(Refused(_, reason)) = each(|app| {
        if let (Some(id), Some(_)) = (app.str("id"), app.str("version")) {
            installed.push(id.to_owned());
        }
    }) {
        eprintln!("beize-app: {reason}");
        return ExitCode::FAILURE;
    }
    let mut code = ExitCode::SUCCESS;
    for id in installed {
        if let Err(Refused(name, reason)) = change("Update", &id) {
            eprintln!("beize-app: {id}: {reason}");
            if name != error::UNREACHABLE {
                code = ExitCode::FAILURE;
            }
        }
    }
    code
}

/// `xdg-open ADDRESS`, with its exit codes: 1 for a wrong call, 3 for nothing
/// that opens it, 4 for having failed.
fn xdg_open(args: &[String]) -> Result<(), (u8, String)> {
    let [address] = args else {
        return Err((1, "usage: xdg-open <address>".into()));
    };
    let token = std::env::var("XDG_ACTIVATION_TOKEN").ok();
    let Some(links) = std::env::var_os(place::LINKS_VARIABLE) else {
        return open(address, token).map_err(|e| (3, e));
    };
    let launch = Launch {
        lock: false,
        dark: false,
        token: token.unwrap_or_default(),
        args: vec![address.clone()],
    };
    let stream = UnixStream::connect(links).map_err(|e| (4, e.to_string()))?;
    match say(&stream, &launch) {
        Some(true) => Ok(()),
        _ => Err((4, "no app opened it; the journal says why".into())),
    }
}

fn opener(scheme: &str) -> Option<String> {
    beize_systemd::desktop::opens(&format!("x-scheme-handler/{scheme}"))
}

/// Says on the screen that nothing here opens such links (ADR 0040 §4): the
/// app asked for it, and without a word a click in it seems to do nothing.
/// Which link is not said.
fn tell_no_app(id: &str, scheme: &str) {
    let text = format!("{} tried to open a “{scheme}” link.", name(id));
    tell("No app opens this link", &text);
}

fn name(id: &str) -> String {
    let entry = beize_systemd::desktop::find(id).and_then(|(_, entry)| entry.name);
    entry.unwrap_or_else(|| id.to_owned())
}

/// Has the shell show it, as the app's: it runs in the app's own unit.
fn tell(title: &str, text: &str) {
    let told = Bus::session().and_then(|bus| beize_systemd::notify::send(&bus, title, text));
    if let Err(e) = told {
        eprintln!("beize-app: a notification: {e}");
    }
}

/// Has the app that says it opens such addresses open `address`: the browser a
/// web page, 1Password what a page hands back to it (`onepassword://`).
fn open(address: &str, token: Option<String>) -> Result<(), String> {
    let scheme = place::scheme(address).ok_or("that is no address")?;
    let app = opener(scheme).ok_or_else(|| format!("no app here opens {scheme}: addresses"))?;
    beize_systemd::apps::open(&app, address, token)
}

/// Tells the app to lock, if it runs. Its sandbox answers once it did.
fn lock(id: &str, with: &[&str]) -> Result<(), Refused> {
    let persons = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| Refused::failed("XDG_RUNTIME_DIR is not set"))?;
    let runtime = place::runtime(Path::new(&persons), id);
    let Ok(stream) = UnixStream::connect(runtime.join(place::START)) else {
        return Ok(());
    };
    let launch = Launch {
        lock: true,
        args: with.iter().map(|w| (*w).to_owned()).collect(),
        ..Launch::default()
    };
    match say(&stream, &launch) {
        Some(true) => Ok(()),
        _ => Err(Refused::failed(format!("{id} did not lock and was ended"))),
    }
}

/// The links being opened: no app needs more at once, and one that asks
/// without end uses up nothing here.
static LINKS: AtomicUsize = AtomicUsize::new(0);
const MOST_LINKS: usize = 4;

/// What the app asks at [`place::LINKS`]: one address to open.
fn link(mut stream: UnixStream, id: &str) {
    const MOMENT: std::time::Duration = std::time::Duration::from_secs(2);
    let _ = stream.set_read_timeout(Some(MOMENT));
    let opened = match Launch::read(&mut stream) {
        Ok(Launch { token, args, .. }) => match args.as_slice() {
            [address] => {
                // Not every app gives one: 1Password does for a link on its pages, and not for
                // an address in an item. The compositor knows whether the app is in front.
                let token = if token.is_empty() {
                    token_for(&format!("{LINK_FROM}{id}"))
                } else {
                    token
                };
                // None would be the person's own start, in the terminal, which brings the
                // other app to the front.
                let token = if token.is_empty() {
                    NO_TOKEN.into()
                } else {
                    token
                };
                let opened = open(address, Some(token));
                if let Some(scheme) = place::scheme(address).filter(|s| opener(s).is_none()) {
                    tell_no_app(id, scheme);
                }
                opened
            }
            _ => Err("the app asked for no one address".into()),
        },
        Err(e) => Err(e.to_string()),
    };
    // Not which: that is nobody's business who reads the journal.
    match &opened {
        Ok(()) => eprintln!("beize-app: opened a link"),
        Err(e) => eprintln!("beize-app: opening a link: {e}"),
    }
    let _ = stream.write_all(&[u8::from(opened.is_ok())]);
}

fn failed(what: &str, e: impl std::fmt::Display) -> Refused {
    Refused::failed(format!("{what}: {e}"))
}

fn run(id: &str, what: &[&str]) -> Result<(), Refused> {
    if !valid_id(id) {
        return Err(Refused(error::NO_APP, format!("Beize knows no app {id:?}")));
    }
    let variable = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(|| Refused::failed(format!("{name} is not set")))
    };
    let home = variable("HOME")?;
    let persons = variable("XDG_RUNTIME_DIR")?;
    let runtime = place::runtime(&persons, id);
    let launch = Launch {
        lock: false,
        dark: dark(&home),
        token: std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_else(|_| token_for(id)),
        args: what.iter().map(|w| (*w).to_owned()).collect(),
    };
    // Too much for it is known before anybody is asked.
    launch
        .write(&mut std::io::sink())
        .map_err(|e| failed(id, e))?;
    // Two starts at once make one sandbox: the second finds the first's.
    let lock = place::lock(&persons, id);
    private(lock.parent().unwrap_or(&persons))?;
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock)
        .map_err(|e| failed("the lock", e))?;
    lock.lock().map_err(|e| failed("the lock", e))?;
    let start = runtime.join(place::START);
    // One that is ending does not answer; then nobody hears there any more.
    while let Ok(stream) = UnixStream::connect(&start) {
        match say(&stream, &launch) {
            Some(true) => return Ok(()),
            Some(false) => {
                return Err(Refused::failed(format!(
                    "{id} runs, but could not open this; the journal says why"
                )));
            }
            None => {}
        }
    }
    // Anew for each sandbox: this program is outside of it and would follow
    // a link the app left in here.
    match fs::remove_dir_all(&runtime) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            return Err(failed(&runtime.display().to_string(), e));
        }
        _ => private(&runtime)?,
    }

    private(&place::data(&home, id))?;
    // Where the sandbox puts the person's own over the app's (`appsd`).
    for dir in [
        home.join("Downloads"),
        place::data(&home, id).join("Downloads"),
    ] {
        fs::create_dir_all(&dir).map_err(|e| failed(&dir.display().to_string(), e))?;
    }
    // Where it meets the app it is a pair with, whichever starts first.
    if let [_, ..] = pair::partners(id) {
        private(&place::open(&persons, pair::PASSWORDS))?;
        private(&runtime.join(place::OPEN))?;
        if id != pair::PASSWORDS {
            symlink(
                Path::new(place::OPEN).join(pair::SOCKET),
                runtime.join(pair::SOCKET),
            )
            .map_err(|e| failed(pair::SOCKET, e))?;
        }
    }
    private(&runtime.join("pulse"))?;
    private(&runtime.join(place::DOCUMENTS))?;
    for socket in ["pulse/native", place::SESSION_BUS] {
        let socket = runtime.join(socket);
        File::create(&socket).map_err(|e| failed(&socket.display().to_string(), e))?;
    }
    let listener =
        UnixListener::bind(runtime.join(place::WAYLAND)).map_err(|e| failed(place::WAYLAND, e))?;

    let links =
        UnixListener::bind(runtime.join(place::LINKS)).map_err(|e| failed(place::LINKS, e))?;

    // What the person chose for the app holds until it ends: here none is left
    // from before. Without the portal there is nothing to see either.
    match Bus::session().and_then(|bus| documents::show(&bus).map(|()| bus)) {
        Ok(bus) => documents::take_back(&bus, id)
            .map_err(|e| failed("taking back the files chosen before", e))?,
        Err(e) => eprintln!("beize-app: {id} starts without the portal: {e}"),
    }

    ask("Start", id)?;
    let stream = UnixStream::connect(&start).map_err(|e| failed("the app's sandbox", e))?;
    let process = beize_varlink::peer_pidfd(&stream).map_err(|e| failed("the sandbox", e))?;
    context(id, &listener, &process)?;
    drop(listener);
    if say(&stream, &launch) != Some(true) {
        return Err(Refused::failed("the app's sandbox ended at once"));
    }
    drop(lock);
    stay(&stream, &links, id)
}

/// Whether the desktop is dark, as the person chose it.
fn dark(home: &Path) -> bool {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    fs::read_to_string(config.join("beize/appearance")).is_ok_and(|a| a.trim() == "dark")
}

/// A directory only the person reaches.
fn private(dir: &Path) -> Result<(), Refused> {
    let e = |e| failed(&dir.display().to_string(), e);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(e)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(e)
}

/// Says what to start; whether it started, or `None` if nobody answered.
fn say(mut stream: &UnixStream, launch: &Launch) -> Option<bool> {
    let mut started = [0];
    launch.write(&mut stream).ok()?;
    matches!(stream.read(&mut started), Ok(1)).then_some(started == [1])
}

/// Whether the kernel took from the app's sandbox for want of memory (ADR
/// 0038): what its control group says, for the unit is gone with the app.
struct Memory {
    events: File,
    killed: u64,
    last: Option<Instant>,
}

impl Memory {
    /// Of the sandbox at the other end of `stream`.
    fn of(stream: &UnixStream) -> std::io::Result<Memory> {
        let pid = rustix::net::sockopt::socket_peercred(stream)?.pid;
        let groups = fs::read_to_string(format!("/proc/{}/cgroup", pid.as_raw_nonzero()))?;
        let group = groups
            .lines()
            .find_map(|l| l.strip_prefix("0::/"))
            .ok_or(ErrorKind::NotFound)?;
        let path = Path::new("/sys/fs/cgroup").join(group);
        let mut memory = Memory {
            events: File::open(path.join("memory.events"))?,
            killed: 0,
            last: None,
        };
        memory.killed = memory.count()?;
        Ok(memory)
    }

    fn count(&mut self) -> std::io::Result<u64> {
        let mut events = String::new();
        self.events.rewind()?;
        self.events.read_to_string(&mut events)?;
        let killed = events.lines().find_map(|l| l.strip_prefix("oom_kill "));
        Ok(killed.and_then(|n| n.parse().ok()).unwrap_or(0))
    }

    /// Looks again; false if the control group is gone.
    fn look(&mut self) -> bool {
        let Ok(killed) = self.count() else {
            return false;
        };
        if killed > self.killed {
            self.killed = killed;
            self.last = Some(Instant::now());
        }
        true
    }

    /// The app has ended: was it that? Of a browser the kernel may take one
    /// page only, long before.
    fn ended_it(&mut self) -> bool {
        const JUST: Duration = Duration::from_secs(5);
        self.look();
        self.last.is_some_and(|last| last.elapsed() < JUST)
    }
}

/// Until the app has ended, opening the links it asks for. The sandbox ends
/// the app when this end closes; asked to end, this one closes it and waits.
fn stay(stream: &UnixStream, links: &UnixListener, id: &str) -> Result<(), Refused> {
    // SAFETY: a signal set filled in before it is used, both calls read it
    // only; this process has one thread so far, later ones take it over.
    let signals = unsafe {
        let mut set = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&mut set, signal);
        }
        libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        libc::signalfd(-1, &set, libc::SFD_CLOEXEC)
    };
    if signals < 0 {
        return Err(failed("signalfd", std::io::Error::last_os_error()));
    }
    let mut memory = Memory::of(stream)
        .inspect_err(|e| eprintln!("beize-app: the memory of {id}: {e}"))
        .ok();
    let events = memory.as_ref().map_or(-1, |m| m.events.as_raw_fd());
    let mut fds = [stream.as_raw_fd(), signals, links.as_raw_fd(), events].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    // It is always readable; this says that it changed.
    fds[3].events = libc::POLLPRI;
    let mut asked = false;
    loop {
        // SAFETY: four entries, alive during the call.
        if unsafe { libc::poll(fds.as_mut_ptr(), 4, -1) } < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(failed("poll", e));
        }
        if fds[0].revents != 0 {
            if !asked && memory.as_mut().is_some_and(Memory::ended_it) {
                tell(
                    &format!("{} was closed", name(id)),
                    "It needed more memory than this computer has.",
                );
            }
            return Ok(());
        }
        if fds[3].revents != 0 && !memory.as_mut().is_some_and(Memory::look) {
            fds[3].fd = -1;
        }
        // Beside this: an app that is slow to say which keeps nobody waiting.
        if fds[2].revents != 0
            && let Ok((stream, _)) = links.accept()
        {
            if LINKS.fetch_add(1, Relaxed) < MOST_LINKS {
                let id = id.to_owned();
                std::thread::spawn(move || {
                    link(stream, &id);
                    LINKS.fetch_sub(1, Relaxed);
                });
            } else {
                LINKS.fetch_sub(1, Relaxed);
            }
        }
        if fds[1].revents == 0 {
            continue;
        }
        // Asked once is enough; from then on only the app's end counts.
        let _ = stream.shutdown(std::net::Shutdown::Write);
        asked = true;
        fds[1].fd = -1;
    }
}

/// In place of a token, when there is none to be had.
const NO_TOKEN: &str = "none";

/// The token with which the app `id`, started without one, comes to the front if it
/// runs already: outside of every sandbox the compositor takes this program's word
/// that the person wants it. Or, after [`LINK_FROM`], the one for a link of that app:
/// whether it counts the compositor decides (its `activation`). Without a token the app opens all the same.
fn token_for(id: &str) -> String {
    let asked = || -> Result<String, Refused> {
        let (globals, mut queue) = compositor()?;
        let handle = queue.handle();
        let activation: XdgActivationV1 = globals
            .bind(&handle, 1..=1, ())
            .map_err(|e| failed(COMPOSITOR, e))?;
        let token = activation.get_activation_token(&handle, ());
        token.set_app_id(id.into());
        token.commit();
        let mut heard = Heard::default();
        queue
            .roundtrip(&mut heard)
            .map_err(|e| failed(COMPOSITOR, e))?;
        Ok(heard.token)
    };
    asked().unwrap_or_else(|Refused(_, e)| {
        eprintln!("beize-app: a token for {id}: {e}");
        String::new()
    })
}

const COMPOSITOR: &str = "the compositor";

fn compositor() -> Result<(GlobalList, EventQueue<Heard>), Refused> {
    let connection = Connection::connect_to_env().map_err(|e| failed(COMPOSITOR, e))?;
    registry_queue_init(&connection).map_err(|e| failed(COMPOSITOR, e))
}

/// The app's connection to the compositor: whoever comes through `listener`
/// is the app `id`, until `process` ends.
fn context(id: &str, listener: &UnixListener, process: &OwnedFd) -> Result<(), Refused> {
    let (globals, mut queue) = compositor()?;
    let handle = queue.handle();
    let manager: WpSecurityContextManagerV1 = globals
        .bind(&handle, 1..=1, ())
        .map_err(|e| failed(COMPOSITOR, e))?;
    let context = manager.create_listener(listener.as_fd(), process.as_fd(), &handle, ());
    context.set_sandbox_engine(ENGINE.into());
    context.set_app_id(id.into());
    context.commit();
    context.destroy();
    queue
        .roundtrip(&mut Heard::default())
        .map_err(|e| failed(COMPOSITOR, e))?;
    Ok(())
}

/// What the compositor said.
#[derive(Default)]
struct Heard {
    token: String,
}

impl Dispatch<XdgActivationTokenV1, ()> for Heard {
    fn event(
        heard: &mut Self,
        _: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            heard.token = token;
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Heard {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Heard: WpSecurityContextManagerV1);
delegate_noop!(Heard: WpSecurityContextV1);
delegate_noop!(Heard: XdgActivationV1);

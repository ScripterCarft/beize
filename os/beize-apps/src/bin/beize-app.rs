//! `beize-app` – apps from their vendors, on the console and for the dock
//! (ADR 0039).
//!
//! `beize-app run` is what an app's desktop file starts, as the person, in
//! their service manager: it asks `beize-appsd` for the app's sandbox, gives
//! the sandbox a connection to the compositor that is marked as the app's
//! (`wp_security_context_v1`), and stays until the app has ended. Logging out
//! ends it, and it the app, while the desktop is still there. If the app runs
//! already it only passes on what to open.

use std::fs::{self, File};
use std::io::{ErrorKind, IsTerminal, Read, Write};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use beize_apps::place::{self, Launch};
use beize_apps::{INTERFACE, Refused, SOCKET, error, valid_id};
use beize_varlink::client::call;
use beize_varlink::json::{self, Json, Object};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::security_context::v1::client::{
    wp_security_context_manager_v1::WpSecurityContextManagerV1,
    wp_security_context_v1::WpSecurityContextV1,
};

const USAGE: &str = "\
usage: beize-app                      the apps, and which are installed
       beize-app info <app>           what it is and what it may
       beize-app install <app>
       beize-app update [<app>]       one, or all that are installed
       beize-app rollback <app>       the version before, until a newer one than this appears
       beize-app remove <app>         your data in it stays
       beize-app run <app> [files or addresses]";

/// Whose sandboxes these are, for the compositor.
const ENGINE: &str = "io.beize.Apps";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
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
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(Refused(_, reason)) => {
            eprintln!("beize-app: {reason}");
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
        Ok(answer) => println!("{id} {} is installed.", version(&answer)),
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
        dark: dark(&home),
        token: std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default(),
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
    private(&runtime.join("pulse"))?;
    let sound = runtime.join("pulse/native");
    File::create(&sound).map_err(|e| failed(&sound.display().to_string(), e))?;
    let listener =
        UnixListener::bind(runtime.join(place::WAYLAND)).map_err(|e| failed(place::WAYLAND, e))?;

    ask("Start", id)?;
    let stream = UnixStream::connect(&start).map_err(|e| failed("the app's sandbox", e))?;
    let process = beize_varlink::peer_pidfd(&stream).map_err(|e| failed("the sandbox", e))?;
    context(id, &listener, &process)?;
    drop(listener);
    if say(&stream, &launch) != Some(true) {
        return Err(Refused::failed("the app's sandbox ended at once"));
    }
    drop(lock);
    stay(&stream)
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

/// Until the app has ended. The sandbox ends the app when this end closes;
/// asked to end, this one closes it and waits.
fn stay(stream: &UnixStream) -> Result<(), Refused> {
    // SAFETY: a signal set filled in before it is used, both calls read it
    // only; this process has one thread.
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
    let mut fds = [stream.as_raw_fd(), signals].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    loop {
        // SAFETY: two entries, alive during the call.
        if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(failed("poll", e));
        }
        if fds[0].revents != 0 {
            return Ok(());
        }
        // Asked once is enough; from then on only the app's end counts.
        let _ = stream.shutdown(std::net::Shutdown::Write);
        fds[1].fd = -1;
    }
}

/// The app's connection to the compositor: whoever comes through `listener`
/// is the app `id`, until `process` ends.
fn context(id: &str, listener: &UnixListener, process: &OwnedFd) -> Result<(), Refused> {
    let what = "the compositor";
    let connection = Connection::connect_to_env().map_err(|e| failed(what, e))?;
    let (globals, mut queue) =
        registry_queue_init::<Nothing>(&connection).map_err(|e| failed(what, e))?;
    let handle = queue.handle();
    let manager: WpSecurityContextManagerV1 = globals
        .bind(&handle, 1..=1, ())
        .map_err(|e| failed(what, e))?;
    let context = manager.create_listener(listener.as_fd(), process.as_fd(), &handle, ());
    context.set_sandbox_engine(ENGINE.into());
    context.set_app_id(id.into());
    context.commit();
    context.destroy();
    queue.roundtrip(&mut Nothing).map_err(|e| failed(what, e))?;
    Ok(())
}

struct Nothing;

impl Dispatch<WlRegistry, GlobalListContents> for Nothing {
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

delegate_noop!(Nothing: WpSecurityContextManagerV1);
delegate_noop!(Nothing: WpSecurityContextV1);

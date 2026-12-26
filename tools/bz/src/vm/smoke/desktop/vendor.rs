//! An app straight from its vendor (ADR 0039): a vendor of the test's own,
//! two versions of one small app (`vendor/make.sh`), served as an APT
//! repository. It is installed, starts in its sandbox, is updated, goes back
//! and is removed; what is not the vendor's, or older, is refused.

use super::*;
use crate::util;
use crate::vm::serve::Server;

/// What the vendor has, version by version.
const KEY: &[u8] = include_bytes!("vendor/test-app.gpg");
const ICON: &[u8] = include_bytes!("../../../../../../os/beize-draw/gtk/gtk-3.0/idle@2.png");

struct Files {
    release: &'static [u8],
    packages: &'static [u8],
    deb: (&'static str, &'static [u8]),
}

const OLD: Files = Files {
    release: include_bytes!("vendor/1.0/InRelease"),
    packages: include_bytes!("vendor/1.0/Packages"),
    deb: (
        "test-app_1.0.deb",
        include_bytes!("vendor/1.0/test-app_1.0.deb"),
    ),
};
const NEW: Files = Files {
    release: include_bytes!("vendor/1.1/InRelease"),
    packages: include_bytes!("vendor/1.1/Packages"),
    deb: (
        "test-app_1.1.deb",
        include_bytes!("vendor/1.1/test-app_1.1.deb"),
    ),
};
/// The new version's list, signed by somebody else.
const STRANGERS: &[u8] = include_bytes!("vendor/1.1/InRelease-stranger");

impl Files {
    /// The vendor has these from now on.
    fn publish(&self, place: &Path) -> Result<()> {
        let list = place.join("dists/stable/main/binary-amd64");
        fs::create_dir_all(&list)?;
        fs::write(place.join("dists/stable/InRelease"), self.release)?;
        fs::write(list.join("Packages"), self.packages)?;
        fs::write(place.join(self.deb.0), self.deb.1)?;
        Ok(())
    }
}

/// The catalog of the test, in place of the image's, for the three services
/// that read it. (`$` stays for the guest.)
fn catalog(url: &str) -> String {
    let recipe = format!(
        "name = \"Test App\"\nvendor = \"Test Vendor\"\nsummary = \"Checks its sandbox\"\n\
         files = \"opt/test/app\"\nrun = \"run\"\nargs = [\"--always\"]\nicon = \"icon_{{}}.png\"\n\
         [apt]\nurl = \"{url}\"\nsuite = \"stable\"\ncomponent = \"main\"\n\
         package = \"test-app\"\nkey = \"test-app.gpg\"\n\
         [rights]\ndownloads = \"The test looks\"\n[add]\n\"added\" = \"added.png\"\n"
    );
    let put = |name: &str, bytes: &[u8]| {
        format!(
            "echo {} | base64 -d > /run/vendor/{name}; ",
            util::base64(bytes)
        )
    };
    format!(
        "run0 sh -c 'mkdir -p /run/vendor; {}{}{} \
         for s in beize-apps beize-app-fetch beize-app-unpack; do \
             mkdir -p /run/systemd/system/$s@.service.d; \
             printf \"[Service]\\nEnvironment=BEIZE_APPS_CATALOG=/run/vendor\\n\" \
                 > /run/systemd/system/$s@.service.d/test.conf; \
         done; systemctl daemon-reload'",
        put("test-app.toml", recipe.as_bytes()),
        put("test-app.gpg", KEY),
        put("added.png", ICON),
    )
}

/// `beize-app` as a program of the person's session, which is at the
/// computer; the serial console is no seat.
fn beize_app(shell: &Shell, what: &str) -> Result<(i32, Vec<String>)> {
    shell.attempt(&format!(
        "systemd-run --user --quiet --wait --pipe beize-app {what}"
    ))
}

fn works(shell: &Shell, what: &str, says: &str) -> Result<()> {
    let (status, lines) = beize_app(shell, what)?;
    ensure!(
        status == 0 && lines.iter().any(|l| l.contains(says)),
        "beize-app {what} (exit status {status}) does not say {says:?}: {lines:?}"
    );
    Ok(())
}

fn refused(shell: &Shell, what: &str, says: &str) -> Result<()> {
    let (status, lines) = beize_app(shell, what)?;
    ensure!(
        status != 0 && lines.iter().any(|l| l.contains(says)),
        "beize-app {what} was not refused with {says:?} (exit status {status}): {lines:?}"
    );
    Ok(())
}

/// Starts the app as the dock does: in a unit of the person's manager, which
/// lives as long as the app.
fn open(shell: &Shell, unit: &str, what: &str) -> Result<()> {
    let (status, lines) = shell.attempt(&format!(
        "systemd-run --user --quiet --collect -p SyslogIdentifier={unit} --unit={unit} beize-app run test-app {what}"
    ))?;
    ensure!(status == 0, "{unit} did not start: {lines:?}");
    Ok(())
}

/// What the app wrote down of what it sees, start by start.
fn seen(shell: &Shell, what: &str) -> Result<Vec<String>> {
    let lines = shell.capture(&format!(
        "sed -n -E 's/^SEEN {what}( |$)/SEEN:/p' ~/.local/share/beize-apps/test-app/seen"
    ))?;
    Ok(lines
        .iter()
        .filter_map(|l| l.strip_prefix("SEEN:"))
        .map(|l| l.trim().to_owned())
        .collect())
}

const SANDBOX: &str = "'app-test\\x2dapp@1000.service'";

/// Until the app's sandbox is gone.
fn ended(shell: &Shell) -> Result<()> {
    let deadline = Instant::now() + SCREEN_TIMEOUT;
    loop {
        let (status, lines) = shell.attempt(&format!("systemctl is-active {SANDBOX}"))?;
        if status != 0 && lines.iter().any(|l| l == "inactive") {
            return Ok(());
        }
        if Instant::now() >= deadline {
            let left = shell.attempt(&format!("systemctl status --no-pager --full {SANDBOX}"))?;
            bail!("the app's sandbox did not end: {left:?}");
        }
        pause::look_again(Duration::from_millis(100));
    }
}

pub(in crate::vm::smoke) fn app_from_vendor(paths: &Paths, installed: &Installed) -> Result<()> {
    let mut phases = Phases(Instant::now());
    let machine = desktop_machine(paths, installed, "smoke-app-from-vendor")?;
    let place = paths.variant_work.join("smoke-vendor");
    crate::tree::remove(&place)?;
    OLD.publish(&place)?;
    let server = Server::start(&place)?;
    let shell = desktop_boot(&machine)?;
    let mut journal = JournalOnFailure {
        shell: &shell,
        passed: false,
    };
    let qmp = machine.qmp();
    sign_in(&shell, &machine, &qmp)?;
    shell.capture(&catalog(server.url().trim_end_matches('/')))?;
    phases.done("boot and sign-in");

    // Who is not at the computer may look, no more.
    let (status, lines) = shell.attempt("beize-app list; beize-app install test-app")?;
    ensure!(
        status != 0
            && lines.iter().any(|l| l.contains("not installed"))
            && lines.iter().any(|l| l.contains("not allowed")),
        "installing from no seat was not refused (exit status {status}): {lines:?}"
    );
    refused(&shell, "run test-app", "not installed")?;
    refused(&shell, "install ../../etc/passwd", "knows no app")?;
    works(&shell, "install test-app", "test-app 1.0 is installed")?;
    wait_for_dock(&shell, |apps| apps == ["beize-terminal", "test-app"])?;
    let lines = shell.capture(
        "for f in /var/lib/vendor-script-ran /usr/bin/vendor-elsewhere \
             /var/lib/beize/apps/test-app/1.0/usr; do \
             if [ -e $f ]; then echo $f; fi; done; \
         cd /var/lib/beize/apps/test-app/1.0; stat -c 'FILE %n %a %u:%g' * | sort; cd; \
         cat /var/lib/beize/app-share/applications/test-app.desktop; \
         ls /var/lib/beize/app-share/icons/hicolor/32x32/apps; \
         run0 ls /var/cache/private/beize-app-fetch /var/cache/private/beize-app-unpack",
    )?;
    let files: Vec<&str> = lines
        .iter()
        .filter_map(|l| l.strip_prefix("FILE "))
        .collect();
    ensure!(
        files == ["added 644 0:0", "icon_32.png 644 0:0", "run 755 0:0"]
            && lines
                .iter()
                .any(|l| l == "Exec=/usr/bin/beize-app run test-app %U")
            && lines.iter().any(|l| l == "test-app.png")
            && !lines
                .iter()
                .any(|l| l.contains("vendor-") || l.ends_with("/usr") || l.contains(".deb")),
        "not only the app's directory arrived, as root's, without setuid: {lines:?}"
    );
    say!("  ok: the person at the computer installs an app; it comes without scripts and rights");
    phases.done("install");

    // Two starts: one sandbox.
    shell.capture("echo private > ~/private; mkdir -p ~/Downloads; echo x > ~/Downloads/mine")?;
    open(&shell, "first", "one 'two three'")?;
    placed(&shell, "test-app", 1)?;
    wait_for_dock(&shell, |apps| apps.iter().any(|a| a == "test-app running"))?;
    open(&shell, "second", "https://example.org/")?;
    placed(&shell, "test-app", 2)?;
    let sandboxes = seen(&shell, "sandbox")?;
    let own = shell.capture("readlink /proc/self/ns/pid")?;
    ensure!(
        sandboxes.len() == 2 && sandboxes[0] == sandboxes[1] && !own.contains(&sandboxes[0]),
        "two starts should share one sandbox of its own: {sandboxes:?}, outside {own:?}"
    );
    ensure!(
        seen(&shell, "arguments")? == ["--always one two three", "--always https://example.org/"],
        "the arguments did not arrive: {:?}",
        seen(&shell, "arguments")?
    );
    for (what, wanted) in [
        ("version", "1.0"),
        ("theme", "Beize"),
        ("home", "Downloads seen"),
        ("homes", "smoke"),
        ("state", ""),
        ("disks", "0"),
        ("namespace", "refused"),
        // No capability, never any new right, a system call filter.
        ("rights", "0000000000000000 1 2"),
    ] {
        let found = seen(&shell, what)?;
        ensure!(
            found.first().map(String::as_str) == Some(wanted),
            "the app sees {what} {found:?}, not {wanted:?}"
        );
    }
    let (runtime, run) = (seen(&shell, "runtime")?, seen(&shell, "run")?);
    ensure!(
        runtime[0] == "beize-lock beize-start pulse wayland-0" && run[0] == "host user",
        "the app reaches the session's own sockets: {runtime:?}, {run:?}"
    );
    ensure!(
        seen(&shell, "own files changed")?.is_empty(),
        "the app could change its own files"
    );
    let lines = shell.capture(&format!("systemctl show -P Slice -P BindsTo {SANDBOX}"))?;
    ensure!(
        lines.iter().any(|l| l == "user-1000-apps.slice")
            && lines.iter().any(|l| l.contains("session-")),
        "the app's unit does not belong to the person's session: {lines:?}"
    );
    say!("  ok: two starts share one sandbox, which shows the app its own and Downloads only");
    phases.done("sandbox");

    // What is not the vendor's.
    NEW.publish(&place)?;
    fs::write(place.join("dists/stable/InRelease"), STRANGERS)?;
    refused(&shell, "update test-app", "not signed by Test Vendor")?;
    NEW.publish(&place)?;
    let mut other = NEW.deb.1.to_vec();
    let middle = other.len() / 2;
    other[middle] ^= 1;
    fs::write(place.join(NEW.deb.0), &other)?;
    refused(&shell, "update test-app", "not what the vendor's list says")?;
    NEW.publish(&place)?;
    // What was altered is not kept.
    works(&shell, "update test-app", "test-app 1.1 is installed")?;
    refused(&shell, "remove test-app", "quit it first")?;
    say!("  ok: another's signature and an altered package are refused, the real one is taken");

    // Still the old version, until it is opened again.
    open(&shell, "third", "")?;
    placed(&shell, "test-app", 3)?;
    ensure!(
        seen(&shell, "version")?.last().map(String::as_str) == Some("1.0"),
        "an app that runs changed its version"
    );
    // Ends as the desktop does with the session.
    shell.capture("systemctl --user stop first.service")?;
    ended(&shell)?;
    wait_for_dock(&shell, |apps| apps == ["beize-terminal", "test-app"])?;
    open(&shell, "fourth", "")?;
    placed(&shell, "test-app", 4)?;
    ensure!(
        seen(&shell, "version")?.last().map(String::as_str) == Some("1.1"),
        "opened again it should be the new version"
    );
    shell.capture("systemctl --user stop fourth.service")?;
    ended(&shell)?;

    works(
        &shell,
        "rollback test-app",
        "test-app 1.0 starts from now on",
    )?;
    works(&shell, "update test-app", "was left on purpose")?;
    works(&shell, "install test-app", "test-app 1.1 is installed")?;
    // An old list, played back.
    OLD.publish(&place)?;
    works(&shell, "update test-app", "1.1 is the newest")?;
    works(&shell, "info test-app", "Installed: 1.1")?;
    // The daily look, as the system does it.
    let lines = shell.capture(
        "run0 systemctl start beize-app-update.service; \
         systemctl show -P Result beize-app-update.service; \
         systemctl is-active beize-app-update.timer",
    )?;
    ensure!(
        lines.iter().any(|l| l == "success") && lines.iter().any(|l| l == "active"),
        "the daily look for updates failed: {lines:?}"
    );
    say!("  ok: back to the version before and forward again, never by itself to an older one");
    phases.done("update and rollback");

    works(&shell, "remove test-app", "test-app is removed")?;
    wait_for_dock(&shell, |apps| apps == ["beize-terminal"])?;
    let lines = shell.capture(
        "ls /var/lib/beize/apps; find /var/lib/beize/app-share -type f; \
         cat ~/private; ls -1 ~/.local/share/beize-apps/test-app",
    )?;
    ensure!(
        lines == ["private", "Downloads", "seen"],
        "removed, only the person's data should stay: {lines:?}"
    );
    say!("  ok: removed, the app is gone from the disk and the dock, its data stays");
    no_warnings(&shell)?;
    phases.done("remove");
    journal.passed = true;
    drop(journal);
    shell.stop()?;
    remove_screens(&machine.screens)?;
    machine.remove()
}

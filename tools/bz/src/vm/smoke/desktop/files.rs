//! An app asks for files (ADR 0039 §4): a program in the sandbox of the
//! test's app asks the portal, the person answers in Beize's dialog with the
//! keyboard, and the app has what was chosen – that, nothing beside it, and
//! only until it closes, but for a folder it was given for good. The dialog's
//! pictures go to `build/gallery/files`, light and dark, for the design.

use super::gallery::set_dark;
use super::vendor::{OLD, SANDBOX, catalog, ended, open, works};
use super::*;
use crate::util;
use crate::vm::serve::Server;

const LOG: &str = "/run/beize-asker.log";
/// A moment for the picture: the dialog has grown to its size, its pictures
/// are read.
const SETTLE: Duration = Duration::from_millis(900);

/// Longer than the dialog takes no key after the last (its `ahead::PAUSE`).
const AHEAD: Duration = Duration::from_millis(700);

/// Has the app ask with the test's program, in its sandbox and by its own way
/// to the bus; it goes on in the background until it has its answer.
fn asks(shell: &Shell, what: &str, title: &str) -> Result<()> {
    until_session_says(shell, &format!("the dialog: {title}"), || {
        shell.capture(&format!(
            "p=$(systemctl show -P MainPID {SANDBOX}); \
             run0 sh -c 'rm -f {LOG}; systemd-run --quiet --collect --unit=beize-asker -p SyslogIdentifier=beize-asker \
                 -p StandardOutput=file:{LOG} -p StandardError=file:{LOG} \
                 chroot --userspec=1000:1000 /proc/'$p'/root \
                 env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus \
                 /home/smoke/asker {what}'"
        ))
    })
    .or_else(|e| {
        let heard = shell.capture(&format!("cat {LOG}"))?;
        bail!("{e}; the app heard: {heard:?}")
    })?;
    Ok(())
}

/// The dialog's `count`th window is there, and takes keys: not those typed
/// before a pause, which are for something else (`ahead`).
fn shows(shell: &Shell, count: usize) -> Result<()> {
    placed(shell, "beize-files", count)?;
    pause::on_purpose(AHEAD, "the dialog takes no key yet");
    Ok(())
}

/// What the app got, once it has its answer and tried it.
fn got(shell: &Shell) -> Result<Vec<String>> {
    let (status, lines) = shell.attempt(&format!(
        "timeout {} sh -c 'until grep -qE \"^(DONE|ASKER)\" {LOG}; do sleep 0.1; done'; cat {LOG}",
        SCREEN_TIMEOUT.as_secs()
    ))?;
    ensure!(
        status == 0 && lines.iter().any(|l| l == "DONE"),
        "the app has no answer: {lines:?}"
    );
    Ok(lines)
}

fn has(lines: &[String], what: &str) -> bool {
    lines.iter().any(|l| l == what)
}

/// A picture of its own per name, wide enough to be made smaller.
fn picture(shade: u8) -> Result<Vec<u8>> {
    let (width, height) = (480, 320);
    let pixels = (0..width * height)
        .flat_map(|i| {
            let (x, y) = (i % width, i / width);
            [shade, (y * 255 / height) as u8, (x * 255 / width) as u8]
        })
        .collect();
    let image = Image {
        width,
        height,
        pixels,
    };
    let file = std::env::temp_dir().join(format!("beize-files-{}-{shade}.png", std::process::id()));
    image.write_png(&file)?;
    let png = fs::read(&file)?;
    fs::remove_file(&file)?;
    Ok(png)
}

/// The person's files, as on the pictures the owner approved.
fn home(shell: &Shell) -> Result<()> {
    shell.capture(
        "cd ~/Documents && mkdir -p Contracts Projects/plans 'Taxes 2026' && \
         echo 'only this' > 'Application Berlin.pdf' && echo secret > 'Beize ideas.md' && \
         echo x > 'Invoice 2026-118.pdf' && head -c 41000 /dev/zero > Budget.xlsx && \
         echo x > 'Packing list.txt' && head -c 18200000 /dev/zero > 'Old website.zip' && \
         ln -s ~/.config Holiday && touch -d '3 days ago' Contracts Budget.xlsx && \
         touch -d yesterday 'Beize ideas.md'; cd",
    )?;
    for (name, shade) in [
        ("Morning", 40),
        ("Night blue", 90),
        ("Lake", 150),
        ("Dusk", 220),
    ] {
        shell.capture(&format!(
            "echo {} | base64 -d > ~/Pictures/'{name}.png'",
            util::base64(&picture(shade)?)
        ))?;
    }
    Ok(())
}

pub(in crate::vm::smoke) fn files(paths: &Paths, installed: &Installed) -> Result<()> {
    let mut phases = Phases(Instant::now());
    let machine = desktop_machine(paths, installed, "smoke-files")?;
    let place = paths.variant_work.join("smoke-files-vendor");
    crate::tree::remove(&place)?;
    OLD.publish(&place)?;
    let server = Server::start(&place)?;
    let pictures = paths.root.join("build/gallery/files");
    crate::tree::remove(&pictures)?;
    fs::create_dir_all(&pictures)?;
    let shell = desktop_boot(&machine)?;
    let mut journal = JournalOnFailure {
        shell: &shell,
        passed: false,
    };
    let qmp = machine.qmp();
    let screen = screen_size(&machine)?;
    sign_in(&shell, &machine, &qmp)?;
    home(&shell)?;
    shell.capture(&catalog(server.url().trim_end_matches('/')))?;
    works(&shell, "install test-app", "test-app 1.0 is installed")?;
    open(&shell, "first", "")?;
    placed(&shell, "test-app", 1)?;
    shell.capture(
        "cp /run/t/beize-file-asker ~/.local/share/beize-apps/test-app/asker; \
         chmod 755 ~/.local/share/beize-apps/test-app/asker",
    )?;
    park(&qmp, screen)?;
    phases.done("boot, sign-in and the app");
    let shot = |name: &str| -> Result<()> {
        pause::on_purpose(SETTLE, "a picture of the dialog");
        self::screen(&machine, "files")?.write_png(&pictures.join(format!("{name}.png")))
    };

    // One file: the app has it and sees nothing beside it.
    asks(
        &shell,
        "open /home/smoke/Documents",
        "Choose a file for Test App",
    )?;
    shows(&shell, 1)?;
    keys(&qmp, &["a"])?;
    shot("open-light")?;
    keys(&qmp, &["ret"])?;
    let lines = got(&shell)?;
    ensure!(
        has(&lines, "ANSWER 0 1")
            && has(&lines, "READ only this")
            && has(&lines, "BESIDE Application Berlin.pdf")
            && lines
                .iter()
                .any(|l| l.starts_with("CHOSEN /run/user/1000/doc/")),
        "the app does not have the file that was chosen, alone: {lines:?}"
    );
    say!("  ok: the app has the one file the person chose and sees nothing beside it");

    // Its own windows get no glass: none looks like a dialog of Beize's.
    let lines = shell.capture(&format!(
        "cp /run/t/beize-testclient ~/.local/share/beize-apps/test-app/client; \
         chmod 755 ~/.local/share/beize-apps/test-app/client; \
         p=$(systemctl show -P MainPID {SANDBOX}); \
         run0 chroot --userspec=1000:1000 /proc/$p/root env \
             XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY=/run/user/1000/wayland-0 \
             /home/smoke/client --protocol-errors"
    ))?;
    for case in ["glass for a toplevel", "glass before its toplevel"] {
        ensure!(
            has(&lines, &format!("protocol {case}: error 1")),
            "an app in a sandbox got {case}: {lines:?}"
        );
    }
    say!("  ok: an app in a sandbox gets no glass below its windows, whenever it orders it");

    // Nothing chosen; the app's own title nowhere.
    asks(
        &shell,
        "open /home/smoke/.config",
        "Choose a file for Test App",
    )?;
    shows(&shell, 2)?;
    keys(&qmp, &["esc"])?;
    let lines = got(&shell)?;
    ensure!(
        has(&lines, "ANSWER 1 0"),
        "a dialog that was cancelled gave something: {lines:?}"
    );

    // Pictures show as such; two of them.
    asks(&shell, "pictures", "Choose pictures for Test App")?;
    shows(&shell, 3)?;
    keys(&qmp, &["right", "shift+right"])?;
    shot("pictures-light")?;
    keys(&qmp, &["ret"])?;
    let lines = got(&shell)?;
    ensure!(
        has(&lines, "ANSWER 0 2"),
        "not two pictures were chosen: {lines:?}"
    );
    say!("  ok: cancelled, it has nothing; two pictures chosen, it has two");
    phases.done("open");

    // A new file, and again over the first.
    asks(&shell, "save \"Boarding pass.pdf\"", "Save from Test App")?;
    shows(&shell, 4)?;
    shot("save-light")?;
    keys(&qmp, &["ret"])?;
    let lines = got(&shell)?;
    ensure!(
        has(&lines, "WROTE ok") && has(&lines, "READ saved"),
        "the app could not save as programs do, by renaming: {lines:?}"
    );
    asks(&shell, "save \"Boarding pass.pdf\"", "Save from Test App")?;
    shows(&shell, 5)?;
    until_session_says(&shell, "the dialog: replace a file?", || {
        keys(&qmp, &["ret"])
    })?;
    shot("replace-light")?;
    keys(&qmp, &["esc"])?;
    // The name goes on: "2" in place of what was marked.
    pause::on_purpose(SETTLE, "the question goes");
    keys(&qmp, &["2", "ret"])?;
    let lines = got(&shell)?;
    ensure!(has(&lines, "WROTE ok"), "saving again: {lines:?}");
    let lines = shell.capture("cd ~/Downloads; grep -H . *; cd")?;
    ensure!(
        lines == ["2.pdf:saved", "Boarding pass.pdf:saved"],
        "what the app saved is not where the person said: {lines:?}"
    );
    say!("  ok: it saves where the person said; what is there is replaced only when they say so");
    phases.done("save");

    // It comes while the person types for something else: their Return gives
    // nothing away, nor does one later on a folder that only shows.
    asks(
        &shell,
        "folder /home/smoke/Documents",
        "Choose a folder for Test App",
    )?;
    for _ in 0..12 {
        keys(&qmp, &["c"])?;
        pause::on_purpose(Duration::from_millis(100), "as a person types");
    }
    keys(&qmp, &["ret"])?;
    shows(&shell, 7)?;
    keys(&qmp, &["ret"])?;
    pause::on_purpose(SETTLE, "an answer would come");
    let lines = shell.capture(&format!("cat {LOG}"))?;
    ensure!(
        !lines.iter().any(|l| l.starts_with("ANSWER")),
        "a Return typed for something else answered the app: {lines:?}"
    );
    keys(&qmp, &["esc"])?;
    let lines = got(&shell)?;
    ensure!(has(&lines, "ANSWER 1 0"), "Escape: {lines:?}");
    say!("  ok: what is typed for something else gives no folder away");

    // A folder for good. Its button is after the search, the places and the
    // folders; the menu's second row is "Always".
    asks(
        &shell,
        "folder /home/smoke/Documents",
        "Choose a folder for Test App",
    )?;
    shows(&shell, 8)?;
    keys(&qmp, &["p", "tab"])?;
    until_session_says(&shell, "the dialog's menu: .*", || keys(&qmp, &["spc"]))?;
    keys(&qmp, &["down"])?;
    shot("folder-light")?;
    keys(&qmp, &["down", "ret"])?;
    pause::on_purpose(SETTLE, "the menu goes");
    until_session_says(&shell, "the app keeps a folder", || {
        keys(&qmp, &["tab", "tab", "ret"])
    })?;
    let lines = got(&shell)?;
    ensure!(
        has(&lines, "HOLDS plans") && has(&lines, "WROTE ok"),
        "the app does not have the folder: {lines:?}"
    );
    // Another one for good, and again only until the app closes: the last word
    // counts.
    let contracts = "folder /home/smoke/Documents";
    let title = "Choose a folder for Test App";
    asks(&shell, contracts, title)?;
    shows(&shell, 9)?;
    keys(&qmp, &["c", "tab"])?;
    until_session_says(&shell, "the dialog's menu: .*", || keys(&qmp, &["spc"]))?;
    keys(&qmp, &["down", "down", "ret"])?;
    pause::on_purpose(SETTLE, "the menu goes");
    until_session_says(&shell, "the app keeps a folder", || {
        keys(&qmp, &["tab", "tab", "ret"])
    })?;
    got(&shell)?;
    asks(&shell, contracts, title)?;
    shows(&shell, 10)?;
    until_session_says(&shell, "the app keeps a folder no longer", || {
        keys(&qmp, &["c", "ret"])
    })?;
    got(&shell)?;
    phases.done("folder");

    // The dark ones, answered by nobody: the app closes.
    set_dark(&shell, &qmp, screen, true)?;
    for (n, (what, title, name)) in [
        (
            "open /home/smoke/Documents",
            "Choose a file for Test App",
            "open-dark",
        ),
        ("pictures", "Choose pictures for Test App", "pictures-dark"),
        (
            "save \"Boarding pass.pdf\"",
            "Save from Test App",
            "save-dark",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        asks(&shell, what, title)?;
        shows(&shell, 11 + n)?;
        park(&qmp, screen)?;
        shot(name)?;
        keys(&qmp, &["esc"])?;
        got(&shell)?;
    }
    phases.done("dark");

    // It closes and starts again: only the folder is left.
    let mine = |shell: &Shell| -> Result<Vec<String>> {
        let mut lines = shell.capture(&format!(
            "p=$(systemctl show -P MainPID {SANDBOX}); \
             run0 chroot --userspec=1000:1000 /proc/$p/root sh -c \
                 'for d in /run/user/1000/doc/*/*; do echo \"HAS ${{d##*/}}\"; done'"
        ))?;
        // `run0` may ask for the password in between.
        lines.retain(|l| l.starts_with("HAS "));
        Ok(lines)
    };
    let before = mine(&shell)?;
    ensure!(
        has(&before, "HAS Projects") && has(&before, "HAS Application Berlin.pdf"),
        "while it runs the app does not keep what it was given: {before:?}"
    );
    shell.capture("systemctl --user stop first.service")?;
    ended(&shell)?;
    open(&shell, "again", "")?;
    placed(&shell, "test-app", 2)?;
    let after = mine(&shell)?;
    ensure!(
        after == ["HAS Projects"],
        "after it closed the app should have the folder it was given for good, nothing else: {after:?}"
    );
    say!("  ok: closed, it loses every file, but for the folder given until it is taken back");
    phases.done("start again");
    no_warnings(&shell)?;
    journal.passed = true;
    drop(journal);
    shell.stop()?;
    remove_screens(&machine.screens)?;
    machine.remove()
}

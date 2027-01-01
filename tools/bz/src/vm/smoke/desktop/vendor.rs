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

pub(super) struct Files {
    release: &'static [u8],
    packages: &'static [u8],
    deb: (&'static str, &'static [u8]),
}

pub(super) const OLD: Files = Files {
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
    pub(super) fn publish(&self, place: &Path) -> Result<()> {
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
pub(super) fn catalog(url: &str) -> String {
    let recipe = format!(
        "name = \"Test App\"\nvendor = \"Test Vendor\"\nsummary = \"Checks its sandbox\"\n\
         files = \"opt/test/app\"\nrun = \"run\"\nargs = [\"--always\"]\nicon = \"icon_{{}}.png\"\n\
         [apt]\nurl = \"{url}\"\nsuite = \"stable\"\ncomponent = \"main\"\n\
         package = \"test-app\"\nkey = \"test-app.gpg\"\n\
         [rights]\nsound = \"The test listens\"\ndownloads = \"The test looks\"\n[add]\n\"added\" = \"added.png\"\n"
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

pub(super) fn works(shell: &Shell, what: &str, says: &str) -> Result<()> {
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

/// As a person types, with the image's own catalog: a part of the name, a
/// slip, and Tab.
fn names(shell: &Shell) -> Result<()> {
    works(shell, "info brave", "Brave Origin by Brave Software")?;
    refused(shell, "info barve", "Did you mean brave-origin?")?;
    let lines = shell.capture(
        "bash -ic '_completion_loader beize-app; echo LOADED $?; complete -p beize-app' 2>/dev/null; \
         beize-app complete beize-app br install",
    )?;
    ensure!(
        [
            "LOADED 124",
            "complete -C 'beize-app complete' beize-app",
            "brave-origin"
        ]
        .iter()
        .all(|l| lines.iter().any(|line| line == l)),
        "Tab does not offer what beize-app can take: {lines:?}"
    );
    say!(
        "  ok: beize-app takes a part of a name, names the nearest after a slip, and offers with Tab"
    );
    Ok(())
}

/// Starts the app as the dock does: in a unit of the person's manager, which
/// lives as long as the app.
pub(super) fn open(shell: &Shell, unit: &str, what: &str) -> Result<()> {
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

pub(super) const SANDBOX: &str = "'app-test\\x2dapp@1000.service'";

/// Until the app's sandbox is gone.
pub(super) fn ended(shell: &Shell) -> Result<()> {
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

/// Through the app's own connection a program is offered no more than an app:
/// neither the shell's part, nor a way to pose as another app.
fn offered_as_an_app(shell: &Shell) -> Result<()> {
    const UNIT: &str = "beize-testclient-offered";
    let (_, lines) = shell.attempt(&format!(
        "systemd-run --user --unit={UNIT} --collect -p SyslogIdentifier={UNIT} \
             -E WAYLAND_DISPLAY=$XDG_RUNTIME_DIR/beize-apps/test-app/wayland-0 \
             /run/t/beize-testclient; \
         for i in $(seq 150); do journalctl --user -t {UNIT} -o cat | grep -q '^configure ' && break; \
             sleep 0.2; [ $i -lt 150 ]; done; \
         journalctl --user -t {UNIT} -o cat; systemctl --user stop {UNIT}"
    ))?;
    let offered: Vec<&str> = lines
        .iter()
        .find_map(|l| l.strip_prefix("globals "))
        .with_context(|| format!("no globals through the app's connection: {lines:?}"))?
        .split(' ')
        .collect();
    ensure!(
        offered.contains(&"xdg_wm_base")
            && ![
                "wp_security_context_manager_v1",
                "zwlr_layer_shell_v1",
                "beize_shell_v1",
                "ext_data_control_manager_v1"
            ]
            .iter()
            .any(|own| offered.contains(own)),
        "an app in its sandbox is offered more than an app's: {offered:?}"
    );
    Ok(())
}

/// What was copied is not for whichever app is in front: one in its sandbox
/// reads it only once the person presses the keys that paste, and the
/// person is told so when they tried otherwise. An offer it kept gives nothing.
fn pasted_by_keys(shell: &Shell, machine: &Machine) -> Result<()> {
    let qmp = &machine.qmp();
    let screen = screen_size(machine)?;
    const FIRST: &str = "copied-first";
    const SECOND: &str = "copied-second";
    let start = |unit: &str, options: &str, what: &str| {
        shell.capture(&format!(
            "systemd-run --user --quiet --collect --unit={unit} -p SyslogIdentifier={unit} {options} \
                 /run/t/beize-testclient {what}"
        ))
    };
    const THIRD: &str = "copied-third";
    const OWN: &str = "copied-own";
    // A window of the app: with another app in front it opens behind, and the person
    // goes there.
    let start_inside = |unit: &str, what: &str| -> Result<()> {
        let behind = compositor_mark(shell, BEHIND)?;
        until_compositor_says(shell, OPENED, || start(unit, INSIDE, what))?;
        if behind.heard()? {
            wait_for_dock(shell, |apps| apps.iter().any(|a| a == "test-app waits"))?;
            click(qmp, screen, tile(shell, screen, "test-app")?, 1)?;
        }
        Ok(())
    };
    let copied = |unit: &str, how: &str, text: &str| {
        until_session_says(shell, "secret: copied", || {
            start(unit, "", &format!("{how} {text}"))
        })
    };
    copied("secret-one", "--unmarked", FIRST)?;
    // In front, the app looks by itself; nobody did anything in it yet.
    until_session_says(shell, "curious: at once <>", || {
        start_inside("curious", "--curious")
    })?;
    ensure!(
        shell_count(shell, TOLD)? == 0,
        "the person was told of an app that looked by itself"
    );
    // A, then Ctrl+V, by their codes.
    until_shell_says(shell, TOLD, || {
        until_session_says(shell, "curious: key 30 <>", || keys(qmp, &["a"]))
    })?;
    until_session_says(shell, &format!("curious: key 47 <{FIRST}>"), || {
        keys(qmp, &["ctrl+v"])
    })?;
    // The next copy, a password, is another matter, and the first is over, though who
    // copied it would still answer.
    copied("secret-two", "--secret", SECOND)?;
    until_session_says(shell, "curious: at once <>", || keys(qmp, &["alt+tab"]))?;
    until_shell_says(shell, TOLD, || {
        until_session_says(shell, "curious: old <>", || {
            until_session_says(shell, "curious: key 30 <>", || keys(qmp, &["a"]))
        })
    })?;
    // It pastes the second: the offer of the first, which it kept, still
    // gives nothing.
    until_session_says(shell, "curious: old <>", || {
        until_session_says(shell, &format!("curious: key 47 <{SECOND}>"), || {
            keys(qmp, &["ctrl+v"])
        })
    })?;
    // Outside a sandbox a program reads it at once: there was one to read.
    until_session_says(shell, &format!("curious: at once <{SECOND}>"), || {
        start("curious-outside", "", "--curious")
    })?;
    // Who copies the third ends at once, and the compositor offers it: that
    // is no way around.
    shell.capture("systemctl --user stop curious-outside secret-one secret-two")?;
    // Nor can the app before put its own text in the place of the third, though it
    // answers only now.
    until_session_says(shell, "swap: asked twice", || {
        start("swap", "", "--swap swapped")
    })?;
    until_session_says(shell, "swap: gave late", || {
        start("copies", "", &format!("--copy {THIRD}"))
    })?;
    until_session_says(shell, "curious: at once <>", || keys(qmp, &["alt+tab"]))?;
    until_session_says(shell, &format!("curious: key 47 <{THIRD}>"), || {
        keys(qmp, &["ctrl+v"])
    })?;
    // Pasted, it may read it again; the first time was by the keys.
    let lines = shell.capture(
        "journalctl --user -b -t curious -o cat | found copied-; systemctl --user stop curious swap",
    )?;
    for text in [FIRST, SECOND, THIRD] {
        let first = lines.iter().find(|l| l.contains(text));
        ensure!(
            first.is_some_and(|l| *l == format!("curious: key 47 <{text}>")),
            "the app read {text} without the keys that paste: {lines:?}"
        );
    }
    ensure!(
        !lines.iter().any(|l| l.starts_with("curious: old <copied-")),
        "an offer the app kept still gives what was copied: {lines:?}"
    );
    // What the app copied itself it reads as it likes.
    until_session_says(shell, "secret: copied", || {
        start_inside("own", &format!("--unmarked {OWN}"))
    })?;
    until_session_says(shell, &format!("curious: at once <{OWN}>"), || {
        start_inside("curious-own", "--curious")
    })?;
    shell.capture("systemctl --user stop own curious-own")?;
    ensure!(
        shell_count(shell, TOLD)? == 2,
        "the person was not told once for each copy they tried"
    );
    say!(
        "  ok: an app gets what was copied only by the keys that paste, and only that, also once who copied it ended"
    );
    Ok(())
}

/// Through the app's own connection to the compositor.
const INSIDE: &str = "-E WAYLAND_DISPLAY=$XDG_RUNTIME_DIR/beize-apps/test-app/wayland-0";
/// What the compositor says of a new window of the app, and of one it keeps back.
const OPENED: &str = "window test-app .*";
const BEHIND: &str = "test-app opens behind: the person is elsewhere";
const FOCUS: &str = "keyboard focus";

/// Working in another app, the person is not taken out of it by a window the app
/// opens: the dock shows that it waits, and a click there goes to it. Started by the
/// person, the app comes to the front (ADR 0030).
fn opens_behind(shell: &Shell, machine: &Machine, pictures: &Path) -> Result<()> {
    let qmp = &machine.qmp();
    let screen = screen_size(machine)?;
    let start = |unit: &str, options: &str| {
        shell.capture(&format!(
            "systemd-run --user --quiet --collect --unit={unit} -p SyslogIdentifier={unit} {options} \
                 /run/t/beize-testclient"
        ))
    };
    let focused = |unit: &str| -> Result<usize> {
        let lines = shell.capture(&format!(
            "journalctl --user -b -t {unit} -o cat | grep -cx '{FOCUS}' | sed 's/^/FOCUS /'"
        ))?;
        let count = lines
            .iter()
            .find_map(|l| l.strip_prefix("FOCUS ")?.parse().ok());
        count.with_context(|| format!("{unit} was not counted: {lines:?}"))
    };
    until_session_says(shell, FOCUS, || start("in-front", ""))?;
    keys(qmp, &["a"])?;
    until_compositor_says(shell, BEHIND, || start("behind", INSIDE))?;
    wait_for_dock(shell, |apps| apps.iter().any(|a| a == "test-app waits"))?;
    park(qmp, screen)?;
    pause::on_purpose(Duration::from_millis(500), "it is drawn");
    self::screen(machine, "waits")?.write_png(&pictures.join("waits.png"))?;
    ensure!(
        focused("behind")? == 0,
        "a window the app opened behind has the keyboard"
    );
    let at = tile(shell, screen, "test-app")?;
    until_session_says(shell, FOCUS, || click(qmp, screen, at, 1))?;
    wait_for_dock(shell, |apps| apps.iter().any(|a| a == "test-app running"))?;
    ensure!(
        focused("behind")? == 1,
        "the click in the dock did not go to the window that waited"
    );
    say!("  ok: a window the app opens while the person is elsewhere waits, and the dock shows it");

    // Back in the other one; there the person asks for the app, as in the terminal.
    let at = tile(shell, screen, "beize-testclient")?;
    until_session_says(shell, FOCUS, || click(qmp, screen, at, 1))?;
    keys(qmp, &["a"])?;
    let behind = compositor_mark(shell, BEHIND)?;
    until_compositor_says(shell, OPENED, || open(shell, "asked-for", ""))?;
    pause::on_purpose(Duration::from_millis(300), "the dock has heard of it");
    let apps = last_dock(shell)?;
    ensure!(
        !behind.heard()? && apps.iter().any(|a| a == "test-app running"),
        "the app the person started stayed behind: {apps:?}"
    );
    say!("  ok: started by the person it comes to the front, though it ran already");
    // This closes it, as it has the keyboard, which goes back.
    until_session_says(shell, FOCUS, || keys(qmp, &["alt+f4"]))?;
    // No other window of the app: it would come instead of what is tried. The one it
    // runs with is put away for that long.
    shell.capture("systemctl --user stop behind")?;
    let to_the_app = || {
        until_session_says(shell, "menu bar menus: .*", || {
            click(qmp, screen, tile(shell, screen, "test-app")?, 1)
        })
    };
    to_the_app()?;
    minimize_the_app(shell, qmp, screen)?;
    sneaks_nowhere(shell, qmp, screen)?;
    to_the_app()?;
    shell.capture("systemctl --user stop in-front")?;
    brings_by_link(shell, qmp, screen)
}

/// A link the app opens without a token, as 1Password does for an address in an item,
/// brings the app it opens in to the front, though that runs: while the app has the
/// keyboard, and until the person goes on (ADR 0030).
fn brings_by_link(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    const CAME: &str = "activated beize-testclient";
    const NOT_ACTIVE: &str = "a token does not count (link from test-app): not from the active app";
    // What opens such links hands the token on only when the test says so.
    shell.capture(
        "mkdir -p ~/.local/share/applications; \
         printf '[Desktop Entry]\\nType=Application\\nName=Links\\nExec=sh %s %%u\\nMimeType=x-scheme-handler/bz-test;\\n' \
             ~/keeps-token > ~/.local/share/applications/bz-links.desktop; \
         echo 'printf %s \"$XDG_ACTIVATION_TOKEN\" > ~/token.new; mv ~/token.new ~/token.kept' > ~/keeps-token",
    )?;
    let run = |unit: &str, what: &str| {
        shell.capture(&format!(
            "systemd-run --user --quiet --collect --unit={unit} -p SyslogIdentifier={unit} {what}"
        ))
    };
    let link = || {
        shell.capture(
            "BEIZE_LINKS=$XDG_RUNTIME_DIR/beize-apps/test-app/beize-links xdg-open bz-test://x && \
             for i in $(seq 50); do [ -e ~/token.kept ] && break; sleep 0.2; [ $i -lt 50 ]; done",
        )
    };
    let hand_on = || shell.capture("mv ~/token.kept ~/token");
    let to_the_app = || {
        until_shell_says(shell, "menu bar: Test App", || {
            click(qmp, screen, tile(shell, screen, "test-app")?, 1)
        })
    };
    until_session_says(shell, FOCUS, || {
        run(
            "linked",
            "/run/t/beize-testclient --linked /home/smoke/token",
        )
    })?;
    to_the_app()?;
    link()?;
    until_session_says(shell, FOCUS, || until_compositor_says(shell, CAME, hand_on))
        .context("a link without a token did not bring the app that opens it to the front")?;
    say!("  ok: a link the app gave no token for brings what opens it to the front");

    // That has the keyboard now: the app is behind.
    until_compositor_says(shell, NOT_ACTIVE, link).context("a link of an app behind counts")?;
    shell.capture("rm ~/token.kept")?;
    to_the_app()?;
    link()?;
    keys(qmp, &["a"])?;
    until_compositor_says(
        shell,
        "activation of beize-testclient refused: the person went on since",
        hand_on,
    )
    .context("a link took the person away who typed on")?;
    say!("  ok: not one of an app behind, nor once the person typed on");

    // Its window goes before it opens what was chosen there, as 1Password's Quick Access.
    // No other window of the app is there to come instead.
    minimize_the_app(shell, qmp, screen)?;
    until_session_says(shell, FOCUS, || run("over", "/run/t/beize-testclient"))?;
    let chosen_in = || {
        until_compositor_says(shell, BEHIND, || {
            run(
                "chosen-in",
                &format!("{INSIDE} /run/t/beize-testclient --linked /home/smoke/goes"),
            )
        })?;
        until_session_says(shell, FOCUS, to_the_app)
    };
    // By itself, not as an app that ends.
    let goes = || shell.capture("touch ~/goes");
    chosen_in()?;
    until_session_says(shell, FOCUS, goes)?;
    link()?;
    until_compositor_says(shell, CAME, hand_on)
        .context("a link of an app whose window in front just went did not count")?;
    say!("  ok: one the app opens as its window goes counts, too");

    chosen_in()?;
    until_session_says(shell, FOCUS, goes)?;
    keys(qmp, &["a"])?;
    until_compositor_says(shell, NOT_ACTIVE, link)
        .context("a link of an app counts though its window went and the person typed on")?;
    shell.capture("rm ~/token.kept")?;

    // So does Alt+Tab here, and the dialog that asks for a password.
    chosen_in()?;
    until_compositor_says(shell, "switcher shown", || {
        hold(qmp, "alt", true)?;
        keys(qmp, &["tab"])
    })?;
    let held = until_compositor_says(shell, "destroyed test-app", goes)
        .and_then(|_| link())
        .and_then(|_| {
            until_compositor_says(
                shell,
                "beize-testclient stays behind: Beize holds the keyboard",
                hand_on,
            )
        })
        .context("a link of an app took the keyboard from Beize");
    let let_go = keys(qmp, &["esc"]).and(hold(qmp, "alt", false));
    held?;
    let_go?;
    say!("  ok: not once the person typed elsewhere, nor while Beize has the keyboard");
    shell.capture(
        "systemctl --user stop over linked; rm ~/.local/share/applications/bz-links.desktop ~/keeps-token",
    )?;
    to_the_app()?;
    Ok(())
}

/// Puts the app's window in front away, as the person does in the menu bar.
fn minimize_the_app(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    let bar = gallery::bar_menus(shell)?;
    let window = *bar.last().context("the bar has no Window menu")?;
    let row =
        shell_menu(shell, "WindowMenu open", || click(qmp, screen, window, 1))?.row("Minimize")?;
    until_compositor_says(shell, "minimized test-app", || click(qmp, screen, row, 1))?;
    Ok(())
}

/// What the app prepared while it was in front does not bring it back: neither a
/// window it shows later, nor a menu for a click of then, nor a dialog that
/// another program opens over it and closes, its window put away or gone in that moment,
/// or what is in front ending. `in-front` is there.
fn sneaks_nowhere(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    let middle = (i32::try_from(screen.0 / 2)?, i32::try_from(screen.1 / 2)?);
    let another = |unit: &str| {
        shell.capture(&format!(
            "systemd-run --user --quiet --collect --unit={unit} -p SyslogIdentifier={unit} \
                 /run/t/beize-testclient"
        ))
    };
    for how in [
        "again",
        "window",
        "menu",
        "dialog",
        "minimized",
        "anew",
        "under",
    ] {
        let unit = format!("sneaks-{how}");
        let clicks = matches!(how, "again" | "menu");
        let tells = if clicks { "click" } else { "ready" };
        let ready = session_mark(shell, "sneaks: ready")?;
        if how == "under" {
            // Over `in-front`, which is to have the keyboard once this one ends, and not
            // the dialog that opened between the two.
            until_session_says(shell, FOCUS, || another("over"))?;
        }
        until_session_says(shell, &format!("sneaks: {tells}"), || {
            until_compositor_says(shell, BEHIND, || {
                shell.capture(&format!(
                    "outside=$(systemctl --user show-environment | sed -n 's/^WAYLAND_DISPLAY=//p'); \
                     systemd-run --user --quiet --collect --unit={unit} -p SyslogIdentifier={unit} \
                         {INSIDE} -E BEIZE_OUTSIDE=$outside \
                         /run/t/beize-testclient --sneaks {how}"
                ))
            })?;
            wait_for_dock(shell, |apps| apps.iter().any(|a| a == "test-app waits"))?;
            click(qmp, screen, tile(shell, screen, "test-app")?, 1)
        })?;
        if how == "again" {
            let ended = compositor_mark(shell, "destroyed beize-testclient-sneaks")?;
            until_session_says(shell, "sneaks: got the keyboard", || {
                click(qmp, screen, middle, 1)
            })
            .context(
                "an app that closed its window by itself did not come forward with its next",
            )?;
            // It ended in front, so its next would come, until the person goes on.
            ended.again()?;
            keys(qmp, &["a"])?;
            continue;
        }
        if clicks {
            click(qmp, screen, middle, 1)?;
        }
        ready.again()?;
        until_session_says(shell, "sneaks: got nothing", || {
            // With Alt+Tab from the menu: a click in the dock would be the newer one,
            // and the old one refused for that alone.
            let elsewhere = || match how {
                "menu" => keys(qmp, &["alt+tab"]),
                _ => click(qmp, screen, tile(shell, screen, "beize-testclient")?, 1),
            };
            if how == "under" {
                until_session_says(shell, "sneaks: dialog", elsewhere)?;
                shell.capture("systemctl --user stop over")?;
                Ok(())
            } else {
                elsewhere()
            }
        })
        .with_context(|| format!("the app got the keyboard back with a {how}"))?;
    }
    say!("  ok: a window, a menu and a dialog it prepared do not bring it back to the front");
    say!("  ok: its window gone by itself, its next comes to the front");

    // Started by the person and nothing typed since: another program's window comes,
    // and what is typed is for that one.
    until_compositor_says(shell, OPENED, || open(shell, "asked-before", ""))?;
    until_session_says(shell, FOCUS, || another("other"))?;
    until_compositor_says(shell, BEHIND, || {
        shell.capture(&format!(
            "systemd-run --user --quiet --collect --unit=after -p SyslogIdentifier=after {INSIDE} \
                 /run/t/beize-testclient"
        ))
    })
    .context("the app started before took the keyboard from a window that came after it")?;
    say!("  ok: a window of another program came: the app started before it has had its time");
    shell.capture("systemctl --user stop after")?;
    click(qmp, screen, tile(shell, screen, "test-app")?, 1)?;
    until_session_says(shell, FOCUS, || keys(qmp, &["alt+f4"]))?;

    // Started by the person, who closes it or goes to another in the dock before
    // typing anything: they do not wait for its next window.
    for how in ["close", "dock"] {
        until_compositor_says(shell, OPENED, || open(shell, &format!("asked-{how}"), ""))?;
        until_session_says(shell, FOCUS, || match how {
            "close" => keys(qmp, &["alt+f4"]),
            _ => click(qmp, screen, tile(shell, screen, "beize-testclient")?, 1),
        })?;
        until_compositor_says(shell, BEHIND, || {
            shell.capture(&format!(
                "systemd-run --user --quiet --collect --unit=next -p SyslogIdentifier=next {INSIDE} \
                     /run/t/beize-testclient"
            ))
        })
        .with_context(|| format!("the app came forward though the person had gone on ({how})"))?;
        shell.capture("systemctl --user stop next")?;
        if how == "dock" {
            // Its window is still there, and is the running app's, no unit's.
            click(qmp, screen, tile(shell, screen, "test-app")?, 1)?;
            until_session_says(shell, FOCUS, || keys(qmp, &["alt+f4"]))?;
        }
    }
    say!("  ok: left with Alt+F4 or in the dock, the app does not come forward again");
    shell.capture("systemctl --user stop other")?;
    Ok(())
}

/// What the shell says as it tells the person.
const TOLD: &str = "test-app is told to paste with the keys";

/// Crashing, it leaves no copy of its memory on the disk.
fn crashes(shell: &Shell) -> Result<()> {
    let lines = shell.capture(&format!(
        "d=\"/sys/fs/cgroup$(systemctl show -P ControlGroup {SANDBOX})\"; \
         p=$(sort -n \"$d/cgroup.procs\" | tail -n 1); kill -SEGV $p; run0 sh -c 'for i in $(seq 100); do \
             journalctl -b -o cat | grep -q \"Process '$p' (.*) of user\" && break; \
             sleep 0.2; [ $i -lt 100 ] || echo BEIZE-IN-VAIN; done; \
             echo DUMPS $(ls /var/lib/systemd/coredump | wc -l)'"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "DUMPS 0"),
        "an app that crashed left its memory on the disk: {lines:?}"
    );
    ended(shell)?;
    say!("  ok: an app that crashes leaves no copy of its memory");
    Ok(())
}

/// Links where the person, or the app, can put them: root follows none into
/// what is not the person's, and `beize-app`, outside the sandbox, none the
/// app left for it.
fn links(shell: &Shell) -> Result<()> {
    const DATA: &str = "~/.local/share/beize-apps/test-app/Downloads";
    for (link, undo, says) in [
        (
            "mv ~/Downloads ~/kept; ln -s /run/vendor ~/Downloads".to_owned(),
            "rm ~/Downloads; mv ~/kept ~/Downloads".to_owned(),
            "/home/smoke/Downloads is not this person.s",
        ),
        (
            format!("rmdir {DATA}; ln -s /tmp {DATA}"),
            format!("rm {DATA}"),
            "/home/smoke/Downloads: ",
        ),
    ] {
        let said = format!("run0 journalctl -b -o cat -u {SANDBOX} | found '{says}' | wc -l");
        shell.capture(&link)?;
        let before = shell.capture(&said)?;
        // Were it let in, it would stay.
        let (_, lines) = shell.attempt(
            "systemd-run --user --quiet --wait --pipe -p RuntimeMaxSec=20 beize-app run test-app",
        )?;
        ensure!(
            lines.iter().any(|l| l.contains("did not start")),
            "the app started over what is not the person's ({says:?}): {lines:?}"
        );
        ended(shell)?;
        let after = shell.capture(&said)?;
        ensure!(
            before != after,
            "the sandbox was not refused for {says:?}: {before:?}, {after:?}"
        );
        shell.capture(&undo)?;
    }
    // What the app can leave for the next start.
    shell.capture(
        "cd $XDG_RUNTIME_DIR/beize-apps/test-app; rm -rf *; mkdir pulse; \
         for f in beize-lock beize-start wayland-0 pulse/native; do ln -s ~/private $f; done; cd",
    )?;
    open(shell, "fifth", "")?;
    let opened = wait_for_dock(shell, |apps| apps.iter().any(|a| a == "test-app running"));
    let lines = shell.capture("cat ~/private")?;
    ensure!(
        lines == ["a-private-letter"],
        "a link the app left emptied the person's file: {lines:?}"
    );
    opened?;
    shell.capture("systemctl --user stop fifth.service")?;
    ended(shell)?;
    say!("  ok: no link leads root or the launcher to what is not the app's");
    Ok(())
}

/// Of the session's bus the app has the portal, by which it can ask for a file
/// (ADR 0039 §4), and of the files chosen for apps its own. Mounting them
/// takes nobody's right: who asks for more gets no mount.
fn portal(shell: &Shell) -> Result<()> {
    // One question for the password; no answer is no reason to wait for ever.
    let lines = shell.capture(&format!(
        "echo OUTSIDE $(ls $XDG_RUNTIME_DIR/doc); p=$(systemctl show -P MainPID {SANDBOX}); \
         run0 sh -c 'i() {{ timeout 10 chroot --userspec=1000:1000 /proc/'$p'/root \"$@\"; }}; \
             b() {{ i busctl --address=unix:path=/run/user/1000/bus --timeout=5 \"$@\" 2>&1; }}; \
             echo DOC $(i stat -f -c %T /run/user/1000/doc) $(i ls -A /run/user/1000/doc | wc -l); \
             b introspect org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop \
                 | sed \"s/^/PORTAL /\"; \
             for name in org.freedesktop.systemd1 org.freedesktop.portal.Documents \
                     org.freedesktop.impl.portal.PermissionStore; do \
                 echo OTHER $(b call $name / org.freedesktop.DBus.Peer Ping); done'; \
         mount | grep -c ' /run/user/1000/doc type fuse.portal (.*nosuid,nodev,noexec.*user_id=1000' \
             | sed 's/^/MOUNTS /'; \
         timeout 10 /usr/lib/beize/documents/fusermount3 -o rw -- /mnt 2>&1 | sed 's/^/NO /'; \
         find /usr -name 'fusermount*' -perm /6000 | sed 's/^/SETUID /'"
    ))?;
    let said = |what: &str| -> Vec<&str> {
        let what = format!("{what} ");
        lines.iter().filter_map(|l| l.strip_prefix(&what)).collect()
    };
    ensure!(
        said("DOC") == ["fuseblk 0"] || said("DOC") == ["fuse 0"],
        "the app does not see the files chosen for it, none so far: {lines:?}"
    );
    ensure!(
        said("PORTAL")
            .iter()
            .any(|l| l.contains("org.freedesktop.DBus.Peer")),
        "the app does not reach the portal: {lines:?}"
    );
    ensure!(
        said("OTHER").len() == 3
            && said("OTHER").iter().all(|l| l.contains("ServiceUnknown")
                || l.contains("not activatable")
                || l.contains("AccessDenied")
                || l.contains("Access denied")),
        "the app reaches more of the session's bus than the portal: {lines:?}"
    );
    ensure!(
        said("MOUNTS") == ["1"]
            && said("NO").iter().any(|l| l.contains("mounts only"))
            && said("SETUID").is_empty(),
        "the portal's files are not mounted as they should be: {lines:?}"
    );
    say!("  ok: the app reaches the portal and nothing else of the session, and its files only");
    Ok(())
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
    names(&shell)?;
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
    shell.capture(
        "echo a-private-letter > ~/private; mkdir -p ~/Downloads; echo x > ~/Downloads/mine",
    )?;
    snoops::prepared(&shell, &server.url())?;
    open(&shell, "first", "one 'two three'")?;
    placed(&shell, "test-app", 1)?;
    wait_for_dock(&shell, |apps| apps.iter().any(|a| a == "test-app running"))?;
    open(&shell, "second", "https://example.org/")?;
    placed(&shell, "test-app", 2)?;
    snoops::saw(&shell)?;
    say!(
        "  ok: an app that looks at everything sees only what it needs, and nothing that names the computer"
    );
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
        ("home", "Downloads seen snoop"),
        ("homes", "smoke"),
        ("state", ""),
        ("disks", "0"),
        ("namespace", "refused"),
        ("files", "ro"),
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
        runtime[0] == "beize-links beize-start bus doc pulse wayland-0" && run[0] == "host user",
        "the app reaches the session's own sockets: {runtime:?}, {run:?}"
    );
    let lines = shell.capture(&format!("systemctl show -P Slice -P BindsTo {SANDBOX}"))?;
    ensure!(
        lines.iter().any(|l| l == "user-1000-apps.slice")
            && lines.iter().any(|l| l.contains("session-")),
        "the app's unit does not belong to the person's session: {lines:?}"
    );
    // Its program not to be started for a moment: what is open stays open.
    const PROGRAM: &str = "/var/lib/beize/apps/test-app/1.0/run";
    shell.capture(&format!("run0 mv {PROGRAM} {PROGRAM}.away"))?;
    refused(&shell, "run test-app", "could not open this")?;
    shell.capture(&format!("run0 mv {PROGRAM}.away {PROGRAM}"))?;
    let still = shell.capture(&format!("systemctl is-active {SANDBOX}"))?;
    ensure!(
        still == ["active"],
        "a start that failed ended the app that was open: {still:?}"
    );
    let took = shell.capture(
        "for t in InactiveExit ActiveEnter; do \
             systemctl show -P ${t}TimestampMonotonic beize-app-net@1.service; done",
    )?;
    if let [Ok(from), Ok(to)] = took.iter().map(|t| t.parse::<u64>()).collect::<Vec<_>>()[..] {
        say!("  time: the app's network {} ms", (to - from) / 1000);
    }
    say!("  ok: two starts share one sandbox, which shows the app its own and Downloads only");
    portal(&shell)?;
    phases.done("sandbox");
    app_sound::prepared(&shell)?;
    app_sound::tried(&shell, false)?;
    // From its next start on.
    shell.capture(
        "run0 sed -i 's/^sound = .*/&\\nmicrophone = \"The test speaks\"/' /run/vendor/test-app.toml",
    )?;
    phases.done("sound");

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
    offered_as_an_app(&shell)?;
    pasted_by_keys(&shell, &machine)?;
    let pictures = paths.root.join("build/gallery/questions");
    crate::tree::remove(&pictures)?;
    fs::create_dir_all(&pictures)?;
    opens_behind(&shell, &machine, &pictures)?;
    questions::asked(&shell, &machine, &pictures)?;
    phases.done("asked for the microphone");
    app_sound::tried(&shell, true)?;
    app_sound::goes_on(&shell)?;
    phases.done("sound with a microphone");
    crashes(&shell)?;
    links(&shell)?;
    phases.done("links");
    questions::asked_again(&shell, &machine)?;
    phases.done("asked again");

    let whole = "stat -c %i /var/lib/beize/apps/test-app/1.1";
    let before = shell.capture(whole)?;
    works(
        &shell,
        "rollback test-app",
        "test-app 1.0 starts from now on",
    )?;
    works(&shell, "update test-app", "was left on purpose")?;
    works(&shell, "install test-app", "test-app 1.1 is installed")?;
    let after = shell.capture(whole)?;
    ensure!(
        before == after,
        "forward again replaced the version that was here, perhaps in use: {before:?}, {after:?}"
    );
    // An old list, played back. What a change cut short left out is mended.
    OLD.publish(&place)?;
    shell.capture("run0 rm /var/lib/beize/app-share/applications/test-app.desktop")?;
    wait_for_dock(&shell, |apps| apps == ["beize-terminal"])?;
    works(&shell, "update test-app", "1.1 is the newest")?;
    wait_for_dock(&shell, |apps| apps == ["beize-terminal", "test-app"])?;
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
        "ls /var/lib/beize/apps; ls /var/lib/beize/app-answers/1000; find /var/lib/beize/app-share -type f; \
         cat ~/private; ls -1 ~/.local/share/beize-apps/test-app",
    )?;
    ensure!(
        lines == ["a-private-letter", "Downloads", "seen", "snoop"],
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

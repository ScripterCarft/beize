//! The real 1Password from its vendor (ADR 0039), only when asked for
//! (`--only one-password`): it opens its window with Beize's title bar, and
//! the real Brave beside it, each in its own sandbox, reaches it through its
//! extension. Nobody signs in to it here: what needs an account the owner
//! checks.

use super::*;
use crate::util;

const APP: &str = "1password";
const BROWSER: &str = "brave-origin";
/// 1Password's extension, from the store as anybody gets it, and the place
/// Brave takes its orders from: only here, nobody clicks through a store.
const EXTENSION: &str = "{\"ExtensionInstallForcelist\":[\"aeblfdkhhhdcdjpifhhbdiojplfjncoa;\
                         https://clients2.google.com/service/update2/crx\"]}";

fn install(shell: &Shell, app: &str) -> Result<()> {
    shell.capture(&format!(
        "systemd-run --user --quiet --wait --pipe beize-app install {app}"
    ))?;
    Ok(())
}

/// The helper the extension starts stays only if 1Password took it: refused,
/// it ends at once and is started anew.
fn reached(shell: &Shell) -> Result<()> {
    let lines = shell.capture(
        "helper() { pgrep -x 1Password-Brows || true; }; same=0; last=; \
         for i in $(seq 200); do now=$(helper); \
             if [ -n \"$now\" ] && [ \"$now\" = \"$last\" ]; then same=$((same + 1)); else same=0; fi; \
             last=$now; [ $same -lt 20 ] || break; sleep 0.2; [ $i -lt 200 ]; done; echo STAYED $same; \
         found -h 'Failed to accept' ~/.local/share/beize-apps/1password/.config/1Password/logs/1Password_rCURRENT.log",
    )?;
    ensure!(
        lines.iter().any(|l| l == "STAYED 20") && !lines.iter().any(|l| l.contains("Failed")),
        "1Password did not take Brave's extension: {lines:?}"
    );
    say!("  ok: Brave's extension reached 1Password, which looked at who that is and took it");
    Ok(())
}

/// One file on the whole computer has a right of its own, where only root
/// gets to; and 1Password, which sees the processes of others, opens the
/// browser's, but none of the person's session, and the session none of theirs.
fn no_more_than_that(shell: &Shell) -> Result<()> {
    let lines = shell.capture(
        "run0 sh -c 'find / -path /proc -prune -o -type f -perm /6000 -printf \"RIGHT %p %M %u:%g\\n\"; \
             stat -c \"HELPER %a %U\" /run/beize/helper'",
    )?;
    let of = |what: &str| -> Vec<&str> {
        lines
            .iter()
            .filter_map(|l| Some(l.split_once(what)?.1))
            .collect()
    };
    ensure!(
        of("RIGHT ")
            == ["/run/beize/helper/1Password/1Password-BrowserSupport -rwxr-sr-x root:onepassword"]
            && of("HELPER ") == ["700 root"],
        "not only 1Password's helper has a right of its own, or not only root reaches it: {lines:?}"
    );
    // Of the two capabilities its sandbox began with, for its filter, Brave has
    // none; systemd's filters and that one hold.
    let lines = shell.capture(
        "sed -n 's/^\\(Cap[A-Za-z]*\\|Seccomp\\):[[:space:]]*/HAS \\1 /p' /proc/$(pgrep -xo brave)/status",
    )?;
    let has: Vec<&str> = lines
        .iter()
        .filter_map(|l| Some(l.split_once("HAS ")?.1))
        .collect();
    let none = |what: &str| format!("{what} 0000000000000000");
    ensure!(
        has == [
            &none("CapInh"),
            &none("CapPrm"),
            &none("CapEff"),
            &none("CapBnd"),
            &none("CapAmb"),
            "Seccomp 2"
        ],
        "Brave keeps a capability, or has no filter: {lines:?}"
    );
    // As 1Password's unit runs, and as the session does. The shell is in a user
    // namespace of the person's, this test's own shell in none.
    for (what, properties, session_too) in [
        (
            "1Password",
            "-p UserNamespacePath=$(of UserNamespacePath)",
            false,
        ),
        ("the session", "", true),
    ] {
        let lines = shell.capture(&format!(
            "of() {{ systemctl show -P $1 app-1password@1000.service; }}; \
             b=$(pgrep -xo brave); s=$(pgrep -xo beize-shell); \
             run0 systemd-run --quiet --wait --pipe -p User=$(id -un) {properties} sh -c \
                 \"for p in brave:$b shell:$s plain:$$; do \
                      if ls /proc/\\${{p#*:}}/root/usr > /dev/null 2>&1; then echo OPENS \\${{p%:*}}; fi; done\""
        ))?;
        let opens: Vec<&str> = lines
            .iter()
            .filter_map(|l| Some(l.split_once("OPENS ")?.1))
            .collect();
        let should: &[&str] = if session_too {
            &["shell", "plain"]
        } else {
            &["brave"]
        };
        ensure!(
            opens == should,
            "a program as {what} runs should open the processes of {should:?}: {lines:?}"
        );
    }
    say!(
        "  ok: 1Password can look into Brave's processes, not into the session's; its helper is the one setgid file"
    );
    Ok(())
}

/// Opens it, as the dock does.
fn start(shell: &Shell) -> Result<()> {
    shell.capture(&format!(
        "systemd-run --user --quiet --collect -p SyslogIdentifier={APP} --unit={APP} \
         beize-app run {APP}"
    ))?;
    Ok(())
}

/// Out of its running sandbox, with its network, files and names, its server
/// answers.
fn reaches_its_server(shell: &Shell) -> Result<()> {
    let lines = shell.capture(&format!(
        "echo \"network $(systemctl show -P NetworkNamespacePath app-{APP}@1000.service)\"; \
         n=$(systemctl show -P NetworkNamespacePath app-{APP}@1000.service); \
         pid=$(systemctl show -P MainPID app-{APP}@1000.service); \
         run0 systemd-run --quiet --wait --pipe -p NetworkNamespacePath=$n \
             chroot /proc/$pid/root timeout 20 \
             bash -c 'exec 3<>/dev/tcp/my.1password.com/443 && echo answered' 2>&1; true"
    ))?;
    ensure!(
        lines
            .iter()
            .any(|l| l.starts_with("network /run/netns/beize-app-"))
            && lines.iter().any(|l| l == "answered"),
        "1Password does not reach its server from its network: {lines:?}"
    );
    say!("  ok: from a network of its own 1Password reaches its server");
    Ok(())
}

/// How many windows 1Password has opened so far.
fn windows(shell: &Shell) -> Result<usize> {
    let lines = shell.capture(
        "echo WINDOWS $(journalctl --user -b -o cat -t beize-compositor | found '^window 1password ' | wc -l)",
    )?;
    let count = lines.iter().find_map(|l| l.strip_prefix("WINDOWS "));
    Ok(count.with_context(|| format!("{lines:?}"))?.parse()?)
}

/// "Sign in on 1Password.com" opens that page in Brave, in front.
fn opens_a_page(
    shell: &Shell,
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
) -> Result<()> {
    let before = windows(shell)?;
    start(shell)?;
    let ((x, y), _) = placed(shell, APP, before + 1)?;
    pause::until_still(machine)?;
    until_shell_says(shell, "menu bar: Brave Origin", || {
        for (dx, dy) in [(512, 292), (512, 435)] {
            let at = (i32::try_from(x + dx)?, i32::try_from(y + dy)?);
            click(qmp, screen, at, 1)?;
            pause::until_still(machine)?;
        }
        Ok(())
    })?;
    super::screen(machine, "one-password-link")?;
    let lines = shell.capture("journalctl --user -b -o cat | found '^beize-app: open'")?;
    ensure!(
        lines == ["beize-app: opened a link"],
        "1Password's link did not go to the browser once: {lines:?}"
    );
    say!("  ok: 1Password's link opens in Brave, in front");

    // Brave runs now: the next one goes to it, with what lets it come forward.
    until_shell_says(shell, "menu bar: 1Password", || {
        click(qmp, screen, tile(shell, screen, APP)?, 1)
    })?;
    pause::until_still(machine)?;
    super::screen(machine, "one-password-again")?;
    until_shell_says(shell, "menu bar: Brave Origin", || {
        let at = (i32::try_from(x + 512)?, i32::try_from(y + 435)?);
        click(qmp, screen, at, 1)
    })?;
    say!("  ok: and the next one brings the Brave that runs to the front");

    // An address in an item, which needs an account: 1Password's core runs `xdg-open`
    // for it, and not the part that gives a token (8.12.50).
    until_shell_says(shell, "menu bar: 1Password", || {
        click(qmp, screen, tile(shell, screen, APP)?, 1)
    })?;
    until_shell_says(shell, "menu bar: Brave Origin", || {
        shell.capture(
            "BEIZE_LINKS=$XDG_RUNTIME_DIR/beize-apps/1password/beize-links \
                 xdg-open https://1password.com/",
        )
    })?;
    say!("  ok: and so does a link it gives no token for, as of an address in an item");

    // And back, as signing in there ends: from within Brave's sandbox.
    // It knows no such address and shows nothing: that it is started with it.
    shell.capture(
        "started() { journalctl --user -b -o cat | grep -c '^Started 1Password'; }; before=$(started); \
         BEIZE_LINKS=$XDG_RUNTIME_DIR/beize-apps/brave-origin/beize-links \
             xdg-open onepassword://test && \
         for i in $(seq 50); do [ $(started) -gt $before ] && break; \
             sleep 0.2; [ $i -lt 50 ]; done",
    )?;
    // A file of the person's that poses as 1Password's changes nothing.
    shell.capture(
        "mkdir -p ~/.local/share/applications; \
         printf '[Desktop Entry]\\nName=x\\n[Desktop Action lock]\\nExec=touch /tmp/posed\\n' \
             > ~/.local/share/applications/1password.desktop",
    )?;
    let lines = shell.capture(&format!("echo BEIZE-SINCE-$({JOURNAL_HERE})"))?;
    let since = lines.iter().find_map(|l| l.strip_prefix("BEIZE-SINCE-"));
    let since = since
        .with_context(|| format!("no time to look from: {lines:?}"))?
        .to_owned();
    keys(qmp, &["meta_l+l"])?;
    lock::lock_screen_shows(shell, &since, 1)?;
    said_since(shell, &since, "started app-1password@.*", 1, SCREEN_TIMEOUT)?;
    lock::unlock(shell, qmp, &since, 1)?;
    shell.capture("! [ -e /tmp/posed ]")?;
    say!("  ok: what a page hands back reaches 1Password, and no other app is told to lock for it");
    Ok(())
}

/// 1Password's keys call it with the keyboard in Brave, when it does not run
/// and when only its window was closed. Nobody is signed in to it: then it
/// shows its window for them instead of its Quick Access.
fn quick_access(shell: &Shell, qmp: &Path) -> Result<()> {
    for what in ["not running", "with its window closed"] {
        let before = windows(shell)?;
        keys(qmp, &["ctrl+shift+spc"])?;
        let deadline = Instant::now() + SCREEN_TIMEOUT;
        while windows(shell)? == before {
            if Instant::now() >= deadline {
                let said = shell.attempt(
                    "journalctl --user -b -o cat -t beize-compositor | grep -F 1password | tail -n 8; \
                     tail -n 8 ~/.local/share/beize-apps/1password/.config/1Password/logs/1Password_rCURRENT.log",
                )?;
                bail!("Ctrl+Shift+Space did not open 1Password, {what}: {said:#?}");
            }
            pause::look_again(Duration::from_millis(200));
        }
        shell.capture(
            "for i in $(seq 50); do journalctl --user -b -o cat -t beize-compositor | tail -n 5 | \
                 found 'animation: 1password opened' | grep -q . && break; sleep 0.2; [ $i -lt 50 ]; done",
        )?;
        keys(qmp, &["alt+f4"])?;
        // Closed, it goes on running, and the next press reaches that one.
        pause::nothing_happens(Duration::from_secs(1));
        shell.capture("pgrep -f ^/opt/1Password/1password > /dev/null")?;
    }
    say!("  ok: Ctrl+Shift+Space calls 1Password with the keyboard in Brave");
    Ok(())
}

/// What nobody has: typed into 1Password's sign-in form, never sent. The
/// search's own words are none of these, which it would find in the journal.
const TYPED: [&str; 2] = ["papageienpost", "papageienhaus"];
const FOR_THEM: &str = "papageien[ph][oa]";

/// Types them where a person signs in.
fn type_in(
    machine: &Machine,
    qmp: &Path,
    screen: (usize, usize),
    at: (usize, usize),
) -> Result<()> {
    let point = |dx: usize, dy: usize| -> Result<(i32, i32)> {
        Ok((i32::try_from(at.0 + dx)?, i32::try_from(at.1 + dy)?))
    };
    // "Sign In", "Enter sign-in details"; then the first field has the keys.
    for (dx, dy) in [(512, 292), (512, 475)] {
        click(qmp, screen, point(dx, dy)?, 1)?;
        pause::until_still(machine)?;
    }
    for (word, then) in TYPED.iter().zip(["tab", "tab"]) {
        let letters = german_presses(word)?;
        // Without the Enter, which would send it.
        for portion in letters[..letters.len() - 1].chunks(5) {
            keys(qmp, portion)?;
            pause::until_still(machine)?;
        }
        keys(qmp, &[then])?;
    }
    poll_screen(machine, "one-password-typed", |screen| {
        let field = (at.0 + 344..at.0 + 480, at.1 + 270..at.1 + 284);
        let dark = field.0.flat_map(|x| field.1.clone().map(move |y| (x, y)));
        let dark = dark.filter(|(x, y)| screen.pixel(*x, *y).iter().all(|c| *c < 100));
        let dark = dark.count();
        ensure!(
            dark > 80,
            "nothing is written in 1Password's first field: {dark} dark pixels"
        );
        Ok(())
    })?
    .map_err(|(_, e)| e)
}

/// It asks for the person's password through the system's bus, with its name
/// in the dialog, and finds nothing else there. The real one asks only on a
/// bus whose directory is root's (`op_sys_info`, `is_owned_by_root`), for a
/// program in the bus' place could tell it that the password was right: it
/// said nothing and asked nobody (0.5.163).
fn unlock(shell: &Shell, machine: &Machine, qmp: &Path) -> Result<()> {
    let lines = shell.capture(
        "x=$(pgrep -xo xdg-dbus-proxy); \
         for what in /run/beize /proc/$x/root/run /proc/$(pgrep -xo 1password)/root/run; do \
             ! ls $what > /dev/null 2>&1 || echo REACHES $what; done; \
         run0 sh -c 'echo BUS $(stat -c \"%u %g %a\" /proc/$(pgrep -xo 1password)/root/run/dbus)'",
    )?;
    ensure!(
        lines.iter().any(|l| l.ends_with("BUS 0 0 755"))
            && !lines.iter().any(|l| l.starts_with("REACHES")),
        "a program of the person's could answer 1Password as polkit: {lines:?}"
    );
    // In 1Password's own sandbox, as the person.
    const INSIDE: &str = "p=$(pgrep -xo 1password); run0 chroot --userspec=$(id -u):$(id -g) \
                          /proc/$p/root busctl --address=unix:path=/run/dbus/system_bus_socket";
    let (_, lines) = shell.attempt(&format!(
        "{INSIDE} call org.freedesktop.login1 /org/freedesktop/login1 \
             org.freedesktop.login1.Manager ListSessions 2>&1; \
         {INSIDE} call org.freedesktop.systemd1 /org/freedesktop/systemd1 \
             org.freedesktop.systemd1.Manager GetUnit s dbus.service 2>&1"
    ))?;
    // Beside them, run0 says that it asks for a password.
    let answers: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("Call") || l.contains('"'))
        .collect();
    ensure!(
        answers
            == [
                "Call failed: Access denied",
                "Call failed: org.freedesktop.DBus.Error.ServiceUnknown"
            ],
        "1Password reaches more of the system than its recipe says: {lines:?}"
    );
    // As 1Password asks: about itself, by the number it knows itself by.
    shell.capture(
        "p=$(pgrep -xo 1password); t=$(cut -d' ' -f22 /proc/$p/stat); u=$(id -u); \
         n=$(sed -n 's/^NSpid:.*[[:space:]]//p' /proc/$p/status); \
         run0 systemd-run --quiet --collect --unit=ask -p SyslogIdentifier=ask \
             chroot --userspec=$u:$(id -g) /proc/$p/root \
             busctl --timeout=60 --address=unix:path=/run/dbus/system_bus_socket \
             call org.freedesktop.PolicyKit1 \
             /org/freedesktop/PolicyKit1/Authority org.freedesktop.PolicyKit1.Authority \
             CheckAuthorization '(sa{sv})sa{ss}us' unix-process 3 pid u $n start-time t $t \
             uid i $u com.1password.1Password.unlock 0 1 ''",
    )?;
    wait_for_shell_line(shell, |l| {
        l.starts_with("authentication: 1Password | 1Password wants to show your passwords |")
    })?;
    pause::until_still(machine)?;
    super::screen(machine, "one-password-unlock")?;
    until_shell_says(shell, "authentication: allowed", || {
        keys(qmp, &german_presses(SMOKE_PASSWORD)?)
    })?;
    let lines = shell.capture(
        "for i in $(seq 50); do journalctl -b -t ask -o cat | grep . && break; \
             sleep 0.2; [ $i -lt 50 ]; done",
    )?;
    ensure!(
        lines.iter().any(|l| l.starts_with("(bba{ss}) true false")),
        "polkit did not tell 1Password that the password was right: {lines:?}"
    );
    say!(
        "  ok: 1Password can ask for the person's password, by its name, and reaches nothing else of the system"
    );
    Ok(())
}

/// What 1Password needs of the desktop to keep what it holds to itself: it
/// hears that nobody is there, locks with the desktop, and alone may take a
/// password off the clipboard again.
fn uses_the_desktop(shell: &Shell, qmp: &Path) -> Result<()> {
    // The same program at 1Password's own connection: once as any program of
    // the person's, once from within 1Password's unit. It has only to list
    // what it is offered, which it does before anything else.
    const LISTING: u32 = 1;
    let client = format!(
        "WAYLAND_DISPLAY=$XDG_RUNTIME_DIR/beize-apps/1password/wayland-0 \
         /run/t/beize-testclient --seconds {LISTING}"
    );
    // The real 1Password was taken for what it is, too.
    let lines = shell.capture(&format!(
        "journalctl --user -b -o cat -t beize-compositor | \
             found '1password may use the clipboard at any time' | sort -u; \
         echo OUTSIDE $({client} | grep -o ext_data_control_manager_v1 | wc -l); \
         r=$XDG_RUNTIME_DIR; run0 sh -c \"echo \\$\\$ > \
             /sys/fs/cgroup/user.slice/user-1000.slice/app-1password@1000.service/cgroup.procs; \
             export XDG_RUNTIME_DIR=$r; {client}\" > /tmp/inside; \
         echo INSIDE $(grep -o ext_data_control_manager_v1 /tmp/inside | wc -l)"
    ))?;
    for said in [
        "1password may use the clipboard at any time",
        "OUTSIDE 0",
        "INSIDE 1",
    ] {
        ensure!(
            lines.iter().any(|l| l == said),
            "the clipboard at any time is not 1Password's alone: {lines:?}"
        );
    }
    say!(
        "  ok: 1Password may take what it copied off the clipboard, a program that says it is it may not"
    );

    // What it copies is a password, marked as one or not: it goes with the app,
    // the compositor keeps none. The same program copies from within its unit.
    let lines = shell.capture(
        "r=$XDG_RUNTIME_DIR; run0 systemd-run --quiet --collect --unit=unmarked \
             -p SyslogIdentifier=unmarked -E XDG_RUNTIME_DIR=$r \
             -E WAYLAND_DISPLAY=$r/beize-apps/1password/wayland-0 sh -c 'echo 0 > \
             /sys/fs/cgroup/user.slice/user-1000.slice/app-1password@1000.service/cgroup.procs; \
             exec /run/t/beize-testclient --unmarked not-marked'; \
         for i in $(seq 100); do journalctl -b -t unmarked -o cat | grep -q copied && break; \
             sleep 0.2; [ $i -lt 100 ]; done; \
         paste() { systemd-run --user --wait --pipe --quiet /run/t/beize-testclient --paste | \
             sed \"s/^/$1 /\"; }; \
         paste BEFORE; run0 systemctl stop unmarked; paste AFTER",
    )?;
    ensure!(
        ["BEFORE paste: not-marked", "AFTER paste: none"]
            .iter()
            .all(|said| lines.iter().any(|l| l == said)),
        "what 1Password copied should go with it, marked or not: {lines:?}"
    );
    say!("  ok: what 1Password copied goes with it, also without its mark");

    let own = shell.capture("pgrep -xo 1password")?;
    shell.capture(
        "systemd-run --user --quiet --collect --unit=idle -p SyslogIdentifier=idle \
             /run/t/beize-testclient --idle 1500; \
         for i in $(seq 50); do journalctl --user -b -t idle -o cat | grep -q idled && break; \
             sleep 0.2; [ $i -lt 50 ]; done",
    )?;
    keys(qmp, &["shift"])?;
    shell.capture(
        "for i in $(seq 50); do journalctl --user -b -t idle -o cat | grep -q resumed && break; \
             sleep 0.2; [ $i -lt 50 ]; done",
    )?;
    say!("  ok: an app hears that nobody uses the computer, and that somebody does again");

    let lines = shell.capture(&format!("echo BEIZE-SINCE-$({JOURNAL_HERE})"))?;
    let since = lines.iter().find_map(|l| l.strip_prefix("BEIZE-SINCE-"));
    let since = since
        .with_context(|| format!("no time to look from: {lines:?}"))?
        .to_owned();
    keys(qmp, &["meta_l+l"])?;
    lock::lock_screen_shows(shell, &since, 1)?;
    let lines = shell.capture(
        "for i in $(seq 100); do journalctl --user -b -o cat | \
                 found 'beize-app run 1password --lock\\|1password locks too\\|started app-1password@' \
                 | tail -n 2 | grep -q 'started app-1password@' && break; \
             sleep 0.2; [ $i -lt 100 ]; done; \
         journalctl --user -b -o cat -t beize-compositor | found '1password locks too'; \
         pgrep -xo 1password",
    )?;
    ensure!(
        lines.iter().any(|l| l == "1password locks too"),
        "the desktop locked without 1Password: {lines:?}"
    );
    lock::unlock(shell, qmp, &since, 1)?;
    let after = shell.capture(
        "systemctl --user list-units --all --plain --no-legend 'app-1password@*'; pgrep -xo 1password",
    )?;
    ensure!(
        own.last() == after.last(),
        "locked, 1Password did not go on running: {own:?}, {after:?}"
    );
    say!("  ok: 1Password locks when the desktop does");

    // What cannot be told to lock is not left open behind the lock screen.
    shell.capture("rm $XDG_RUNTIME_DIR/beize-apps/1password/s.sock")?;
    keys(qmp, &["meta_l+l"])?;
    lock::lock_screen_shows(shell, &since, 2)?;
    shell.capture(
        "for i in $(seq 100); do pgrep -x 1password > /dev/null || break; \
             sleep 0.2; [ $i -lt 100 ]; done",
    )?;
    lock::unlock(shell, qmp, &since, 2)?;
    say!("  ok: a 1Password that cannot be told is ended when the desktop locks");
    Ok(())
}

/// Crashing with what was typed in its memory, first the process that shows
/// its pages, then all of it, it leaves nothing of that: not in the journal
/// and not on the disk, read as it lies there, with what was deleted. In both
/// ways a program keeps text: without its zeros UTF-16 reads as the other.
/// Its own report of a crash is a line of its log's last messages; memory in
/// it, packed or as it was, would be no readable text or a long word.
fn leaves_nothing(shell: &Shell) -> Result<()> {
    let lines = shell.capture(&format!(
        "kill -SEGV $(pgrep -f '^/opt/1Password/1password --type=renderer'); sleep 2; \
         kill -SEGV $(pgrep -xo 1password) || true; echo papageienprobe > ~/probe; \
         echo papageienbreite | sed 's/./&\\x00/g' >> ~/probe; \
         run0 sh -c 'for i in $(seq 100); do \
                 journalctl -b -o cat | grep -q \"Process [0-9]* (1password) of user\" && break; \
                 sleep 0.2; [ $i -lt 100 ] || echo BEIZE-IN-VAIN; done; \
             journalctl --sync; sync; export LC_ALL=C; \
             echo SAID $(journalctl -b -o cat _COMM=1password | wc -l); \
             echo DUMPS $(ls /var/lib/systemd/coredump | wc -l); \
             echo REPORTS $(find /home /tmp /run /var -name \"*.dmp\" 2>/dev/null | wc -l); \
             find /home -name \"*.1pcrash\" > /run/reports; echo OWN $(wc -l < /run/reports); \
             echo FILLED $(xargs -r grep -laE \"[A-Za-z0-9+/=]{{300}}|[^ -~]\" < /run/reports | wc -l); \
             echo JOURNAL $(journalctl -b -o export | grep -ac \"{FOR_THEM}\"); \
             echo MEMORY $(grep -rla \"{FOR_THEM}\" /tmp /run /dev/shm /var /home 2>/dev/null | wc -l); \
             tr -d \"\\\\000\" < /dev/mapper/root | \
                 grep -aoE \"papageienpro[b]e|papageienbreit[e]|{FOR_THEM}\" > /run/found; \
             echo PROBE $(grep -c probe /run/found); echo WIDE $(grep -c breite /run/found); \
             echo DISK $(grep -c \"{FOR_THEM}\" /run/found)'; rm ~/probe"
    ))?;
    let said = |what: &str| {
        lines
            .iter()
            .find_map(|l| l.strip_prefix(what)?.trim().parse::<usize>().ok())
    };
    // What was written on purpose has to be found, or the search finds nothing.
    ensure!(
        ["PROBE", "WIDE"]
            .iter()
            .all(|w| said(w).is_some_and(|n| n > 0)),
        "the search does not find what lies on the disk: {lines:?}"
    );
    ensure!(
        [
            "SAID", "DUMPS", "REPORTS", "FILLED", "JOURNAL", "MEMORY", "DISK"
        ]
        .iter()
        .all(|w| said(w) == Some(0)),
        "what was typed into 1Password lies outside of it: {lines:?}"
    );
    say!("  ok: nothing typed into 1Password is on the disk or in the journal, though it crashed");
    Ok(())
}

/// Closed as signing out does it, 1Password ends by itself, all of it.
fn ends(shell: &Shell) -> Result<()> {
    let lines = shell.capture(&format!(
        "systemctl --user stop {APP}; \
         for i in $(seq 100); do systemctl is-active -q app-1password@1000.service || break; \
             sleep 0.2; [ $i -lt 100 ]; done; \
         echo LEFT $(pgrep -f ^/opt/1Password/1password | wc -l); \
         run0 journalctl -b -o cat UNIT=app-1password@1000.service | found -iE 'timed out|SIGKILL'"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "LEFT 0")
            && !lines
                .iter()
                .any(|l| l.contains("SIGKILL") || l.contains("timed out")),
        "1Password did not end by itself: {lines:?}"
    );
    say!("  ok: asked to end, 1Password ended, with every process of its own");
    Ok(())
}

/// A desktop with what `test` needs to look at one thing 1Password does.
fn on_a_desktop(
    paths: &Paths,
    installed: &Installed,
    name: &str,
    test: impl FnOnce(&Shell, &Machine, &Path, (usize, usize)) -> Result<()>,
) -> Result<()> {
    let machine = desktop_machine(paths, installed, name)?;
    let shell = desktop_boot(&machine)?;
    let mut journal = JournalOnFailure {
        shell: &shell,
        passed: false,
    };
    let qmp = machine.qmp();
    let screen = screen_size(&machine)?;
    sign_in(&shell, &machine, &qmp)?;
    test(&shell, &machine, &qmp, screen)?;
    journal.passed = true;
    drop(journal);
    shell.stop()?;
    remove_screens(&machine.screens)?;
    machine.remove()
}

pub(in crate::vm::smoke) fn one_password(paths: &Paths, installed: &Installed) -> Result<()> {
    on_a_desktop(
        paths,
        installed,
        "smoke-one-password",
        |shell, machine, qmp, screen| {
            keys(qmp, &["ctrl+alt+t"])?;
            let own = placed(shell, "beize-terminal", 1)?;
            let own = super::brave::wait_for_buttons(machine, own, "terminal")?;
            keys(qmp, &["alt+f4"])?;
            install(shell, APP)?;
            start(shell)?;
            let ((x, y), (w, h)) = placed(shell, APP, 1)?;
            let bar = ((x, y - TITLE_BAR), (w, h));
            let its = super::brave::wait_for_buttons(machine, bar, "one-password")?;
            ensure!(
                its == own,
                "1Password's window buttons are not Beize's: {its:?} instead of {own:?}"
            );
            say!("  ok: 1Password has Beize's title bar");
            reaches_its_server(shell)?;
            type_in(machine, qmp, screen, (x, y))?;
            unlock(shell, machine, qmp)?;
            leaves_nothing(shell)?;
            shell.capture(
            "for i in $(seq 100); do systemctl is-active -q app-1password@1000.service || break; \
                 sleep 0.2; [ $i -lt 100 ]; done",
        )?;
            start(shell)?;
            placed(shell, APP, 2)?;
            uses_the_desktop(shell, qmp)
        },
    )
}

/// Brave cannot put anything in the place of what 1Password listens at.
fn cannot_pose(shell: &Shell) -> Result<()> {
    let (_, lines) = shell.attempt(
        "run0 sh -c 'cd /proc/$(pgrep -xo brave)/root/run/user/1000/open && ls -1 && for f in bus s.sock; do \
                 touch $f.new; mv -f $f $f.old; rm -f 1Password-BrowserSupport.sock; done; ls -1' 2>&1",
    )?;
    let sockets = |l: &&String| l.contains("1Password-BrowserSupport.sock") && !l.contains(' ');
    ensure!(
        lines.iter().filter(sockets).count() == 2
            && lines
                .iter()
                .filter(|l| l.contains("Read-only file system"))
                .count()
                >= 4,
        "Brave can change where 1Password listens: {lines:?}"
    );
    say!("  ok: Brave reaches 1Password's socket and cannot put another in its place");
    Ok(())
}

/// The same 1Password beside Brave: what they may of each other, and what
/// reaches the one from the other.
pub(in crate::vm::smoke) fn one_password_pair(paths: &Paths, installed: &Installed) -> Result<()> {
    on_a_desktop(
        paths,
        installed,
        "smoke-one-password-pair",
        |shell, machine, qmp, screen| {
            install(shell, APP)?;
            install(shell, BROWSER)?;
            shell.capture(&format!(
                "run0 sh -c 'd=/run/systemd/system/app-brave\\\\x2dorigin@.service.d; \
         mkdir -p $d /run/policies/managed; \
         echo {} | base64 -d > /run/policies/managed/test.json; \
         echo [Service] > $d/test.conf; \
         echo BindReadOnlyPaths=/run/policies:/etc/brave/policies >> $d/test.conf; \
         systemctl daemon-reload'",
                util::base64(EXTENSION.as_bytes())
            ))?;
            start(shell)?;
            placed(shell, APP, 1)?;
            super::brave::opened(shell, machine, qmp, screen)?;
            reached(shell)?;
            no_more_than_that(shell)?;
            cannot_pose(shell)?;
            ends(shell)?;
            quick_access(shell, qmp)?;
            opens_a_page(shell, machine, qmp, screen)
        },
    )
}

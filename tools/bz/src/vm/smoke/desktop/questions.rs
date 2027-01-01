//! An app wants to hear the microphone (ADR 0039 §4): it hears silence until
//! the person answers, and what they answer holds as long as it says. The app
//! records from inside its sandbox, over its own sound server; the person
//! answers in the shell's question with the keyboard, and takes it back in the
//! dock's menu. The question's pictures go to `build/gallery/questions`.

use super::gallery::set_dark;
use super::vendor::{SANDBOX, ended, open};
use super::*;

const KEPT: &str = "/var/lib/beize/app-answers/1000/test-app";
const ASKS: &str = "microphone: asking for test-app";
const IN_USE: &str = "in use: test-app microphone";
const NOT_IN_USE: &str = "in use: nothing";
/// The first key goes to "Don't Allow", whichever it is.
const ONCE: [&str; 3] = ["down", "up", "ret"];
const DENY: [&str; 2] = ["down", "ret"];
/// Longer than the question takes no key after it came (Beize UI's `ahead`).
const AHEAD: Duration = Duration::from_millis(900);
/// A second of the sound the app records: 44100 Hz, two channels of 16 bits.
const SECOND: u64 = 44_100 * 4;

/// What the app records, in a file outside its sandbox.
struct Recording<'a> {
    shell: &'a Shell,
    name: &'static str,
}

impl<'a> Recording<'a> {
    fn start(shell: &'a Shell, name: &'static str) -> Result<Recording<'a>> {
        shell.capture(&format!(
            "p=$(systemctl show -P MainPID {SANDBOX}); \
             run0 systemd-run --quiet --collect --unit={name} -p SyslogIdentifier={name} \
                 -p StandardOutput=file:/run/{name} -p StandardError=journal \
                 chroot --userspec=1000:1000 /proc/$p/root \
                 env -i PATH=/usr/bin HOME=/home/smoke XDG_RUNTIME_DIR=/run/user/1000 \
                 timeout 600 /home/smoke/snoop/pacat --raw --latency-msec=50 --record \
                 --device=beize-microphone"
        ))?;
        Ok(Recording { shell, name })
    }

    /// How much came, and how much of the last tenth of a second is sound.
    fn heard(&self) -> Result<(u64, u64)> {
        let Recording { shell, name } = self;
        let lines = shell.capture(&format!(
            "stat -c %s /run/{name}; tail -c {} /run/{name} | tr -d '\\0' | wc -c",
            SECOND / 10
        ))?;
        match lines.iter().map(|l| l.parse()).collect::<Vec<_>>()[..] {
            [Ok(all), Ok(loud)] => Ok((all, loud)),
            _ => bail!("what {name} recorded: {lines:?}"),
        }
    }

    fn until(&self, what: &str, done: impl Fn(u64, u64) -> bool) -> Result<()> {
        let deadline = Instant::now() + DEADLINE;
        loop {
            let (all, loud) = self.heard()?;
            if done(all, loud) {
                return Ok(());
            }
            ensure!(
                Instant::now() < deadline,
                "{} {what}: {all} bytes, {loud} of the last are sound",
                self.name
            );
            pause::look_again(Duration::from_millis(100));
        }
    }

    /// It goes on, and hears nothing.
    fn is_silent(&self) -> Result<()> {
        let (before, _) = self.heard()?;
        self.until("does not go on without an answer", |all, _| {
            all > before + SECOND / 2
        })?;
        let lines = self
            .shell
            .capture(&format!("tr -d '\\0' < /run/{} | wc -c", self.name))?;
        ensure!(
            lines == ["0"],
            "{} heard the microphone without an answer: {lines:?}",
            self.name
        );
        Ok(())
    }

    fn hears(&self) -> Result<()> {
        // What it heard before does not count.
        let (before, _) = self.heard()?;
        self.until("does not hear the microphone it may", |all, loud| {
            all > before + SECOND / 10 && loud > 0
        })
        .with_context(|| {
            let out_here = app_sound::loud(self.shell);
            format!("out here {out_here:?} bytes of a second are sound")
        })
    }

    fn ends(&self) -> Result<()> {
        let deadline = Instant::now() + DEADLINE;
        while self.runs()? {
            ensure!(
                Instant::now() < deadline,
                "{} still records though the person said no",
                self.name
            );
            pause::look_again(Duration::from_millis(100));
        }
        Ok(())
    }

    fn runs(&self) -> Result<bool> {
        let (status, _) = self
            .shell
            .attempt(&format!("systemctl is-active --quiet {}", self.name))?;
        Ok(status == 0)
    }

    fn stop(self) -> Result<()> {
        self.shell
            .capture(&format!("run0 systemctl stop {}", self.name))?;
        Ok(())
    }
}

/// The question comes for a new recording; it is silent meanwhile.
fn asks<'a>(shell: &'a Shell, name: &'static str) -> Result<Recording<'a>> {
    let recording = until_shell_says(shell, ASKS, || Recording::start(shell, name))?;
    recording.is_silent()?;
    pause::on_purpose(AHEAD, "the question takes no key yet");
    Ok(recording)
}

fn kept(shell: &Shell) -> Result<Vec<String>> {
    let (_, lines) = shell.attempt(&format!("cat {KEPT}"))?;
    Ok(lines)
}

/// Until the answer is on the disk: it holds before.
fn until_kept(shell: &Shell, answer: &str) -> Result<()> {
    let deadline = Instant::now() + DEADLINE;
    loop {
        let lines = kept(shell)?;
        if lines.iter().any(|l| l == answer) {
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "the answer is not kept as {answer:?}: {lines:?}"
        );
        pause::look_again(Duration::from_millis(100));
    }
}

/// The app runs, and may ask. Afterwards it may, until it ends.
pub(super) fn asked(shell: &Shell, machine: &Machine, pictures: &Path) -> Result<()> {
    let qmp = &machine.qmp();
    let screen = screen_size(machine)?;
    park(qmp, screen)?;
    let recording = asks(shell, "hears-first")?;
    let shot = |name: &str| -> Result<()> {
        self::screen(machine, "question")?.write_png(&pictures.join(format!("{name}.png")))
    };
    shot("light")?;
    set_dark(shell, qmp, screen, true)?;
    pause::on_purpose(AHEAD, "a picture of the question in the dark");
    shot("dark")?;
    set_dark(shell, qmp, screen, false)?;
    // Return alone says nothing: no button is picked.
    keys(qmp, &["ret"])?;
    recording.is_silent()?;
    until_shell_says(shell, "microphone: test-app: not now", || {
        keys(qmp, &["esc"])
    })?;
    recording.ends()?;
    ensure!(
        kept(shell)?.iter().all(|l| !l.starts_with("microphone")),
        "\"not now\" was kept: {:?}",
        kept(shell)?
    );
    say!(
        "  ok: an app that wants the microphone hears silence; Return says nothing, Escape sends it away"
    );

    // The dialog for a password, over the question and before it.
    const AUTHENTICATION: &str = "polkit asks: org.freedesktop.systemd1.manage-units";
    let dialog = |unit: &str| -> Result<()> {
        until_shell_says(shell, AUTHENTICATION, || {
            shell.capture(&format!(
                "systemd-run --user --quiet --collect --unit={unit} -p SyslogIdentifier={unit} run0 true"
            ))
        })?;
        pause::on_purpose(AHEAD, "the dialog is there");
        Ok(())
    };
    let cancel = || until_shell_says(shell, "authentication: cancelled", || keys(qmp, &["esc"]));
    let recording = asks(shell, "hears-below")?;
    dialog("over-the-question")?;
    cancel()?;
    until_shell_says(shell, "microphone: test-app: not now", || {
        keys(qmp, &["esc"])
    })
    .context("the keyboard did not go back to the question below the dialog")?;
    recording.ends()?;
    dialog("before-the-question")?;
    let asked = shell_mark(shell, ASKS)?;
    let recording = until_shell_says(shell, "microphone: test-app wants to have it: None", || {
        Recording::start(shell, "hears-second")
    })?;
    recording.is_silent()?;
    ensure!(
        !asked.heard()?,
        "an app had Beize ask for it over the dialog for a password"
    );
    cancel()?;
    asked.again()?;
    pause::on_purpose(AHEAD, "the question takes no key yet");
    say!(
        "  ok: a question waits for the dialog for a password, and has the keyboard after one over it"
    );

    ensure!(
        shell_count(shell, IN_USE)? == 0,
        "the bar says that an app hears that waits for its answer"
    );
    let at = Instant::now();
    let took = until_shell_says(shell, IN_USE, || {
        keys(qmp, &ONCE)?;
        recording.hears()?;
        Ok(at.elapsed())
    })?;
    park(qmp, screen)?;
    shot("in-use")?;
    let start = shell.capture(&format!("systemctl show -P InvocationID {SANDBOX}"))?;
    until_kept(shell, &format!("microphone once {}", start[0]))?;
    until_shell_says(shell, NOT_IN_USE, || recording.stop())?;
    // Not asked again.
    let count = shell_count(shell, ASKS)?;
    let recording = Recording::start(shell, "hears-third")?;
    recording.hears()?;
    recording.stop()?;
    ensure!(
        shell_count(shell, ASKS)? == count,
        "the app may hear until it ends, and was asked about again"
    );
    say!(
        "  ok: \"Allow Once\", and the recording that waited hears the microphone ({} ms later at \
         most); the bar says so until it ends",
        took.as_millis()
    );
    Ok(())
}

/// The app ended since: once is over. Then "Don't Allow", and the dock's menu.
pub(super) fn asked_again(shell: &Shell, machine: &Machine) -> Result<()> {
    let qmp = &machine.qmp();
    let screen = screen_size(machine)?;
    open(shell, "asks-again", "")?;
    wait_for_dock(shell, |apps| apps.iter().any(|a| a == "test-app running"))?;
    app_sound::speaks(shell)?;
    let recording = asks(shell, "hears-fourth")?;
    // WirePlumber starts anew: what waits still hears nothing, and asks again.
    until_shell_says(shell, ASKS, || {
        shell.capture("systemctl --user restart wireplumber")?;
        app_sound::speaks(shell)
    })?;
    recording.is_silent()?;
    pause::on_purpose(AHEAD, "the question takes no key yet");
    keys(qmp, &DENY)?;
    recording.ends()?;
    until_kept(shell, "microphone deny")?;
    let asked = shell_count(shell, ASKS)?;
    // Forgotten, the no is a riddle: the next time the person is told.
    pause::on_purpose(
        Duration::from_secs(6),
        "right after the no nobody is told of it",
    );
    const REFUSED: &str = "notification Refused([0-9]*) from Beize: shown";
    let told = session_mark(shell, REFUSED)?;
    let recording = Recording::start(shell, "hears-fifth")?;
    told.again()
        .context("the person was not told why the app hears nothing")?;
    pause::on_purpose(Duration::from_secs(1), "a picture of it, slid in");
    self::screen(machine, "question")?.write_png(&machine.screens.join("refused.png"))?;
    recording.ends()?;
    let (_, loud) = recording.heard()?;
    ensure!(
        loud == 0 && shell_count(shell, ASKS)? == asked,
        "told no for good, the app heard {loud} bytes or was asked about again"
    );
    let told = session_mark(shell, REFUSED)?;
    let tries = session_mark(shell, "microphone: test-app wants to have it: Some(false)")?;
    let recording = Recording::start(shell, "hears-nothing")?;
    tries.again()?;
    recording.ends()?;
    pause::nothing_happens(Duration::from_secs(1));
    ensure!(
        !told.heard()?,
        "an app that goes on trying is told about again and again"
    );
    say!("  ok: the next time it wants to, the person is told that they had said no, once");
    say!(
        "  ok: opened anew it asks again; after \"Don't Allow\" it hears nothing and does not ask"
    );

    // In the dock's menu the person changes it.
    let tile = tile(shell, screen, "test-app")?;
    let switch = || -> Result<()> {
        let menu = shell_menu(shell, "DockMenu open", || right_click(qmp, screen, tile))?;
        until_shell_says(shell, "DockMenu closed", || {
            click(qmp, screen, menu.row("Microphone")?, 1)
        })
    };
    until_shell_says(
        shell,
        "microphone: that it is refused is no longer said",
        switch,
    )?;
    until_kept(shell, "microphone allow")?;
    app_sound::speaks(shell)?;
    let recording = Recording::start(shell, "hears-sixth")?;
    recording.hears()?;
    // WirePlumber starts anew, and with it all it knew.
    shell.capture("systemctl --user restart wireplumber")?;
    app_sound::speaks(shell)?;
    recording.hears()?;
    // Beize cannot keep the no: it holds all the same, and the person is told.
    shell.capture("run0 systemctl stop beize-apps.socket")?;
    let told = session_mark(shell, "notification Answer([0-9]*) from Beize: shown")?;
    switch()?;
    told.again()?;
    recording.ends()?;
    let recording = Recording::start(shell, "hears-seventh")?;
    recording.ends()?;
    ensure!(
        recording.heard()?.1 == 0 && shell_count(shell, ASKS)? == asked,
        "a no that is not kept does not hold"
    );
    shell.capture("run0 systemctl start beize-apps.socket")?;
    for kept in ["microphone allow", "microphone deny"] {
        switch()?;
        until_kept(shell, kept)?;
    }
    park(qmp, screen)?;
    shell.capture("systemctl --user stop asks-again.service")?;
    ended(shell)?;
    say!(
        "  ok: in the dock's menu the person lets it hear, and takes it back while it records, even when that cannot be kept"
    );
    Ok(())
}

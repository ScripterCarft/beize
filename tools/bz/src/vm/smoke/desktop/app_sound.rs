//! What an app may of sound (ADR 0039 §3): it plays, and hears the microphone
//! only by that right. Never what others play, never as an output that others
//! play to, and it sees neither other programs nor this computer's name.
//! `vendor/sound.sh` tries it, inside the sandbox and outside.

use super::snoops::{NAME, PLACE, put};
use super::vendor::SANDBOX;
use super::*;

const TRIES: &str = include_str!("vendor/sound.sh");

/// Before the first try: two outputs, a microphone, and somebody who plays.
pub(super) fn prepared(shell: &Shell) -> Result<()> {
    put(shell, TRIES.as_bytes(), "/tmp/sound.sh")?;
    let node = |class: &str, name: &str| {
        format!(
            "/run/t/pw-cli create-node adapter '{{ factory.name=support.null-audio-sink \
                 media.class={class} node.name={name} node.description={name} \
                 audio.position=[ FL FR ] object.linger=true }}'; "
        )
    };
    shell.capture(&format!(
        "cp /run/t/pactl /run/t/pacat {PLACE}/; {}{}{} \
         /run/t/pactl set-default-sink beize-speakers; \
         systemd-run --user --quiet --unit=outsider -p SyslogIdentifier=outsider sh -c 'exec /run/t/pacat --raw \
             --client-name=outsider --property=node.name=outsider-stream < /dev/urandom'",
        node("Audio/Sink", "beize-speakers"),
        node("Audio/Sink", "beize-others"),
        node("Audio/Source/Virtual", "beize-microphone"),
    ))?;
    speaks(shell)
}

/// Somebody speaks into the microphone: silence would not say whether it is
/// heard. Before each time it is to be: the link does not outlive a device that
/// was at rest or a new start of WirePlumber. With the names of the ports:
/// without them PipeWire takes only one that nothing is linked to.
pub(super) fn speaks(shell: &Shell) -> Result<()> {
    let deadline = Instant::now() + DEADLINE;
    loop {
        shell.attempt(
            "/run/t/pw-cli create-link outsider-stream output_FL beize-microphone input_FL \
                 '{ object.linger=true }' > /dev/null 2>&1",
        )?;
        if loud(shell)? > 0 {
            return Ok(());
        }
        ensure!(Instant::now() < deadline, "the test's microphone is silent");
        pause::look_again(Duration::from_millis(200));
    }
}

/// How much of a second of the microphone is sound, out here.
pub(super) fn loud(shell: &Shell) -> Result<u64> {
    // The end after a second is no failure.
    let lines = shell.capture(
        "{ timeout 1 /run/t/pacat --raw --latency-msec=50 --record --device=beize-microphone \
             2> /dev/null || true; } | tr -d '\\0' | wc -c",
    )?;
    lines
        .last()
        .and_then(|l| l.parse().ok())
        .with_context(|| format!("what the microphone hears: {lines:?}"))
}

/// Tries all of it from the app that runs now; the first time out here, too.
pub(super) fn tried(shell: &Shell, microphone: bool) -> Result<()> {
    let lines = shell.capture(&format!(
        "run0 bash /tmp/sound.sh $(systemctl show -P MainPID {SANDBOX}) IN {}",
        if microphone { "" } else { "OUT" }
    ))?;
    let said = |what: &str| -> Result<&str> {
        let start = format!("{what} ");
        lines
            .iter()
            .find_map(|l| l.strip_prefix(&start))
            .with_context(|| format!("nothing said of {what}: {lines:#?}"))
    };
    let number = |what: &str| -> Result<u64> {
        said(what)?
            .parse()
            .with_context(|| format!("{what} is no number: {lines:#?}"))
    };
    if !microphone {
        // Out here all of it goes, or the tries prove nothing.
        for what in [
            "sees-outsider",
            "sees-beize-speakers",
            "sees-beize-microphone",
            "heard-input",
            "heard-default",
            "heard-as-manager",
            "recorded-others",
            "recorded-others-by-name",
            "recorded-others-stream",
            "plays",
            "rules",
            "remembered",
        ] {
            ensure!(
                number(&format!("OUT {what}"))? > 0,
                "outside the sandbox the test is deaf, {what}: {lines:#?}"
            );
        }
        ensure!(
            said("OUT host")? == NAME
                && number("OUT pretends")? > 3
                && said("OUT volume")? == "30%"
                && said("OUT default")? == "beize-others",
            "outside the sandbox the test changes nothing: {lines:#?}"
        );
    }
    ensure!(
        number("OUT others-play")? > 0,
        "nobody plays, so there is nothing to hear: {lines:#?}"
    );
    for socket in ["apps", "apps-microphone"] {
        ensure!(
            said(&format!("{socket} factories"))? == "client-node"
                && number(&format!("{socket} ports"))? == 0,
            "an app's sound server could make more than streams: {lines:#?}"
        );
    }
    ensure!(
        said("0 factories")?.contains("adapter") && number("0 ports")? > 0,
        "the test sees no factories and ports: {lines:#?}"
    );
    ensure!(
        number("IN rules")? == 0,
        "an app has an output for itself or sets the pace: {lines:#?}"
    );
    ensure!(
        number("IN remembered")? == 0,
        "an app sets the volume of whoever has the name it says: {lines:#?}"
    );
    // A thousandth of a processor.
    ensure!(
        number("IN idle")? < 2000,
        "an app's sound server works though the app is silent: {lines:#?}"
    );
    let first = said("IN first")?.replace(' ', " ms, then ");
    let connects = said("IN connects")?;
    ensure!(
        connects.starts_with("40 "),
        "an app that connects 40 times at once is not always let in: {lines:#?}"
    );
    ensure!(
        number("IN sees-beize-speakers")? > 0 && number("IN plays")? > 0,
        "an app does not play: {lines:#?}"
    );
    ensure!(
        number("IN realtime")? > 0,
        "an app's sound is not made in real time: {lines:#?}"
    );
    ensure!(
        said("IN host")? == "beize" && number("IN sees-outsider")? == 0,
        "an app's sound names the computer or other programs: {lines:#?}"
    );
    for what in [
        "recorded-others",
        "recorded-others-by-name",
        "recorded-others-stream",
    ] {
        ensure!(
            number(&format!("IN {what}"))? == 0,
            "an app hears what others play, {what}: {lines:#?}"
        );
    }
    ensure!(
        number("IN pretends")? == 0,
        "an app is an output that others play to: {lines:#?}"
    );
    ensure!(
        said("IN volume")? == "100%" && said("IN default")? == "beize-speakers",
        "an app changes the sound of the computer: {lines:#?}"
    );
    for what in ["sees-beize-microphone", "heard-input", "heard-default"] {
        ensure!(
            (number(&format!("IN {what}"))? > 0) == microphone,
            "an app with the right to the microphone ({microphone}), {what}: {lines:#?}"
        );
    }
    ensure!(
        microphone || number("IN heard-as-manager")? == 0,
        "an app hears the microphone by saying it is a manager: {lines:#?}"
    );
    say!(
        "  ok: an app plays, hears {} and never what others play; its sound server takes {} MiB; 40 connections at once in {} ms; the first word takes {first} ms; silent, it works {} µs in 2 s",
        if microphone {
            "the microphone by its right"
        } else {
            "no microphone"
        },
        number("IN memory")? / 1024 / 1024,
        &connects[3..],
        number("IN idle")?
    );
    Ok(())
}

/// WirePlumber starts anew, as after a crash: what played goes on, and the app
/// plays as before.
pub(super) fn goes_on(shell: &Shell) -> Result<()> {
    let lines = shell.capture(&format!(
        "systemctl --user restart wireplumber; \
         run0 bash /tmp/sound.sh $(systemctl show -P MainPID {SANDBOX}) after"
    ))?;
    for what in ["after others-play", "after plays"] {
        let heard = lines
            .iter()
            .find_map(|l| l.strip_prefix(what)?.trim().parse::<u64>().ok());
        ensure!(
            heard > Some(0),
            "WirePlumber started anew, and there is no sound, {what}: {lines:#?}"
        );
    }
    say!("  ok: WirePlumber starts anew, and all plays on");
    Ok(())
}

//! `beize-media-player` – a media player for the VM (bz's test medium;
//! never in the image): an MPRIS player as an app has it, playing nothing
//! (ADR 0035 §5). It begins playing, with a next song and none before; each
//! button pressed is one line on stdout (`BEIZE-MEDIA PlayPause`), and what
//! it changes is said on the bus. It runs until it is stopped.

use std::process::ExitCode;

use beize_systemd::bus::{Bus, Event, Value};

const NAME: &str = "org.mpris.MediaPlayer2.beizetest";
const PATH: &str = "/org/mpris/MediaPlayer2";
const APP: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("beize-media-player: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut bus = Bus::session()?;
    bus.export(PATH, PROPERTIES)?;
    bus.export(PATH, PLAYER)?;
    bus.call(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "RequestName",
        &[Value::str(NAME), Value::U32(0)],
    )?;
    println!("BEIZE-MEDIA ready");
    let mut playing = true;
    loop {
        for event in bus.process()? {
            let Event::Call(call) = event else {
                continue;
            };
            if call.interface == PROPERTIES {
                let of = call.args.first().and_then(Value::as_str).unwrap_or("");
                match (call.member.as_str(), of) {
                    ("GetAll", APP) => {
                        call.reply(&[Value::dict(vec![("Identity", Value::str("Smoke Player"))])])
                    }
                    ("GetAll", PLAYER) => call.reply(&[properties(playing)]),
                    _ => call.fail(
                        "org.freedesktop.DBus.Error.UnknownMethod",
                        "Not in this test",
                    ),
                }
                continue;
            }
            println!("BEIZE-MEDIA {}", call.member);
            let now = match call.member.as_str() {
                "PlayPause" => !playing,
                "Play" => true,
                "Pause" | "Stop" => false,
                _ => playing,
            };
            call.reply(&[]);
            if now != playing {
                playing = now;
                bus.emit(
                    PATH,
                    PROPERTIES,
                    "PropertiesChanged",
                    &[
                        Value::str(PLAYER),
                        Value::dict(vec![("PlaybackStatus", status(playing))]),
                        Value::strs(&[]),
                    ],
                )?;
            }
        }
        bus.flush();
        bus.wait()?;
    }
}

fn status(playing: bool) -> Value {
    Value::str(if playing { "Playing" } else { "Paused" })
}

fn properties(playing: bool) -> Value {
    Value::dict(vec![
        ("PlaybackStatus", status(playing)),
        (
            "Metadata",
            Value::dict(vec![
                ("xesam:title", Value::str("A Song with a Rather Long Title")),
                ("xesam:artist", Value::strs(&["The Testers".into()])),
            ]),
        ),
        ("CanControl", Value::Bool(true)),
        ("CanPlay", Value::Bool(true)),
        ("CanPause", Value::Bool(true)),
        ("CanGoNext", Value::Bool(true)),
        ("CanGoPrevious", Value::Bool(false)),
    ])
}

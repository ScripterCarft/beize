//! `beize-camera-asker` – an app that asks for the camera, for the VM (bz's test
//! medium; never in the image): it asks xdg-desktop-portal as browsers do (ADR
//! 0039 §4) and becomes a program that has the connection to PipeWire it was
//! given as its standard input. Run in an app's sandbox, it is that app.
//!
//!     beize-camera-asker PROGRAM [ARGUMENT]...

use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode};

use beize_systemd::bus::{Bus, Event, Value};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const OBJECT: &str = "/org/freedesktop/portal/desktop";
const CAMERA: &str = "org.freedesktop.portal.Camera";
const REQUEST: &str = "org.freedesktop.portal.Request";

fn main() -> ExitCode {
    let e = run();
    println!("ASKER {e}");
    ExitCode::FAILURE
}

/// Comes back only with what went wrong.
fn run() -> String {
    match asked() {
        Ok(mut program) => program.exec().to_string(),
        Err(e) => e,
    }
}

fn asked() -> Result<Command, String> {
    let mut args = std::env::args().skip(1);
    let program = args.next().ok_or("what to start?")?;
    let mut bus = Bus::session()?;
    bus.add_match(&format!(
        "type='signal',sender='{PORTAL}',interface='{REQUEST}',member='Response'"
    ))?;
    let token = Value::dict(vec![("handle_token", Value::str("asker"))]);
    bus.call(PORTAL, OBJECT, CAMERA, "AccessCamera", &[token])?;
    let code = loop {
        let answer = bus.process()?.into_iter().find_map(|event| match event {
            Event::Signal(signal) if signal.member == "Response" => signal.args[0].as_u64(),
            _ => None,
        });
        match answer {
            Some(answer) => break answer,
            None => bus.wait()?,
        }
    };
    println!("ANSWER {code}");
    let given = bus.call_for_fd(
        (PORTAL, OBJECT, CAMERA),
        "OpenPipeWireRemote",
        &[Value::dict(vec![])],
    )?;
    let mut command = Command::new(program);
    command.args(args).stdin(given);
    Ok(command)
}

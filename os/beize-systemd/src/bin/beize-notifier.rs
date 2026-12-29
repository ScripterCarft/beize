//! `beize-notifier` – an app that sends notifications, for the VM (bz's test
//! medium; never in the image): as every app on the session bus (ADR 0040).
//! It claims to be another, and to matter most. Run in an app's sandbox, it
//! is that app. It says what it hears.
//!
//!     beize-notifier send TITLE TEXT ORIGIN [BUTTON…]
//!
//! A button called "Reply" asks for an answer.
//!
//!     beize-notifier close NUMBER
//!     beize-notifier listen

use std::process::ExitCode;

use beize_systemd::bus::{Bus, Event, Value};
use beize_systemd::notify::{NAME, REPLY};

const PATH: &str = "/org/freedesktop/Notifications";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            println!("NOTIFIER {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut bus = Bus::session()?;
    let (what, args) = args.split_first().ok_or("what to do?")?;
    bus.add_match(&format!("type='signal',interface='{NAME}'"))?;
    match (what.as_str(), args) {
        ("listen", _) => println!("LISTENS"),
        ("close", [id]) => {
            let id = id.parse().map_err(|_| "no number")?;
            bus.call(NAME, PATH, NAME, "CloseNotification", &[Value::U32(id)])?;
            println!("CLOSED");
            return Ok(());
        }
        ("send", [title, text, origin, labels @ ..]) => {
            let mut actions = vec!["default".to_owned(), String::new()];
            for (i, label) in labels.iter().enumerate() {
                let key = if label == "Reply" {
                    REPLY.to_owned()
                } else {
                    i.to_string()
                };
                actions.extend([key, label.clone()]);
            }
            let mut hints = vec![
                ("urgency", Value::Byte(2)),
                ("desktop-entry", Value::str("beize-terminal")),
            ];
            if !origin.is_empty() {
                hints.push(("x-kde-origin-name", Value::str(origin)));
            }
            let sent = [
                Value::str("Beize"),
                Value::U32(0),
                Value::str("beize-terminal"),
                Value::str(title),
                Value::str(text),
                Value::strs(&actions),
                Value::dict(hints),
                // Never to go.
                Value::I32(0),
            ];
            let reply = bus.call(NAME, PATH, NAME, "Notify", &sent)?;
            let id = reply.first().and_then(Value::as_u64).ok_or("no number")?;
            println!("SENT {id}");
        }
        _ => return Err(format!("not known: {what}")),
    }
    loop {
        for event in bus.process()? {
            let Event::Signal(signal) = event else {
                continue;
            };
            let args: Vec<String> = signal.args.iter().map(said).collect();
            println!("{} {}", signal.member, args.join(" "));
            if signal.member == "NotificationClosed" && what == "send" {
                return Ok(());
            }
        }
        bus.wait()?;
    }
}

fn said(value: &Value) -> String {
    match (value.as_u64(), value.as_str()) {
        (Some(number), _) => number.to_string(),
        // A token is a secret, and another each time.
        (_, Some(text)) if text.len() > 20 => "(long)".to_owned(),
        (_, Some(text)) => text.to_owned(),
        _ => "?".to_owned(),
    }
}

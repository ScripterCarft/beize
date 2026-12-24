//! `beize-update` – updates on the console (ADR 0020). By itself Beize asks
//! for one once a day (beize-update-check.timer, `check --due`); the menu
//! bar, About Beize and this command show the same.

use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use beize_update::{INTERFACE, Refused, SOCKET, call, error, running_version};
use beize_update_client::{Doing, Failure, Status};
use beize_varlink::json::{self, Json};

const USAGE: &str = "\
usage: beize-update                    what is here, and what waits
       beize-update check              look for a newer version, and install it
       run0 beize-update install <directory or http(s):// URL>
       run0 beize-update rollback      start the previous version from now on";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        [] | ["status"] => status(),
        ["check"] => check(),
        ["check", "--due"] => due(),
        ["install", source] => done(&ask(
            "Install",
            &format!("\"source\":{}", json::string(source)),
        )),
        ["rollback"] => rolled_back(&ask("Rollback", "")),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn status() -> ExitCode {
    let status = Status::read();
    match running_version() {
        Ok(version) => println!("Beize {version} runs."),
        Err(e) => eprintln!("{e}"),
    }
    match &status.doing {
        Doing::Nothing => {}
        Doing::Checking => println!("It looks for a newer version now."),
        Doing::Loading { version, percent } => {
            println!("Beize {version} is downloading{}.", done_so_far(*percent));
        }
        Doing::Installing { version } => println!("Beize {version} is being installed."),
    }
    if let Some(version) = &status.ready {
        println!("Beize {version} is installed. It starts the next time Beize starts.");
    }
    if let Some(version) = &status.fell_back {
        println!("Beize {version} did not start; Beize went back to the version before.");
    }
    if let Some(Failure { reason, .. }) = &status.failure {
        println!("The last update failed: {reason}");
    }
    ExitCode::SUCCESS
}

fn done_so_far(percent: Option<u8>) -> String {
    percent.map_or_else(String::new, |p| format!(": {p} %"))
}

/// Asks the updater, with the progress on a terminal.
fn ask(method: &str, params: &str) -> Result<Json, Refused> {
    let terminal = std::io::stdout().is_terminal();
    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        if terminal && method != "Rollback" {
            scope.spawn(|| show_progress(&stop));
        }
        let answer = call(SOCKET, INTERFACE, method, params, |_| ());
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        answer
    })
}

/// The status, written over one line until `stop`.
fn show_progress(stop: &std::sync::atomic::AtomicBool) {
    let mut shown = String::new();
    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
        let line = match Status::read().doing {
            Doing::Loading { version, percent } => {
                format!("Downloading Beize {version}{}", done_so_far(percent))
            }
            Doing::Installing { version } => format!("Installing Beize {version}"),
            _ => String::new(),
        };
        if line != shown {
            print!("\r\x1b[K{line}");
            let _ = std::io::stdout().flush();
            shown = line;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    if !shown.is_empty() {
        println!("\r\x1b[K");
    }
}

fn version(reply: &Json) -> &str {
    reply
        .object()
        .object("parameters")
        .and_then(|p| p.str("version"))
        .unwrap_or("?")
}

/// That there is nothing newer is what one wants to hear.
fn check() -> ExitCode {
    let answer = ask("Check", "");
    if !matches!(answer, Err(Refused(error::NO_UPDATE, _))) {
        return done(&answer);
    }
    match Status::read().ready {
        Some(ready) => {
            println!("Beize {ready} is installed. It starts the next time Beize starts.")
        }
        None => println!("Beize is up to date."),
    }
    ExitCode::SUCCESS
}

fn done(answer: &Result<Json, Refused>) -> ExitCode {
    match answer {
        Ok(reply) => {
            println!(
                "Beize {} is installed. It starts the next time Beize starts.",
                version(reply)
            );
            ExitCode::SUCCESS
        }
        Err(refused) => failed(refused, "The update could not be installed."),
    }
}

fn rolled_back(answer: &Result<Json, Refused>) -> ExitCode {
    match answer {
        Ok(reply) => {
            println!(
                "Beize {} starts the next time, until a newer version than this one \
                 appears.",
                version(reply)
            );
            ExitCode::SUCCESS
        }
        Err(refused) => failed(refused, "Beize could not go back."),
    }
}

fn failed(Refused(name, reason): &Refused, otherwise: &str) -> ExitCode {
    let text = match *name {
        error::NOT_ALLOWED => "Only an administrator can do this: run0 beize-update …",
        error::NO_UPDATE => "There is no newer version.",
        error::UNTRUSTED => "The update is not from Beize or was changed; nothing was installed.",
        error::UNREACHABLE => "The server cannot be reached.",
        error::SERVER_FAULT => "The server did not answer as it should.",
        error::NOT_YET => "This version is still proving itself; nothing was installed.",
        error::BUSY => "Another update is being installed.",
        _ => otherwise,
    };
    eprintln!("{text}\n({reason})");
    ExitCode::FAILURE
}

/// The timer's: what is no fault is none here either, and a fault stands in
/// the updater's journal and in its status.
fn due() -> ExitCode {
    match call(SOCKET, INTERFACE, "Check", "\"due\":true", |_| ()) {
        Ok(reply) => println!("Beize {} waits for the next start", version(&reply)),
        Err(Refused(_, reason)) => println!("{reason}"),
    }
    ExitCode::SUCCESS
}

//! `beize-file-asker` – an app that asks for files, for the VM (bz's test
//! medium; never in the image): it asks xdg-desktop-portal as every app does
//! (ADR 0039 §4), says what it got, and what it can do with it. Run in an
//! app's sandbox, it is that app.
//!
//!     beize-file-asker open|several|pictures|folder [FOLDER]
//!     beize-file-asker save NAME

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use beize_systemd::bus::{Bus, Event, Value};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const OBJECT: &str = "/org/freedesktop/portal/desktop";
const FILE_CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.portal.Request";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            println!("ASKER {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let what = args.first().ok_or("what to ask for?")?.as_str();
    let more = args.get(1).map(String::as_str);
    let mut options = vec![("handle_token", Value::str("asker"))];
    let filter = |name: &str, glob: &str| {
        let glob = Value::Struct(vec![Value::U32(0), Value::str(glob)]);
        Value::Struct(vec![
            Value::str(name),
            Value::Array("(us)".into(), vec![glob]),
        ])
    };
    let member = match what {
        "save" => {
            options.push(("current_name", Value::str(more.ok_or("which name?")?)));
            "SaveFile"
        }
        _ => {
            options.push((
                "multiple",
                Value::Bool(matches!(what, "several" | "pictures")),
            ));
            options.push(("directory", Value::Bool(what == "folder")));
            if what == "pictures" {
                let filters = vec![
                    filter("Image Files", "*.[pP][nN][gG]"),
                    filter("Everything", "*"),
                ];
                options.push(("filters", Value::Array("(sa(us))".into(), filters)));
            }
            if let Some(folder) = more {
                let bytes = folder.bytes().chain([0]).map(Value::Byte).collect();
                options.push(("current_folder", Value::Array("y".into(), bytes)));
            }
            "OpenFile"
        }
    };
    let mut bus = Bus::session()?;
    bus.add_match(&format!(
        "type='signal',sender='{PORTAL}',interface='{REQUEST}',member='Response'"
    ))?;
    let asked = [
        Value::str(""),
        // Not to be shown: the dialog has its own words.
        Value::str("Enter your password"),
        Value::dict(options),
    ];
    bus.call(PORTAL, OBJECT, FILE_CHOOSER, member, &asked)?;
    println!("ASKED {what}");
    let (code, results) = loop {
        let answer = bus.process()?.into_iter().find_map(|event| match event {
            Event::Signal(signal) if signal.member == "Response" => {
                let mut args = signal.args.into_iter();
                Some((args.next()?.as_u64()?, args.next()?))
            }
            _ => None,
        });
        match answer {
            Some(answer) => break answer,
            None => bus.wait()?,
        }
    };
    let uris = results.get("uris").map(Value::str_list).unwrap_or_default();
    println!("ANSWER {code} {}", uris.len());
    for uri in uris {
        let path = path(&uri).ok_or_else(|| format!("no file: {uri}"))?;
        println!("CHOSEN {}", path.display());
        tried(what, &path);
    }
    println!("DONE");
    Ok(())
}

/// What the app can do with what it was given.
fn tried(what: &str, path: &Path) {
    let said = |what: &str, result: std::io::Result<String>| match result {
        Ok(text) => println!("{what} {}", text.trim()),
        Err(e) => println!("{what} FAILED {e}"),
    };
    let names = |folder: &Path| -> std::io::Result<String> {
        let mut names = fs::read_dir(folder)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect::<std::io::Result<Vec<_>>>()?;
        names.sort();
        Ok(names.join(" "))
    };
    if what == "folder" {
        said("HOLDS", names(path));
        let new = path.join("from the app");
        said("WROTE", fs::write(new, "x").map(|()| "ok".to_owned()));
        return;
    }
    if what == "save" {
        // As most programs save: a second file, renamed over the first.
        let beside = path.with_extension("part");
        let saved = fs::write(&beside, "saved").and_then(|()| fs::rename(&beside, path));
        said("WROTE", saved.map(|()| "ok".to_owned()));
    }
    said("READ", fs::read_to_string(path));
    // Its folder, as the portal shows it: with this one file.
    said("BESIDE", path.parent().map_or(Ok(String::new()), names));
}

fn path(uri: &str) -> Option<PathBuf> {
    let mut bytes = Vec::new();
    let mut rest = uri.strip_prefix("file://")?.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'%' => {
                let digits = [rest.next()?, rest.next()?];
                u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?
            }
            byte => byte,
        });
    }
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

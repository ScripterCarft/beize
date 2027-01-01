//! `beize-bluetooth-peer` – the other side of a Bluetooth pairing in the
//! VM (bz's test medium; never in the image): what BlueZ' own functional
//! test has on its second host (`test_agent_pair_bredr`). The smoke test's
//! two virtual controllers share one bluetoothd, and BlueZ asks an agent
//! one thing at a time, so the shell's agent cannot answer for both sides.
//!
//! `beize-bluetooth-peer <adapter>` makes the adapter pairable and visible,
//! registers an agent that can show a code and say yes (DisplayYesNo) as
//! the default one – BlueZ asks it for the pairings a device begins –, and
//! says yes to everything it is asked, one line each on stdout:
//! `BEIZE-PEER confirm 123456`, `BEIZE-PEER authorize-service <uuid>`. It
//! runs until it is stopped.
//!
//! `beize-bluetooth-peer <adapter> <file>` is a stranger's device: it searches
//! until it knows the computer (`BEIZE-PEER found`) and begins the pairing
//! once `file` is there. Its agent is not the default one, so the computer's
//! own, the shell's, is asked about it.

use std::process::ExitCode;

use std::time::Duration;

use beize_systemd::bus::{Bus, Event, Value, Wait};

const AGENT_PATH: &str = "/io/beize/Test/BluetoothPeer";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("beize-bluetooth-peer: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The first device `adapter` knows: of the test's two, the other.
fn found(bus: &Bus, adapter: &str) -> Result<Option<String>, String> {
    let objects = bus
        .call(
            "org.bluez",
            "/",
            "org.freedesktop.DBus.ObjectManager",
            "GetManagedObjects",
            &[],
        )
        .map_err(|e| format!("GetManagedObjects: {e}"))?;
    let of = format!("{adapter}/dev_");
    Ok(objects
        .first()
        .and_then(|all| {
            all.entries()
                .filter_map(|(path, _)| path.as_str())
                .find(|p| p.starts_with(&of) && !p[of.len()..].contains('/'))
        })
        .map(str::to_owned))
}

fn run() -> Result<(), String> {
    let adapter = std::env::args()
        .nth(1)
        .ok_or("usage: beize-bluetooth-peer <adapter path> [<file>]")?;
    let begins = std::env::args().nth(2);
    let mut bus = Bus::system()?;
    bus.export(AGENT_PATH, "org.bluez.Agent1")?;
    let manager = ("org.bluez", "/org/bluez", "org.bluez.AgentManager1");
    let call = |bus: &Bus, to: (&str, &str, &str), member: &str, args: &[Value]| {
        bus.call(to.0, to.1, to.2, member, args)
            .map(|_| ())
            .map_err(|e| format!("{member}: {e}"))
    };
    call(
        &bus,
        manager,
        "RegisterAgent",
        &[Value::path(AGENT_PATH), Value::str("DisplayYesNo")],
    )?;
    if let Some(file) = &begins {
        let us = ("org.bluez", adapter.as_str(), "org.bluez.Adapter1");
        call(&bus, us, "StartDiscovery", &[])?;
        let computer = loop {
            if let Some(path) = found(&bus, &adapter)? {
                break path;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        call(&bus, us, "StopDiscovery", &[])?;
        println!("BEIZE-PEER found");
        while !std::path::Path::new(file).exists() {
            std::thread::sleep(Duration::from_millis(50));
        }
        let to = ("org.bluez", computer.as_str(), "org.bluez.Device1");
        bus.call_async(to, "Pair", &[], Wait::Service)?;
    } else {
        call(
            &bus,
            manager,
            "RequestDefaultAgent",
            &[Value::path(AGENT_PATH)],
        )?;
        for name in ["Pairable", "Discoverable"] {
            call(
                &bus,
                ("org.bluez", &adapter, "org.freedesktop.DBus.Properties"),
                "Set",
                &[
                    Value::str("org.bluez.Adapter1"),
                    Value::str(name),
                    Value::variant(Value::Bool(true)),
                ],
            )?;
        }
    }
    println!("BEIZE-PEER ready on {adapter}");
    loop {
        for event in bus.process()? {
            let call = match event {
                Event::Call(call) => call,
                Event::Reply { result, .. } => {
                    let how = result.map_or_else(|e| e.to_string(), |_| "paired".to_owned());
                    println!("BEIZE-PEER ended: {how}");
                    continue;
                }
                Event::Signal(_) => continue,
            };
            let number = |i: usize| call.args.get(i).and_then(Value::as_u64).unwrap_or(0);
            match call.member.as_str() {
                "RequestConfirmation" => println!("BEIZE-PEER confirm {:06}", number(1)),
                "RequestAuthorization" => println!("BEIZE-PEER authorize"),
                "AuthorizeService" => println!(
                    "BEIZE-PEER authorize-service {}",
                    call.args.get(1).and_then(Value::as_str).unwrap_or("")
                ),
                "Cancel" | "Release" => println!("BEIZE-PEER {}", call.member.to_lowercase()),
                other => {
                    println!("BEIZE-PEER refused {other}");
                    call.fail("org.bluez.Error.Rejected", "Not in this test");
                    continue;
                }
            }
            call.reply(&[]);
        }
        bus.flush();
        bus.wait()?;
    }
}

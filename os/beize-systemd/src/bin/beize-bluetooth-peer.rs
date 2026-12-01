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

use std::process::ExitCode;

use beize_systemd::bus::{Bus, Event, Value};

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

fn run() -> Result<(), String> {
    let adapter = std::env::args()
        .nth(1)
        .ok_or("usage: beize-bluetooth-peer <adapter path>")?;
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
    println!("BEIZE-PEER ready on {adapter}");
    loop {
        for event in bus.process()? {
            let Event::Call(call) = event else {
                continue;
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

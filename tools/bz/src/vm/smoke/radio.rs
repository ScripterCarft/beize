//! Bluetooth and Wi-Fi (ADR 0035) with the kernel's test devices, the way
//! BlueZ and iwd test themselves: virtual Bluetooth controllers over
//! `hci_vhci` (BlueZ' btvirt) and two Wi-Fi radios over `mac80211_hwsim`.
//!
//! Without the hardware nothing of either runs. With it, systemd's udev rule
//! wakes bluetoothd and iwd's rule starts iwd. bluetoothd powers the
//! adapters, and PipeWire's Bluetooth plugin (in WirePlumber) registers
//! A2DP and the headset profile with SBC, AAC and LC3. One radio becomes an
//! access point; the other signs in with a saved network and gets its
//! address from networkd behind the cable (route metric 600 against 100).
//!
//! Pairing two controllers needs an agent that stays connected to BlueZ
//! while it discovers; the shell becomes that agent (ADR 0035 §5, step 4),
//! and its test pairs them.

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use super::desktop::{shell_count, wait_for_shell_count};
use crate::say;
use crate::vm::console::{SMOKE_PASSWORD, german_presses, keys};
use crate::vm::debug::Shell;

/// What root does once, in the same run0 call that mounts the test medium:
/// two Bluetooth controllers from btvirt (on the test medium), a DHCP
/// server for whichever radio becomes an access point (in /run, only for
/// this boot), the two radios, and the first of them made an access point
/// (`wifi-access-point`, root's: only beize-wireless may call iwd).
pub(super) const ROOT_SETUP: &str = r#"modprobe hci_vhci && systemd-run --quiet --unit=beize-btvirt /run/t/btvirt -l2 && mkdir -p /run/systemd/network && printf "%s\n" "[Match]" "WLANInterfaceType=ap" "[Network]" "Address=192.168.77.1/24" "DHCPServer=yes" > /run/systemd/network/10-smoke-ap.network && networkctl reload && modprobe mac80211_hwsim radios=2 && systemd-run --quiet --unit=beize-smoke-ap /run/t/wifi-access-point beize-smoke beize-smoke-wlan"#;

/// The SSID of the access point.
const SSID: &str = "beize-smoke";

/// The units that should warn about nothing.
pub(super) const UNITS: [&str; 2] = ["bluetooth.service", "iwd.service"];

/// Before the hardware exists, nothing of Bluetooth or Wi-Fi runs.
pub(super) fn nothing_without_hardware(shell: &Shell) -> Result<()> {
    let (_, lines) = shell.capture("systemctl is-active bluetooth.service iwd.service")?;
    ensure!(
        lines == ["inactive", "inactive"],
        "without Bluetooth or Wi-Fi hardware, bluetoothd and iwd should not run: {lines:?}"
    );
    Ok(())
}

/// bluetoothd comes with the controllers and powers them; PipeWire's
/// Bluetooth plugin registers its audio profiles with it and has its three
/// codecs.
pub(super) fn bluetooth(shell: &Shell) -> Result<()> {
    let (_, lines) = shell.capture(
        "adapters() { busctl tree org.bluez --list 2>/dev/null | grep -E '^/org/bluez/hci[0-9]+$'; }; \
         for i in $(seq 300); do [ \"$(adapters | wc -l)\" = 2 ] && break; sleep 0.2; done; \
         systemctl is-active bluetooth.service; \
         for a in $(adapters); do echo \"BEIZE-ADAPTER $a $(busctl get-property org.bluez $a \
         org.bluez.Adapter1 Powered)\"; done",
    )?;
    let adapters: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("BEIZE-ADAPTER "))
        .collect();
    ensure!(
        lines.iter().any(|l| l == "active")
            && adapters.len() == 2
            && adapters.iter().all(|l| l.ends_with(" b true")),
        "bluetoothd should run with both virtual controllers, powered: {lines:?}"
    );
    say!("  ok: the Bluetooth controllers woke bluetoothd, which powered both");

    // A2DP source and sink and the headset profile's two roles (HFP), as
    // BlueZ lists what is registered on the adapter (Bluetooth's assigned
    // numbers); the codecs as WirePlumber loaded them.
    let wanted = [
        ("0000110a", "A2DP source"),
        ("0000110b", "A2DP sink"),
        ("0000111e", "HFP hands-free"),
        ("0000111f", "HFP audio gateway"),
    ];
    let (_, lines) = shell.capture(&format!(
        "uuids() {{ busctl get-property org.bluez /org/bluez/hci0 org.bluez.Adapter1 UUIDs; }}; \
         for i in $(seq 300); do u=$(uuids); {} break; sleep 0.2; done; \
         echo \"BEIZE-UUIDS $u\"; p=$(systemctl --user show -P MainPID wireplumber.service); \
         grep -o 'libspa-codec-bluez5-[a-z0-9]*' /proc/$p/maps | sort -u | sed 's/^/BEIZE-CODEC /'",
        wanted
            .iter()
            .map(|(uuid, _)| format!("echo \"$u\" | grep -q {uuid}-0000-1000-8000-00805f9b34fb &&"))
            .collect::<String>()
    ))?;
    let uuids = lines
        .iter()
        .find(|l| l.starts_with("BEIZE-UUIDS "))
        .cloned()
        .unwrap_or_default();
    let missing: Vec<&str> = wanted
        .iter()
        .filter(|(uuid, _)| !uuids.contains(&format!("{uuid}-0000-1000-8000-00805f9b34fb")))
        .map(|(_, name)| *name)
        .collect();
    ensure!(
        missing.is_empty(),
        "PipeWire did not register {missing:?} with BlueZ: {lines:?}"
    );
    for codec in ["sbc", "aac", "lc3"] {
        ensure!(
            lines
                .iter()
                .any(|l| *l == format!("BEIZE-CODEC libspa-codec-bluez5-{codec}")),
            "PipeWire's Bluetooth plugin has no {codec} codec: {lines:?}"
        );
    }
    say!(
        "  ok: PipeWire registered A2DP and the headset profile with BlueZ, with SBC, AAC \
         and LC3"
    );
    Ok(())
}

/// iwd comes with the radios; root made one an access point. Only
/// beize-wireless may call iwd (ADR 0035 §7): the owner – an administrator
/// – cannot. Through the service, from the user's service manager as the
/// shell calls it, the station finds the network and signs in with its
/// passphrase, which iwd asks the service's own agent for and saves;
/// networkd gives the link its address behind the cable. Showing the saved
/// passphrase asks for an administrator in the shell's dialog, and without
/// a dialog to ask in (the serial console) it is refused; an administrator
/// forgets the network without being asked.
pub(super) fn wifi(shell: &Shell, qmp: &Path) -> Result<()> {
    let (_, lines) = shell.capture(
        "for i in $(seq 300); do journalctl -b -u beize-smoke-ap -o cat | grep -q '^BEIZE-AP ' \
         && break; sleep 0.2; done; systemctl is-active iwd.service; \
         journalctl -b -u beize-smoke-ap -o cat | grep '^BEIZE-AP '; \
         busctl call net.connman.iwd / org.freedesktop.DBus.ObjectManager GetManagedObjects \
         >/dev/null 2>&1; echo BEIZE-DIRECT $?",
    )?;
    ensure!(
        lines.iter().any(|l| l == "active") && lines.iter().any(|l| l.starts_with("BEIZE-AP ")),
        "the Wi-Fi radios should have started iwd, and root made one an access point: {lines:?}"
    );
    ensure!(
        lines.iter().any(|l| l == "BEIZE-DIRECT 1"),
        "only beize-wireless may call iwd, not the owner: {lines:?}"
    );
    say!("  ok: iwd came with the radios; the owner cannot call it, only beize-wireless");

    // The network, once a scan found it.
    wireless(shell, "Scan", "{}")?;
    let deadline = Instant::now() + Duration::from_secs(60);
    let network = loop {
        let wifi = wireless(shell, "Watch", "{}")?;
        if let Some(n) = networks(&wifi).find(|n| n["name"] == SSID) {
            break n.clone();
        }
        ensure!(
            Instant::now() < deadline,
            "beize-wireless did not find {SSID}: {wifi}"
        );
        thread::sleep(Duration::from_millis(500));
    };
    ensure!(
        network["known"] == false && network["security"] == "psk",
        "{SSID} should be a new WPA network: {network}"
    );
    let id = network["id"].as_str().unwrap_or_default().to_owned();
    wireless(
        shell,
        "Connect",
        &format!("{{\"network\":\"{id}\",\"passphrase\":\"{PASSPHRASE}\"}}"),
    )?;
    let wifi = wireless(shell, "Watch", "{}")?;
    let connected = networks(&wifi).find(|n| n["name"] == SSID).cloned();
    ensure!(
        wifi["connection"] == "connected"
            && connected.is_some_and(|n| n["connected"] == true && n["known"] == true),
        "after Connect with its passphrase the station should be connected to {SSID}, \
         saved: {wifi}"
    );
    let (_, lines) = shell.capture(
        "w=$(ip -br link | awk '/^wlan/ {print $1}' | while read l; do \
         networkctl status $l 2>/dev/null | grep -q 'carrier\\|routable' && echo $l; done \
         | head -n 1); for i in $(seq 300); do ip -4 route show default dev $w | grep -q . \
         && break; sleep 0.2; done; ip -4 route show default | sed 's/^/BEIZE-ROUTE /'; \
         echo \"BEIZE-WLAN $w\"; networkctl status $w | grep 'Network File' | sed 's/^ */BEIZE-/'",
    )?;
    let wlan = lines
        .iter()
        .find_map(|l| l.strip_prefix("BEIZE-WLAN "))
        .unwrap_or_default();
    ensure!(
        lines
            .iter()
            .any(|l| l == "BEIZE-Network File: /usr/lib/systemd/network/80-beize-wlan.network"),
        "networkd does not configure the Wi-Fi link {wlan} with 80-beize-wlan.network: {lines:?}"
    );
    let routes: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("BEIZE-ROUTE default"))
        .collect();
    ensure!(
        routes
            .iter()
            .any(|l| l.contains(&format!(" dev {wlan} ")) && l.contains(" metric 600"))
            && routes
                .iter()
                .any(|l| !l.contains(&format!(" dev {wlan} ")) && l.contains(" metric 100")),
        "the cable should come before Wi-Fi (default routes with metric 100 and 600): \
         {routes:?}"
    );
    say!(
        "  ok: through beize-wireless the station found {SSID} and signed in with its \
         passphrase (the service's agent); networkd configured the link behind the cable \
         (metric 600 against 100)"
    );

    // Its passphrase: an administrator confirms in the shell's dialog.
    let wifi = wireless(shell, "Watch", "{}")?;
    let known = wifi["known"]
        .as_array()
        .and_then(|k| k.iter().find(|k| k["name"] == SSID))
        .and_then(|k| k["id"].as_str())
        .with_context(|| format!("{SSID} should be saved: {wifi}"))?
        .to_owned();
    let show = format!("{{\"known\":\"{known}\"}}");
    let (status, _) = shell.capture(&format!(
        "systemd-run --user --quiet --unit=beize-wifi-show varlinkctl --no-pager call {SOCKET} \
         io.beize.Wireless.ShowPassword '{show}'"
    ))?;
    ensure!(status == 0, "could not ask for the passphrase");
    wait_for_shell_count(shell, "polkit asks: io.beize.wireless.show-password", 1)?;
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    wait_for_shell_count(shell, "authentication: allowed", 1)?;
    let (_, lines) = shell.capture(
        "for i in $(seq 300); do journalctl --user -b -u beize-wifi-show -o cat \
         | grep -q passphrase && break; sleep 0.2; done; \
         journalctl --user -b -u beize-wifi-show -o cat",
    )?;
    // The reply as JSON, however varlinkctl lays it out (compact without
    // a terminal).
    ensure!(
        lines.iter().any(|l| {
            serde_json::from_str::<Value>(l).is_ok_and(|v| v["passphrase"] == PASSPHRASE)
        }),
        "after the administrator's password the service should show {SSID}'s passphrase: \
         {lines:?}"
    );
    // Without a dialog to ask in – the serial console has no agent –
    // polkit cannot ask, and the passphrase stays.
    let (status, lines) = shell.capture(&format!(
        "varlinkctl --no-pager call {SOCKET} io.beize.Wireless.ShowPassword '{show}' 2>&1"
    ))?;
    ensure!(
        status != 0
            && lines
                .iter()
                .any(|l| l.contains("io.beize.Wireless.NotAuthorized"))
            && !lines.iter().any(|l| l.contains(PASSPHRASE)),
        "without an administrator's confirmation the passphrase must stay: {lines:?}"
    );
    say!(
        "  ok: the saved passphrase came only after an administrator's password in the \
         shell's dialog; without a dialog it was refused"
    );

    // An administrator forgets it without being asked.
    wireless(shell, "Forget", &show)?;
    let wifi = wireless(shell, "Watch", "{}")?;
    ensure!(
        wifi["known"].as_array().is_some_and(Vec::is_empty),
        "an administrator should forget {SSID} without a dialog: {wifi}"
    );
    ensure!(
        shell_count(shell, "polkit asks: io.beize.wireless.forget")? == 0,
        "forgetting asked an administrator: {wifi}"
    );
    say!("  ok: the administrator forgot {SSID} without a dialog");
    Ok(())
}

/// beize-wireless' socket.
const SOCKET: &str = "/run/beize-wireless/io.beize.Wireless";
/// The access point's passphrase (`ROOT_SETUP`).
const PASSPHRASE: &str = "beize-smoke-wlan";

/// Calls `method` of beize-wireless with `parameters`, from the owner's
/// service manager as the shell does – polkit takes the display session
/// for it –; its reply's parameters.
fn wireless(shell: &Shell, method: &str, parameters: &str) -> Result<Value> {
    let (status, lines) = shell.capture(&format!(
        "systemd-run --user --wait --pipe --quiet varlinkctl --no-pager call {SOCKET} \
         io.beize.Wireless.{method} '{parameters}' 2>&1"
    ))?;
    let text = lines.join("\n");
    ensure!(status == 0, "beize-wireless {method}: {text}");
    serde_json::from_str(&text).with_context(|| format!("beize-wireless {method}: {text}"))
}

/// The networks of a `Watch` reply.
fn networks(wifi: &Value) -> impl Iterator<Item = &Value> {
    wifi["networks"].as_array().into_iter().flatten()
}

/// What a red run needs to see.
pub(super) const DIAGNOSIS: &str = "journalctl -b --no-hostname -o short-monotonic -n 60 \
     _SYSTEMD_UNIT=bluetooth.service + _SYSTEMD_UNIT=iwd.service \
     + _SYSTEMD_UNIT=beize-btvirt.service + _SYSTEMD_UNIT=systemd-networkd.service; \
     busctl tree org.bluez --list; busctl tree net.connman.iwd --list; ip -br addr; \
     ip route; networkctl list --no-legend";

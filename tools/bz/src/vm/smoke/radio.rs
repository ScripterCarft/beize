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

use anyhow::{Result, ensure};

use crate::say;
use crate::vm::debug::Shell;

/// What root does once, in the same run0 call that mounts the test medium:
/// two Bluetooth controllers from btvirt (on the test medium), a DHCP
/// server for whichever radio becomes an access point (in /run, only for
/// this boot), the saved network the station signs in with, and the two
/// radios.
pub(super) const ROOT_SETUP: &str = r#"modprobe hci_vhci && systemd-run --quiet --unit=beize-btvirt /run/t/btvirt -l2 && mkdir -p /run/systemd/network && printf "%s\n" "[Match]" "WLANInterfaceType=ap" "[Network]" "Address=192.168.77.1/24" "DHCPServer=yes" > /run/systemd/network/10-smoke-ap.network && networkctl reload && install -d -m 0700 /var/lib/iwd && printf "%s\n" "[Security]" "Passphrase=beize-smoke-wlan" > /var/lib/iwd/beize-smoke.psk && modprobe mac80211_hwsim radios=2"#;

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

/// iwd comes with the radios; one becomes an access point, the other signs
/// in with the saved network, and networkd gives it its address behind the
/// cable.
pub(super) fn wifi(shell: &Shell) -> Result<()> {
    let (_, lines) = shell.capture(&format!(
        "devices() {{ busctl tree net.connman.iwd --list 2>/dev/null \
         | grep -E '^/net/connman/iwd/[0-9]+/[0-9]+$'; }}; \
         for i in $(seq 300); do [ \"$(devices | wc -l)\" = 2 ] && break; sleep 0.2; done; \
         systemctl is-active iwd.service; set -- $(devices); ap=$1; st=$2; \
         busctl set-property net.connman.iwd $ap net.connman.iwd.Device Mode s ap; \
         for i in $(seq 300); do busctl introspect net.connman.iwd $ap \
         net.connman.iwd.AccessPoint >/dev/null 2>&1 && break; sleep 0.2; done; \
         busctl call net.connman.iwd $ap net.connman.iwd.AccessPoint Start ss {SSID} \
         beize-smoke-wlan; busctl call net.connman.iwd $st net.connman.iwd.Station Scan; \
         for i in $(seq 300); do n=$(busctl tree net.connman.iwd --list | grep \"^$st/.*_psk$\"); \
         [ -n \"$n\" ] && break; sleep 0.2; done; \
         busctl call net.connman.iwd $n net.connman.iwd.Network Connect; \
         echo \"BEIZE-STATION $(busctl get-property net.connman.iwd $st net.connman.iwd.Station State)\"; \
         w=$(busctl get-property net.connman.iwd $st net.connman.iwd.Device Name | cut -d'\"' -f2); \
         for i in $(seq 300); do ip -4 route show default dev $w | grep -q . && break; sleep 0.2; done; \
         ip -4 route show default | sed 's/^/BEIZE-ROUTE /'; echo \"BEIZE-WLAN $w\"; \
         networkctl status $w | grep 'Network File' | sed 's/^ */BEIZE-/'"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "active"),
        "the Wi-Fi radios should have started iwd: {lines:?}"
    );
    ensure!(
        lines.iter().any(|l| l == "BEIZE-STATION s \"connected\""),
        "iwd did not sign in to its own access point with the saved network: {lines:?}"
    );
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
        "  ok: iwd signed in to its own access point; networkd configured the Wi-Fi link \
         behind the cable (metric 600 against 100)"
    );
    Ok(())
}

/// What a red run needs to see.
pub(super) const DIAGNOSIS: &str = "journalctl -b --no-hostname -o short-monotonic -n 60 \
     _SYSTEMD_UNIT=bluetooth.service + _SYSTEMD_UNIT=iwd.service \
     + _SYSTEMD_UNIT=beize-btvirt.service + _SYSTEMD_UNIT=systemd-networkd.service; \
     busctl tree org.bluez --list; busctl tree net.connman.iwd --list; ip -br addr; \
     ip route; networkctl list --no-legend";

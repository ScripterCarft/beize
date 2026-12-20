//! Bluetooth and Wi-Fi (ADR 0035) with the kernel's test devices, the way
//! BlueZ and iwd test themselves: virtual Bluetooth controllers over
//! `hci_vhci` (BlueZ' btvirt) and three Wi-Fi radios over `mac80211_hwsim` (iwd drives two, hostapd the
//! third).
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
//!
//! Switched off in the control center, Wi-Fi and Bluetooth stay off across
//! a restart (ADR 0035 §2, §7): `beize-wireless` blocks them in rfkill,
//! systemd-rfkill saves it and blocks the radios again when they come.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use super::controls::{control, rows};
use super::desktop::{
    bar_buttons, compositor_count, shell_count, wait_for_compositor_count, wait_for_shell_count,
    wait_for_shell_line,
};
use super::pause;
use super::sound::{JOURNAL_HERE, SCREEN, bluetooth_said, sign_in_at_greeter};
use crate::say;
use crate::vm::console::{SMOKE_PASSWORD, click, german_presses, keys};
use crate::vm::debug::Shell;

/// The test devices: two Bluetooth controllers from btvirt (on the test
/// medium) and three Wi-Fi radios, the third left to hostapd
/// (`wifi_changed`).
macro_rules! devices {
    () => {
        "modprobe hci_vhci && systemd-run --quiet --unit=beize-btvirt /run/t/btvirt -l2 \
         && d=/run/systemd/system/iwd.service.d && mkdir -p $d \
         && printf \"%s\\n\" [Service] ExecStart= \"ExecStart=/usr/lib/iwd/iwd --nophys phy2\" \
         > $d/smoke.conf && systemctl daemon-reload && modprobe mac80211_hwsim radios=3"
    };
}

/// What btmon records from the start (`ROOT_SETUP`): what the kernel tells
/// the Bluetooth controllers.
macro_rules! btmon_file {
    () => {
        "/run/smoke-btmon.snoop"
    };
}

/// What root does once, in the same run0 call that mounts the test medium:
/// a DHCP server for whichever radio becomes an access point (in /run, only
/// for this boot), the test devices, and the first radio made an access
/// point (`wifi-access-point`, root's: only beize-wireless may call iwd).
pub(super) const ROOT_SETUP: &str = concat!(
    r#"mkdir -p /run/systemd/network && printf "%s\n" "[Match]" "WLANInterfaceType=ap" "[Network]" "Address=192.168.77.1/24" "DHCPServer=yes" > /run/systemd/network/10-smoke-ap.network && networkctl reload && "#,
    devices!(),
    " && systemd-run --quiet --unit=beize-smoke-ap /run/t/wifi-access-point beize-smoke \
     beize-smoke-wlan && systemd-run --quiet --unit=beize-smoke-btmon /run/t/btmon -w ",
    btmon_file!()
);

pub(super) const BTMON_FILE: &str = btmon_file!();

/// What the Bluetooth controllers and the kernel said to each other last,
/// after a failure: without the searches, which drown the rest.
pub(super) const TRACE: &str = concat!(
    "/run/t/btmon -t -r ",
    btmon_file!(),
    " 2>/dev/null | awk '/^[<>@=]/ { skip = /RAW (Open|Close)|Inquiry|bluetoothd:|LE |Device Found|Discover|\
     Number of Completed|Vendor|Extended Adv/ } !skip' | tail -n 700"
);

/// udevd busy with each change of an rfkill device for 2 s, and
/// systemd-rfkill's udev monitor opened 3 s late (`slow_monitor`): its
/// wait for udevd hits the window systemd patch 0004 closes every time –
/// without it, systemd-rfkill waits for good and saves nothing, or does not
/// become ready after a restart. In /run: again after the restart.
macro_rules! slow_udev {
    () => {
        "mkdir -p /run/udev/rules.d && echo \"SUBSYSTEM==\\\"rfkill\\\", ACTION==\\\"change\\\", \
         RUN+=\\\"/usr/bin/sleep 2\\\"\" > /run/udev/rules.d/99-smoke-slow.rules \
         && udevadm control --reload \
         && d=/run/systemd/system/systemd-rfkill.service.d && mkdir -p $d \
         && { echo [Service]; echo Environment=LD_PRELOAD=/run/t/libbeize_slow_monitor.so; } \
         > $d/slow.conf && systemctl daemon-reload"
    };
}

/// The test devices alone, after the restart.
const DEVICES: &str = devices!();

/// `slow_udev!` as a constant, for `format!`.
const SLOW: &str = slow_udev!();

/// The radios as the kernel's rfkill has them: `BEIZE-RFKILL <type> <soft>`.
const RFKILL: &str = "rf() { for r in /sys/class/rfkill/rfkill*; do \
     echo \"BEIZE-RFKILL $(cat $r/type) $(cat $r/soft)\"; done; }";

/// The SSID of the access point.
const SSID: &str = "beize-smoke";

/// The units that should warn about nothing.
pub(super) const UNITS: [&str; 2] = ["bluetooth.service", "iwd.service"];

/// Before the hardware exists, nothing of Bluetooth or Wi-Fi runs.
pub(super) fn nothing_without_hardware(shell: &Shell) -> Result<()> {
    let lines = shell.capture("systemctl is-active bluetooth.service iwd.service || true")?;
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
    let lines = shell.capture(
        "adapters() { busctl tree org.bluez --list 2>/dev/null | grep -E '^/org/bluez/hci[0-9]+$'; }; \
         for i in $(seq 300); do [ \"$(adapters | wc -l)\" = 2 ] && break; sleep 0.2; [ $i -lt 300 ]; done; \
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
    let lines = shell.capture(&format!(
        "uuids() {{ busctl get-property org.bluez /org/bluez/hci0 org.bluez.Adapter1 UUIDs; }}; \
         for i in $(seq 300); do u=$(uuids); {} break; sleep 0.2; [ $i -lt 300 ]; done; \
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
pub(super) fn wifi(shell: &Shell) -> Result<()> {
    let lines = shell.capture(
        "for i in $(seq 300); do journalctl -b -u beize-smoke-ap -o cat | grep -q '^BEIZE-AP ' \
         && break; sleep 0.2; [ $i -lt 300 ]; done; systemctl is-active iwd.service; \
         journalctl -b -u beize-smoke-ap -o cat | grep '^BEIZE-AP '; \
         busctl call net.connman.iwd / org.freedesktop.DBus.ObjectManager GetManagedObjects \
         >/dev/null 2>&1 && echo BEIZE-DIRECT 0 || echo BEIZE-DIRECT 1",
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

    // Seeing the networks is for the person at the computer (ADR 0035 §7):
    // a process in no session – as one over SSH has none at the seat – is
    // refused. Root (run0, the owner's password) runs the call as nobody in
    // a service of its own, outside any session; the answer comes through a
    // file (run0 may lose the last output, docs/werkbank.md).
    let lines = shell.capture(&format!(
        "run0 sh -c 'systemd-run --quiet --wait --pipe --uid=nobody varlinkctl --no-pager \
         call {SOCKET} io.beize.Wireless.Watch {{}} > /run/beize-watch 2>&1; \
         chmod 644 /run/beize-watch'; sed 's/^/BEIZE-WATCH /' /run/beize-watch"
    ))?;
    ensure!(
        lines
            .iter()
            .any(|l| l.starts_with("BEIZE-WATCH") && l.contains("io.beize.Wireless.NotAuthorized")),
        "a caller outside any session should not see the networks: {lines:?}"
    );
    say!("  ok: a caller outside any session may not see the networks");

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
        pause::look_again(Duration::from_millis(500));
    };
    ensure!(
        network["known"] == false && network["security"] == "psk",
        "{SSID} should be a new WPA network: {network}"
    );
    say!("  ok: through beize-wireless the station found {SSID}, a new WPA network");
    Ok(())
}

/// Joining {SSID} from the shell, as a person does (ADR 0035 §7): the
/// network tile opens Wi-Fi's list, a press on the network asks for its
/// password; a wrong one asks again – iwd says only "Failed" –, the right
/// one joins through the service's agent. Then its link and routes, its
/// saved password for an administrator, and forgetting it. After the
/// Bluetooth test: the control center's and dialogs' counts go on from
/// where they are.
pub(super) fn wifi_join(shell: &Shell, qmp: &Path) -> Result<()> {
    let opened = shell_count(shell, "ControlCenter open")?;
    let appeared = compositor_count(shell, "animation: control center appeared")?;
    let dialogs = compositor_count(shell, "animation: dialog appeared")?;
    let (_, button) = bar_buttons(shell)?;
    click(qmp, SCREEN, button, 1)?;
    wait_for_shell_count(shell, "ControlCenter open", opened + 1)?;
    wait_for_compositor_count(shell, "animation: control center appeared", appeared + 1)?;
    click(qmp, SCREEN, control(shell, SCREEN, "network")?, 1)?;
    wait_for_shell_count(shell, "control center: module Networks", 1)?;
    let said = wifi_said(shell, "on; others 1")?;
    ensure!(
        !said.contains("connected") && !said.contains("known"),
        "the list should have {SSID} among the others, nothing joined: {said}"
    );
    // Its rows: the heading "Other Networks", then the network.
    click(qmp, SCREEN, rows(shell, SCREEN, 2)?[1], 1)?;
    wait_for_shell_count(shell, "Wi-Fi dialog: password", 1)?;
    wait_for_compositor_count(shell, "animation: dialog appeared", dialogs + 1)?;
    keys(qmp, &german_presses("beize-wrong-password")?)?;
    wait_for_shell_count(shell, "Wi-Fi dialog: password, again", 1)?;
    wait_for_compositor_count(shell, "animation: dialog appeared", dialogs + 2)?;
    say!(
        "  ok: the network tile opened Wi-Fi's list; {SSID} asked for its password, a wrong one again"
    );
    keys(qmp, &german_presses(PASSPHRASE)?)?;
    let said = wifi_said(shell, "on; connected to beize-smoke")?;
    ensure!(
        said.contains(&format!("known {SSID} (Connected)")),
        "after its password the shell should be joined to {SSID}, now saved: {said}"
    );
    let wifi = wireless(shell, "Watch", "{}")?;
    let connected = networks(&wifi).find(|n| n["name"] == SSID).cloned();
    ensure!(
        wifi["connection"] == "connected"
            && connected.is_some_and(|n| n["connected"] == true && n["known"] == true),
        "the service should say the station is connected to {SSID}, saved: {wifi}"
    );
    say!("  ok: with the right password the shell joined {SSID} through beize-wireless: {said}");
    let network = wait_for_shell_line(shell, |l| l.starts_with("network: "))?;
    let lines = shell.capture(
        "journalctl --user -b -u beize-shell.service -o cat | grep '^network: ' | tail -n 1",
    )?;
    ensure!(
        lines
            .iter()
            .any(|l| l == "network: Status { kind: Some(Ethernet), connected: true }"),
        "with cable and Wi-Fi both online the shell should say the cable: {network}, {lines:?}"
    );

    let lines = shell.capture(
        "for i in $(seq 300); do w=$(ip -4 route show default | awk '/ dev wlan/ \
         {for (i = 1; i < NF; i++) if ($i == \"dev\") print $(i + 1)}' | head -n 1); \
         [ -n \"$w\" ] && break; sleep 0.2; [ $i -lt 300 ]; done; ip -4 route show default | sed 's/^/BEIZE-ROUTE /'; \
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
        "  ok: networkd configured the Wi-Fi link behind the cable (metric 600 against 100); \
         the shell still says the cable"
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
    // A caller that goes while the dialog is open withdraws its question:
    // the service hears it go and ends, and polkitd cancels what a vanished
    // caller asked (its NameOwnerChanged handler) – it sets no deadline of
    // its own. Counter-proof: a service that waits on regardless keeps the
    // dialog open.
    let (status, _) = shell.attempt(&format!(
        "systemd-run --user --quiet --unit=beize-wifi-gone -p SyslogIdentifier=beize-wifi-gone varlinkctl --no-pager call {SOCKET} \
         io.beize.Wireless.ShowPassword '{show}'"
    ))?;
    ensure!(status == 0, "could not ask for the passphrase");
    wait_for_shell_count(shell, "polkit asks: io.beize.wireless.show-password", 1)?;
    // After the two password dialogs, the third.
    wait_for_compositor_count(shell, "animation: dialog appeared", dialogs + 3)?;
    shell.capture("systemctl --user stop beize-wifi-gone.service || true")?;
    wait_for_shell_count(shell, "authentication cancelled by polkit", 1)?;
    say!("  ok: a caller that went withdrew its question: polkit closed the dialog");
    // The answer goes to a file the service manager writes, and the unit
    // stays to say how varlinkctl ended: read there, not from the unit's
    // journal, whose lines came too late under load (2.12.: none at all
    // within 60 s, not even varlinkctl's own 45 s timeout, `sd-varlink.c`
    // VARLINK_DEFAULT_TIMEOUT_USEC).
    let (status, _) = shell.attempt(&format!(
        "systemd-run --user --quiet --unit=beize-wifi-show -p SyslogIdentifier=beize-wifi-show -p RemainAfterExit=yes \
         -p StandardOutput=truncate:$XDG_RUNTIME_DIR/beize-wifi-show -p StandardError=inherit \
         varlinkctl --no-pager call {SOCKET} io.beize.Wireless.ShowPassword '{show}'"
    ))?;
    ensure!(status == 0, "could not ask for the passphrase");
    wait_for_shell_count(shell, "polkit asks: io.beize.wireless.show-password", 2)?;
    // Typed once the dialog is up and has the keyboard – the fourth –: keys
    // before it are lost, and polkit hears a wrong password (the gate on
    // 2.12., under load).
    wait_for_compositor_count(shell, "animation: dialog appeared", dialogs + 4)?;
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    wait_for_shell_count(shell, "authentication: allowed", 1)?;
    let lines = shell.capture(
        "u=beize-wifi-show; for i in $(seq 300); do case \"$(systemctl --user show -P SubState \
         $u)\" in exited|failed|dead) break;; esac; sleep 0.2; [ $i -lt 300 ]; done; \
         cat $XDG_RUNTIME_DIR/$u; systemctl --user show -p SubState,Result,ExecMainStatus $u; \
         systemctl --user stop $u",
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
    let (status, lines) = shell.attempt(&format!(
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
    // Still in range, the network is no longer known – in the shell's
    // subscription, which follows iwd's signals since it began: iwd names
    // the property invalidated (`network_set_info`). A new call reads iwd
    // whole and would not show it.
    let said = wifi_said(shell, "on; others 1")?;
    ensure!(
        !said.contains("known"),
        "forgotten, {SSID} should be among the others, no longer known: {said}"
    );
    say!("  ok: the administrator forgot {SSID} without a dialog; the shell no longer knows it");
    Ok(())
}

/// The WPA3 access point (`wifi-sae-access-point`, hostapd on the third
/// radio) and its passphrase.
const SAE_SSID: &str = "beize-smoke-sae";
/// Its name as a WPA2 router: one of its own, so that the station finds it
/// only once it heard it. Under the old name a scan that missed it left the
/// kernel's entry of the WPA3 router (kept 30 s), and the station asked for
/// SAE (status 43; 12.12., again 19.12. with a scan that had ended).
const WPA2_SSID: &str = "beize-smoke-wpa2";
const SAE_PASSPHRASE: &str = "beize-smoke-sae-wlan";
/// What its passphrase becomes: for WPA3, for WPA3 with a router that
/// confirms at once, then for WPA2.
const CHANGED: &str = "beize-smoke-changed";
const CHANGED_AT_ONCE: &str = "beize-smoke-changed-at-once";
const CHANGED_AGAIN: &str = "beize-smoke-changed-again";

/// A known network whose password changed at the router (ADR 0035 §7),
/// through beize-wireless as the shell calls it: joining without a
/// passphrase fails, and the new one typed after it joins – for WPA3 (SAE),
/// which iwd failed as an authentication, kept its saved passphrase and
/// never asked again before Beize's iwd patch 0001; for WPA3 with a router
/// that sends its Confirm without waiting for the station's, as an
/// iPhone's hotspot (0.5.138: iwd's "SAE: Confirm could not be verified",
/// "Passwort falsch" for every password typed): its Confirm does not
/// verify, it never rejects the station's (iwd patch 0002); and for WPA2. A WPA3
/// router that is merely full rejects earlier, before the password is
/// checked: that must not make iwd ask, the saved passphrase joins once
/// there is room. hostapd for both: iwd's own access point, stopped and
/// started with a new passphrase, still let the old one in (iwd 3.12,
/// 12.12.). After `wifi_join`, which forgot the WPA2 network.
pub(super) fn wifi_changed(shell: &Shell) -> Result<()> {
    let (status, lines) = shell.attempt(&format!(
        "run0 systemd-run --quiet --unit=beize-smoke-sae /run/t/wifi-sae-access-point \
         {SAE_SSID} {SAE_PASSPHRASE} $(id -un); for i in $(seq 300); do \
         [ \"$(cat /run/beize-sae/started 2>/dev/null)\" = 0 ] && break; sleep 0.2; [ $i -lt 300 ]; done; \
         /run/t/hostapd_cli -p /run/hostapd ping"
    ))?;
    ensure!(
        status == 0 && lines.iter().any(|l| l == "PONG"),
        "hostapd should have made the third radio a WPA3 access point: {lines:?}"
    );
    let network = joined(shell, SAE_SSID, Some(SAE_PASSPHRASE))?;
    ensure!(
        network["security"] == "psk",
        "{SAE_SSID} should be a password network like WPA2: {network}"
    );
    say!("  ok: the station joined {SAE_SSID}, a WPA3 network, now known");

    // Full: hostapd refuses every station at its first step.
    restart(shell, &["max_num_sta=0"], true)?;
    let refused = join(shell, SAE_SSID, None)?;
    ensure!(
        refused.is_err(),
        "a full access point should have refused the station: {refused:?}"
    );
    restart(shell, &["max_num_sta=2007"], false)?;
    joined(shell, SAE_SSID, None)?;
    say!("  ok: a full WPA3 router refused the station; with room the saved passphrase joined");

    // The password changes at the router.
    restart(shell, &[&format!("wpa_passphrase={CHANGED}")], true)?;
    changed(shell, SAE_SSID, "WPA3", CHANGED)?;
    restart(
        shell,
        &[
            "sae_confirm_immediate=1",
            &format!("wpa_passphrase={CHANGED_AT_ONCE}"),
        ],
        true,
    )?;
    changed(
        shell,
        SAE_SSID,
        "WPA3 (the router confirming at once)",
        CHANGED_AT_ONCE,
    )?;
    // A WPA2 router, joined anew; then its password changes.
    forget_all(shell)?;
    restart(
        shell,
        &[
            &format!("ssid={WPA2_SSID}"),
            "wpa_key_mgmt=WPA-PSK",
            "ieee80211w=1",
        ],
        true,
    )?;
    joined(shell, WPA2_SSID, Some(CHANGED_AT_ONCE))?;
    restart(shell, &[&format!("wpa_passphrase={CHANGED_AGAIN}")], true)?;
    changed(shell, WPA2_SSID, "WPA2", CHANGED_AGAIN)?;

    // As before: nothing known, hostapd quiet.
    forget_all(shell)?;
    hostapd(shell, &["disable"])?;
    Ok(())
}

/// The WPA3 access point restarted with `settings` added, as a router's
/// owner changes it (`wifi-sae-access-point`): a new hostapd. hostapd's
/// own reload kept the old passphrase's SAE state for a moment, and the
/// station came back in with it (12.12.). With `left`, done once the
/// service no longer says the station is on it – where it cannot come
/// back on its own.
fn restart(shell: &Shell, settings: &[&str], left: bool) -> Result<()> {
    let lines: String = settings.iter().map(|s| format!(" '{s}'")).collect();
    let said = shell.capture(&format!(
        "cd /run/beize-sae && printf '%s\\n'{lines} >> settings \
         && n=$(($(cat started) + 1)) && echo $n > restart; for i in $(seq 300); do \
         [ \"$(cat started)\" = $n ] && break; sleep 0.2; [ $i -lt 300 ]; done; \
         echo BEIZE-STARTED $(cat started) $n; cd"
    ))?;
    ensure!(
        said.iter()
            .filter_map(|l| l.strip_prefix("BEIZE-STARTED "))
            .any(|n| n.split_once(' ').is_some_and(|(a, b)| a == b)),
        "hostapd should have restarted with {settings:?}: {said:?}"
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    if left {
        loop {
            let wifi = wireless(shell, "Watch", "{}")?;
            if !networks(&wifi).any(|n| {
                (n["name"] == SAE_SSID || n["name"] == WPA2_SSID) && n["connected"] == true
            }) {
                break;
            }
            ensure!(
                Instant::now() < deadline,
                "the station should have left the access point: {wifi}"
            );
            pause::look_again(Duration::from_millis(200));
        }
    }
    Ok(())
}

/// After a `kind` password changed to `passphrase` at the router: the
/// saved one is refused, the new one joins.
fn changed(shell: &Shell, ssid: &str, kind: &str, passphrase: &str) -> Result<()> {
    let saved = join(shell, ssid, None)?;
    ensure!(
        saved.is_err(),
        "with its {kind} password changed {ssid} should refuse the saved one: {saved:?}"
    );
    // Once is enough: iwd's code for it is the same for each kind.
    if ssid == WPA2_SSID {
        typed_unheard(shell, ssid, passphrase)?;
    }
    joined(shell, ssid, Some(passphrase))?;
    say!(
        "  ok: with its {kind} password changed, {ssid} refused the saved one and joined \
         with the new one"
    );
    Ok(())
}

/// Every known network forgotten. Judged by the service's list, not by
/// Forget's reply: the serial console once garbled it (12.12., the line
/// redrawn by bash).
fn forget_all(shell: &Shell) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let wifi = wireless(shell, "Watch", "{}")?;
        let Some(id) = wifi["known"]
            .as_array()
            .and_then(|k| k.first())
            .and_then(|k| k["id"].as_str())
        else {
            return Ok(());
        };
        ensure!(
            Instant::now() < deadline,
            "the known networks should be forgotten: {wifi}"
        );
        shell.capture(&format!(
            "systemd-run --user --wait --pipe --quiet varlinkctl --no-pager call {SOCKET} \
             io.beize.Wireless.Forget '{{\"known\":\"{id}\"}}'"
        ))?;
    }
}

/// Commands to the WPA3 access point, as the owner (`wifi-sae-access-point`).
fn hostapd(shell: &Shell, commands: &[&str]) -> Result<()> {
    for command in commands {
        let (status, lines) =
            shell.attempt(&format!("/run/t/hostapd_cli -p /run/hostapd {command}"))?;
        ensure!(
            status == 0 && lines.iter().any(|l| l == "OK"),
            "hostapd {command}: {lines:?}"
        );
    }
    Ok(())
}

/// `join`, which must succeed; the network as the service then says it,
/// connected and known.
fn joined(shell: &Shell, ssid: &str, passphrase: Option<&str>) -> Result<Value> {
    if let Err(e) = join(shell, ssid, passphrase)? {
        anyhow::bail!("{ssid} should have joined: {e}");
    }
    let wifi = wireless(shell, "Watch", "{}")?;
    let network = networks(&wifi).find(|n| n["name"] == ssid).cloned();
    match network {
        Some(n) if n["connected"] == true && n["known"] == true => Ok(n),
        _ => anyhow::bail!("the service should say {ssid} is connected and known: {wifi}"),
    }
}

/// One `Connect`: whether it joined, whether it never reached the router
/// (iwd's "connect-timeout"), and what the service said.
struct Attempt {
    done: bool,
    unheard: bool,
    text: String,
}

/// Calls Connect for the network `id`, once.
fn connect(shell: &Shell, id: &str, passphrase: Option<&str>) -> Result<Attempt> {
    let mut parameters = serde_json::json!({ "network": id });
    if let Some(passphrase) = passphrase {
        parameters["passphrase"] = passphrase.into();
    }
    let (status, lines) = shell.attempt(&format!(
        "here=$({JOURNAL_HERE}); \
         systemd-run --user --wait --pipe --quiet varlinkctl --no-pager call {SOCKET} \
         io.beize.Wireless.Connect '{parameters}' 2>&1; s=$?; \
         journalctl -b -q -u iwd.service -o cat --after-cursor=\"$here\" \
         | grep -q '^event: connect-timeout' && echo BEIZE-UNHEARD; (exit $s)"
    ))?;
    Ok(Attempt {
        done: status == 0,
        unheard: lines.iter().any(|l| l == "BEIZE-UNHEARD"),
        text: lines.join("\n"),
    })
}

/// The router falls silent as the new passphrase is tried for the first
/// time. That says nothing of the passphrase: typed again, it has to be the
/// one that is used. iwd took the saved one again and never asked for the
/// new one (the gate of 20.12., the host had stalled; iwd patch 0004).
fn typed_unheard(shell: &Shell, ssid: &str, passphrase: &str) -> Result<()> {
    let wifi = wireless(shell, "Watch", "{}")?;
    let id = networks(&wifi)
        .find(|n| n["name"] == ssid)
        .and_then(|n| n["id"].as_str())
        .with_context(|| format!("no {ssid} in the list: {wifi}"))?;
    hostapd(shell, &["disable"])?;
    let Attempt {
        done,
        unheard,
        text,
    } = connect(shell, id, Some(passphrase))?;
    hostapd(shell, &["enable"])?;
    ensure!(
        !done && unheard,
        "with its router silent {ssid} should not have been heard: {text}"
    );
    Ok(())
}

/// Connect to the network named `ssid`, with `passphrase` if given, once a
/// scan found it: Ok, or the service's error. iwd still busy joining on its
/// own (a known network in range) answers InProgress: asked again. So is a
/// Connect that never reached the router: a scan may miss its beacons, the
/// more so on a busy host (19.12.), and the kernel gives up without having
/// sent a frame (`cfg80211_sme_scan_done`, iwd's "connect-timeout") – which
/// says nothing of the password, neither that it is right nor wrong.
fn join(
    shell: &Shell,
    ssid: &str,
    passphrase: Option<&str>,
) -> Result<std::result::Result<(), String>> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let wifi = wireless(shell, "Watch", "{}")?;
        let id = networks(&wifi)
            .find(|n| n["name"] == ssid)
            .and_then(|n| n["id"].as_str())
            .map(str::to_owned);
        let Some(id) = id else {
            ensure!(Instant::now() < deadline, "no {ssid} found: {wifi}");
            wireless(shell, "Scan", "{}")?;
            pause::look_again(Duration::from_millis(500));
            continue;
        };
        let Attempt {
            done,
            unheard,
            text,
        } = connect(shell, &id, passphrase)?;
        if done || text.contains("AlreadyConnected") {
            return Ok(Ok(()));
        }
        if unheard {
            ensure!(
                Instant::now() < deadline,
                "the station did not hear {ssid} for a minute: {text}"
            );
            say!("  the station did not hear {ssid}; asked again");
            wireless(shell, "Scan", "{}")?;
        }
        if unheard
            || (text.contains("InProgress") || text.contains("Busy")) && Instant::now() < deadline
        {
            pause::look_again(Duration::from_millis(500));
            continue;
        }
        return Ok(Err(text));
    }
}

/// beize-wireless' socket.
const SOCKET: &str = "/run/beize-wireless/io.beize.Wireless";
/// The access point's passphrase (`ROOT_SETUP`).
const PASSPHRASE: &str = "beize-smoke-wlan";

/// Calls `method` of beize-wireless with `parameters`, from the owner's
/// service manager as the shell does – polkit takes the display session
/// for it –; its reply's parameters.
fn wireless(shell: &Shell, method: &str, parameters: &str) -> Result<Value> {
    let (status, lines) = shell.attempt(&format!(
        "systemd-run --user --wait --pipe --quiet varlinkctl --no-pager call {SOCKET} \
         io.beize.Wireless.{method} '{parameters}' 2>&1"
    ))?;
    let text = lines.join("\n");
    ensure!(status == 0, "beize-wireless {method}: {text}");
    // The reply is the JSON value from a line that starts one: console
    // messages that fall into the echo of the typed line leave a piece of
    // it among the lines (12.12.: "Z-DEBUG-%s\n' rc$?").
    // The first such line: the reply's own; a value inside it may stand on
    // a line of its own too.
    (0..lines.len())
        .filter(|&i| lines[i].starts_with('{'))
        .find_map(|i| {
            serde_json::Deserializer::from_str(&lines[i..].join("\n"))
                .into_iter::<Value>()
                .next()
                .and_then(Result::ok)
                .filter(Value::is_object)
        })
        .with_context(|| format!("beize-wireless {method}: {text}"))
}

/// The shell's last `wifi:` line once it holds `part` (os/beize-shell,
/// `wifi`).
fn wifi_said(shell: &Shell, part: &str) -> Result<String> {
    let lines = shell.capture(&format!(
        "said() {{ journalctl --user -b -u beize-shell.service -o cat \
         | grep '^wifi: ' | tail -n 1; }}; \
         for i in $(seq 300); do case \"$(said)\" in *'{part}'*) break;; esac; \
         sleep 0.2; [ $i -lt 300 ]; done; said"
    ))?;
    let line = lines
        .iter()
        .find_map(|l| l.strip_prefix("wifi: "))
        .with_context(|| format!("the shell said nothing of Wi-Fi: {lines:?}"))?;
    ensure!(
        line.contains(part),
        "the shell's Wi-Fi should hold {part:?}: {line}"
    );
    Ok(line.to_owned())
}

/// The networks of a `Watch` reply.
fn networks(wifi: &Value) -> impl Iterator<Item = &Value> {
    wifi["networks"].as_array().into_iter().flatten()
}

/// What a red run needs to see.
pub(super) const DIAGNOSIS: &str = "journalctl -b --no-hostname -o short-monotonic -n 60 \
     _SYSTEMD_UNIT=bluetooth.service + _SYSTEMD_UNIT=iwd.service \
     + _SYSTEMD_UNIT=beize-btvirt.service + _SYSTEMD_UNIT=systemd-networkd.service; \
     journalctl -b --no-hostname -o short-monotonic -n 20 -u beize-smoke-ap.service; \
     b='busctl --timeout=5'; $b tree org.bluez --list || { p=$(pidof bluetoothd); \
     run0 sh -c \"cat /proc/$p/stack /proc/$p/syscall /proc/$p/status /proc/$p/stat; \
     for s in 1 2 3; do sleep 1; cat /proc/$p/wchan /proc/$p/stat; done; \
     echo w > /proc/sysrq-trigger; dmesg | tail -n 150\"; }; \
     for d in $($b tree org.bluez --list | grep '/dev_[0-9A-F_]*$'); do \
     echo $d Paired Bonded Connected ServicesResolved: $($b get-property org.bluez $d \
     org.bluez.Device1 Paired Bonded Connected ServicesResolved); done; busctl tree net.connman.iwd --list; ip -br addr; \
     ip route; networkctl list --no-legend; \
     journalctl -b --no-hostname -o short-monotonic SYSLOG_IDENTIFIER=beize-wirelessd \
     + _SYSTEMD_UNIT=polkit.service; \
     journalctl --user -b --no-hostname -o short-monotonic -t beize-wifi-show.service; \
     journalctl --user -b --no-hostname -o short-monotonic -u beize-shell.service \
     | grep -E 'polkit|authentication|dialog'; \
     systemctl --user show -p ActiveState,SubState,Result,ExecMainPID beize-wifi-show; \
     ps -eo pid,user,stat,wchan:32,etimes,cmd | grep -E 'beize-wireless|varlinkctl|polkit' \
     | grep -v grep; ss -xp 2>/dev/null | grep -i wireless; \
     systemctl show -p ActiveState,SubState,Result,NRestarts systemd-rfkill.service \
     systemd-rfkill.socket; journalctl -b --no-hostname -o short-monotonic \
     -u systemd-rfkill.service -u systemd-rfkill.socket; grep -H . /var/lib/systemd/rfkill/*; \
     for r in /sys/class/rfkill/rfkill*; do echo \"$r $(cat $r/type) $(cat $r/soft)\"; done";

/// Wi-Fi and Bluetooth switched off in the control center (ADR 0035 §2,
/// §7): the network tile's button switches Wi-Fi off – every Wi-Fi radio
/// blocked in rfkill, iwd takes its device down, and the service says
/// Wi-Fi is there and off –, on again, and off; Bluetooth's button its
/// radio off. systemd-rfkill, woken by the changes on /dev/rfkill, saves
/// them (`restored` checks them after a restart). After `wifi_join`: the
/// control center's counts go on from where they are.
pub(super) fn switch_off(shell: &Shell, qmp: &Path) -> Result<()> {
    let (status, lines) = shell.attempt(concat!(
        "run0 sh -c '",
        slow_udev!(),
        " && systemctl stop systemd-rfkill.service'"
    ))?;
    ensure!(
        status == 0,
        "could not slow udev down for systemd-rfkill (exit status {status}): {lines:?}"
    );
    let opened = shell_count(shell, "ControlCenter open")?;
    let closed = shell_count(shell, "ControlCenter closed")?;
    let appeared = compositor_count(shell, "animation: control center appeared")?;
    let (_, button) = bar_buttons(shell)?;
    click(qmp, SCREEN, button, 1)?;
    wait_for_shell_count(shell, "ControlCenter open", opened + 1)?;
    wait_for_compositor_count(shell, "animation: control center appeared", appeared + 1)?;
    let wifi = control(shell, SCREEN, "network button")?;
    let bluetooth = control(shell, SCREEN, "bluetooth button")?;
    for (want, on) in [("off", false), ("on;", true), ("off", false)] {
        click(qmp, SCREEN, wifi, 1)?;
        let said = wifi_said(shell, want)?;
        let lines = shell.capture(&format!("{RFKILL}; rf"))?;
        let radios: Vec<&String> = lines
            .iter()
            .filter(|l| l.starts_with("BEIZE-RFKILL wlan "))
            .collect();
        let soft = if on { " 0" } else { " 1" };
        ensure!(
            radios.len() == 3 && radios.iter().all(|l| l.ends_with(soft)),
            "the network tile's button should switch all three Wi-Fi radios {} in rfkill: {said}, \
             {lines:?}",
            if on { "on" } else { "off" }
        );
        let watched = wireless(shell, "Watch", "{}")?;
        ensure!(
            watched["present"] == true && watched["powered"] == on,
            "the service should say Wi-Fi is there and {}: {watched}",
            if on { "on" } else { "off" }
        );
    }
    say!("  ok: the network tile's button switched Wi-Fi off (rfkill), on and off again");
    click(qmp, SCREEN, bluetooth, 1)?;
    bluetooth_said(shell, "blocked", "")?;
    keys(qmp, &["esc"])?;
    wait_for_shell_count(shell, "ControlCenter closed", closed + 1)?;

    // systemd-rfkill saves when nothing more came for a while
    // (`systemd-rfkill.c`, EXIT_USEC): each radio's state by its path, or
    // by its type alone for one without (the test devices).
    let lines = shell.capture(
        "s=/var/lib/systemd/rfkill; saved() { grep -s . $s/*wlan $s/*bluetooth; }; \
         for i in $(seq 300); do saved | grep -q ':0$' || { saved | grep -q 'wlan:1$' \
         && saved | grep -q 'bluetooth:1$' && break; }; sleep 0.2; [ $i -lt 300 ]; done; \
         saved | sed 's/^/BEIZE-SAVED /'",
    )?;
    let saved: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("BEIZE-SAVED "))
        .collect();
    ensure!(
        saved.iter().any(|l| l.ends_with("wlan:1"))
            && saved.iter().any(|l| l.ends_with("bluetooth:1"))
            && saved.iter().all(|l| l.ends_with(":1")),
        "systemd-rfkill should have saved Wi-Fi and Bluetooth off: {lines:?}"
    );
    let lines = shell.capture(
        "echo BEIZE-HELD-$(journalctl -b -u systemd-rfkill.service -o cat \
         | grep -c '^beize-slow-monitor: ')",
    )?;
    ensure!(
        !lines.iter().any(|l| l == "BEIZE-HELD-0")
            && lines.iter().any(|l| l.starts_with("BEIZE-HELD-")),
        "systemd-rfkill's udev monitor should have been held back: {lines:?}"
    );
    say!(
        "  ok: Bluetooth's button switched it off; systemd-rfkill saved both off, though udevd was always done before it listened"
    );
    Ok(())
}

/// After the restart: the test devices come again, unblocked as the
/// kernel's rfkill starts (`rfkill.default_state`), and systemd-rfkill
/// blocks each as it saved – BlueZ' adapter is "off-blocked", iwd's device
/// down. The owner signs in at the greeter as before (seeing the networks is for
/// the person at the computer, ADR 0035 §7): bluetoothd and iwd started
/// only once systemd-rfkill was done, the service says Wi-Fi is
/// there and off, the shell shows Wi-Fi off and Bluetooth blocked. Nothing
/// warns.
pub(super) fn restored(shell: &Shell, qmp: &Path) -> Result<()> {
    let (status, lines) = shell.attempt(&format!(
        "run0 sh -c 'mkdir -p /run/t && mount -o ro /dev/disk/by-id/virtio-beize-test /run/t \
         && d=/run/systemd/system/systemd-rfkill.service.d && mkdir -p $d \
         && {{ echo [Service]; echo ExecStartPre=sleep 2; }} > $d/late.conf \
         && {SLOW} && {DEVICES}'"
    ))?;
    ensure!(
        status == 0,
        "could not mount the test medium or bring up the Bluetooth and Wi-Fi test devices \
         (exit status {status}): {lines:?}"
    );
    let lines = shell.capture(&format!(
        "{RFKILL}; for i in $(seq 300); do [ \"$(rf | grep -c ' 1$')\" = 5 ] && break; \
         sleep 0.2; [ $i -lt 300 ]; done; rf"
    ))?;
    let radios: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("BEIZE-RFKILL "))
        .collect();
    let blocked = |kind: &str| {
        radios
            .iter()
            .filter(|l| l.as_str() == format!("BEIZE-RFKILL {kind} 1"))
            .count()
    };
    ensure!(
        radios.len() == 5 && blocked("wlan") == 3 && blocked("bluetooth") == 2,
        "after the restart, systemd-rfkill should block all three Wi-Fi radios and both Bluetooth \
         controllers again: {lines:?}"
    );
    // Held back here, systemd-rfkill is still done before either daemon
    // starts: one that came first would switch on what was switched off.
    let lines = shell.capture(
        "t() { systemctl show -P $1 $2; }; for i in $(seq 300); do \
         r=$(t ActiveEnterTimestampMonotonic systemd-rfkill); [ \"$r\" -gt 0 ] && break; \
         sleep 0.2; [ $i -lt 300 ]; done; for u in bluetooth iwd; do for i in $(seq 300); do \
         s=$(t ExecMainStartTimestampMonotonic $u); [ \"$s\" -gt 0 ] && break; sleep 0.2; [ $i -lt 300 ]; done; \
         [ \"$r\" -gt 0 ] && [ \"$s\" -ge \"$r\" ] && echo \"$u after\" \
         || echo \"$u at $s, systemd-rfkill done at $r\"; done",
    )?;
    ensure!(
        lines == ["bluetooth after", "iwd after"],
        "bluetoothd and iwd should start once systemd-rfkill has blocked the radios: {lines:?}"
    );
    let lines = shell.capture(
        "p() { busctl get-property org.bluez /org/bluez/hci0 org.bluez.Adapter1 $1 \
         2>/dev/null; }; for i in $(seq 300); do [ \"$(p PowerState)\" = 's \"off-blocked\"' ] \
         && break; sleep 0.2; [ $i -lt 300 ]; done; p PowerState; p Powered",
    )?;
    ensure!(
        lines == ["s \"off-blocked\"", "b false"],
        "after the restart, BlueZ should keep the adapter off, blocked: {lines:?}"
    );
    sign_in_at_greeter(shell, qmp)?;
    let deadline = Instant::now() + Duration::from_secs(60);
    let watched = loop {
        let watched = wireless(shell, "Watch", "{}")?;
        if watched["present"] == true && watched["powered"] == false {
            break watched;
        }
        ensure!(
            Instant::now() < deadline,
            "after the restart, the service should say Wi-Fi is there and off: {watched}"
        );
        pause::look_again(Duration::from_millis(500));
    };
    wifi_said(shell, "off")?;
    bluetooth_said(shell, "blocked", "")?;
    let lines = shell.capture(&format!(
        "journalctl -b -p warning -o cat --no-hostname {} | sed 's/^/BEIZE-WARNING /'",
        UNITS
            .iter()
            .map(|unit| format!("_SYSTEMD_UNIT={unit}"))
            .collect::<Vec<_>>()
            .join(" + ")
    ))?;
    let warnings: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("BEIZE-WARNING "))
        .collect();
    ensure!(
        warnings.is_empty(),
        "with the radios blocked at start, bluetoothd or iwd warned: {warnings:?}"
    );
    say!(
        "  ok: after a restart systemd-rfkill blocked the radios again: BlueZ' adapter \
         off-blocked, the service says Wi-Fi is off ({}); no warning",
        watched["connection"]
    );
    Ok(())
}

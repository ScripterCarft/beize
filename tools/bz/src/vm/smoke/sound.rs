//! Sound (ADR 0035): a sound card – QEMU's Intel HDA with a duplex codec,
//! the driver of the owner's PC (`snd-hda-intel`) – is bound with its codec.
//! Until an app asks, nothing of sound runs: PipeWire and pipewire-pulse
//! wait on their sockets, rtkit on the system bus. An app speaking the
//! PulseAudio protocol through libpulse, as a browser does, reaches
//! pipewire-pulse, and WirePlumber has made the card an output; what it
//! plays drives the card – the DMA of the card runs. Meanwhile PipeWire's
//! audio thread runs in real time, granted by rtkit, while its process may
//! not raise itself to real time (no blanket limits, `-Drlimits-install=false`).
//!
//! The owner signs in at the greeter (ADR 0036) and the desktop starts: logind
//! gives the sound devices to the active session at the seat (uaccess), and
//! polkit grants rtkit's real time by the user's display session – not to
//! the serial console's login; both share the owner's service manager.
//!
//! Wi-Fi and Bluetooth (`radio`) on machines of their own beside it, each
//! with the same card, test devices and desktop: PipeWire's Bluetooth
//! plugin needs the session that plays sound.
//!
//! The shell knows how far each device got (ADR 0035 §6, `devices`): the
//! HDA card is up, an AC'97 chip – for which Beize builds no driver – has
//! none; Bluetooth and Wi-Fi appear when their test devices come (udev's
//! events, not a timer); the HDA controller released by its driver, as
//! iwlwifi releases a device whose firmware fails, cannot start, and is up
//! again once bound.
//!
//! The shell's volume (ADR 0035 §5): it hears a volume set elsewhere
//! (libpulse's subscription); the volume keys, which the compositor takes for
//! it, step by a sixteenth and mute (up unmutes, as macOS'); a press on the
//! control center's slider sets the volume the server then has. The sound's
//! module lists the inputs: a microphone that comes is there, and a press on
//! it makes it the one that records (`pactl get-default-source`).
//!
//! The shell's Bluetooth (ADR 0035 §2, §5), as BlueZ' functional test pairs
//! two hosts (`test_agent_pair_bredr`): the shell's adapter finds the other
//! controller in the devices' list, a press pairs it – the shell asks
//! whether the codes match, the other side's agent says yes to the same
//! code –, and it is trusted and connected. The tile's button switches
//! Bluetooth off and on.
//!
//! The shell's media player (ADR 0035 §5): it sees a player come on the
//! session bus, its tile's button and the media keys reach that player –
//! not a button the player cannot –, and the tile is empty once it goes.
//!
//! The screen's brightness (ADR 0035 §5): QEMU's screens speak no DDC/CI, so
//! the control center has no slider for it; with a monitor made up in the
//! service's place it has one, which sets the monitor's brightness and is
//! gone again with the monitor. The real service answers the person at the
//! computer and nobody outside a session.
//!
//! Last, Wi-Fi and Bluetooth switched off in the control center stay off
//! across a restart (rfkill, `radio::switch_off`, `radio::restored`).

use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

use super::desktop::{
    BAR_MARGIN, CONTROL_CENTER_GAP, CONTROL_CENTER_TILE, MENU_BAR, bar_buttons, compositor_count,
    shell_count, wait_for_compositor_count, wait_for_compositor_line,
    wait_for_control_center_grown, wait_for_shell_count, wait_for_shell_line,
};
use super::{Installed, radio};
use crate::paths::Paths;
use crate::say;
use crate::vm::console::{
    Answers, OWNER_CONSOLE_CREDENTIALS, SMOKE_PASSWORD, SMOKE_USER, click, drag, german_presses,
    keys, move_to,
};
use crate::vm::debug::Shell;
use crate::vm::machine::{Machine, test_medium};

/// The tools that ask and play as an app does (libpulse), on the test medium.
const PACTL: &str = "/run/t/pactl";
const PACAT: &str = "/run/t/pacat";
/// PipeWire's own tool, to set a device's route as WirePlumber restores
/// it: without `save`.
const PW_CLI: &str = "/run/t/pw-cli";
/// The other side of the pairing, on the test medium, and its unit.
const PEER: &str = "/run/t/beize-bluetooth-peer";
const PEER_UNIT: &str = "beize-bluetooth-peer.service";
/// What bluetoothd says when two computers connect, each with both roles
/// of the hands-free profile – the test's two controllers in one PipeWire,
/// never a headset or a phone, which have one: BlueZ connects both
/// directions, and PipeWire refuses the second on each side ("Already
/// connected in the opposite direction", `backend-native.c`, answered as
/// unhandled, which libdbus turns into this error).
const TWO_PCS: [&str; 2] = [
    "new_conn_reply() Hands-Free Voice gateway replied with an error: \
     org.freedesktop.DBus.Error.UnknownMethod, Method \"NewConnection\" with signature \
     \"oha{sv}\" on interface \"org.bluez.Profile1\" doesn't exist",
    "new_conn_reply() Hands-Free unit replied with an error: \
     org.freedesktop.DBus.Error.UnknownMethod, Method \"NewConnection\" with signature \
     \"oha{sv}\" on interface \"org.bluez.Profile1\" doesn't exist",
];
/// The same refusal seen by the side that connected: BlueZ on the refusing
/// side closes the channel (`new_conn_reply` → `ext_io_destroy`), and the
/// connecting side's callback hears it reset (`profile.c`, `ext_connect`:
/// "<profile> failed connect to <address>: …"). Which of the lines comes
/// depends on whether that connection had completed – timing.
const TWO_PCS_RESET: (&str, &str) = (
    "ext_connect() Hands-Free ",
    ": Connection reset by peer (104)",
);
/// The same once more: the refused channel was closed before the connecting
/// side's callback looked at it (`ext_connect`, `bt_io_get`; 19.12.).
const TWO_PCS_CLOSED: (&str, &str) = (
    "ext_connect() Unable to get connect data for Hands-Free ",
    ": getpeername: Transport endpoint is not connected (107)",
);
/// The brightness of the monitor made up (os/beize-brightness/tests), a file
/// of the owner's, and what root does once for it: first the real service
/// asked outside any session, then the monitor in its place (as the owner of
/// the file: the service's sandbox leaves even root no capability).
const MONITOR: &str = "/run/beize-monitor/value";
const BRIGHTNESS_SETUP: &str = r#"{ systemd-run --quiet --wait --pipe --uid=nobody varlinkctl --no-pager call /run/beize-brightness/io.beize.Brightness io.beize.Brightness.Watch {} > /run/beize-brightness-nobody 2>&1; chmod 644 /run/beize-brightness-nobody; } && install -d -o smoke /run/beize-monitor && mkdir -p /run/systemd/system/beize-brightness@.service.d && printf "%s\n" "[Service]" "ExecStart=" "ExecStart=/run/t/beize-brightness-monitor /run/beize-monitor/value" "User=smoke" "ProtectSystem=no" > /run/systemd/system/beize-brightness@.service.d/monitor.conf && systemctl daemon-reload"#;
/// The shell's adapter, and the other.
const OURS: &str = "/org/bluez/hci0";
const THEIRS: &str = "/org/bluez/hci1";

pub(super) fn sound(paths: &Paths, installed: &Installed) -> Result<()> {
    let machine = machine(paths, installed, "smoke-sound")?;
    let shell = boot(&machine, 0)?;
    diagnosed(&shell, check(&shell, &machine.qmp()))?;
    shell.stop()?;
    machine.remove()
}

/// Wi-Fi (`radio`): iwd comes with the radios, the shell joins a network, and
/// known ones again once their password changed.
pub(super) fn wifi(paths: &Paths, installed: &Installed) -> Result<()> {
    let machine = machine(paths, installed, "smoke-wifi")?;
    let shell = boot(&machine, 0)?;
    let qmp = machine.qmp();
    let check = || {
        radios_come(&shell, &qmp)?;
        radio::wifi(&shell)?;
        radio::wifi_join(&shell, &qmp)?;
        radio::wifi_changed(&shell)?;
        no_warnings(&shell)
    };
    diagnosed(&shell, check())?;
    shell.stop()?;
    machine.remove()
}

/// Bluetooth (`radio`): the shell pairs, also with a device that lost its key
/// (`repeat` times); and what is switched off stays off.
pub(super) fn bluetooth(paths: &Paths, installed: &Installed, repeat: usize) -> Result<()> {
    let machine = machine(paths, installed, "smoke-bluetooth")?;
    let shell = boot(&machine, repeat)?;
    let qmp = machine.qmp();
    let check = || {
        radios_come(&shell, &qmp)?;
        radio::bluetooth(&shell)?;
        pairing(&shell, &qmp)?;
        // Which of the two sides is faster is chance: one run shows one order.
        for _ in 0..repeat.max(1) {
            lost_key(&shell, &qmp)?;
        }
        radio::switch_off(&shell, &qmp)?;
        no_warnings(&shell)
    };
    diagnosed(&shell, check())?;

    // Switched off stays off: after a restart – the kernel's rfkill starts
    // unblocked – the test devices come again, and systemd-rfkill blocks
    // them as it saved. One run0: the test medium and the devices.
    // The file system noted an error, as after a crash or a bad block: the
    // next start repairs it before it mounts.
    let (status, lines) =
        shell.attempt("run0 sh -c 'echo smoke | tee /sys/fs/ext4/dm-*/trigger_fs_error'")?;
    ensure!(status == 0, "could not damage the file system: {lines:?}");
    shell.power_off()?;
    let shell = boot(&machine, 0)?;
    let after = repaired(&shell).and_then(|()| radio::restored(&shell, &qmp));
    diagnosed(&shell, after)?;
    shell.stop()?;
    machine.remove()
}

/// The machine of these tests: a sound card, the test medium, a desktop.
fn machine(paths: &Paths, installed: &Installed, name: &str) -> Result<Machine> {
    let mut machine = installed.machine.copy_as(paths, name)?;
    machine.test_medium = test_medium(paths)?;
    machine.sound = true;
    // A press on the control center lands on the pixel (`console::click`).
    machine.tablet = true;
    ensure!(
        machine.test_medium.is_some(),
        "no test medium: pactl, pacat and btvirt are missing"
    );
    Ok(machine)
}

/// Starts it, with a password for each question: `repeat` more, for each
/// `lost_key`.
fn boot(machine: &Machine, repeat: usize) -> Result<Shell> {
    // All three tests together: polkit asks for the owner's password thirteen times: run0 to mount the
    // test medium and bring up Bluetooth and Wi-Fi test devices, to call
    // the Wi-Fi service outside any session (`radio::wifi`), to slow udev
    // down for systemd-rfkill (`radio::switch_off`), to start the WPA3 access point
    // (`radio::wifi_changed`), to give Beize another Bluetooth key
    // (`lost_key`), to stop the device service and start it again, the same
    // for networkd (`networkd_goes`), to release
    // the sound card's driver, and to bind it again; and powering off for
    // the file system's error, the restart – the serial console's session is not the seat's active
    // one (the desktop's session is), and logind's power-off asks such a
    // session for an administrator.
    Shell::boot(
        machine,
        &Answers::passwords(&vec![SMOKE_PASSWORD; 14 + repeat]),
        &OWNER_CONSOLE_CREDENTIALS,
        false,
    )
}

/// `result`; failed, with what the services say and their journals.
fn diagnosed(shell: &Shell, result: Result<()>) -> Result<()> {
    if result.is_err() {
        let lines = shell.capture(
            "journalctl -b --no-hostname -o short-monotonic -n 60 \
             _SYSTEMD_USER_UNIT=pipewire.service + _SYSTEMD_USER_UNIT=wireplumber.service \
             + _SYSTEMD_USER_UNIT=pipewire-pulse.service + _SYSTEMD_UNIT=rtkit-daemon.service \
             + SYSLOG_IDENTIFIER=rtkit-daemon + _SYSTEMD_UNIT=polkit.service; \
             loginctl list-sessions --no-legend; loginctl show-user smoke -p Display; \
             p=$(systemctl --user show -P MainPID pipewire.service); \
             for t in /proc/$p/task/*; do echo \"$(cat $t/comm) $(cut -d' ' -f41 $t/stat)\"; done; \
             pkcheck --action-id org.freedesktop.RealtimeKit1.acquire-real-time --process $p; \
             echo pkcheck=$?;              journalctl --user -b -o cat -n 40 -u beize-shell.service; \
             journalctl --user -b -o cat -t beize-bluetooth-peer.service",
        )?;
        for line in lines {
            say!("  | {line}");
        }
        for command in [radio::DIAGNOSIS, radio::TRACE] {
            for line in shell.attempt(command)?.1 {
                say!("  | {line}");
            }
        }
    }
    result
}

/// The owner signs in, and the Bluetooth and Wi-Fi test devices come: the
/// shell sees them up, and the control center has their rows.
fn radios_come(shell: &Shell, qmp: &std::path::Path) -> Result<()> {
    sign_in_at_greeter(shell, qmp)?;
    let (status, lines) = shell.attempt(&format!(
        "run0 sh -c 'mkdir -p /run/t && mount -o ro /dev/disk/by-id/virtio-beize-test /run/t \
         && {}'",
        radio::ROOT_SETUP
    ))?;
    ensure!(
        status == 0,
        "could not mount the test medium or bring up the Bluetooth and Wi-Fi test devices \
         (exit status {status}): {lines:?}"
    );
    radios_seen(shell)
}

/// systemd checked the root file system in the initrd; ext4 mounts what it
/// has not repaired with a warning.
fn repaired(shell: &Shell) -> Result<()> {
    let lines = shell.capture(
        "journalctl -b -o cat -u systemd-fsck-root.service -t systemd-fsck -t kernel \
         | grep -E 'systemd-fsck|e2fsck is recommended|clean,|recovering|contains a file system \
         with errors|files.*blocks' | sed 's/^/BEIZE-FSCK /'",
    )?;
    ensure!(
        lines.iter().any(|l| l.contains("file system with errors"))
            && !lines.iter().any(|l| l.contains("e2fsck is recommended")),
        "the start should have repaired the root file system: {lines:?}"
    );
    say!("  ok: the start found an error on the root file system and repaired it");
    Ok(())
}

/// Moves the pointer, which is drawn into the frame here, until the device
/// was lost. On a busy host the desktop comes up in fewer frames than
/// `BEIZE_LOSE_DEVICE` counts and rests then: the loss would never come
/// (19.12.).
fn draw_until_lost(shell: &Shell, qmp: &std::path::Path) -> Result<()> {
    const MOVES: usize = 20;
    for _ in 0..MOVES {
        if compositor_count(shell, "the GPU dropped the Vulkan device: a new one")? > 0 {
            break;
        }
        drag(qmp, SCREEN, (600, 400), (680, 400), false)?;
    }
    Ok(())
}

fn check(shell: &Shell, qmp: &std::path::Path) -> Result<()> {
    // The card: the HDA controller's driver and its codec's.
    let lines = shell.capture(
        "cat /proc/asound/cards; for c in /sys/bus/hdaudio/devices/*/driver; do \
         echo BEIZE-CODEC-$(basename $(readlink $c)); done",
    )?;
    ensure!(
        lines.iter().any(|l| l.contains("HDA-Intel"))
            && lines
                .iter()
                .any(|l| l == "BEIZE-CODEC-snd_hda_codec_generic"),
        "the sound card is not bound (snd-hda-intel with the generic codec): {lines:?}"
    );

    // Nothing of sound before an app asks: the sockets listen, the services
    // and rtkit wait.
    let lines = shell.capture(
        "systemctl --user is-active pipewire.socket pipewire-pulse.socket pipewire.service \
         pipewire-pulse.service wireplumber.service || true; \
         systemctl is-active rtkit-daemon.service || true",
    )?;
    ensure!(
        lines
            == [
                "active", "active", "inactive", "inactive", "inactive", "inactive"
            ],
        "before an app asks, only PipeWire's sockets should be active (pipewire.socket, \
         pipewire-pulse.socket, pipewire, pipewire-pulse, wireplumber, rtkit): {lines:?}"
    );
    say!("  ok: the sound card is bound; until an app asks, only PipeWire's sockets listen");
    radio::nothing_without_hardware(shell)?;
    say!("  ok: without Bluetooth and Wi-Fi hardware, neither bluetoothd nor iwd runs");

    // The GPU drops the compositor's device as the desktop comes up: it
    // goes on drawing on a new one, as all that follows shows.
    shell.capture("systemctl --user set-environment BEIZE_LOSE_DEVICE=30")?;
    sign_in_at_greeter(shell, qmp)?;
    draw_until_lost(shell, qmp)?;
    wait_for_compositor_line(shell, "drawing goes on, on a new Vulkan device")?;
    let lines = shell.capture(
        "sleep 3; journalctl --user -b -u beize-compositor.service -o cat \
         | grep -E 'a frame failed|of another device' | sed 's/^/BEIZE-FAILED /'",
    )?;
    ensure!(
        matches!(&lines[..], [one] if one.contains("the GPU dropped the device")),
        "with a new device one frame should have failed, no more: {lines:?}"
    );
    say!("  ok: the GPU dropped the compositor's device, and the desktop goes on on a new one");
    let said = devices_said(shell, &[])?;
    ensure!(
        said == [
            "sound 0000:00:14.0 (snd_hda_intel) up",
            "sound 0000:00:15.0 no driver",
            "display 0000:00:01.0 (virtio-pci) up"
        ],
        "the shell should see the HDA card up and the AC'97 chip without a driver, \
         neither Bluetooth nor Wi-Fi, and the GPU up: {said:?}"
    );
    say!("  ok: the shell sees the sound card up, a chip without a driver as such");

    // The device service goes, its socket first, and comes again: the shell
    // asks again with growing pauses until it answers (beize_varlink::
    // follow), not only once the control center opens.
    let chain = format!("devices: {}", said.join(", "));
    let before = shell_count(shell, &chain)?;
    let (failing, answering) = (
        shell_count(shell, "not responding: devices")?,
        shell_count(shell, "not responding: none")?,
    );
    let (status, lines) = shell.attempt(
        "run0 sh -c 'systemctl stop beize-devices.socket \
         && systemctl stop \"beize-devices@*.service\"'",
    )?;
    ensure!(status == 0, "could not stop the device service: {lines:?}");
    let failed = wait_for_shell_line(shell, |l| {
        l.contains("the device service: ") && l.ends_with("asked again in 2 s")
    })?;
    wait_for_shell_count(shell, "not responding: devices", failing + 1)?;
    let (status, lines) = shell.attempt("run0 systemctl start beize-devices.socket")?;
    ensure!(status == 0, "could not start the device service: {lines:?}");
    wait_for_shell_count(shell, &chain, before + 1)?;
    wait_for_shell_count(shell, "not responding: none", answering + 1)?;
    say!(
        "  ok: the device service went and came again; the shell asked until it answered: {failed}"
    );
    networkd_goes(shell, qmp)?;

    no_brightness(shell)?;

    let (status, lines) = shell.attempt(&format!(
        "run0 sh -c 'mkdir -p /run/t && mount -o ro /dev/disk/by-id/virtio-beize-test /run/t \
         && {BRIGHTNESS_SETUP} && {}'",
        radio::ROOT_SETUP
    ))?;
    ensure!(
        status == 0,
        "could not mount the test medium or bring up the Bluetooth and Wi-Fi test devices \
         (exit status {status}): {lines:?}"
    );

    // An app asks through libpulse: pipewire-pulse answers, and WirePlumber
    // makes the card an output, the default one.
    // Without one, which session holds the seat says why: the sound card
    // is the active session's (uaccess).
    let lines = shell.capture(&format!(
        "for i in $(seq 300); do {PACTL} list short sinks 2>/dev/null | grep -q alsa_output. \
         && break; sleep 0.2; [ $i -lt 300 ]; done; {PACTL} info; {PACTL} list short sinks; \
         {PACTL} list short sinks | grep -q alsa_output. \
         || {{ loginctl list-sessions --no-legend; \
         journalctl -b -u beize-login.service -o short-monotonic --no-pager | tail -n 30; }}"
    ))?;
    ensure!(
        lines
            .iter()
            .any(|l| l.starts_with("Server Name: PulseAudio (on PipeWire ")),
        "pipewire-pulse did not answer libpulse: {lines:?}"
    );
    let sink = lines
        .iter()
        .find_map(|l| l.strip_prefix("Default Sink: "))
        .filter(|s| s.starts_with("alsa_output."))
        .with_context(|| format!("the sound card is not the default output: {lines:?}"))?
        .to_owned();
    say!("  ok: libpulse reaches pipewire-pulse; the card is the default output ({sink})");

    // It plays: silence from libpulse, in the format of a browser, until the
    // card's DMA runs; meanwhile PipeWire's audio thread is real time.
    let lines = shell.capture(&format!(
        "{PACAT} --raw --format=s16le --rate=48000 --channels=2 < /dev/zero & a=$!; \
         for i in $(seq 300); do grep -qs RUNNING /proc/asound/card*/pcm*p/sub0/status && break; \
         sleep 0.2; [ $i -lt 300 ]; done; grep -hs ^state /proc/asound/card*/pcm*p/sub0/status; \
         p=$(systemctl --user show -P MainPID pipewire.service); \
         ps -L -o cls=,comm= -p $p | sed 's/^ */BEIZE-THREAD-/'; \
         awk '/^Max realtime priority/ {{print \"BEIZE-RTPRIO-\" $4 \"-\" $5}}' /proc/$p/limits; \
         systemctl is-active rtkit-daemon.service; kill $a"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "state: RUNNING"),
        "what libpulse played did not drive the sound card: {lines:?}"
    );
    ensure!(
        lines.iter().any(|l| l == "BEIZE-THREAD-RR data-loop.0"),
        "PipeWire's audio thread does not run in real time (SCHED_RR, rtkit's policy): \
         {lines:?}"
    );
    ensure!(
        lines.iter().any(|l| l == "BEIZE-RTPRIO-0-0") && lines.iter().any(|l| l == "active"),
        "real time should come from rtkit, not from limits that allow it to the whole \
         process (RLIMIT_RTPRIO 0, rtkit active): {lines:?}"
    );
    say!(
        "  ok: what libpulse plays drives the sound card; PipeWire's audio thread runs in real \
         time, granted by rtkit"
    );

    // With them the control center has its rows: network, Bluetooth,
    // light/dark, volume.
    radios_seen(shell)?;
    volume(shell, qmp)?;
    media(shell, qmp)?;
    brightness(shell, qmp)?;
    input(shell, qmp)?;
    no_warnings(shell)?;

    // The driver releases the HDA controller, as iwlwifi releases a device
    // whose firmware fails (`device_release_driver`): a driver exists, but
    // the device is not up. Last, as PipeWire loses its card.
    let driver = "/sys/bus/pci/drivers/snd_hda_intel";
    let (status, lines) =
        shell.attempt(&format!("run0 sh -c 'echo 0000:00:14.0 > {driver}/unbind'"))?;
    ensure!(
        status == 0,
        "could not release the sound card's driver: {lines:?}"
    );
    let said = devices_said(shell, &["0000:00:14.0 (snd_hda_intel) cannot start"])?;
    ensure!(
        said.contains(&"sound 0000:00:14.0 (snd_hda_intel) cannot start".to_owned()),
        "released by its driver, the HDA controller should not start: {said:?}"
    );
    let (status, lines) =
        shell.attempt(&format!("run0 sh -c 'echo 0000:00:14.0 > {driver}/bind'"))?;
    ensure!(
        status == 0,
        "could not bind the sound card's driver: {lines:?}"
    );
    let said = devices_said(shell, &["0000:00:14.0 (snd_hda_intel) up"])?;
    ensure!(
        said.contains(&"sound 0000:00:14.0 (snd_hda_intel) up".to_owned()),
        "bound again, the HDA card should be up: {said:?}"
    );
    say!("  ok: released by its driver the sound card cannot start, bound again it is up");
    Ok(())
}

/// The shell saw the test devices come: hci_vhci's controllers and
/// mac80211_hwsim's radios have no bus, they are up, with the driver of the
/// radio (its device's).
fn radios_seen(shell: &Shell) -> Result<()> {
    let said = devices_said(shell, &["bluetooth hci1", "wifi phy2"])?;
    let radios: Vec<&String> = said
        .iter()
        .filter(|d| d.starts_with("bluetooth ") || d.starts_with("wifi "))
        .collect();
    ensure!(
        radios.len() == 5
            && said.contains(&"bluetooth hci0 up".to_owned())
            && said.contains(&"bluetooth hci1 up".to_owned())
            && radios
                .iter()
                .filter(|d| d.starts_with("wifi phy") && d.ends_with(" up"))
                .count()
                == 3,
        "after the test devices came, the shell should see two Bluetooth controllers and \
         three Wi-Fi radios up: {said:?}"
    );
    say!("  ok: the shell saw the Bluetooth and Wi-Fi test devices come, up");
    Ok(())
}

/// All of it without a warning: no plugin missing, no request refused.
/// bluetoothd and WirePlumber, which follows its devices, without the
/// time of `lost_key`, whose failures are made.
fn no_warnings(shell: &Shell) -> Result<()> {
    let units = radio::UNITS
        .iter()
        .filter(|unit| **unit != "bluetooth.service")
        .map(|unit| format!("+ _SYSTEMD_UNIT={unit} "))
        .collect::<String>();
    let lines = shell.capture(&format!(
        "w() {{ journalctl -b -p warning -o cat --no-hostname \"$@\"; }}; \
         {{ w _SYSTEMD_USER_UNIT=pipewire.service + _SYSTEMD_USER_UNIT=pipewire-pulse.service \
         {units}; \
         b() {{ w _SYSTEMD_UNIT=bluetooth.service + _SYSTEMD_USER_UNIT=wireplumber.service \
         \"$@\"; }}; \
         if [ -s {LOST_KEY_TIMES} ]; then \
         b | head -n -$(b --after-cursor=\"$(sed -n 1p {LOST_KEY_TIMES})\" | wc -l); \
         b --after-cursor=\"$(tail -n 1 {LOST_KEY_TIMES})\"; else b; fi; }} \
         | sed 's/^/BEIZE-WARNING /'"
    ))?;
    let warnings: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("BEIZE-WARNING "))
        .filter(|l| !TWO_PCS.iter().any(|said| l.ends_with(said)))
        .filter(|l| {
            ![TWO_PCS_RESET, TWO_PCS_CLOSED]
                .iter()
                .any(|(start, end)| l.contains(start) && l.ends_with(end))
        })
        .collect();
    ensure!(
        warnings.is_empty(),
        "PipeWire, pipewire-pulse, WirePlumber, bluetoothd or iwd warned: {warnings:?}"
    );
    say!("  ok: PipeWire, pipewire-pulse, WirePlumber, bluetoothd and iwd ran without a warning");
    Ok(())
}

/// The shell's volume against the server's (`pactl`), each step said by
/// both: set elsewhere, by the keys, by a press on the slider.
fn volume(shell: &Shell, qmp: &std::path::Path) -> Result<()> {
    sound_said(shell, " on ")?;
    server_goes(shell)?;
    // Not for a first level: the session's start, the server back
    // (0.5.141 showed it as the session began).
    let shown = shell_count(shell, "level display: Volume shown")?;
    ensure!(
        shown == 0,
        "the level display showed {shown} times before the volume changed"
    );
    let gone = shell_count(shell, "level display gone")?;
    let faded = compositor_count(shell, "animation: fades in")?;
    pactl(shell, "set-sink-volume @DEFAULT_SINK@ 50%")?;
    let said = sound_said(shell, "50 % on ")?;
    ensure!(
        server(shell)? == (50, false),
        "the server does not have the volume set (50 %): {said}"
    );
    // An app's change is the user's (PipeWire's `save`, ADR 0035 §5).
    wait_for_shell_count(shell, "level display: Volume shown", shown + 1)?;
    say!("  ok: the shell heard a volume set by an app, and showed it: {said}");

    // A sixteenth down from 8/16: 7/16, 44 %. With the control center
    // closed, the level shows a moment (the shell's `hud`) – still, from
    // the app's change –, then goes by itself.
    keys(qmp, &["volumedown"])?;
    let said = sound_said(shell, "44 % on ")?;
    ensure!(
        server(shell)? == (44, false),
        "the volume key down should leave 7/16 (44 %) at the server: {said}"
    );
    keys(qmp, &["audiomute"])?;
    let said = sound_said(shell, "44 % muted on ")?;
    ensure!(
        server(shell)? == (44, true),
        "the mute key should mute the output: {said}"
    );
    // Up unmutes, and a sixteenth up: 8/16.
    keys(qmp, &["volumeup"])?;
    let said = sound_said(shell, "50 % on ")?;
    ensure!(
        server(shell)? == (50, false),
        "the volume key up should unmute and leave 8/16 (50 %): {said}"
    );
    wait_for_shell_count(shell, "level display gone", gone + 1)?;
    say!(
        "  ok: the volume keys step by a sixteenth and mute, up unmutes, the level shown a \
         moment: {said}"
    );
    restored(shell)?;
    // Its first frame is complete and in its place (0.5.141: it flashed
    // lower, drawn before the compositor configured it), and the compositor
    // fades it in, not the shell: the compositor says where each panel's
    // first picture lay (`layers.rs` `panel_shown`). The tile as wide as
    // the control center, the gap above it; at the top right below the bar.
    wait_for_compositor_count(shell, "animation: fades in", faded + 1)?;
    let w = 4 * CONTROL_CENTER_TILE + 3 * CONTROL_CENTER_GAP;
    let h = CONTROL_CENTER_GAP + CONTROL_CENTER_TILE;
    let want = format!(
        "panel shown level {w}x{h} at {},{MENU_BAR} in {w}x{h}",
        SCREEN.0 - BAR_MARGIN - w
    );
    let firsts = shell.capture(
        "journalctl --user -b -u beize-compositor.service -o cat | grep '^panel shown level '",
    )?;
    ensure!(
        !firsts.is_empty() && firsts.iter().all(|l| *l == want),
        "the level display's first picture should be \"{want}\": {firsts:?}"
    );
    say!(
        "  ok: the level display shows first complete, in its place, faded in by the compositor: {want}"
    );

    // The sound tile, the fourth row below the network's, the Bluetooth's
    // and the light/dark tile's, four cells wide; its slider below its
    // title, 48 from the tile's top (os/beize-shell/src/control_center.rs:
    // `Slider`): the small speaker's centre 26 from its side, the track
    // from 64 to 232 (the knob, a capsule, flush with the bar's ends) – a press three quarters along it.
    let (opened, closed) = (
        shell_count(shell, "ControlCenter open")?,
        shell_count(shell, "ControlCenter closed")?,
    );
    let (_, button) = bar_buttons(shell)?;
    click(qmp, SCREEN, button, 1)?;
    wait_for_shell_count(shell, "ControlCenter open", opened + 1)?;
    wait_for_control_center_grown(shell, opened + 1)?;
    let width = 4 * CONTROL_CENTER_TILE + 3 * CONTROL_CENTER_GAP;
    let left = SCREEN.0 - BAR_MARGIN - width;
    let top = MENU_BAR + CONTROL_CENTER_GAP;
    let y = i32::try_from(top + 3 * (CONTROL_CENTER_TILE + CONTROL_CENTER_GAP) + 48)?;
    click(qmp, SCREEN, (i32::try_from(left + 64 + 168 * 3 / 4)?, y), 1)?;
    let said = sound_said_after(shell, "% on ", "50 % on ")?;
    let shown: u32 = said
        .split(" %")
        .next()
        .and_then(|v| v.parse().ok())
        .with_context(|| format!("the shell's volume is no number: {said}"))?;
    let (at_server, muted) = server(shell)?;
    ensure!(
        (65..=85).contains(&shown) && at_server == shown && !muted,
        "a press three quarters along the slider should set about 75 %, at the server as \
         shown ({at_server} %): {said}"
    );
    say!("  ok: a press on the control center's slider set the volume the server has: {said}");

    // The small speaker mutes and the level stays (Windows 11's quick
    // settings); a second press unmutes at that level.
    let speaker = (i32::try_from(left + 26)?, y);
    for muted in [true, false] {
        click(qmp, SCREEN, speaker, 1)?;
        let want = if muted {
            format!("{shown} % muted on ")
        } else {
            format!("{shown} % on ")
        };
        let said = sound_said(shell, &want)?;
        ensure!(
            server(shell)? == (shown, muted),
            "a press on the speaker should leave {shown} % and muted {muted} at the server: \
             {said}"
        );
    }
    // Muted, a press on the slider is heard again.
    click(qmp, SCREEN, speaker, 1)?;
    sound_said(shell, &format!("{shown} % muted on "))?;
    click(qmp, SCREEN, (i32::try_from(left + 64 + 168 * 3 / 4)?, y), 1)?;
    let said = sound_said(shell, &format!("{shown} % on "))?;
    ensure!(
        server(shell)? == (shown, false),
        "a press on the slider should unmute: {said}"
    );
    keys(qmp, &["esc"])?;
    wait_for_shell_count(shell, "ControlCenter closed", closed + 1)?;
    say!("  ok: a press on the speaker muted at {shown} %, a second one or the slider unmuted");
    Ok(())
}

/// Four microphones that come – virtual sources, as PipeWire's own recipe
/// makes them – are listed among the sound's inputs; with the first
/// recording, a press on the last one's row makes it the input: the
/// server's default source, as the shell says. Four, so that the module is
/// taller than the grid and the control center grows, as on the owner's
/// computer with five outputs (0.5.138: no press on an input arrived).
/// The sound server goes, its socket too, and only the socket comes again,
/// as after `systemctl --user stop` and a new login's start: the shell asks
/// again by the one rule for services (beize_varlink::retry), and the
/// socket starts the server – it does not wait for a server to announce
/// itself, which one started by its socket never does.
fn server_goes(shell: &Shell) -> Result<()> {
    let none = shell_count(shell, "sound: none")?;
    let (failing, answering) = (
        shell_count(shell, "not responding: sound")?,
        shell_count(shell, "not responding: none")?,
    );
    let (status, lines) =
        shell.attempt("systemctl --user stop pipewire-pulse.socket pipewire-pulse.service")?;
    ensure!(status == 0, "could not stop pipewire-pulse: {lines:?}");
    wait_for_shell_count(shell, "sound: none", none + 1)?;
    wait_for_shell_count(shell, "not responding: sound", failing + 1)?;
    let (status, lines) = shell.attempt("systemctl --user start pipewire-pulse.socket")?;
    ensure!(
        status == 0,
        "could not start pipewire-pulse.socket: {lines:?}"
    );
    let back = sound_said(shell, " on ")?;
    wait_for_shell_count(shell, "not responding: none", answering + 1)?;
    say!("  ok: the sound server went and its socket came again; the shell asked again: {back}");
    Ok(())
}

/// networkd goes with its sockets, and a change of its state files makes the
/// shell ask it in vain; then only its sockets come again, without a change
/// of the files: the shell asks again by itself (beize_varlink::retry), and
/// the call starts networkd – it does not wait for the next change.
/// Meanwhile the control center greys the network's tile and says why: the
/// line, too long for the tile, scrolls while the pointer rests on it, and
/// a press asks again.
fn networkd_goes(shell: &Shell, qmp: &std::path::Path) -> Result<()> {
    const ONLINE: &str = "network: Status { kind: Some(Ethernet), connected: true }";
    // All of them: any one left starts networkd again (resolved calls its
    // hook), and the stop is cancelled.
    const SOCKETS: &str = "systemd-networkd.socket systemd-networkd-varlink.socket \
         systemd-networkd-varlink-metrics.socket systemd-networkd-resolve-hook.socket";
    // A refused call (the first failure may also be the connection's
    // reset); the pause it names depends on how many came before and when
    // the state file's change asked: only once in this boot.
    const FAILED: &str = "asking networkd: /run/systemd/netif/io.systemd.Network: \
         Connection refused (os error 111); asked again in ";
    let online = shell_count(shell, ONLINE)?;
    let (failing, answering) = (
        shell_count(shell, "not responding: network")?,
        shell_count(shell, "not responding: none")?,
    );
    let (status, lines) = shell.attempt(&format!(
        "run0 sh -c 'systemctl stop {SOCKETS} systemd-networkd.service \
         && cp /run/systemd/netif/state /run/systemd/netif/.beize-state \
         && mv /run/systemd/netif/.beize-state /run/systemd/netif/state'"
    ))?;
    ensure!(status == 0, "could not stop networkd: {lines:?}");
    let failed = wait_for_shell_line(shell, |l| l.starts_with(FAILED))?;
    wait_for_shell_count(shell, "not responding: network", failing + 1)?;
    greyed_network(shell, qmp)?;
    let (status, lines) = shell.attempt(&format!("run0 systemctl start {SOCKETS}"))?;
    ensure!(status == 0, "could not start networkd's sockets: {lines:?}");
    wait_for_shell_count(shell, ONLINE, online + 1)?;
    wait_for_shell_count(shell, "not responding: none", answering + 1)?;
    say!(
        "  ok: networkd went and its sockets came again; the shell asked until it answered: {failed}"
    );
    Ok(())
}

/// The network's tile, greyed while networkd does not answer: the pointer
/// rests on it, its line ("Service Not Responding", longer than the
/// tile) scrolls after a second; a press on it asks the services again.
fn greyed_network(shell: &Shell, qmp: &std::path::Path) -> Result<()> {
    const SCROLLS: &str = "control center: the line of Network scrolls";
    const ASKED: &str = "control center: asked the services again";
    let (opened, closed, scrolls, asked) = (
        shell_count(shell, "ControlCenter open")?,
        shell_count(shell, "ControlCenter closed")?,
        shell_count(shell, SCROLLS)?,
        shell_count(shell, ASKED)?,
    );
    let (_, button) = bar_buttons(shell)?;
    click(qmp, SCREEN, button, 1)?;
    wait_for_shell_count(shell, "ControlCenter open", opened + 1)?;
    wait_for_control_center_grown(shell, opened + 1)?;
    // The network's tile: top left, two cells wide.
    let width = 4 * CONTROL_CENTER_TILE + 3 * CONTROL_CENTER_GAP;
    let left = SCREEN.0 - BAR_MARGIN - width;
    let tile = (
        i32::try_from(left + CONTROL_CENTER_TILE + CONTROL_CENTER_GAP / 2)?,
        i32::try_from(MENU_BAR + CONTROL_CENTER_GAP + CONTROL_CENTER_TILE / 2)?,
    );
    move_to(qmp, SCREEN, tile)?;
    wait_for_shell_count(shell, SCROLLS, scrolls + 1)?;
    click(qmp, SCREEN, tile, 1)?;
    wait_for_shell_count(shell, ASKED, asked + 1)?;
    keys(qmp, &["esc"])?;
    wait_for_shell_count(shell, "ControlCenter closed", closed + 1)?;
    // Away from where the level display shows: under the pointer it stays.
    move_to(qmp, SCREEN, (640, 600))?;
    say!(
        "  ok: the network's tile said networkd does not answer; resting on it, its line \
         scrolled, a press asked again"
    );
    Ok(())
}

fn input(shell: &Shell, qmp: &std::path::Path) -> Result<()> {
    let before = said_input(shell, " of ")?;
    let inputs: usize = before
        .rsplit(" of ")
        .next()
        .and_then(|n| n.parse().ok())
        .with_context(|| format!("the shell's inputs are no number: {before}"))?;
    for name in ["A", "B", "C", "D"] {
        pactl(
            shell,
            &format!(
                "load-module module-null-sink media.class=Audio/Source/Virtual \
                 sink_name=beize-microphone-{name} channel_map=front-left,front-right \
                 sink_properties=device.description=Microphone-{name}"
            ),
        )?;
    }
    pactl(shell, "set-default-source beize-microphone-A")?;
    // All listed before the module opens: the last row is the last.
    let listed = said_input(shell, &format!("Microphone-A of {}", inputs + 4))?;
    // The sound's module: the button at the end of the sound tile, the
    // fourth row (`volume`). Its rows: "Output", the outputs, "Input", the
    // inputs – the last microphone to come, the last.
    let (_, button) = bar_buttons(shell)?;
    let opened = shell_count(shell, "ControlCenter open")?;
    click(qmp, SCREEN, button, 1)?;
    wait_for_shell_count(shell, "ControlCenter open", opened + 1)?;
    wait_for_control_center_grown(shell, opened + 1)?;
    let width = 4 * CONTROL_CENTER_TILE + 3 * CONTROL_CENTER_GAP;
    let left = SCREEN.0 - BAR_MARGIN - width;
    let top = MENU_BAR + CONTROL_CENTER_GAP;
    let outputs = (
        i32::try_from(left + width - 32)?,
        i32::try_from(top + 3 * (CONTROL_CENTER_TILE + CONTROL_CENTER_GAP) + 48)?,
    );
    let shown = shell_count(shell, "control center: module Outputs shown")?;
    click(qmp, SCREEN, outputs, 1)?;
    wait_for_shell_count(shell, "control center: module Outputs shown", shown + 1)?;
    let rows = rows_said(shell, 5)?;
    let row = rows.last().context("the sound's module has no rows")?;
    let at = (
        i32::try_from(left)? + row.0,
        i32::try_from(MENU_BAR)? + row.1,
    );
    click(qmp, SCREEN, at, 1)?;
    let said = said_input(shell, "Microphone-D of ")?;
    let lines = shell.capture(&format!("{PACTL} get-default-source"))?;
    ensure!(
        lines.iter().any(|l| l == "beize-microphone-D"),
        "a press on the last microphone should make it the server's input: {lines:?} \
         (the shell: {listed}, then {said})"
    );
    say!(
        "  ok: the sound's module, grown taller than the grid, listed the microphones; a press made the last the input: {said}"
    );
    // A press beside the control center takes the module back to the grid,
    // as macOS'; only the next one closes it. Escape does the same.
    let closed = shell_count(shell, "ControlCenter closed")?;
    let back = "control center: back from module Outputs";
    let backs = shell_count(shell, back)?;
    let beside = (i32::try_from(left)? - 300, at.1);
    click(qmp, SCREEN, beside, 1)?;
    wait_for_shell_count(shell, back, backs + 1)?;
    ensure!(
        shell_count(shell, "ControlCenter closed")? == closed,
        "a press beside the control center should take its module back, not close it"
    );
    click(qmp, SCREEN, beside, 1)?;
    wait_for_shell_count(shell, "ControlCenter closed", closed + 1)?;
    let opened = shell_count(shell, "ControlCenter open")?;
    click(qmp, SCREEN, button, 1)?;
    wait_for_shell_count(shell, "ControlCenter open", opened + 1)?;
    wait_for_control_center_grown(shell, opened + 1)?;
    let shown = shell_count(shell, "control center: module Outputs shown")?;
    click(qmp, SCREEN, outputs, 1)?;
    wait_for_shell_count(shell, "control center: module Outputs shown", shown + 1)?;
    keys(qmp, &["esc"])?;
    wait_for_shell_count(shell, back, backs + 2)?;
    ensure!(
        shell_count(shell, "ControlCenter closed")? == closed + 1,
        "Escape should take the module back first, not close the control center"
    );
    keys(qmp, &["esc"])?;
    wait_for_shell_count(shell, "ControlCenter closed", closed + 2)?;
    say!(
        "  ok: a press beside the control center or Escape took the module back to the grid, \
         a second one closed it"
    );
    let (status, lines) = shell.attempt(&format!(
        "{PACTL} list short modules | grep module-null-sink | cut -f1 \
         | while read m; do {PACTL} unload-module $m; done; echo GONE"
    ))?;
    ensure!(
        status == 0 && lines.iter().any(|l| l == "GONE"),
        "could not take the microphones away: {lines:?}"
    );
    Ok(())
}

/// The shell's last `sound input:` line once it holds `part`.
fn said_input(shell: &Shell, part: &str) -> Result<String> {
    let lines = shell.capture(&format!(
        "said() {{ journalctl --user -b -u beize-shell.service -o cat \
         | grep '^sound input: ' | tail -n 1; }}; \
         for i in $(seq 300); do said | grep -qF -- '{part}' && break; sleep 0.2; [ $i -lt 300 ]; done; said"
    ))?;
    let line = lines
        .iter()
        .find_map(|l| l.strip_prefix("sound input: "))
        .with_context(|| format!("the shell said nothing of the input: {lines:?}"))?;
    ensure!(
        line.contains(part),
        "the shell's input should hold {part:?}: {line}"
    );
    Ok(line.to_owned())
}

/// The real service: the machine's screen has no DDC/CI, so it has no
/// screen to set, and says so to the person at the computer.
fn no_brightness(shell: &Shell) -> Result<()> {
    wait_for_shell_count(shell, "brightness: none", 1)?;
    let (status, lines) = shell.attempt(
        "systemd-run --user --wait --pipe --quiet varlinkctl --no-pager --json=short call \
         /run/beize-brightness/io.beize.Brightness io.beize.Brightness.Watch '{}' 2>&1",
    )?;
    ensure!(
        status == 0 && lines.iter().any(|l| l.contains("\"screens\":[]")),
        "the brightness service should answer the owner that no screen can be set: {lines:?}"
    );
    say!("  ok: no screen here can be set: the shell shows no brightness");
    Ok(())
}

/// The brightness' slider: there with a monitor that can be set, its press
/// sets the monitor, and gone with it.
fn brightness(shell: &Shell, qmp: &std::path::Path) -> Result<()> {
    let lines = shell.capture("cat /run/beize-brightness-nobody")?;
    ensure!(
        lines
            .iter()
            .any(|l| l.contains("io.beize.Brightness.NotAuthorized")),
        "a caller outside any session should not reach the screens: {lines:?}"
    );
    let opened = shell_count(shell, "ControlCenter open")?;
    let closed = shell_count(shell, "ControlCenter closed")?;
    let appeared = compositor_count(shell, "animation: control center appeared")?;
    let none = shell_count(shell, "brightness: none")?;
    let (_, button) = bar_buttons(shell)?;
    let open = |times: usize| -> Result<()> {
        click(qmp, SCREEN, button, 1)?;
        wait_for_shell_count(shell, "ControlCenter open", opened + times)?;
        wait_for_compositor_count(
            shell,
            "animation: control center appeared",
            appeared + times,
        )
    };
    shell.capture(&format!("echo 75 > {MONITOR}"))?;
    open(1)?;
    wait_for_shell_count(shell, "brightness: DP-1 75 %", 1)?;
    // Its tile is the fourth row; the track from 64 to 276 – a press a
    // quarter along it (os/beize-shell/src/control_center.rs: `Slider`).
    let left = SCREEN.0 - BAR_MARGIN - 4 * CONTROL_CENTER_TILE - 3 * CONTROL_CENTER_GAP;
    let top = MENU_BAR + CONTROL_CENTER_GAP;
    let y = i32::try_from(top + 3 * (CONTROL_CENTER_TILE + CONTROL_CENTER_GAP) + 48)?;
    click(qmp, SCREEN, (i32::try_from(left + 64 + 212 / 4)?, y), 1)?;
    wait_for_shell_count(shell, "brightness: DP-1 25 %", 1)?;
    let lines = shell.capture(&format!(
        "for i in $(seq 300); do [ \"$(cat {MONITOR})\" = 25 ] && break; sleep 0.2; [ $i -lt 300 ]; done; \
         cat {MONITOR}"
    ))?;
    ensure!(
        lines == ["25"],
        "a press a quarter along the slider should set the monitor to 25 of 100: {lines:?}"
    );
    // The monitor refuses the next level: the slider goes back to what it has.
    shell.capture(&format!("chmod 444 {MONITOR}"))?;
    click(qmp, SCREEN, (i32::try_from(left + 64 + 212 * 3 / 4)?, y), 1)?;
    wait_for_shell_count(shell, "brightness: DP-1 25 %", 2)?;
    shell.capture(&format!("chmod 644 {MONITOR}"))?;
    keys(qmp, &["esc"])?;
    wait_for_shell_count(shell, "ControlCenter closed", closed + 1)?;

    shell.capture(&format!("rm {MONITOR}"))?;
    open(2)?;
    wait_for_shell_count(shell, "brightness: none", none + 1)?;
    keys(qmp, &["esc"])?;
    wait_for_shell_count(shell, "ControlCenter closed", closed + 2)?;
    say!(
        "  ok: with a monitor that can be set the control center has its slider, which set it \
         to 25 %, and back to 25 % when the monitor refused 75 %; without one it has none; a caller outside any session may not set it"
    );
    Ok(())
}

/// The link the pairing opened, which the shell's adapter leads, has
/// bluetoothd's supervision timeout of 5 s (`/usr/lib/beize/bluetooth.conf`)
/// and not the controller's 20 s: the kernel wrote it to the controller once
/// the link was up (kernel patch 0005), and btvirt took it (BlueZ patch
/// 0003); btmon has recorded since root set the devices up
/// (`radio::ROOT_SETUP`). Without it AirPods carried out of range stayed connected (0.5.137).
fn supervision_timeout(shell: &Shell) -> Result<()> {
    let file = radio::BTMON_FILE;
    let lines = shell.capture(&format!(
        "for i in $(seq 50); do /run/t/btmon -r {file} 2>/dev/null \
         | grep -qF '(0x03|0x0037)' && break; sleep 0.2; [ $i -lt 50 ]; done; \
         /run/t/btmon -r {file} 2>/dev/null | grep -F -A3 '(0x03|0x0037)' \
         | sed 's/^ */BEIZE-LSTO /'"
    ))?;
    let said: Vec<&str> = lines
        .iter()
        .filter_map(|l| l.strip_prefix("BEIZE-LSTO "))
        .collect();
    ensure!(
        said.iter()
            .any(|l| l.starts_with("Timeout: 5000.000 msec (0x1f40)"))
            && said.iter().any(|l| l.starts_with("Status: Success")),
        "the kernel should give the link the shell's adapter leads bluetoothd's supervision \
         timeout of 5 s (LinkSupervisionTimeout=8000): {lines:?}"
    );
    say!(
        "  ok: the link the shell leads gives up on a silent device after 5 s, not the \
         controller's 20 s"
    );
    Ok(())
}

/// The other side holds another key than Beize – as the AirPods, reset
/// and paired anew, in 0.5.138: the controller's Authentication Failure,
/// BlueZ' `br-connection-key-missing` –: one press on its row in the shell
/// pairs it anew, with the usual question, and it is connected again; no
/// "Couldn't Connect" in between. btvirt pairs by itself when the other
/// side has no key at all, so Beize's stored key is changed instead, with
/// bluetoothd stopped – and masked meanwhile: anyone asking for BlueZ on the
/// bus starts it, which cancels the stop –; the other side's agent comes
/// again after it.
fn lost_key(shell: &Shell, qmp: &std::path::Path) -> Result<()> {
    const ANEW: &str = "Bluetooth: pairing beize anew, it lost Beize's key";
    // btvirt's controllers always give 000000 (`btdev.c`).
    const ASKED: &str = "Bluetooth dialog: confirm 000000";
    const BY_ITSELF: &str = "Bluetooth: the device paired by itself";
    const DONE: &str = "Bluetooth: Pairing beize: done";
    const MET: &str = "Bluetooth: pairing anew: ";
    shell.capture(&format!(
        "[ -e {LOST_KEY_TIMES} ] || {JOURNAL_HERE} > {LOST_KEY_TIMES}"
    ))?;
    let readies = shell
        .capture(&format!(
            "journalctl --user -b -t {PEER_UNIT} -o cat | grep -c '^BEIZE-PEER ready'"
        ))?
        .first()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(0);
    let lines = shell.capture(&format!(
        "d=$(busctl tree org.bluez --list | grep '^{OURS}/dev_' | head -n 1); \
         busctl call org.bluez $d org.bluez.Device1 Disconnect; \
         for i in $(seq 100); do busctl get-property org.bluez $d org.bluez.Device1 Connected \
         | grep -q false && break; sleep 0.2; [ $i -lt 100 ]; done; \
         ours=$(busctl get-property org.bluez {OURS} org.bluez.Adapter1 Address | cut -d '\"' -f 2); \
         theirs=$(busctl get-property org.bluez $d org.bluez.Device1 Address | cut -d '\"' -f 2); \
         systemctl --user stop {PEER_UNIT} || true; systemctl --user reset-failed {PEER_UNIT} 2>/dev/null || true; \
         run0 sh -c \"systemctl mask --runtime --quiet bluetooth && systemctl stop bluetooth && sed -i '/^\\[LinkKey\\]/,/^\\[/ \
         s/^Key=.*/Key=00112233445566778899AABBCCDDEEFF/' /var/lib/bluetooth/$ours/$theirs/info \
         && grep -q '^Key=00112233445566778899AABBCCDDEEFF' /var/lib/bluetooth/$ours/$theirs/info \
         && systemctl unmask --runtime --quiet bluetooth && systemctl start bluetooth\" && {{ \
         for i in $(seq 100); do busctl get-property org.bluez {THEIRS} org.bluez.Adapter1 Powered \
         2>/dev/null | grep -q true && break; sleep 0.2; [ $i -lt 100 ]; done; \
         systemd-run --user --quiet --unit={PEER_UNIT} -p SyslogIdentifier={PEER_UNIT} {PEER} {THEIRS}; \
         for i in $(seq 300); do [ $(journalctl --user -b -t {PEER_UNIT} -o cat \
         | grep -c '^BEIZE-PEER ready') -gt {readies} ] && break; sleep 0.2; [ $i -lt 300 ]; done; \
         echo FORGOTTEN; }}"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "FORGOTTEN"),
        "could not give Beize another key than the other side's: {lines:?}"
    );
    let anew = shell_count(shell, ANEW)?;

    let opened = shell_count(shell, "ControlCenter open")?;
    let modules = shell_count(shell, "control center: module Devices")?;
    let asked = shell_count(shell, ASKED)?;
    let done = shell_count(shell, DONE)?;
    let by_itself = shell_count(shell, BY_ITSELF)?;
    let met = shell_count_starting(shell, MET)?;
    let dialogs = compositor_count(shell, "animation: dialog appeared")?;
    let (_, button) = bar_buttons(shell)?;
    click(qmp, SCREEN, button, 1)?;
    wait_for_shell_count(shell, "ControlCenter open", opened + 1)?;
    wait_for_control_center_grown(shell, opened + 1)?;
    let width = 4 * CONTROL_CENTER_TILE + 3 * CONTROL_CENTER_GAP;
    let left = SCREEN.0 - BAR_MARGIN - width;
    let tile = (
        i32::try_from(left + 2 * CONTROL_CENTER_TILE)?,
        i32::try_from(
            MENU_BAR + 2 * CONTROL_CENTER_GAP + CONTROL_CENTER_TILE + CONTROL_CENTER_TILE / 2,
        )?,
    );
    click(qmp, SCREEN, tile, 1)?;
    wait_for_shell_count(shell, "control center: module Devices", modules + 1)?;
    // Its rows: the heading "My Devices", then hci1.
    let rows = rows_said(shell, 2)?;
    let at = (
        i32::try_from(left)? + rows[1].0,
        i32::try_from(MENU_BAR)? + rows[1].1,
    );
    click(qmp, SCREEN, at, 1)?;
    // One press: the shell forgets the old key and pairs anew.
    wait_for_shell_count(shell, ANEW, anew + 1)?;
    // Not findable yet: back from the list and into it again, as the owner
    // in 0.5.139 – its row stays the user's, pairing, and it pairs once
    // found (there the AirPods came back as a stranger).
    let back = shell_count(shell, "control center: back from module Devices")?;
    keys(qmp, &["esc"])?;
    wait_for_shell_count(shell, "control center: back from module Devices", back + 1)?;
    click(qmp, SCREEN, tile, 1)?;
    wait_for_shell_count(shell, "control center: module Devices", modules + 2)?;
    let said = bluetooth_said(shell, "on", "beize (Pairing…)")?;
    ensure!(
        said.contains("nearby 0"),
        "the device paired anew should stay among the user's, not show as nearby: {said}"
    );
    // Now it can be found. That the device also comes by itself in the same
    // milliseconds, as headphones do, is played in every order by the tests
    // of `bluez/anew.rs`; here it would be another order in each run.
    shell.capture(&format!(
        "busctl set-property org.bluez {THEIRS} org.bluez.Adapter1 Discoverable b true"
    ))?;
    // The other side's bluetoothd may still reconnect by itself and be the
    // faster one: its pairing asks its own agent, the default one.
    let begun = wait_for_shell_line(shell, {
        let nth = |line: &'static str, before: usize| {
            let before = std::cell::Cell::new(before);
            move |l: &str| l == line && before.replace(before.get().saturating_sub(1)) == 0
        };
        let (asked, done) = (nth(ASKED, asked), nth(DONE, done));
        let by_itself = nth(BY_ITSELF, by_itself);
        move |l| by_itself(l) || asked(l) || done(l)
    })?;
    if begun == ASKED {
        // Once, or again for each time the two pairings met and ended each
        // other (`bluez/anew.rs`).
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut yes = 0;
        while shell_count(shell, DONE)? == done && shell_count(shell, BY_ITSELF)? == by_itself {
            ensure!(
                Instant::now() < deadline,
                "paired anew, the device was not paired after {yes} answers"
            );
            if shell_count(shell, ASKED)? > asked + yes {
                wait_for_compositor_count(shell, "animation: dialog appeared", dialogs + yes + 1)?;
                keys(qmp, &["ret"])?;
                yes += 1;
            }
            thread::sleep(Duration::from_millis(200));
        }
    } else {
        // No question of Beize's, which would have closed the control center.
        let closed = shell_count(shell, "ControlCenter closed")?;
        let (_, button) = bar_buttons(shell)?;
        click(qmp, SCREEN, button, 1)?;
        wait_for_shell_count(shell, "ControlCenter closed", closed + 1)?;
    }
    let said = bluetooth_said(shell, "on", "(Connected)")?;
    ensure!(
        !said.contains("Couldn't"),
        "after pairing anew the device should be connected, nothing failed: {said}"
    );
    // The failures it was made for warn in bluetoothd's journal: the
    // check for warnings at the end leaves this out.
    shell.capture(&format!("{JOURNAL_HERE} >> {LOST_KEY_TIMES}"))?;
    let met = shell_count_starting(shell, MET)? - met;
    let faster = if begun == ASKED {
        "Beize"
    } else {
        "the device"
    };
    say!(
        "  ok: with another key than the other side's, one press paired it anew and connected \
         it; {faster} was faster, they met {met} times: {said}"
    );
    Ok(())
}

/// When `lost_key` first began and each time it ended, a line each.
const LOST_KEY_TIMES: &str = "/tmp/beize-lost-key";

/// The journal's place now, its cursor: what came after is after it, by
/// the journal's order – a time would not do, the guest's clock jumps when
/// NTP first sets it (seconds, back or ahead, ~2 min after the boot).
pub(super) const JOURNAL_HERE: &str =
    "journalctl -n0 --show-cursor -q | sed -n 's/^-- cursor: //p'";

/// Bluetooth in the shell: hci1 found, paired with the same code on both
/// sides, trusted and connected; switched off and on with the tile's button.
fn pairing(shell: &Shell, qmp: &std::path::Path) -> Result<()> {
    // The other side: pairable, visible, its agent the default one.
    let lines = shell.capture(&format!(
        "systemd-run --user --quiet --unit={PEER_UNIT} -p SyslogIdentifier={PEER_UNIT} {PEER} {THEIRS}; \
         said() {{ journalctl --user -b -t {PEER_UNIT} -o cat; }}; \
         for i in $(seq 300); do said | grep -q '^BEIZE-PEER ready' && break; sleep 0.2; [ $i -lt 300 ]; done; said"
    ))?;
    ensure!(
        lines.iter().any(|l| l.starts_with("BEIZE-PEER ready")),
        "the other side of the pairing did not get ready: {lines:?}"
    );
    let said = bluetooth_said(shell, "on", "")?;
    ensure!(
        !said.contains("paired"),
        "before the pairing, the shell should know no paired device: {said}"
    );

    // The control center, its Bluetooth tile pressed beside the button: the
    // devices' list opens, and the adapter searches until it hears hci1.
    let (opened, closed, appeared) = (
        shell_count(shell, "ControlCenter open")?,
        shell_count(shell, "ControlCenter closed")?,
        compositor_count(shell, "animation: control center appeared")?,
    );
    let (_, button) = bar_buttons(shell)?;
    click(qmp, SCREEN, button, 1)?;
    wait_for_shell_count(shell, "ControlCenter open", opened + 1)?;
    wait_for_compositor_count(shell, "animation: control center appeared", appeared + 1)?;
    let width = 4 * CONTROL_CENTER_TILE + 3 * CONTROL_CENTER_GAP;
    let left = SCREEN.0 - BAR_MARGIN - width;
    let tile = (
        i32::try_from(left + 2 * CONTROL_CENTER_TILE)?,
        i32::try_from(
            MENU_BAR + 2 * CONTROL_CENTER_GAP + CONTROL_CENTER_TILE + CONTROL_CENTER_TILE / 2,
        )?,
    );
    click(qmp, SCREEN, tile, 1)?;
    wait_for_shell_count(shell, "control center: module Devices", 1)?;
    let said = bluetooth_said(shell, "on", "nearby 1")?;
    ensure!(
        !said.contains("paired"),
        "the list should have hci1 nearby, nothing paired: {said}"
    );
    let lines = shell.capture(&format!(
        "busctl get-property org.bluez {OURS} org.bluez.Adapter1 Discovering Discoverable"
    ))?;
    ensure!(
        lines == ["b true", "b true"],
        "while the list is open, the adapter should search and be visible: {lines:?}"
    );
    say!("  ok: the devices' module opened; the adapter searched and found the other: {said}");

    // Its rows: the heading "Nearby Devices", then hci1.
    let rows = rows_said(shell, 2)?;
    let row = rows[1];
    let at = (
        i32::try_from(left)? + row.0,
        i32::try_from(MENU_BAR)? + row.1,
    );
    click(qmp, SCREEN, at, 1)?;
    // The shell asks whether the codes match; the dialog closed the control
    // center and has the keyboard.
    wait_for_shell_count(shell, "ControlCenter closed", closed + 1)?;
    let asked = shell_line(shell, "Bluetooth dialog: confirm ")?;
    wait_for_compositor_count(shell, "animation: dialog appeared", 1)?;
    keys(qmp, &["ret"])?;
    wait_for_shell_count(shell, "Bluetooth answered: yes", 1)?;
    let said = bluetooth_said(shell, "on", "(Connected)")?;
    let lines = shell.capture(&format!(
        "journalctl --user -b -t {PEER_UNIT} -o cat | grep '^BEIZE-PEER confirm'; \
         d=$(busctl tree org.bluez --list | grep '^{OURS}/dev_' | head -n 1); \
         echo BEIZE-DEVICE $d; for p in Paired Trusted Connected; do \
         echo \"BEIZE-$p $(busctl get-property org.bluez $d org.bluez.Device1 $p)\"; done"
    ))?;
    // Both sides were asked; that the codes match says little here:
    // btvirt's controllers always give 000000 (`btdev.c`).
    let code = asked.trim_start_matches("Bluetooth dialog: confirm ");
    ensure!(
        lines
            .iter()
            .any(|l| *l == format!("BEIZE-PEER confirm {code}")),
        "both sides should have been asked for the same code ({code}): {lines:?}"
    );
    for flag in ["Paired", "Trusted", "Connected"] {
        ensure!(
            lines.iter().any(|l| *l == format!("BEIZE-{flag} b true")),
            "after the pairing, hci1 should be {flag} at BlueZ: {lines:?}"
        );
    }
    say!(
        "  ok: a press paired the nearby device, both sides asked ({code}); trusted and \
         connected: {said}"
    );
    supervision_timeout(shell)?;

    // The button: off – the radio blocked in rfkill, which BlueZ follows
    // (ADR 0035 §2) –, and on again: unblocked, BlueZ powers the adapter by
    // itself.
    for (n, (want, flag, soft)) in [("blocked", "false", "1"), ("on", "true", "0")]
        .into_iter()
        .enumerate()
    {
        click(qmp, SCREEN, button, 1)?;
        wait_for_shell_count(shell, "ControlCenter open", opened + 2 + n)?;
        wait_for_compositor_count(
            shell,
            "animation: control center appeared",
            appeared + 2 + n,
        )?;
        let power = (
            i32::try_from(left)? + (CONTROL_CENTER_TILE / 2) as i32,
            tile.1,
        );
        click(qmp, SCREEN, power, 1)?;
        let said = bluetooth_said(shell, want, "")?;
        let lines = shell.capture(&format!(
            "busctl get-property org.bluez {OURS} org.bluez.Adapter1 Powered; \
             cat /sys/class/bluetooth/hci0/rfkill*/soft"
        ))?;
        ensure!(
            lines == [format!("b {flag}"), soft.to_owned()] && said.starts_with(want),
            "the tile's button should switch Bluetooth {want} (Powered {flag}, rfkill's soft \
             block {soft}): {said}, {lines:?}"
        );
        keys(qmp, &["esc"])?;
        wait_for_shell_count(shell, "ControlCenter closed", closed + 2 + n)?;
    }
    say!("  ok: the tile's button switched Bluetooth off (rfkill) and on again");
    Ok(())
}

/// The media player in the shell: seen, paused by the tile's button, played
/// by its key, and gone with its app.
fn media(shell: &Shell, qmp: &std::path::Path) -> Result<()> {
    const UNIT: &str = "beize-media-player.service";
    let opened = shell_count(shell, "ControlCenter open")?;
    let closed = shell_count(shell, "ControlCenter closed")?;
    let appeared = compositor_count(shell, "animation: control center appeared")?;
    let (status, lines) = shell.attempt(&format!(
        "systemd-run --user --quiet --unit={UNIT} -p SyslogIdentifier={UNIT} /run/t/beize-media-player"
    ))?;
    ensure!(status == 0, "the media player did not start: {lines:?}");
    wait_for_shell_count(shell, "media: playing in Smoke Player", 1)?;

    let (_, button) = bar_buttons(shell)?;
    click(qmp, SCREEN, button, 1)?;
    wait_for_shell_count(shell, "ControlCenter open", opened + 1)?;
    wait_for_compositor_count(shell, "animation: control center appeared", appeared + 1)?;
    // The player's tile: the two right columns, two rows high; its buttons
    // 28 above its bottom, 44 apart (os/beize-shell/src/control_center.rs:
    // `media_buttons`). It has no song before: that press does nothing.
    let size = 2 * CONTROL_CENTER_TILE + CONTROL_CENTER_GAP;
    let middle = i32::try_from(SCREEN.0 - BAR_MARGIN - size / 2)?;
    let y = i32::try_from(MENU_BAR + CONTROL_CENTER_GAP + size - 28)?;
    click(qmp, SCREEN, (middle - 44, y), 1)?;
    click(qmp, SCREEN, (middle, y), 1)?;
    wait_for_shell_count(shell, "media: paused in Smoke Player", 1)?;
    keys(qmp, &["esc"])?;
    wait_for_shell_count(shell, "ControlCenter closed", closed + 1)?;
    keys(qmp, &["audioplay"])?;
    wait_for_shell_count(shell, "media: playing in Smoke Player", 2)?;
    keys(qmp, &["audionext"])?;
    let lines = shell.capture(&format!(
        "said() {{ journalctl --user -b -t {UNIT} -o cat | grep '^BEIZE-MEDIA '; }}; \
         for i in $(seq 300); do said | grep -q Next && break; sleep 0.2; [ $i -lt 300 ]; done; said"
    ))?;
    ensure!(
        lines
            == [
                "BEIZE-MEDIA ready",
                "BEIZE-MEDIA PlayPause",
                "BEIZE-MEDIA PlayPause",
                "BEIZE-MEDIA Next"
            ],
        "the player should have been paused by the tile, played and sent on by the keys, and \
         nothing else: {lines:?}"
    );
    let (status, lines) = shell.attempt(&format!("systemctl --user stop {UNIT}"))?;
    ensure!(status == 0, "could not stop the media player: {lines:?}");
    wait_for_shell_count(shell, "media: none", 1)?;
    say!(
        "  ok: the shell saw a media player come; its tile's button paused it, the media keys \
         played it and sent it on; it went with its app"
    );
    Ok(())
}

/// The shell's last `bluetooth:` line once it begins with `start` and
/// holds `part` (os/beize-shell, `bluetooth`).
pub(super) fn bluetooth_said(shell: &Shell, start: &str, part: &str) -> Result<String> {
    let lines = shell.capture(&format!(
        "said() {{ journalctl --user -b -u beize-shell.service -o cat \
         | grep '^bluetooth: ' | tail -n 1; }}; \
         for i in $(seq 300); do case \"$(said)\" in 'bluetooth: {start}'*'{part}'*) break;; esac; \
         sleep 0.2; [ $i -lt 300 ]; done; said"
    ))?;
    let line = lines
        .iter()
        .find_map(|l| l.strip_prefix("bluetooth: "))
        .with_context(|| format!("the shell said nothing of Bluetooth: {lines:?}"))?;
    ensure!(
        line.starts_with(start) && line.contains(part),
        "the shell's Bluetooth should begin with {start:?} and hold {part:?}: {line}"
    );
    Ok(line.to_owned())
}

/// How many of the shell's lines of this boot begin with `start`.
fn shell_count_starting(shell: &Shell, start: &str) -> Result<usize> {
    let lines = shell.capture(&format!(
        "journalctl --user -b -u beize-shell.service -o cat | grep -c '^{start}' || true"
    ))?;
    lines
        .first()
        .and_then(|n| n.parse().ok())
        .with_context(|| format!("no count of {start:?}: {lines:?}"))
}

/// The shell's first line that begins with `start`, once it said one.
fn shell_line(shell: &Shell, start: &str) -> Result<String> {
    let lines = shell.capture(&format!(
        "said() {{ journalctl --user -b -u beize-shell.service -o cat \
         | grep -m 1 '^{start}'; }}; \
         for i in $(seq 300); do [ -n \"$(said)\" ] && break; sleep 0.2; [ $i -lt 300 ]; done; said"
    ))?;
    lines
        .iter()
        .find(|l| l.starts_with(start))
        .cloned()
        .with_context(|| format!("the shell did not say {start:?}: {lines:?}"))
}

/// The centres of the control center's list's rows, in the popup, once it
/// has `count` (os/beize-shell, `control center rows:`).
pub(super) fn rows_said(shell: &Shell, count: usize) -> Result<Vec<(i32, i32)>> {
    let lines = shell.capture(&format!(
        "said() {{ journalctl --user -b -u beize-shell.service -o cat \
         | grep '^control center rows: ' | tail -n 1; }}; \
         for i in $(seq 300); do [ \"$(said | wc -w)\" -ge {} ] && break; sleep 0.2; [ $i -lt 300 ]; done; said",
        count + 3
    ))?;
    let line = lines
        .iter()
        .find_map(|l| l.strip_prefix("control center rows: "))
        .with_context(|| format!("the shell said no rows: {lines:?}"))?;
    let rows: Vec<(i32, i32)> = line
        .split(' ')
        .filter_map(|at| {
            let (x, y) = at.split_once(',')?;
            Some((x.parse().ok()?, y.parse().ok()?))
        })
        .collect();
    ensure!(
        rows.len() >= count,
        "the list should have {count} rows: {line}"
    );
    Ok(rows)
}

/// The screen of the test's machine (QEMU's).
pub(super) const SCREEN: (usize, usize) = (1280, 800);

/// The shell's last `sound:` line once it holds `part` (os/beize-shell,
/// `sound`): `<volume> %[ muted] on <output>`.
fn sound_said(shell: &Shell, part: &str) -> Result<String> {
    sound_said_after(shell, part, "")
}

/// As `sound_said`, once the line is no longer the one that began with
/// `before` (the shell said something new).
fn sound_said_after(shell: &Shell, part: &str, before: &str) -> Result<String> {
    let lines = shell.capture(&format!(
        "said() {{ journalctl --user -b -u beize-shell.service -o cat \
         | grep '^sound: ' | tail -n 1; }}; \
         for i in $(seq 300); do l=$(said); case \"$l\" in *'{part}'*) \
         case \"$l\" in 'sound: {before}'*) [ -z '{before}' ] && break;; *) break;; esac;; \
         esac; sleep 0.2; [ $i -lt 300 ]; done; said"
    ))?;
    let line = lines
        .iter()
        .find_map(|l| l.strip_prefix("sound: "))
        .with_context(|| format!("the shell said nothing of the sound: {lines:?}"))?;
    ensure!(
        line.contains(part),
        "the shell's sound should hold {part:?}: {line}"
    );
    Ok(line.to_owned())
}

fn pactl(shell: &Shell, args: &str) -> Result<()> {
    let (status, lines) = shell.attempt(&format!("{PACTL} {args}"))?;
    ensure!(status == 0, "pactl {args}: {lines:?}");
    Ok(())
}

/// A volume restored, as WirePlumber restores the saved one when a device
/// comes – the route set without `save`: heard, never shown. Then back to
/// 50 % by an app: PipeWire says the routes in order, so once the shell
/// took that for the user's, it heard the restored one before.
fn restored(shell: &Shell) -> Result<()> {
    const USER: &str = "volume: changed by the user";
    let (shown, users) = (
        shell_count(shell, "level display: Volume shown")?,
        shell_count(shell, USER)?,
    );
    // The default sink's device, its route's device and port, from the
    // properties pipewire-pulse gives it.
    let (status, lines) = shell.attempt(&format!(
        "s=$({PACTL} get-default-sink); {PACTL} list sinks | awk -v s=\"$s\" \
         '$1 == \"Name:\" {{ on = ($2 == s) }} \
          on && $1 == \"device.id\" {{ gsub(/\"/, \"\", $3); d = $3 }} \
          on && $1 == \"card.profile.device\" {{ gsub(/\"/, \"\", $3); p = $3 }} \
          on && $1 == \"Active\" && $2 == \"Port:\" {{ a = $3 }} \
          END {{ print \"route\", d, p, a }}'"
    ))?;
    let route = lines
        .iter()
        .find_map(|l| l.strip_prefix("route "))
        .map(|l| l.split_whitespace().collect::<Vec<_>>())
        .filter(|r| r.len() == 3)
        .with_context(|| format!("the default sink's route is unknown ({status}): {lines:?}"))?;
    let (device, profile, port) = (route[0], route[1], route[2]);
    let (status, lines) = shell.attempt(&format!(
        "{PW_CLI} set-param {device} Route '{{ name: \"{port}\", device: {profile}, \
         props: {{ channelVolumes: [ 0.008, 0.008 ] }}, save: false }}'"
    ))?;
    ensure!(status == 0, "pw-cli could not set the route: {lines:?}");
    let said = sound_said(shell, "20 % on ")?;
    // The old way showed it in the turn it said the sound.
    let now = shell_count(shell, "level display: Volume shown")?;
    ensure!(
        now == shown,
        "a volume restored ({said}) showed the level display ({now} times, not {shown})"
    );
    pactl(shell, "set-sink-volume @DEFAULT_SINK@ 50%")?;
    sound_said(shell, "50 % on ")?;
    wait_for_shell_count(shell, USER, users + 1)?;
    let (now, by_user) = (
        shell_count(shell, "level display: Volume shown")?,
        shell_count(shell, USER)?,
    );
    ensure!(
        by_user == users + 1 && now <= shown + 1,
        "a volume restored ({said}) was taken for the user's ({by_user} changes by the user, \
         not {}; the level display showed {now} times, not at most {})",
        users + 1,
        shown + 1
    );
    say!("  ok: a volume restored, the route without save, is heard and not shown");
    Ok(())
}

/// The default output's volume (its first channel, in %) and mute, as the
/// server has them.
fn server(shell: &Shell) -> Result<(u32, bool)> {
    let lines = shell.capture(&format!(
        "{PACTL} get-sink-volume @DEFAULT_SINK@; {PACTL} get-sink-mute @DEFAULT_SINK@"
    ))?;
    let volume = lines
        .iter()
        .find_map(|l| l.strip_prefix("Volume: "))
        .and_then(|l| l.split(" / ").nth(1))
        .and_then(|v| v.trim().trim_end_matches('%').parse().ok())
        .with_context(|| format!("pactl said no volume: {lines:?}"))?;
    let muted = lines.iter().any(|l| l == "Mute: yes");
    Ok((volume, muted))
}

/// The devices of the shell's last `devices:` line (os/beize-shell,
/// `devices`), once it holds each of `parts` – each `<kind> <name>
/// [(<driver>)] <stage>`.
fn devices_said(shell: &Shell, parts: &[&str]) -> Result<Vec<String>> {
    let parts: String = parts.iter().map(|p| format!(" '{p}'")).collect();
    let lines = shell.capture(&format!(
        "said() {{ journalctl --user -b -u beize-shell.service -o cat \
         | grep '^devices: ' | tail -n 1; }}; \
         holds() {{ l=$(said); [ -n \"$l\" ] || return 1; for p in{parts}; do \
         case \"$l\" in *\"$p\"*) ;; *) return 1;; esac; done; }}; \
         for i in $(seq 300); do holds && break; sleep 0.2; [ $i -lt 300 ]; done; said"
    ))?;
    let line = lines
        .iter()
        .find_map(|l| l.strip_prefix("devices: "))
        .with_context(|| format!("the shell said nothing of its devices: {lines:?}"))?;
    Ok(line.split(", ").map(str::to_owned).collect())
}

/// The owner signs in at the greeter (ADR 0036) at the keyboard, as in
/// front of the computer: the password into the field that waits for it,
/// Return; done once that session is the user's display. polkit judges
/// what runs outside any session – PipeWire in the owner's service manager
/// – by that session (sd_uid_get_display), and rtkit asks polkit. The
/// serial console signed in first; logind elects the greeter's session
/// since it is a Wayland session from the start.
pub(super) fn sign_in_at_greeter(shell: &Shell, qmp: &std::path::Path) -> Result<()> {
    wait_for_login_status(shell, "the greeter shows")?;
    keys(qmp, &german_presses(SMOKE_PASSWORD)?)?;
    wait_for_login_status(shell, &format!("{SMOKE_USER}'s desktop shows"))?;
    let lines = shell.capture(
        "s=$(loginctl show-user $(id -u) -P Display); \
         loginctl show-session \"$s\" -p Active -p Name -p Seat -p Type -p VTNr",
    )?;
    for wanted in ["Active=yes", "Name=smoke", "Seat=seat0", "Type=wayland"] {
        ensure!(
            lines.iter().any(|l| l == wanted),
            "the desktop is not the user's display session with {wanted}: {lines:?}"
        );
    }
    // A VT of its own, not the greeter's (ADR 0036 §1.3).
    ensure!(
        lines
            .iter()
            .filter_map(|l| l.strip_prefix("VTNr="))
            .any(|vt| vt.parse::<u32>().is_ok_and(|vt| vt >= 2)),
        "the session has no VT of its own: {lines:?}"
    );
    Ok(())
}

/// Waits until beize-login says `wanted` (its unit's status, which anyone
/// may read), for up to a minute.
pub(super) fn wait_for_login_status(shell: &Shell, wanted: &str) -> Result<()> {
    let lines = shell.capture(&format!(
        "for i in $(seq 300); do s=$(systemctl show -P StatusText beize-login.service); \
         [ \"$s\" = \"{wanted}\" ] && break; sleep 0.2; [ $i -lt 300 ]; done; echo \"BEIZE-STATUS $s\""
    ))?;
    ensure!(
        lines.iter().any(|l| l == &format!("BEIZE-STATUS {wanted}")),
        "beize-login did not say \"{wanted}\": {lines:?}"
    );
    Ok(())
}

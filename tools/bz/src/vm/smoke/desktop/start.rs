//! The greeter's start, whatever comes late or fails: there is always a way
//! in (ADR 0036 §1.2).
//!
//! The GPU's driver comes late, as nouveau does on the owner's PC (8.73 s,
//! STATUS 2.1): until then there is only the firmware's picture (simpledrm),
//! which logind counts as a screen all the same. The greeter waits while a
//! GPU starts and comes on the GPU, never on the firmware's picture. With
//! no driver for the GPU, and no device service to say so, it comes on that
//! picture, and back on the GPU should its driver take the picture away. And
//! beize-login itself: a crash brings it back, and only if it cannot start at
//! all does the console's login take VT 1.
//!
//! Meanwhile the mark shows, a light running over it (`beize-splash`, §1.1),
//! from the initrd on, and no text – until there is one worth it: then the
//! light gives the console the screen.
//!
//! The driver loads in the initrd, from /usr (`beize-gpu.service`), virtio-gpu
//! as nouveau. It comes late with a credential that keeps that unit from
//! running (`LATE_GPU`) and a udev rule of the test's, which holds the GPU's
//! event before its module loads (PROGRAM runs before `80-drivers.rules`), as
//! a slow driver would.

use super::*;

/// Holds udev's event of the GPU (class VGA) before its module loads: the
/// worker waits, the queue stays busy, the driver comes after. beize-login
/// waits for it at most 10 s from its own start on, and so starts later, too
/// (`LATE_LOGIN`). Both wait for the test's word (`MAY_COME`), not for a time:
/// until 27.12. the driver came after 14 s, and on a busy computer that was
/// before the test had looked at the light (red twice that day).
const SLOW_GPU: &str = "ACTION==\"add\", SUBSYSTEM==\"pci\", ATTR{class}==\"0x030000\", \
                        PROGRAM==\"/usr/bin/bash /etc/beize-smoke-wait gpu\"";
const LATE_LOGIN: &str = "/etc/systemd/system/beize-login.service.d/beize-smoke-late.conf";
/// Waits for the test's word, a file: `<MAY_COME>login`, `<MAY_COME>gpu`.
const WAIT: &str = "/etc/beize-smoke-wait";
const MAY_COME: &str = "/run/beize-smoke-may-come-";
/// Keeps the driver out of the initrd (`beize-gpu.service`).
const LATE_GPU: &str = "io.systemd.credential:beize.late-gpu=1";
const SLOW_GPU_RULE: &str = "/etc/udev/rules.d/01-beize-smoke-slow-gpu.rules";
/// The light takes a second to end once told to: the greeter gets the GPU
/// only after. A drop-in of `beize-splash.service`, `ExecStop=/usr/bin/sleep 1`.
const SLOW_LIGHT: &str = "io.systemd.credential.binary:systemd.unit-dropin.beize-splash.service=\
                          W1NlcnZpY2VdCkV4ZWNTdG9wPS91c3IvYmluL3NsZWVwIDEK";
/// udev loads no module listed so by itself; `modprobe` by name does.
const NO_GPU_DRIVER: &str = "/etc/modprobe.d/beize-smoke-no-gpu.conf";

/// What the greeter's compositor said in this boot, for root.
const GREETER_COMPOSITOR: &str = "journalctl -b -q -o cat _UID=$(id -u beize-greeter) \
                                  _SYSTEMD_USER_UNIT=beize-compositor.service";

pub(crate) fn greeter_start(paths: &Paths, installed: &Installed) -> Result<()> {
    let mut machine = installed.machine.copy_as(paths, "smoke-greeter-start")?;
    machine.smbios.push(SLOW_LIGHT.to_owned());
    let shell = boot(&machine)?;
    checked(&shell, on_the_gpu)?;
    checked(&shell, light_from_the_initrd_on)?;
    checked(&shell, firewall)?;
    light_leaves_its_picture(&shell, &machine)?;
    shell.power_off()?;
    machine.smbios = vec![LATE_GPU.to_owned()];
    // Looked at while the start goes on: it is over once the greeter shows.
    let shell = Shell::boot_so_far(
        &machine,
        &Answers::owner(),
        &OWNER_CONSOLE_CREDENTIALS,
        false,
    )?;
    light_shows(&shell, &machine)?;
    the_gpu_comes(&shell)?;
    shell.rest_of_the_start()?;
    checked(&shell, waits_for_the_gpu)?;
    shell.power_off()?;
    let shell = boot(&machine)?;
    checked(&shell, on_the_firmwares_picture)?;
    checked(&shell, supervisor_cannot_start)?;
    shell.stop()?;
    machine.remove()
}

/// The greeter without a screen, on a machine of its own: the start's
/// timeout, 60 s, is most of it.
pub(crate) fn greeter_waits(paths: &Paths, installed: &Installed) -> Result<()> {
    let machine = installed.machine.copy_as(paths, "smoke-greeter-waits")?;
    let shell = boot(&machine)?;
    wait_for_login_status(&shell, "the greeter shows")?;
    checked(&shell, without_a_screen)?;
    checked(&shell, stuck_before_its_first_frame)?;
    shell.stop()?;
    machine.remove()
}

/// The greeter whose screen never gets its password field.
pub(crate) fn greeter_broken(paths: &Paths, installed: &Installed) -> Result<()> {
    let machine = installed.machine.copy_as(paths, "smoke-greeter-broken")?;
    // Its screen has no password field: the console, and no good boot.
    let shell = boot(&machine)?;
    checked(&shell, breaks_the_greeters_screen)?;
    shell.power_off()?;
    let shell = boot(&machine)?;
    checked(&shell, screen_never_ready)?;
    shell.stop()?;
    machine.remove()
}

fn boot(machine: &Machine) -> Result<Shell> {
    Shell::boot(
        machine,
        &Answers::owner(),
        &OWNER_CONSOLE_CREDENTIALS,
        false,
    )
}

/// One boot's checks; failed, they leave its journal in the log.
fn checked(shell: &Shell, check: fn(&Shell) -> Result<()>) -> Result<()> {
    let mut journal = JournalOnFailure {
        shell,
        passed: false,
    };
    check(shell)?;
    journal.passed = true;
    Ok(())
}

/// As it starts every day: the greeter on the GPU. The next boot's driver
/// comes late.
fn on_the_gpu(shell: &Shell) -> Result<()> {
    wait_for_login_status(shell, "the greeter shows")?;
    // The rule goes through a file of the owner's: in `sh -c '…'` its
    // quotes would end the command's.
    let (status, lines) = shell.attempt(&format!(
        "printf '%s\\n' '{SLOW_GPU}' > /tmp/slow-gpu.rules && \
         run0 sh -c 'late={LATE_LOGIN}; \
         {GREETER_COMPOSITOR} | grep -c \"only the firmware\" | sed \"s/^/BEIZE-FIRMWARE /\"; \
         journalctl -b -q -o cat -u beize-login.service | grep \"no GPU starts\" | sed \"s/^/BEIZE-SAID /\"; \
         mkdir -p /etc/udev/rules.d ${{late%/*}} && cp /tmp/slow-gpu.rules {SLOW_GPU_RULE} \
         && printf \"until [ -e {MAY_COME}\\$1 ]; do sleep 0.1; done\\n\" > {WAIT} \
         && printf \"[Service]\\nExecStartPre=/usr/bin/bash {WAIT} login\\n\" > $late'"
    ))?;
    ensure!(
        status == 0
            && lines.iter().any(|l| l == "BEIZE-FIRMWARE 0")
            && lines.iter().any(|l| l.starts_with("BEIZE-SAID")
                && l.contains("display")
                && l.ends_with(" up")),
        "the greeter should come on the GPU, its driver up: {lines:?}"
    );
    Ok(())
}

/// The light ran on the GPU from the initrd on, through the change to the
/// system, until the greeter was prepared; the console never took the screen.
/// The greeter's compositor went on with it in the same mode, and drew its
/// end.
fn light_from_the_initrd_on(shell: &Shell) -> Result<()> {
    let (status, lines) = shell.attempt(&format!(
        "run0 sh -c 'for i in $(seq 50); do {GREETER_COMPOSITOR} | grep \"light went\" && break; \
         sleep 0.1; [ $i -lt 50 ] || echo BEIZE-IN-VAIN; done; journalctl -b -q -o cat | grep -E \"^beize-splash: |^Switching root\\.|\
         ^fbcon: Taking over\" | sed \"s/^/BEIZE-START /\"; true'",
    ))?;
    let start: Vec<&str> = lines
        .iter()
        .filter_map(|l| l.strip_prefix("BEIZE-START "))
        .collect();
    ensure!(
        status == 0
            && matches!(start[..], [runs, "Switching root."]
                if runs.starts_with("beize-splash: the light runs on virtio_gpu")),
        "the light should run on the GPU from the initrd until the greeter came, and no text \
         should take the screen: {lines:?}"
    );
    let (status, order) = shell.attempt(
        "run0 sh -c 'journalctl -b -q -o cat -u beize-login.service -u beize-splash.service \
         | grep -E \"^beize-login: the greeter (is prepared|shows)|^Stopped Beize.s light\" | sed \"s/^/BEIZE-ORDER /\"; \
         systemctl show beize-splash.service -P ExecStop | grep -o \"sleep 1\" | sort -u; \
         echo \"BEIZE-GREETERS $(journalctl -b -q -o cat -u beize-greeter.service \
         | grep -c \"^Started Beize\")\"'",
    )?;
    ensure!(
        order.iter().any(|l| l == "sleep 1") && order.iter().any(|l| l == "BEIZE-GREETERS 1"),
        "the light should take its time to end, and the greeter wait for it and start once: {order:?}"
    );
    let order: Vec<&str> = order
        .iter()
        .filter_map(|l| l.strip_prefix("BEIZE-ORDER "))
        .collect();
    ensure!(
        status == 0
            && matches!(order[..], [prepared, stopped, shows, ..]
                if prepared.ends_with("the greeter is prepared")
                    && stopped.starts_with("Stopped")
                    && shows.ends_with("the greeter shows")),
        "the light should go on until the greeter is prepared, and end before it shows: {order:?}"
    );
    let (_, screen) = shell.attempt(&format!(
        "run0 sh -c '{GREETER_COMPOSITOR} | grep -oE \"screen .* it had .*\" | head -n 1'"
    ))?;
    let same_mode = screen.iter().any(|l| {
        l.split_once(": ")
            .and_then(|(_, modes)| modes.trim().split_once(", it had "))
            .is_some_and(|(has, had)| has == had)
    });
    ensure!(
        same_mode,
        "the light and the greeter should show in the same mode: {screen:?}"
    );
    // On a real computer the console is the screen, here it is the serial port:
    // what a unit says there would take the picture away unseen by the above
    // (the recovery key's did, on every start of the owner's PC).
    let (status, said) = shell.attempt(
        "run0 sh -c 'journalctl -b -q -o cat _TRANSPORT=stdout \
         _SYSTEMD_UNIT=beize-boot-check.service _SYSTEMD_UNIT=beize-recovery-key.service \
         _SYSTEMD_UNIT=beize-tpm.service _SYSTEMD_UNIT=beize-setup.service | sed \"s/^/BEIZE-TEXT /\"; true'",
    )?;
    ensure!(
        status == 0 && !said.iter().any(|l| l.starts_with("BEIZE-TEXT")),
        "an ordinary start should write nothing on the screen: {said:?}"
    );
    let end = lines.iter().find(|l| l.contains("light went"));
    ensure!(
        end.is_some(),
        "the greeter's compositor should draw the light's end: {lines:?}"
    );
    // It goes on where the light was: it counts from the initrd.
    let since: Option<u32> = end.and_then(|l| {
        let ms = l.split(" frames in ").nth(1)?.split(' ').next()?;
        ms.parse().ok()
    });
    ensure!(
        since.is_some_and(|ms| ms > 1000),
        "the greeter's compositor should go on with the light the initrd began: {end:?}"
    );
    say!("  ok: {}; {}", start[0], end.map_or("", String::as_str));
    Ok(())
}

/// Nobody comes in from outside who was not asked (ADR 0037), here a computer
/// of its own at the other end of a cable: a port that listens is reached from
/// this computer and not from there, answers pass, and so does a ping. The
/// image's `ip` knows no words for a cable's other end: the kernel names it.
///
/// That nothing answers is not told by waiting: until 27.12. a slow machine
/// was red for it, and one slow enough would have been green with the port
/// open. The ping leaves after the question at the port, on the same cable:
/// once it is answered, so would the question be.
fn firewall(shell: &Shell) -> Result<()> {
    let (_, lines) = shell.attempt(
        "run0 sh -c 'ip netns add far; ip link add near0 type veth; \
         ip link set veth0 name far0 netns far; \
         ip addr add 198.51.100.1/24 dev near0; ip link set near0 up; \
         ip -n far addr add 198.51.100.2/24 dev far0; ip -n far link set far0 up; \
         systemd-run -q --unit=smoke-near systemd-socket-activate -l 0.0.0.0:7777 cat; \
         systemd-run -q --unit=smoke-far ip netns exec far systemd-socket-activate -l 0.0.0.0:7777 cat; \
         for i in $(seq 300); do ss -Hltn | grep -q :7777 \
         && ip netns exec far ss -Hltn | grep -q :7777 && break; sleep 0.1; \
         [ $i -lt 300 ] || echo BEIZE-IN-VAIN; done; \
         try() { name=$1; shift; \"$@\" >/dev/null 2>&1 && echo BEIZE-$name yes || echo BEIZE-$name no; }; \
         asks() { ip netns exec far ss -Htn state syn-sent dport = :7777 | grep -q .; }; \
         in=$(ip netns exec far bash -c \": <>/dev/tcp/198.51.100.1/7777\" >/dev/null 2>&1 & echo $!); \
         while kill -0 $in 2>/dev/null && ! asks; do sleep 0.05; done; \
         try PING ip netns exec far ping -c 1 -W 60 198.51.100.1; \
         asks && echo BEIZE-IN no || echo BEIZE-IN yes; kill $in 2>/dev/null; \
         try HERE timeout 60 bash -c \": <>/dev/tcp/198.51.100.1/7777\"; \
         try OUT timeout 60 bash -c \": <>/dev/tcp/198.51.100.2/7777\"; \
         systemctl stop smoke-near smoke-far; ip netns del far'",
    )?;
    let said: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .filter(|l| l.starts_with("BEIZE-"))
        .collect();
    ensure!(
        said == [
            "BEIZE-PING yes",
            "BEIZE-IN no",
            "BEIZE-HERE yes",
            "BEIZE-OUT yes"
        ],
        "from outside only answers and a ping should come in: {lines:?}"
    );
    say!("  ok: a port that listens is not reached from outside; answers and a ping pass");
    Ok(())
}

/// What the light showed last stays on the screen when it ends, even killed,
/// as long as someone holds the GPU open (beize-login).
fn light_leaves_its_picture(shell: &Shell, machine: &Machine) -> Result<()> {
    let (status, lines) = shell.attempt(
        "run0 sh -c 'systemctl stop beize-login.service beize-greeter.service; \
         systemctl start beize-splash.service; \
         for i in $(seq 50); do journalctl -b -q -o cat -u beize-splash.service \
         | grep -c \"light runs on virtio\" | grep -qx 2 && break; \
         sleep 0.1; [ $i -lt 50 ] || echo BEIZE-IN-VAIN; done; \
         systemd-run -q --unit=beize-smoke-holds \
         sh -c \"for c in /dev/dri/card*; do exec 3<>\\$c; done; exec sleep infinity\"; sleep 0.5; \
         systemctl kill -s KILL beize-splash.service; sleep 0.5; \
         systemctl is-active beize-splash.service beize-smoke-holds.service | sed \"s/^/BEIZE-NOW /\"'",
    )?;
    ensure!(
        status == 0
            && lines.iter().any(|l| l == "BEIZE-NOW failed")
            && lines.iter().any(|l| l == "BEIZE-NOW active"),
        "the light should have been killed, the GPU still held: {lines:?}"
    );
    poll_screen(machine, "light-left", only_the_mark)?.map_err(|(_, e)| e)?;
    say!("  ok: the light killed, its last picture stays on the screen");
    Ok(())
}

/// While the GPU's driver is late the screen shows the mark and its light,
/// which moves, and nothing else. Text to the console then takes the screen:
/// as the recovery key's question does on a real computer, whose console is
/// the screen (the VM's is its serial port).
fn light_shows(shell: &Shell, machine: &Machine) -> Result<()> {
    let first = poll_screen(machine, "light", only_the_mark)?.map_err(|(_, e)| e)?;
    let moved = poll_screen(machine, "light-moved", |screen| {
        let now = only_the_mark(screen)?;
        ensure!(now != first, "the light stands still: {now:?}");
        Ok(())
    })?;
    moved.map_err(|(_, e)| e)?;
    let (status, lines) = shell.attempt(
        "run0 sh -c 'for i in $(seq 40); do echo \"Beize has something to say. $i\"; done \
         > /dev/tty0; for i in $(seq 50); do systemctl -q is-active beize-splash.service || break; \
         sleep 0.1; [ $i -lt 50 ] || echo BEIZE-IN-VAIN; done; journalctl -b -q -o cat | grep \"^beize-splash: \" | tail -n 1'",
    )?;
    ensure!(
        status == 0
            && lines
                .iter()
                .any(|l| l.starts_with("beize-splash: the console has something to say")),
        "text on the console should end the light: {lines:?}"
    );
    let text = poll_screen(machine, "light-text", |screen| {
        // The left edge of the lines: characters, no black, no mark.
        let lit = (0..screen.height)
            .flat_map(|y| screen.pixels[y * screen.width * 3..][..200 * 3].iter())
            .filter(|c| **c > 100)
            .count();
        ensure!(lit > 1000, "the console's text does not show: {lit}");
        Ok(())
    })?;
    text.map_err(|(_, e)| e)?;
    say!(
        "  ok: while the GPU's driver was late the screen showed the mark and its light alone; \
         text on the console took it"
    );
    Ok(())
}

/// The light was looked at: beize-login may start, and once it waits for the
/// GPU, that one's driver may come.
fn the_gpu_comes(shell: &Shell) -> Result<()> {
    let (status, lines) = shell.attempt(&format!(
        "run0 sh -c 'touch {MAY_COME}login; for i in $(seq 300); do \
         journalctl -b -q -o cat -u beize-login.service | grep -q \"waits while a GPU starts\" && break; \
         sleep 0.1; [ $i -lt 300 ] || echo BEIZE-IN-VAIN; done; touch {MAY_COME}gpu'"
    ))?;
    ensure!(
        status == 0 && !lines.iter().any(|l| l == "BEIZE-IN-VAIN"),
        "beize-login should wait for the GPU: {lines:?}"
    );
    Ok(())
}

/// That `screen` shows the mark in its middle, lit or not, and black around
/// it; the colours along its bars.
pub(super) fn only_the_mark(screen: &Image) -> Result<Vec<[u8; 3]>> {
    let mark = beize_mark::Mark::boot();
    let (left, top) = (
        (screen.width - mark.side) / 2,
        (screen.height - mark.side) / 2,
    );
    let pixel = |x: usize, y: usize| -> [u8; 3] {
        let at = (y * screen.width + x) * 3;
        [
            screen.pixels[at],
            screen.pixels[at + 1],
            screen.pixels[at + 2],
        ]
    };
    let around = (0..screen.height)
        .flat_map(|y| (0..screen.width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            !((left..left + mark.side).contains(&x) && (top..top + mark.side).contains(&y))
        })
        .find(|&(x, y)| pixel(x, y) != [0; 3]);
    ensure!(
        around.is_none(),
        "beside the mark there is something at {around:?}"
    );
    let along: Vec<[u8; 3]> = [beize_mark::LOWER, beize_mark::UPPER]
        .iter()
        .flat_map(|bar| (0..=8).map(move |i| (bar, i as f32 / 8.0)))
        .map(|(bar, k)| {
            let at = |axis: usize| bar[0][axis] + (bar[1][axis] - bar[0][axis]) * k;
            let (x, y) = mark.place([at(0), at(1)]);
            pixel(left + x, top + y)
        })
        .collect();
    // Unlit a bar's blue is 54; lit one of its colours is always more.
    ensure!(
        along.iter().all(|p| p.iter().any(|c| *c >= 50)),
        "the mark is not in the screen's middle: {along:?}"
    );
    Ok(along)
}

/// The driver comes late: the greeter waits for it. The next boot has
/// neither a driver nor the device service.
fn waits_for_the_gpu(shell: &Shell) -> Result<()> {
    wait_for_login_status(shell, "the greeter shows")?;
    let (status, lines) = shell.attempt(&format!(
        "run0 sh -c '{GREETER_COMPOSITOR} | grep -c \"only the firmware\" | sed \"s/^/BEIZE-FIRMWARE /\"; \
         journalctl -b -q -o cat -u beize-login.service | grep -E \"waits while a GPU starts|no GPU starts\" \
         | sed \"s/^/BEIZE-SAID /\"; systemctl mask --quiet beize-devices.socket; rm {SLOW_GPU_RULE} {LATE_LOGIN} {WAIT}; \
         mkdir -p /etc/modprobe.d && echo blacklist virtio_gpu > {NO_GPU_DRIVER}'"
    ))?;
    let said: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("BEIZE-SAID"))
        .collect();
    let waited = said
        .iter()
        .position(|l| l.contains("waits while a GPU starts") && l.contains(" starting"));
    let came = said
        .iter()
        .position(|l| l.contains("no GPU starts") && l.ends_with(" up"));
    ensure!(
        status == 0
            && lines.iter().any(|l| l == "BEIZE-FIRMWARE 0")
            && matches!((waited, came), (Some(w), Some(c)) if w < c),
        "with the GPU's driver late, the greeter should wait for it and come on the GPU, \
         never on the firmware's picture: {lines:?}"
    );
    say!("  ok: the GPU's driver came late; the greeter waited for it and came on the GPU");
    Ok(())
}

/// No driver, and no device service the login could wait for: the greeter
/// comes on the firmware's picture, and back on the GPU once its driver
/// took that away. beize-login, which held the firmware's card, lets go of
/// it: no open file of a card that is gone, in systemd's fd store only the
/// cards there are (held, a removed GPU would live on in the kernel).
fn on_the_firmwares_picture(shell: &Shell) -> Result<()> {
    wait_for_login_status(shell, "the greeter shows")?;
    let (status, lines) = shell.attempt(&format!(
        "run0 sh -c 'modprobe virtio_gpu; for i in $(seq 300); do \
         n=$(journalctl -b -q -o cat -u beize-login.service | grep -cx \"beize-login: the greeter shows\"); \
         [ \"$n\" -ge 2 ] && break; sleep 0.2; [ $i -lt 300 ] || echo BEIZE-IN-VAIN; done; \
         echo BEIZE-SHOWN $n; \
         {GREETER_COMPOSITOR} | grep -E \"only the firmware|the GPU is gone\" | sed \"s/^/BEIZE-COMPOSITOR /\"; \
         journalctl -b -q -o cat -u beize-login.service | grep \"does not wait\" | sed \"s/^/BEIZE-SAID /\"; \
         for i in $(seq 50); do journalctl -b -q -o cat -u beize-login.service \
         | grep -q \"is gone: let go\" && break; sleep 0.1; [ $i -lt 50 ] || echo BEIZE-IN-VAIN; done; \
         journalctl -b -q -o cat -u beize-login.service | grep -c \"is gone: let go\" \
         | sed \"s/^/BEIZE-LET-GO /\"; \
         ls -l /proc/$(systemctl show -P MainPID beize-login.service)/fd \
         | grep \"/dev/dri/card\" | sed \"s/.* -> /BEIZE-OPEN /\"; \
         ls /dev/dri | grep -c ^card | sed \"s/^/BEIZE-CARDS /\"; \
         systemctl show -P NFileDescriptorStore beize-login.service | sed \"s/^/BEIZE-STORE /\"'"
    ))?;
    ensure!(
        status == 0
            && lines.iter().any(|l| l == "BEIZE-SHOWN 2")
            && lines.iter().any(|l| l.starts_with("BEIZE-SAID"))
            && lines
                .iter()
                .any(|l| l.starts_with("BEIZE-COMPOSITOR") && l.contains("only the firmware"))
            && lines
                .iter()
                .any(|l| l.starts_with("BEIZE-COMPOSITOR") && l.contains("the GPU is gone")),
        "without a driver and the device service the greeter should come on the firmware's \
         picture, and back once the GPU's driver took it away: {lines:?}"
    );
    let after = |prefix: &str| -> Vec<&str> {
        lines
            .iter()
            .filter_map(|l| l.strip_prefix(prefix))
            .collect()
    };
    let open = after("BEIZE-OPEN ");
    ensure!(
        after("BEIZE-LET-GO ") == ["1"]
            && !open.is_empty()
            && !open.iter().any(|card| card.ends_with("(deleted)"))
            && after("BEIZE-CARDS ") == [open.len().to_string()]
            && after("BEIZE-STORE ") == after("BEIZE-CARDS "),
        "the firmware's card went: beize-login should hold the cards there are and no other, \
         itself and in the fd store: {lines:?}"
    );
    wait_for_login_status(shell, "the greeter shows")?;
    say!(
        "  ok: without a driver and the device service the greeter came on the firmware's \
         picture, and back on the GPU once its driver took that away; beize-login let go of \
         the firmware's card"
    );
    Ok(())
}

/// beize-login crashes once: systemd restarts it, the console's login stays
/// away. It cannot start at all (as without the greeter's user): once
/// systemd gave up, the console's login has VT 1, the greeter and the
/// sockets, which would start beize-login over it, go – never a VT 1 without
/// a way in.
///
/// SIGKILL: Rust's runtime handles a SIGSEGV from outside and runs on.
fn supervisor_cannot_start(shell: &Shell) -> Result<()> {
    let (status, lines) = shell.attempt(
        "run0 sh -c 'held() { journalctl -b -q -o cat -u beize-login.service \
         | grep -c \"from before its restart\"; }; before=$(held); \
         pid=$(systemctl show -P MainPID beize-login.service); kill -KILL $pid; \
         for i in $(seq 100); do n=$(systemctl show -P MainPID beize-login.service); \
         [ \"$n\" != 0 ] && [ \"$n\" != \"$pid\" ] && systemctl -q is-active beize-login.service \
         && echo BEIZE-BACK && break; sleep 0.1; \
         [ $i -lt 100 ] || echo BEIZE-IN-VAIN; done; \
         systemctl is-active beize-greeter.service getty@tty1.service | sed \"s/^/BEIZE-ONCE /\"; \
         systemctl show -P NFileDescriptorStore beize-login.service | sed \"s/^/BEIZE-STORE /\"; \
         for i in $(seq 50); do [ $(held) -gt $before ] && break; sleep 0.1; \
         [ $i -lt 50 ] || echo BEIZE-IN-VAIN; done; \
         echo BEIZE-HELD-$(( $(held) - before )); \
         mkdir -p /run/systemd/system/beize-login.service.d \
         && printf \"[Service]\\nExecStart=\\nExecStart=/usr/bin/false\\n\" \
         > /run/systemd/system/beize-login.service.d/broken.conf \
         && systemctl daemon-reload && systemctl kill -s KILL beize-login.service; \
         for i in $(seq 100); do systemctl -q is-active getty@tty1.service && break; sleep 0.1; \
         [ $i -lt 100 ] || echo BEIZE-IN-VAIN; done; systemctl show -P Result beize-login.service | sed \"s/^/BEIZE-RESULT /\"; \
         systemctl is-active getty@tty1.service beize-greeter.service beize-login-session.socket \
         beize-login-control.socket | sed \"s/^/BEIZE-GAVE-UP /\"; \
         sed \"s/^/BEIZE-VT /\" /sys/class/tty/tty0/active'",
    )?;
    let after = |prefix: &str| -> Vec<&str> {
        lines
            .iter()
            .filter_map(|l| l.strip_prefix(prefix))
            .collect()
    };
    ensure!(
        lines.iter().any(|l| l == "BEIZE-BACK") && after("BEIZE-ONCE ") == ["active", "inactive"],
        "killed once, beize-login should be back with the greeter, without the console's \
         login: {lines:?} ({status})"
    );
    // The GPUs it held came back from systemd's fd store: held all along,
    // no moment for the kernel to restore the console.
    ensure!(
        after("BEIZE-STORE ")
            .first()
            .and_then(|n| n.parse::<u32>().ok())
            .is_some_and(|n| n > 0)
            && lines
                .iter()
                .any(|l| l.starts_with("BEIZE-HELD-") && l != "BEIZE-HELD-0"),
        "killed, beize-login should get the GPUs it held back from the fd store: {lines:?}"
    );
    ensure!(
        after("BEIZE-RESULT ") == ["start-limit-hit"]
            && matches!(
                after("BEIZE-GAVE-UP ")[..],
                ["active", greeter, session, control]
                    if [greeter, session, control].iter().all(|s| *s != "active")
            )
            && after("BEIZE-VT ") == ["tty1"],
        "beize-login could not start: the console's login should have VT 1, the greeter and \
         the sockets be gone: {lines:?}"
    );
    say!(
        "  ok: beize-login was killed and came back, without the console, holding its GPUs from \
         the fd store; when it could not \
         start at all, the console's login took VT 1"
    );
    Ok(())
}

/// What the two checks without a screen share, for `sh -c '…'`: until
/// beize-login says `$1`, its state then; the greeter's compositor.
const WITHOUT_A_SCREEN: &str = "s() { systemctl show -P $1 beize-login.service; }; \
    until_is() { for i in $(seq 150); do [ \"$(s StatusText)\" = \"$1\" ] && break; sleep 0.1; \
    [ $i -lt 150 ] || echo BEIZE-IN-VAIN; done; \
    echo \"BEIZE-SCREEN $(s StatusText), $(s ActiveState)\"; }; \
    compositor() { pgrep -u beize-greeter -xf /usr/lib/beize/beize-compositor; }; \
    c=$(ls -d /sys/class/drm/card*-*/ | head -1);";

/// No screen connected (the connector forced off, as without a monitor):
/// the greeter waits for one, beize-login says so and counts as started –
/// a computer without a monitor starts well. It waits beyond its start
/// timeout (5 s here): its loop extends that for as long as it runs. That the
/// compositor can draw says its check then, which leaves it to the greeter
/// on a screen.
fn without_a_screen(shell: &Shell) -> Result<()> {
    let (status, lines) = shell.attempt(&format!(
        "run0 sh -c '{WITHOUT_A_SCREEN} \
         checked() {{ journalctl -b -q -o cat -u beize-compositor-check.service -n 200 \
         | grep -oE \"^(a screen is connected|the compositor can draw)\" | tail -n 1 \
         | sed \"s/^/BEIZE-CHECK $1 /\"; }}; checked with; echo off > $c/status; \
         systemctl stop beize-login.service beize-greeter.service \
         user@$(id -u beize-greeter).service; \
         mkdir -p /run/systemd/user/beize-compositor.service.d \
         && printf \"[Service]\\nTimeoutStartSec=5\\n\" \
         > /run/systemd/user/beize-compositor.service.d/short.conf; \
         systemctl start --no-block beize-login.service; until_is \"no screen is connected\"; \
         p=$(compositor); sleep 8; [ -n \"$p\" ] && [ \"$(compositor)\" = \"$p\" ] && echo BEIZE-WAITS; \
         systemctl restart beize-compositor-check.service; checked without'"
    ))?;
    ensure!(
        lines
            .iter()
            .any(|l| l == "BEIZE-SCREEN no screen is connected, active")
            && lines.iter().any(|l| l == "BEIZE-WAITS")
            && lines
                .iter()
                .any(|l| l == "BEIZE-CHECK with a screen is connected")
            && lines
                .iter()
                .any(|l| l == "BEIZE-CHECK without the compositor can draw"),
        "without a screen beize-login should have started, and the greeter's compositor wait \
         for one beyond its start timeout: {lines:?} ({status})"
    );
    say!("  ok: without a screen the start counted as good, and the greeter waited for one");
    Ok(())
}

/// A compositor stuck before its first frame (stopped while it waits for a
/// screen): its start timeout ends it, 60 s after its loop's last beat, and
/// the next one shows the greeter once a screen comes.
fn stuck_before_its_first_frame(shell: &Shell) -> Result<()> {
    let (status, lines) = shell.attempt(&format!(
        "run0 sh -c '{WITHOUT_A_SCREEN} {HOTPLUG} p=$(compositor); kill -STOP $p; \
         for i in $(seq 400); do n=$(compositor); [ -n \"$n\" ] && [ \"$n\" != \"$p\" ] \
         && echo BEIZE-ENDED && break; sleep 0.2; \
         [ $i -lt 400 ] || echo BEIZE-IN-VAIN; done; \
         echo detect > $c/status; hotplug $(dirname $(realpath $c)); \
         until_is \"the greeter shows\"'"
    ))?;
    ensure!(
        lines.iter().any(|l| l == "BEIZE-ENDED")
            && lines
                .iter()
                .any(|l| l == "BEIZE-SCREEN the greeter shows, active"),
        "a compositor stuck before its first frame should end, and the greeter show once a \
         screen is there: {lines:?} ({status})"
    );
    say!("  ok: a compositor stuck before its first frame ended; the next showed the greeter");
    Ok(())
}

/// Breaks the greeter's screen for the next boot: it runs, but never draws.
fn breaks_the_greeters_screen(shell: &Shell) -> Result<()> {
    wait_for_login_status(shell, "the greeter shows")?;
    let (status, lines) = shell.attempt(
        "run0 sh -c 'mkdir -p /etc/systemd/user/beize-login-ui.service.d \
         && printf \"[Service]\\nTimeoutStartSec=1\\nExecStart=\\nExecStart=/usr/bin/sleep infinity\\n\" \
         > /etc/systemd/user/beize-login-ui.service.d/broken.conf'",
    )?;
    ensure!(
        status == 0,
        "could not break the greeter's screen: {lines:?}"
    );
    Ok(())
}

/// The greeter's screen hangs before its password field, in each start:
/// the desktop's background shows, which is no way in. Each greeter's start
/// takes four of the screen's start timeouts (1 s here, which nothing that
/// runs is held to) and the seconds between them: four greeters fit in no
/// short time window, and count all the same. Each is a start of its
/// own – the last one's compositor went with it. Then the console's login
/// takes VT 1, and the boot is none to keep a version for.
fn screen_never_ready(shell: &Shell) -> Result<()> {
    let (status, lines) = shell.attempt(
        "for i in $(seq 500); do systemctl -q is-active getty@tty1.service && break; sleep 0.2; [ $i -lt 500 ]; done; \
         systemctl is-active getty@tty1.service beize-login.service beize-greeter.service \
         | sed 's/^/BEIZE-STATE /'; \
         for i in $(seq 100); do s=$(systemctl show -P ActiveState beize-boot-health.service); \
         [ \"$s\" = failed ] || [ \"$s\" = active ] && break; sleep 0.2; [ $i -lt 100 ]; done; \
         echo \"BEIZE-HEALTH $s\"; journalctl -b -q -o cat -u beize-boot-health.service \
         | grep 'This boot' | sed 's/^/BEIZE-JUDGED /'; \
         journalctl -b -q -o cat -u beize-login.service | grep -cx 'beize-login: the greeter shows' \
         | sed 's/^/BEIZE-SHOWN /'; \
         journalctl -b -q -o short-monotonic -u beize-greeter.service \
         | grep -E 'Started|already runs' | sed 's/^/BEIZE-GREETER /'",
    )?;
    // Each greeter's start, by when it began (`[  12.345678] …`).
    let starts: Vec<f64> = lines
        .iter()
        .filter_map(|l| l.strip_prefix("BEIZE-GREETER ["))
        .filter(|l| l.contains("Started"))
        .filter_map(|l| l.split(']').next()?.trim().parse().ok())
        .collect();
    let spread = starts.last().unwrap_or(&0.0) - starts.first().unwrap_or(&0.0);
    ensure!(
        starts.len() == 4 && spread > 30.0 && !lines.iter().any(|l| l.contains("already runs")),
        "four greeters should each have started afresh, over more than a short time window \
         ({:.0} s): {lines:?}",
        spread
    );
    let after = |prefix: &str| -> Vec<&str> {
        lines
            .iter()
            .filter_map(|l| l.strip_prefix(prefix))
            .collect()
    };
    ensure!(
        matches!(after("BEIZE-STATE ")[..], ["active", login, greeter]
            if login != "active" && greeter != "active")
            && after("BEIZE-SHOWN ") == ["0"],
        "a greeter without a password field should count as none, and the console's login take \
         VT 1: {lines:?} ({status})"
    );
    ensure!(
        after("BEIZE-HEALTH ") == ["failed"]
            && after("BEIZE-JUDGED ")
                .iter()
                .any(|l| l.contains("This boot failed") && l.contains("beize-login.service")),
        "a boot without a greeter should not be a good one: {lines:?}"
    );
    say!(
        "  ok: a greeter whose screen never got its password field gave VT 1 to the console's \
         login after four starts in {spread:.0} s, and the boot was not a good one"
    );
    Ok(())
}

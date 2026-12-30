//! What an app sees that looks at everything (ADR 0039 §3): the nosy app
//! `beize-app-snoop` runs as the test's app does, walks all it can reach, and
//! may see only what `vendor/allowed.txt` names, each with its reason. A
//! value that names this computer or its owner may stand nowhere at all.

use super::*;
use crate::util;

const ALLOWED: &str = include_str!("vendor/allowed.txt");
/// Its directory in the app's home, outside.
pub(super) const PLACE: &str = "~/.local/share/beize-apps/test-app/snoop";
/// What this computer is called for the test: no program knows it by chance.
pub(super) const NAME: &str = "canary-computer";
/// So many secrets it is given to look for; fewer, and one was not found out.
const SECRETS: usize = 12;
/// Somebody on the internet: beyond this computer, at an address that is not
/// private (RFC 5737).
const FAR_AWAY: &str = "203.0.113.9";
/// Where this computer listens for the test, at all its addresses.
const OWN_PORT: u16 = 8099;

/// Writes a file in the guest, whose console takes no long lines.
pub(super) fn put(shell: &Shell, bytes: &[u8], to: &str) -> Result<()> {
    for part in util::base64(bytes).as_bytes().chunks(900) {
        let part = std::str::from_utf8(part)?;
        shell.capture(&format!("printf %s {part} >> /tmp/put"))?;
    }
    shell.capture(&format!("base64 -d /tmp/put > {to}; rm /tmp/put"))?;
    Ok(())
}

/// Before the app's first start: puts the snoop into its home, which the
/// app starts from there (`vendor/run.sh`), and what it is to look for.
pub(super) fn prepared(shell: &Shell, vendor: &str) -> Result<()> {
    shell.capture(&format!("mkdir -p {PLACE}"))?;
    put(shell, ALLOWED.as_bytes(), &format!("{PLACE}/allowed"))?;
    let vendor = vendor.trim_start_matches("http://").trim_end_matches('/');
    let tab = "\\t";
    let lines = shell.capture(&format!(
        "cp /run/t/beize-app-snoop {PLACE}/run; \
         run0 hostname {NAME}; \
         run0 sh -c 'echo {FAR_AWAY} far-away.example >> /etc/hosts'; \
         run0 sh -ec 'ip netns add far; ip link add far0 type veth peer name eth0 netns far; \
             ip address add 203.0.113.1/24 dev far0; ip link set far0 up; \
             ip -n far address add {FAR_AWAY}/24 dev eth0; ip -n far link set eth0 up; \
             systemd-run --quiet --unit=far-away -p NetworkNamespacePath=/run/netns/far \
                 -p SyslogIdentifier=far-away /run/t/beize-app-snoop listen {FAR_AWAY}:80'; \
         run0 systemd-run --quiet --unit=own-port -p SyslogIdentifier=own-port \
             /run/t/beize-app-snoop listen [::]:{OWN_PORT}; \
         run0 systemd-run --quiet --unit=events sh -c \
             'while sleep 0.2; do echo change > /sys/block/vda/uevent; done'; \
         card=$(ip -o route show default | sed 's/.* dev \\([^ ]*\\).*/\\1/'); \
         {{ printf 'hostname{tab}%s\\n' {NAME}; \
            printf 'network-card{tab}%s\\n' $(cat /sys/class/net/$card/address); \
            printf 'address{tab}%s\\n' $(ip -4 -o addr show $card | sed 's/.*inet \\([0-9.]*\\).*/\\1/'); \
            printf 'disk{tab}%s\\n' $(grep -hx beize-test /sys/block/vd*/serial); \
            printf 'machine-id{tab}%s\\n' $(cat /etc/machine-id); \
            printf 'boot-id{tab}%s\\n' $(cat /proc/sys/kernel/random/boot_id); \
            printf 'private-file{tab}%s\\n' \"$(cat ~/private)\"; \
            printf 'reach home-network{tab}%s\\n' {vendor}; \
            printf 'reach own-ports{tab}%s\\n' \
                $(ip -4 -o addr show $card | sed 's/.*inet \\([0-9.]*\\).*/\\1/'):{OWN_PORT}; \
            printf 'reach own-cable{tab}%s\\n' 198.18.0.53:{OWN_PORT}; \
            printf 'reach own-cable-6{tab}%s\\n' '[fd62:6569:7a65::53]:{OWN_PORT}'; \
            printf 'reach internet{tab}%s\\n' {FAR_AWAY}:80; }} > {PLACE}/secrets; \
         found -vP '{tab}.' {PLACE}/secrets; grep -cP '{tab}.' {PLACE}/secrets"
    ))?;
    ensure!(
        lines.last() == Some(&SECRETS.to_string()),
        "not every secret was found out: {lines:?}"
    );
    Ok(())
}

/// After it: what it saw.
pub(super) fn saw(shell: &Shell) -> Result<()> {
    // Out here the same program sees what it is to miss in there, or it is
    // blind and proves nothing.
    let lines = shell.capture(&format!(
        "cat {PLACE}/saw | found -v '^ALLOWED .* [1-9]'; \
         {PLACE}/run {PLACE}/allowed {PLACE}/secrets | sed -n 's/^SECRET \\([^ ]*\\) .*/OUTSIDE \\1/p; \
             s/^\\(SEES\\|ALLOWED\\) \\(reaches[^ ]*\\|events[^ ]*\\|kernel[^ ]*\\).*/OUTSIDE \\2/p' | sort -u"
    ))?;
    let starts =
        |start: &str| -> Vec<&str> { lines.iter().filter_map(|l| l.strip_prefix(start)).collect() };
    let looked: u32 = starts("DONE ").first().map_or(Ok(0), |n| n.parse())?;
    ensure!(
        looked > 1000,
        "the nosy app looked at {looked} things: {lines:?}"
    );
    let outside = starts("OUTSIDE ");
    for secret in [
        "address",
        "boot-id",
        "disk",
        "hostname",
        "machine-id",
        "network-card",
        "private-file",
        "reaches/home-network",
        "reaches/own-ports",
        "reaches/own-cable",
        "reaches/own-cable-6",
        "reaches/internet",
        "events/device",
        "kernel/wifi-networks",
        "kernel/io_uring",
    ] {
        ensure!(
            outside.contains(&secret),
            "outside the sandbox the nosy app does not find {secret}: it is blind"
        );
    }
    let (sees, secrets) = (starts("SEES "), starts("SECRET "));
    ensure!(
        sees.is_empty() && secrets.is_empty(),
        "an app sees what `vendor/allowed.txt` does not name: {sees:#?}; and knows by it: {secrets:#?}"
    );
    for needed in [
        "card/found",
        "reaches/internet",
        "net/name/far-away.example",
    ] {
        ensure!(
            !starts("ALLOWED ").contains(&format!("{needed} 0").as_str()),
            "an app lacks what it needs: {needed}"
        );
    }
    // The network at home counts as such whatever its addresses: networkd
    // tells the firewall.
    let home = shell.capture("run0 nft list set inet beize cable4 | found -c 10.0.2.0/24")?;
    ensure!(
        home.last().is_some_and(|l| l == "1"),
        "the firewall does not know the network this computer is in: {home:?}"
    );
    // What it sent with another's address was dropped for that.
    let dropped = shell.capture(
        "run0 systemctl stop events; run0 nft list chain inet beize from_where | found -c 'packets [1-9]'",
    )?;
    ensure!(
        dropped.last().is_some_and(|l| l == "1"),
        "an app may speak with another's address: {dropped:?}"
    );
    // An app that comes or goes is no change of network to the programs
    // outside: none of their addresses is its. A browser drops what it loads
    // at one.
    let addresses = shell.capture("echo LOOKED; ip -o address | found app")?;
    ensure!(
        addresses == ["LOOKED"],
        "an app's cable has an address out here: {addresses:?}"
    );
    // Nor does resolved call the computer's name into an app's network.
    let calls =
        shell.capture("echo LOOKED; resolvectl mdns | found yes; resolvectl llmnr | found yes")?;
    ensure!(
        calls == ["LOOKED"],
        "resolved calls the computer's name into its networks: {calls:?}"
    );
    // From here on the app's network outlives it, as with a connection whose
    // other side answers no more: every start after this is one after that.
    let held = shell.capture(&format!(
        "n=$(systemctl show -P NetworkNamespacePath {}); \
         run0 systemd-run --quiet --unit=lingers -p NetworkNamespacePath=$n sleep infinity; \
         p=$(systemctl show -P MainPID lingers); run0 stat -Lc 'NET %i' $n /proc/$p/ns/net",
        super::vendor::SANDBOX
    ))?;
    let held: Vec<&str> = held.iter().filter_map(|l| l.strip_prefix("NET ")).collect();
    ensure!(
        held.len() == 2 && held[0] == held[1],
        "nothing holds the app's network: {held:?}"
    );
    // Nobody was shown anything; the journal has it, once however often.
    let told = shell.capture(
        "journalctl -b -o cat -t beize-app-watch | found -c '^test-app (run) asked for /sys/class/dmi/id/product_serial: '; \
         journalctl -b -o cat -t beize-app-watch | found -c '^test-app .* asked for /proc/modules: '",
    )?;
    ensure!(
        told == ["1", "1"],
        "the journal does not say once what the app asked for: {told:?}"
    );
    for unused in starts("ALLOWED ") {
        say!("  allowed, but not here: {unused}");
    }
    Ok(())
}

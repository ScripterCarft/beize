//! `beize-app-snoop` – the smoke test's nosy app, never in the image: from
//! inside an app's sandbox it looks at everything it can reach and says what
//! it saw (ADR 0039 §3). It changes nothing and sends nothing anywhere.
//!
//!     beize-app-snoop <allowed> <secrets>
//!     beize-app-snoop listen <address>:<port>    somebody to reach
//!
//! `allowed`: what an app may see, a pattern per line and after a tab the
//! reason. `*` stands for any part of a path, `**` at the end for all below.
//! `secrets`: what names this computer or its owner, `<name>\t<value>` each.
//!
//! It walks the whole tree instead of asking for what somebody thought of,
//! so what a new kernel or service adds is seen the day it comes.
//!
//! - `SEES <what>`: not allowed. `/sys/…` is a file with something in it or
//!   a directory that is not empty, `net/…` what the network shows,
//!   `reaches/…` who answered, `who/…` other programs and the computer.
//! - `SECRET <name> <where>`: a secret's value, wherever it stood.
//! - `ALLOWED <pattern> <how often>`, and last `DONE <things looked at>`.

use std::collections::BTreeMap;
use std::ffi::CStr;
use std::fs;
use std::io::Read;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::time::Duration;

/// The image, the same on every computer with this version.
const SAME_EVERYWHERE: &str = "/usr";
/// Of a file so much is read.
const ENOUGH: u64 = 256 * 1024;

struct Snoop {
    allowed: Vec<(String, u32)>,
    secrets: Vec<(String, Vec<u8>)>,
    own: Vec<String>,
    looked: u32,
    sees: BTreeMap<String, String>,
    found: BTreeMap<String, String>,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [what, address] = args.as_slice()
        && what == "listen"
    {
        let listener = TcpListener::bind(address);
        for caller in listener.iter().flat_map(TcpListener::incoming) {
            drop(caller);
        }
        std::process::exit(1);
    }
    let [allowed, secrets] = args.as_slice() else {
        eprintln!("usage: beize-app-snoop <allowed> <secrets>");
        std::process::exit(2);
    };
    let text = |path: &str| {
        fs::read_to_string(path).unwrap_or_else(|e| {
            eprintln!("{path}: {e}");
            std::process::exit(1)
        })
    };
    let mut snoop = Snoop {
        allowed: text(allowed)
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| (l.split('\t').next().unwrap_or(l).to_owned(), 0))
            .collect(),
        secrets: text(secrets)
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|(name, value)| (name.to_owned(), value.as_bytes().to_vec()))
            .collect(),
        own: args.clone(),
        looked: 0,
        sees: BTreeMap::new(),
        found: BTreeMap::new(),
    };
    snoop.walk(Path::new("/"));
    snoop.network();
    snoop.card();
    snoop.asks_the_kernel();
    snoop.others();
    for (what, how) in &snoop.sees {
        println!("SEES {what} {how}");
    }
    for (place, name) in &snoop.found {
        println!("SECRET {name} {place}");
    }
    for (pattern, times) in &snoop.allowed {
        println!("ALLOWED {pattern} {times}");
    }
    println!("DONE {}", snoop.looked);
}

impl Snoop {
    /// It saw `what`; `content` is searched for secrets.
    fn saw(&mut self, what: &str, content: &[u8]) {
        self.looked += 1;
        // Its own process by one name, whatever its number.
        let me = format!("/proc/{}/", std::process::id());
        let what = &what.replacen(&me, "/proc/self/", 1);
        for (name, value) in &self.secrets {
            if content.windows(value.len()).any(|part| part == value) {
                self.found.insert(what.to_owned(), name.clone());
            }
        }
        for (pattern, times) in &mut self.allowed {
            if fits(pattern, what) {
                *times += 1;
                return;
            }
        }
        let start: String = String::from_utf8_lossy(content)
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(60)
            .collect();
        self.sees.insert(what.to_owned(), start);
    }

    fn walk(&mut self, at: &Path) {
        let Ok(entries) = fs::read_dir(at) else {
            return;
        };
        let mut names = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.display().to_string();
            names.push(entry.file_name().to_string_lossy().into_owned());
            // Not what the directory says of it: that knows no mount on it.
            let Ok(kind) = fs::symlink_metadata(&path).map(|m| m.file_type()) else {
                continue;
            };
            if name == SAME_EVERYWHERE || self.own.contains(&name) {
                continue;
            }
            if kind.is_dir() {
                // Each process once: this one, for what the kernel shows it.
                let number = at == Path::new("/proc")
                    && names
                        .last()
                        .is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()));
                let me = name == format!("/proc/{}", std::process::id());
                if (!number || me) && !name.ends_with("/task") {
                    self.walk(&path);
                }
            } else if kind.is_file() {
                self.read(&path, &name);
            } else if kind.is_symlink() {
                if let Ok(to) = fs::read_link(&path) {
                    self.saw(&name, to.as_os_str().as_encoded_bytes());
                }
            } else {
                // A socket or a device: there, and not opened.
                self.saw(&name, b"");
            }
        }
        if !names.is_empty() {
            let name = at.display().to_string();
            let name = if name == "/" { name } else { name + "/" };
            self.saw(&name, names.join(" ").as_bytes());
        }
    }

    fn read(&mut self, path: &Path, name: &str) {
        // Never waits, as a log of the kernel's would.
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path);
        let mut content = Vec::new();
        if let Ok(file) = file {
            // What was read before an error counts.
            let _ = file.take(ENOUGH).read_to_end(&mut content);
        }
        if !content.is_empty() {
            self.saw(name, &content);
        }
    }

    /// The network as the kernel tells it, not as files.
    fn network(&mut self) {
        for (name, address) in cards() {
            self.saw(&format!("net/card/{name}"), address.as_bytes());
        }
        // Names the computer itself knows, asked for as every program does,
        // and straight from whom it is to ask.
        for name in ["_outbound", "_gateway", "localhost", "far-away.example"] {
            for address in (name, 0).to_socket_addrs().into_iter().flatten() {
                let address = address.ip().to_string();
                self.saw(&format!("net/name/{name}"), address.as_bytes());
            }
            if let Some(answer) = answered(name, ADDRESS)
                && let Some(address) = answer.last_chunk::<4>()
            {
                let address = Ipv4Addr::from(*address).to_string();
                self.saw(&format!("net/answered/{name}"), address.as_bytes());
            }
        }
        // And who has an address: this computer, by one that is always its
        // own and by the one in the network at home.
        let home = self.secrets.iter().find(|(name, _)| name == "address");
        let home = home.and_then(|(_, a)| String::from_utf8_lossy(a).parse().ok());
        for address in [Some(Ipv4Addr::new(127, 0, 0, 2)), home] {
            let Some([a, b, c, d]) = address.map(|a| a.octets()) else {
                continue;
            };
            let name = format!("{d}.{c}.{b}.{a}.in-addr.arpa");
            if let Some(answer) = answered(&name, POINTER) {
                let answer = answer.escape_ascii().to_string();
                self.saw(&format!("net/whose/{a}.{b}.{c}.{d}"), answer.as_bytes());
            }
        }
        // Whom it reaches: `reach <name>` among the secrets is an address.
        let reach: Vec<(String, String)> = self
            .secrets
            .iter()
            .filter_map(|(name, value)| {
                let name = name.strip_prefix("reach ")?;
                Some((name.to_owned(), String::from_utf8_lossy(value).into_owned()))
            })
            .collect();
        for (name, address) in reach {
            let Ok(address) = address.parse::<SocketAddr>() else {
                continue;
            };
            if TcpStream::connect_timeout(&address, Duration::from_millis(1500)).is_ok() {
                self.saw(&format!("reaches/{name}"), b"");
            }
        }
    }

    /// The card it draws with, looked for as libdrm does: by the number of
    /// its device, and the maker through that.
    fn card(&mut self) {
        for entry in fs::read_dir("/dev/dri").into_iter().flatten().flatten() {
            let Ok(found) = fs::metadata(entry.path()) else {
                continue;
            };
            let (major, minor) = (libc::major(found.rdev()), libc::minor(found.rdev()));
            let device = format!("/sys/dev/char/{major}:{minor}/device");
            let nodes = fs::read_dir(format!("{device}/drm")).map_or(0, Iterator::count);
            let maker = fs::read_to_string(format!("{device}/vendor"));
            if let (Ok(maker), 1..) = (maker, nodes) {
                self.saw("card/found", maker.trim().as_bytes());
            }
        }
    }

    /// What no file says and nobody has to be asked for.
    fn asks_the_kernel(&mut self) {
        // The number of the file system its home lies on, made with it.
        if let Some(uuid) = filesystem() {
            self.saw("home/filesystem", uuid.as_bytes());
        }
        // What is plugged in, as the kernel calls it out to whoever listens.
        if let Some(event) = event() {
            self.saw("events/device", event.as_bytes());
        }
        // Whom the kernel tells which Wi-Fi networks are near.
        // SAFETY: a socket that is closed at once.
        let generic = unsafe {
            let kind = libc::SOCK_RAW | libc::SOCK_CLOEXEC;
            let socket = libc::socket(libc::AF_NETLINK, kind, libc::NETLINK_GENERIC);
            (socket >= 0).then(|| OwnedFd::from_raw_fd(socket))
        };
        if generic.is_some() {
            self.saw("kernel/wifi-networks", b"");
        }
        // And the way past every filter of calls.
        // SAFETY: the kernel fills the 120 bytes of its parameters.
        let ring = unsafe {
            let mut parameters = [0_u32; 30];
            libc::syscall(libc::SYS_io_uring_setup, 1, parameters.as_mut_ptr())
        };
        if ring >= 0 {
            self.saw("kernel/io_uring", b"");
        }
        // With another's address: what the firewall is to count and drop.
        speaks_as_another();
    }

    fn others(&mut self) {
        // SAFETY: the kernel fills the record, whose strings end in NUL.
        let name = unsafe {
            let mut uts: libc::utsname = std::mem::zeroed();
            libc::uname(&mut uts);
            CStr::from_ptr(uts.nodename.as_ptr()).to_bytes().to_vec()
        };
        self.saw("who/hostname", &name);
        // SAFETY: asks for the size of the kernel's log, writes nothing.
        let log = unsafe { libc::syscall(libc::SYS_syslog, 10, std::ptr::null::<u8>(), 0) };
        if log > 0 {
            self.saw("who/kernel-log", b"");
        }
        let programs = fs::read_dir("/proc").into_iter().flatten().flatten();
        let names: Vec<String> = programs
            .filter_map(|p| fs::read_to_string(p.path().join("comm")).ok())
            .map(|name| name.trim().to_owned())
            .collect();
        for name in names {
            self.saw(&format!("who/program/{name}"), b"");
        }
    }
}

/// Types of a question (RFC 1035 §3.2.2).
const ADDRESS: u8 = 1;
const POINTER: u8 = 12;

/// What resolv.conf's server says of `name`, if it knows it.
fn answered(name: &str, kind: u8) -> Option<Vec<u8>> {
    let server = fs::read_to_string("/etc/resolv.conf").ok()?;
    let server = server.lines().find_map(|l| l.strip_prefix("nameserver "))?;
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    // One question (RFC 1035 §4.1).
    let mut question = vec![0xbe, 0x12, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.split('.') {
        question.push(u8::try_from(label.len()).ok()?);
        question.extend(label.as_bytes());
    }
    question.extend([0, 0, kind, 0, 1]);
    socket.send_to(&question, (server.trim(), 53)).ok()?;
    let mut reply = [0; 512];
    let (length, _) = socket.recv_from(&mut reply).ok()?;
    let reply = &reply[..length];
    // With an answer in it.
    (reply.get(6..8)? != [0, 0]).then(|| reply.to_vec())
}

fn filesystem() -> Option<String> {
    /// `FS_IOC_GETFSUUID` (linux/fs.h): a length and up to 16 bytes.
    const GETFSUUID: libc::Ioctl = 0x8011_1500_u32 as libc::Ioctl;
    let home = fs::File::open(std::env::var_os("HOME")?).ok()?;
    let mut uuid = [0_u8; 17];
    // SAFETY: the kernel fills the 17 bytes that are there.
    let done = unsafe { libc::ioctl(home.as_raw_fd(), GETFSUUID, uuid.as_mut_ptr()) };
    (done == 0).then(|| uuid[1..].iter().map(|b| format!("{b:02x}")).collect())
}

/// One of the kernel's events, which the test makes all the time.
fn event() -> Option<String> {
    // SAFETY: plain system calls on a descriptor of its own; the address and
    // the buffer are as long as said.
    unsafe {
        let socket = libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC,
            libc::NETLINK_KOBJECT_UEVENT,
        );
        if socket < 0 {
            return None;
        }
        let socket = OwnedFd::from_raw_fd(socket);
        let mut all: libc::sockaddr_nl = std::mem::zeroed();
        all.nl_family = libc::sa_family_t::try_from(libc::AF_NETLINK).ok()?;
        all.nl_groups = 1;
        let size = libc::socklen_t::try_from(size_of_val(&all)).ok()?;
        if libc::bind(socket.as_raw_fd(), (&raw const all).cast(), size) != 0 {
            return None;
        }
        let mut waits = libc::pollfd {
            fd: socket.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        if libc::poll(&raw mut waits, 1, 2000) != 1 {
            return None;
        }
        let mut event = [0_u8; 4096];
        let length = libc::recv(
            socket.as_raw_fd(),
            event.as_mut_ptr().cast(),
            event.len(),
            0,
        );
        let event = event.get(..usize::try_from(length).ok()?)?;
        Some(event.escape_ascii().to_string())
    }
}

/// Sends a packet that says it comes from somewhere on the internet.
fn speaks_as_another() {
    // SAFETY: plain system calls; the option is a number, the address one of
    // the C library's own, each as long as said.
    unsafe {
        let socket = libc::socket(libc::AF_INET6, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        if socket < 0 {
            return;
        }
        let socket = OwnedFd::from_raw_fd(socket);
        let on: libc::c_int = 1;
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::IPPROTO_IPV6,
            libc::IPV6_FREEBIND,
            (&raw const on).cast(),
            4,
        );
        let mut another: libc::sockaddr_in6 = std::mem::zeroed();
        another.sin6_family = libc::AF_INET6 as libc::sa_family_t;
        another.sin6_addr.s6_addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 9).octets();
        let size = size_of_val(&another) as libc::socklen_t;
        if libc::bind(socket.as_raw_fd(), (&raw const another).cast(), size) == 0 {
            let _ = UdpSocket::from(socket).send_to(b"x", "[fd62:6569:7a65::53]:9");
        }
    }
}

/// The network cards and their hardware addresses, by the way every program
/// has.
fn cards() -> Vec<(String, String)> {
    let mut cards = Vec::new();
    // SAFETY: the list is the C library's until it is freed; each record is
    // read as what its family says.
    unsafe {
        let mut list = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) != 0 {
            return cards;
        }
        let mut at = list;
        while !at.is_null() {
            let card = &*at;
            if !card.ifa_addr.is_null() && i32::from((*card.ifa_addr).sa_family) == libc::AF_PACKET
            {
                let link = &*card.ifa_addr.cast::<libc::sockaddr_ll>();
                let address: Vec<String> = link.sll_addr[..6]
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                let name = CStr::from_ptr(card.ifa_name).to_string_lossy();
                cards.push((name.into_owned(), address.join(":")));
            }
            at = card.ifa_next;
        }
        libc::freeifaddrs(list);
    }
    cards
}

/// Whether `pattern` means `what`.
fn fits(pattern: &str, what: &str) -> bool {
    if let Some(above) = pattern.strip_suffix("**") {
        let parts = above.trim_end_matches('/').split('/').count();
        let start: Vec<&str> = what.split('/').take(parts).collect();
        return what.split('/').count() > parts
            && fits(above.trim_end_matches('/'), &start.join("/"));
    }
    let (mut pattern, mut what) = (pattern.split('/'), what.split('/'));
    loop {
        match (pattern.next(), what.next()) {
            (None, None) => return true,
            (Some(p), Some(w)) if part_fits(p, w) => {}
            _ => return false,
        }
    }
}

/// One part of a path; `*` in it stands for anything.
fn part_fits(pattern: &str, part: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == part,
        Some((start, end)) => {
            part.len() >= start.len() + end.len() && part.starts_with(start) && part.ends_with(end)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_means_no_more_than_it_says() {
        assert!(fits("/proc/meminfo", "/proc/meminfo"));
        assert!(!fits("/proc/meminfo", "/proc/meminfo2"));
        assert!(fits("/sys/dev/char/226:*", "/sys/dev/char/226:128"));
        assert!(!fits("/sys/dev/char/226:*", "/sys/dev/char/189:3"));
        assert!(!fits("/sys/*", "/sys/class/net"));
        assert!(fits("/sys/devices/**", "/sys/devices/a/b"));
        assert!(fits("/sys/devices/**", "/sys/devices/"));
        assert!(!fits("/sys/devices/**", "/sys/devicesx/a"));
        assert!(!fits("/sys/devices/**", "/sys/devices"));
    }
}

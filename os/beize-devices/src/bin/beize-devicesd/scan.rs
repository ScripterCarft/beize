//! The chain read from `/sys`, as `lspci -k` reads it: the hardware is a
//! PCI function or a USB device of the kind (by the driver that would take
//! it, else by its class code), its driver the `driver` link, the device up
//! once the driver registered it with its subsystem – a sound card, a
//! Bluetooth controller (`hciN`), a wireless PHY. Whether a driver exists
//! for a device without one, libkmod says (the alias lookup udev loads
//! modules by, which `lspci -k` prints as "Kernel modules"):
//!
//! - no module takes it: **no driver** in Beize;
//! - one does, yet nothing is up while udev still works through its events
//!   (`/run/udev/queue`, as `udevadm settle` reads it): it **starts** – udev
//!   loads the module for the device's event, and the driver probes as it
//!   loads; nouveau with its GSP takes seconds;
//!   A GPU's says so itself (`/sys/module/nouveau/initstate`): `coming` while
//!   it probes, also when it was loaded without udev, in the initrd
//!   (beize-gpu.service);
//! - one does, yet nothing is up once udev is done, or a GPU's driver is
//!   `live`: the driver gave up – iwlwifi releases the
//!   device when its firmware fails (`iwl-drv.c`, `device_release_driver`),
//!   snd-hda-intel stays bound without a card when its probe fails
//!   (`intel.c`, `azx_probe_continue`): the device **cannot start**. That
//!   firmware was missing only the kernel's log says (iwlwifi: "no suitable
//!   firmware found!"), not `/sys`; that every firmware a driver asks for is
//!   in the image, the build makes sure (ADR 0035 §4).
//!
//! The last link, the service, comes with each tile: a Bluetooth
//! controller whose firmware failed is registered, but BlueZ never gets it
//! (the kernel announces it only after its setup, `hci_power_on`).
//!
//! Devices only the kernel makes – QEMU's, `hci_vhci`, `mac80211_hwsim` –
//! have no bus: their class device is the hardware, and up. Not so the
//! firmware's picture (simpledrm, efidrm on a platform device, which lies
//! under the GPU's PCI function): no GPU, but what a GPU's driver replaces –
//! never in the chain, and no sign that the GPU is up.
//!
//! A GPU is up for who wants to show on it: once udev has worked through its
//! card's event. Before, logind hands the card to no one (its seat is a tag
//! of udev's, `manager_process_seat_device`).

use std::fs;
use std::path::{Path, PathBuf};

use beize_devices::{Chain, Device, Kind, Stage};
use beize_systemd::device::firmware_picture;

use crate::kmod::{Module, Modules};

/// The subsystems whose events change the chain: the buses its hardware
/// is on, and the classes its devices register with once up.
pub const SUBSYSTEMS: [&str; 6] = ["pci", "usb", "sound", "bluetooth", "ieee80211", "drm"];

/// The file udevd keeps while events are queued or being worked on
/// (`udev-manager.c`, `udev_queue_is_empty` in `udev-util.c`).
pub const UDEV_QUEUE: &str = "/run/udev/queue";

/// What udev knows of each device it worked through: for a node the file
/// `c<major>:<minor>`.
const UDEV_DATA: &str = "/run/udev/data";

/// The chain now, asking libkmod which driver would take a device. Without
/// libkmod (the journal says why) a device without a driver counts as
/// having none, and devices go by their class codes alone.
pub fn now(modules: Option<&Modules>) -> Chain {
    let busy = Path::new(UDEV_QUEUE)
        .exists()
        .then_some(Path::new(UDEV_DATA));
    scan(Path::new("/sys"), busy, &|alias| {
        modules.map(|m| m.lookup(alias)).unwrap_or_default()
    })
}

/// The class a kind's devices register with once up, and which of its
/// entries are devices: a sound card's controls, PCMs and timers sit beside
/// it, a Bluetooth connection is `hciN:handle`, a GPU's screens are
/// `cardN-<connector>` beside it.
fn class(kind: Kind) -> (&'static str, fn(&str) -> bool) {
    match kind {
        Kind::Sound => ("sound", |name| name.starts_with("card")),
        Kind::Bluetooth => ("bluetooth", |name| !name.contains(':')),
        Kind::WiFi => ("ieee80211", |_| true),
        Kind::Display => ("drm", |name| {
            name.strip_prefix("card")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        }),
    }
}

/// The kind by the module that would take a device: where it lies in the
/// kernel's tree.
fn of_module(path: &str) -> Option<Kind> {
    if path.contains("/sound/") {
        Some(Kind::Sound)
    } else if path.contains("/drivers/bluetooth/") {
        Some(Kind::Bluetooth)
    } else if path.contains("/drivers/net/wireless/") {
        Some(Kind::WiFi)
    } else if path.contains("/drivers/gpu/drm/") {
        Some(Kind::Display)
    } else {
        None
    }
}

/// The kind by a PCI function's class code (PCI Code and ID Assignment
/// Specification): multimedia audio, HD Audio; wireless "other" network
/// controllers, which Wi-Fi chips name; Bluetooth; VGA, 3D and other
/// display controllers (a GPU whose driver is no DRM module, virtio-gpu's
/// virtio-pci, goes by these).
fn of_pci_class(class: u32) -> Option<Kind> {
    match class >> 8 {
        0x0401 | 0x0403 => Some(Kind::Sound),
        0x0280 => Some(Kind::WiFi),
        0x0d11 => Some(Kind::Bluetooth),
        0x0300 | 0x0302 | 0x0380 => Some(Kind::Display),
        _ => None,
    }
}

/// The kind by a USB interface's class, subclass and protocol (usb.org's
/// class codes): Audio Control; Wireless Controller, RF, Bluetooth. A
/// vendor-specific Wi-Fi stick has none and goes by its driver.
fn of_usb_interface(class: u8, subclass: u8, protocol: u8) -> Option<Kind> {
    match (class, subclass, protocol) {
        (0x01, 0x01, _) => Some(Kind::Sound),
        (0xe0, 0x01, 0x01) => Some(Kind::Bluetooth),
        _ => None,
    }
}

/// A bus device of a kind while it is gathered: where it lies, its
/// driver, the module that would take it.
struct Unit {
    kind: Kind,
    path: PathBuf,
    name: String,
    driver: Option<String>,
    module: Option<String>,
}

/// `sys` is `/sys`, or a tree like it in the tests; `lookup` resolves a
/// modalias as libkmod does.
///
/// The chain in `sys`; `busy` while udev works through its events, with
/// what it knows of the devices it is done with.
fn scan(sys: &Path, busy: Option<&Path>, lookup: &dyn Fn(&str) -> Vec<Module>) -> Chain {
    // udev is done with a GPU's card: at the latest once its queue is empty.
    let usable = |card: &Path| {
        busy.is_none_or(|data| {
            read(card, "dev").is_some_and(|dev| data.join(format!("c{dev}")).exists())
        })
    };
    let mut units: Vec<Unit> = Vec::new();
    let mut add = |kind: Kind, path: PathBuf, driver: Option<String>, module: Option<String>| {
        if let Some(unit) = units.iter_mut().find(|u| u.kind == kind && u.path == path) {
            unit.driver = unit.driver.take().or(driver);
            unit.module = unit.module.take().or(module);
        } else if let Some(name) = file_name(&path) {
            units.push(Unit {
                kind,
                name,
                path,
                driver,
                module,
            });
        }
    };
    // The driver that would take a device, and its kind.
    let wanted = |modalias: &str| -> (Option<Kind>, Option<String>) {
        lookup(modalias)
            .into_iter()
            .find_map(|m| {
                let kind = of_module(m.path.as_deref()?)?;
                Some((Some(kind), Some(m.name)))
            })
            .unwrap_or((None, None))
    };

    // PCI functions.
    for path in entries(&sys.join("bus/pci/devices")) {
        let class = read(&path, "class")
            .and_then(|c| u32::from_str_radix(c.trim_start_matches("0x"), 16).ok());
        let modalias = read(&path, "modalias").unwrap_or_default();
        let (by_module, module) = wanted(&modalias);
        if let Some(kind) = by_module.or(class.and_then(of_pci_class)) {
            add(kind, path.clone(), driver(&path), module);
        }
    }
    // USB devices by their interfaces (`1-14:1.0`): a Bluetooth controller
    // has two, both bound to btusb, and one device.
    for path in entries(&sys.join("bus/usb/devices")) {
        if !file_name(&path).is_some_and(|n| n.contains(':')) {
            continue;
        }
        let Some(device) = path.parent().map(Path::to_path_buf) else {
            continue;
        };
        let code = |attr| read(&path, attr).and_then(|v| u8::from_str_radix(&v, 16).ok());
        let class = match (
            code("bInterfaceClass"),
            code("bInterfaceSubClass"),
            code("bInterfaceProtocol"),
        ) {
            (Some(c), Some(s), Some(p)) => of_usb_interface(c, s, p),
            _ => None,
        };
        let modalias = read(&path, "modalias").unwrap_or_default();
        let (by_module, module) = wanted(&modalias);
        if let Some(kind) = by_module.or(class) {
            add(kind, device, driver(&path), module);
        }
    }

    let mut chain = Vec::new();
    let mut claimed: Vec<(Kind, PathBuf)> = Vec::new();
    for unit in &units {
        let (class, is_device) = class(unit.kind);
        let mut there = entries(&sys.join("class").join(class));
        there.retain(|d| {
            file_name(d).is_some_and(|n| is_device(&n))
                && d.starts_with(&unit.path)
                && (unit.kind != Kind::Display || !firmware_picture(d))
        });
        // How far the module of a GPU without a card is (`/sys/module`).
        let gpus_driver = unit
            .module
            .as_ref()
            .filter(|_| unit.kind == Kind::Display && there.is_empty())
            .and_then(|m| read(&sys.join("module").join(m.replace('-', "_")), "initstate"));
        let up = there
            .into_iter()
            .find(|d| unit.kind != Kind::Display || usable(d));
        let stage = match (&up, &unit.driver, &unit.module) {
            (Some(_), ..) => Stage::Up,
            // A GPU's driver that is loaded has looked at every GPU, and one
            // that loads is looking: known without udev, which may have
            // other devices to work on for seconds.
            _ if gpus_driver.as_deref() == Some("live") => Stage::CannotStart,
            _ if gpus_driver.as_deref() == Some("coming") => Stage::Starting,
            (None, Some(_), _) | (None, None, Some(_)) if busy.is_some() => Stage::Starting,
            (None, Some(_), _) | (None, None, Some(_)) => Stage::CannotStart,
            (None, None, None) => Stage::NoDriver,
        };
        if let Some(d) = up {
            claimed.push((unit.kind, d));
        }
        chain.push(Device {
            kind: unit.kind,
            name: unit.name.clone(),
            driver: unit.driver.clone().or(unit.module.clone()),
            stage,
        });
    }
    // Devices only the kernel makes: their class device is all there is.
    // The firmware's picture is none (see the module's doc).
    for kind in Kind::ALL.into_iter().filter(|k| *k != Kind::Display) {
        let (class, is_device) = class(kind);
        for d in entries(&sys.join("class").join(class)) {
            let Some(name) = file_name(&d).filter(|n| is_device(n)) else {
                continue;
            };
            if units
                .iter()
                .any(|u| u.kind == kind && d.starts_with(&u.path))
                || claimed.iter().any(|(k, c)| *k == kind && *c == d)
            {
                continue;
            }
            chain.push(Device {
                kind,
                name,
                driver: driver(&d.join("device")),
                stage: Stage::Up,
            });
        }
    }
    Chain::new(chain)
}

/// The entries of a directory of links (`/sys/bus/*/devices`,
/// `/sys/class/*`), each where it really lies; none if it is missing.
fn entries(dir: &Path) -> Vec<PathBuf> {
    let Ok(dir) = fs::read_dir(dir) else {
        return Vec::new();
    };
    dir.filter_map(|e| fs::canonicalize(e.ok()?.path()).ok())
        .collect()
}

fn file_name(path: &Path) -> Option<String> {
    Some(path.file_name()?.to_str()?.to_owned())
}

/// An attribute, without its newline.
fn read(device: &Path, attr: &str) -> Option<String> {
    Some(
        fs::read_to_string(device.join(attr))
            .ok()?
            .trim_end()
            .to_owned(),
    )
}

/// The driver bound to a device: the name its `driver` link points to.
fn driver(device: &Path) -> Option<String> {
    file_name(&fs::read_link(device.join("driver")).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A tree like `/sys` with the owner's PC in parts (ADR 0035): its
    /// devices under `devices/`, the bus and class directories linking to
    /// them.
    struct Sys(PathBuf);

    impl Sys {
        fn new(test: &str) -> Sys {
            let root =
                std::env::temp_dir().join(format!("beize-devicesd-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Sys(root)
        }

        /// A device at `devices/<at>` with its attributes, linked from
        /// `bus/<bus>/devices` when on a bus, bound to `driver` if any.
        fn device(
            &self,
            bus: Option<&str>,
            at: &str,
            attrs: &[(&str, &str)],
            driver: Option<&str>,
        ) {
            let dir = self.0.join("devices").join(at);
            fs::create_dir_all(&dir).unwrap();
            for (attr, value) in attrs {
                fs::write(dir.join(attr), format!("{value}\n")).unwrap();
            }
            if let Some(driver) = driver {
                let target = self.0.join("bus/drivers").join(driver);
                fs::create_dir_all(&target).unwrap();
                symlink(&target, dir.join("driver")).unwrap();
            }
            if let Some(bus) = bus {
                let list = self.0.join("bus").join(bus).join("devices");
                fs::create_dir_all(&list).unwrap();
                symlink(&dir, list.join(dir.file_name().unwrap())).unwrap();
            }
        }

        /// A class device `devices/<at>`, linked from `class/<class>`.
        fn class(&self, class: &str, at: &str) {
            let dir = self.0.join("devices").join(at);
            fs::create_dir_all(&dir).unwrap();
            let list = self.0.join("class").join(class);
            fs::create_dir_all(&list).unwrap();
            symlink(&dir, list.join(dir.file_name().unwrap())).unwrap();
        }

        /// Where udev keeps what it knows of the devices it is done with.
        fn udev(&self) -> PathBuf {
            self.0.join("udev-data")
        }

        /// udev is done with the node `dev` of the class device `at`.
        fn udev_done(&self, at: &str, dev: &str) {
            fs::write(self.0.join("devices").join(at).join("dev"), dev).unwrap();
            fs::create_dir_all(self.udev()).unwrap();
            fs::write(self.udev().join(format!("c{dev}")), "").unwrap();
        }
    }

    impl Drop for Sys {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Beize's modules by the aliases of the devices below.
    fn lookup(alias: &str) -> Vec<Module> {
        let module = |name: &str, path: &str| {
            vec![Module {
                name: name.into(),
                path: Some(path.into()),
            }]
        };
        if alias.starts_with("pci:v00008086d00007A70") {
            module(
                "iwlwifi",
                "/usr/lib/modules/7.3/kernel/drivers/net/wireless/intel/iwlwifi/iwlwifi.ko.zst",
            )
        } else if alias.contains("bc04sc03") {
            module(
                "snd_hda_intel",
                "/usr/lib/modules/7.3/kernel/sound/hda/controllers/snd-hda-intel.ko.zst",
            )
        } else if alias.contains("icE0isc01ip01") {
            module(
                "btusb",
                "/usr/lib/modules/7.3/kernel/drivers/bluetooth/btusb.ko.zst",
            )
        } else if alias.contains("ic03isc01") {
            module(
                "usbhid",
                "/usr/lib/modules/7.3/kernel/drivers/hid/usbhid/usbhid.ko.zst",
            )
        } else if alias.starts_with("pci:v000010DEd00002482") {
            module(
                "nouveau",
                "/usr/lib/modules/7.3/kernel/drivers/gpu/drm/nouveau/nouveau.ko.zst",
            )
        } else {
            Vec::new()
        }
    }

    const XHCI: &str = "pci0000:00/0000:00:14.0";
    /// The owner's RTX 3070 Ti behind the CPU's PCIe port.
    const GPU: &str = "pci0000:00/0000:00:01.0/0000:01:00.0";

    /// The firmware's picture: simpledrm's card on its platform device,
    /// which the kernel puts under the GPU's PCI function
    /// (`sysfb_parent_dev`); udev is done with it.
    fn simpledrm(sys: &Sys, gpu: &str) {
        let device = format!("{gpu}/simple-framebuffer.0");
        let card = format!("{device}/drm/card0");
        sys.device(None, &device, &[], Some("simple-framebuffer"));
        sys.class("drm", &card);
        sys.class("drm", &format!("{card}/card0-Unknown-1"));
        symlink(
            sys.0.join("devices").join(&device),
            sys.0.join("devices").join(&card).join("device"),
        )
        .unwrap();
        sys.udev_done(&card, "226:0");
    }

    /// The GPU, with nouveau bound and its card and screen if `up`.
    fn gpu(sys: &Sys, driver: Option<&str>, up: bool) {
        sys.device(
            Some("pci"),
            GPU,
            &[
                ("class", "0x030000"),
                ("boot_vga", "1"),
                (
                    "modalias",
                    "pci:v000010DEd00002482sv00001043sd00008870bc03sc00i00",
                ),
            ],
            driver,
        );
        if up {
            sys.class("drm", &format!("{GPU}/drm/card1"));
            sys.class("drm", &format!("{GPU}/drm/card1/card1-DP-1"));
            sys.class("drm", &format!("{GPU}/drm/renderD128"));
        }
    }

    /// The owner's PC with everything up: HD Audio with its card, the
    /// AX211's Wi-Fi with its PHY, its Bluetooth on USB with two
    /// interfaces and one controller; a keyboard (HID) is none of them;
    /// the GPU with nouveau, after simpledrm handed over (it is gone).
    fn owners_pc(sys: &Sys) {
        gpu(sys, Some("nouveau"), true);
        sys.device(
            Some("pci"),
            "pci0000:00/0000:00:1f.3",
            &[
                ("class", "0x040300"),
                (
                    "modalias",
                    "pci:v00008086d00007A50sv00001043sd000088C8bc04sc03i00",
                ),
            ],
            Some("snd_hda_intel"),
        );
        sys.class("sound", "pci0000:00/0000:00:1f.3/sound/card0");
        sys.class("sound", "pci0000:00/0000:00:1f.3/sound/card0/controlC0");
        sys.device(
            Some("pci"),
            "pci0000:00/0000:00:14.3",
            &[
                ("class", "0x028000"),
                (
                    "modalias",
                    "pci:v00008086d00007A70sv00008086sd00000094bc02sc80i00",
                ),
            ],
            Some("iwlwifi"),
        );
        sys.class("ieee80211", "pci0000:00/0000:00:14.3/ieee80211/phy0");
        sys.device(
            Some("pci"),
            XHCI,
            &[("class", "0x0c0330"), ("modalias", "pci:xhci")],
            Some("xhci_hcd"),
        );
        for i in 0..2 {
            sys.device(
                Some("usb"),
                &format!("{XHCI}/usb1/1-14/1-14:1.{i}"),
                &[
                    ("bInterfaceClass", "e0"),
                    ("bInterfaceSubClass", "01"),
                    ("bInterfaceProtocol", "01"),
                    (
                        "modalias",
                        "usb:v8087p0033d0000dcE0dsc01dp01icE0isc01ip01in00",
                    ),
                ],
                Some("btusb"),
            );
        }
        sys.class(
            "bluetooth",
            &format!("{XHCI}/usb1/1-14/1-14:1.0/bluetooth/hci0"),
        );
        sys.class(
            "bluetooth",
            &format!("{XHCI}/usb1/1-14/1-14:1.0/bluetooth/hci0/hci0:256"),
        );
        sys.device(
            Some("usb"),
            &format!("{XHCI}/usb1/1-3/1-3:1.0"),
            &[
                ("bInterfaceClass", "03"),
                ("bInterfaceSubClass", "01"),
                ("bInterfaceProtocol", "01"),
                (
                    "modalias",
                    "usb:v046Dp0001d0000dc00dsc00dp00ic03isc01ip01in00",
                ),
            ],
            Some("usbhid"),
        );
    }

    #[test]
    fn every_device_up() {
        let sys = Sys::new("up");
        owners_pc(&sys);
        let chain = scan(&sys.0, None, &lookup);
        assert_eq!(
            chain.to_string(),
            "sound 0000:00:1f.3 (snd_hda_intel) up, bluetooth 1-14 (btusb) up, \
             wifi 0000:00:14.3 (iwlwifi) up, display 0000:01:00.0 (nouveau) up"
        );
        for kind in Kind::ALL {
            assert_eq!(chain.stage(kind), Some(Stage::Up));
        }
    }

    /// The start on the owner's PC before nouveau is there (8.73 s): only
    /// the firmware's picture, which is no GPU. While udev works through its
    /// events the GPU starts – the greeter waits; once udev is done a GPU
    /// not up has given up – the greeter takes what there is.
    #[test]
    fn a_gpu_starts_while_udev_works() {
        let sys = Sys::new("gpu-starts");
        simpledrm(&sys, GPU);
        gpu(&sys, None, false);
        let chain = scan(&sys.0, Some(&sys.udev()), &lookup);
        assert_eq!(chain.to_string(), "display 0000:01:00.0 (nouveau) starting");
        assert!(chain.starting(Kind::Display));
        let chain = scan(&sys.0, None, &lookup);
        assert_eq!(
            chain.to_string(),
            "display 0000:01:00.0 (nouveau) cannot start"
        );
        assert!(!chain.starting(Kind::Display));
        // Its card is there, but udev is not done with it: logind would not
        // hand it out yet. Once done, it is up however busy udev is.
        let sys = Sys::new("gpu-up");
        gpu(&sys, Some("nouveau"), true);
        assert!(scan(&sys.0, Some(&sys.udev()), &lookup).starting(Kind::Display));
        sys.udev_done(&format!("{GPU}/drm/card1"), "226:1");
        assert!(!scan(&sys.0, Some(&sys.udev()), &lookup).starting(Kind::Display));
    }

    /// Its module says how far it is: it probes though udev has nothing to
    /// do (loaded in the initrd), or gave up while udev works on others.
    #[test]
    fn a_gpus_module_says_how_far_it_is() {
        let sys = Sys::new("gpu-module");
        gpu(&sys, None, false);
        let module = sys.0.join("module/nouveau");
        fs::create_dir_all(&module).unwrap();
        fs::write(module.join("initstate"), "coming\n").unwrap();
        assert!(scan(&sys.0, None, &lookup).starting(Kind::Display));
        fs::write(module.join("initstate"), "live\n").unwrap();
        assert!(!scan(&sys.0, Some(&sys.udev()), &lookup).starting(Kind::Display));
    }

    /// A GPU no module takes waits for nothing; the firmware's picture
    /// alone is no GPU at all.
    #[test]
    fn the_firmwares_picture_is_no_gpu() {
        let sys = Sys::new("simpledrm");
        simpledrm(&sys, "platform");
        let chain = scan(&sys.0, Some(&sys.udev()), &lookup);
        assert_eq!(chain.to_string(), "none");
        sys.device(
            Some("pci"),
            "pci0000:00/0000:00:02.0",
            &[
                ("class", "0x030000"),
                ("modalias", "pci:v00001234d00001111sv*"),
            ],
            None,
        );
        let chain = scan(&sys.0, Some(&sys.udev()), &lookup);
        assert_eq!(chain.to_string(), "display 0000:00:02.0 no driver");
        assert!(!chain.starting(Kind::Display));
    }

    /// The smoke test's GPU: virtio-gpu behind virtio-pci, which is bound
    /// whether or not virtio_gpu is; its card sits under the virtio device.
    #[test]
    fn virtio_gpu_goes_by_its_class() {
        let sys = Sys::new("virtio");
        let at = "pci0000:00/0000:00:01.0";
        sys.device(
            Some("pci"),
            at,
            &[
                ("class", "0x030000"),
                ("modalias", "pci:v00001AF4d00001050sv*"),
            ],
            Some("virtio-pci"),
        );
        assert_eq!(
            scan(&sys.0, Some(&sys.udev()), &lookup).to_string(),
            "display 0000:00:01.0 (virtio-pci) starting"
        );
        simpledrm(&sys, at);
        assert_eq!(
            scan(&sys.0, Some(&sys.udev()), &lookup).to_string(),
            "display 0000:00:01.0 (virtio-pci) starting"
        );
        sys.class("drm", &format!("{at}/virtio0/drm/card1"));
        sys.udev_done(&format!("{at}/virtio0/drm/card1"), "226:1");
        assert_eq!(
            scan(&sys.0, Some(&sys.udev()), &lookup).to_string(),
            "display 0000:00:01.0 (virtio-pci) up"
        );
    }

    #[test]
    fn nothing_without_hardware() {
        let sys = Sys::new("none");
        sys.device(
            Some("pci"),
            XHCI,
            &[("class", "0x0c0330"), ("modalias", "pci:xhci")],
            Some("xhci_hcd"),
        );
        let chain = scan(&sys.0, None, &lookup);
        assert_eq!(chain.to_string(), "none");
        for kind in Kind::ALL {
            assert_eq!(chain.stage(kind), None);
        }
    }

    /// iwlwifi without its firmware: it released the device, which has no
    /// driver though one exists; no PHY.
    #[test]
    fn released_by_its_driver_cannot_start() {
        let sys = Sys::new("released");
        sys.device(
            Some("pci"),
            "pci0000:00/0000:00:14.3",
            &[
                ("class", "0x028000"),
                (
                    "modalias",
                    "pci:v00008086d00007A70sv00008086sd00000094bc02sc80i00",
                ),
            ],
            None,
        );
        let chain = scan(&sys.0, None, &lookup);
        assert_eq!(
            chain.to_string(),
            "wifi 0000:00:14.3 (iwlwifi) cannot start"
        );
        assert_eq!(chain.stage(Kind::WiFi), Some(Stage::CannotStart));
    }

    /// snd-hda-intel whose probe failed: bound, but no card.
    #[test]
    fn bound_without_its_device_cannot_start() {
        let sys = Sys::new("bound");
        sys.device(
            Some("pci"),
            "pci0000:00/0000:00:1f.3",
            &[
                ("class", "0x040300"),
                (
                    "modalias",
                    "pci:v00008086d00007A50sv00001043sd000088C8bc04sc03i00",
                ),
            ],
            Some("snd_hda_intel"),
        );
        let chain = scan(&sys.0, None, &lookup);
        assert_eq!(
            chain.to_string(),
            "sound 0000:00:1f.3 (snd_hda_intel) cannot start"
        );
    }

    /// A Wi-Fi chip (by its class code) and a USB headset (by its
    /// interface's) for which Beize has no module.
    #[test]
    fn no_module_is_no_driver() {
        let sys = Sys::new("nodriver");
        sys.device(
            Some("pci"),
            "pci0000:00/0000:00:1c.0/0000:03:00.0",
            &[
                ("class", "0x028000"),
                ("modalias", "pci:v000014C3d00007961sv*"),
            ],
            None,
        );
        sys.device(
            Some("usb"),
            &format!("{XHCI}/usb1/1-2/1-2:1.0"),
            &[
                ("bInterfaceClass", "01"),
                ("bInterfaceSubClass", "01"),
                ("bInterfaceProtocol", "20"),
                (
                    "modalias",
                    "usb:v1234p5678d0100dc00dsc00dp00ic01isc01ip20in00",
                ),
            ],
            None,
        );
        let chain = scan(&sys.0, None, &lookup);
        assert_eq!(
            chain.to_string(),
            "sound 1-2 no driver, wifi 0000:03:00.0 no driver"
        );
        assert_eq!(chain.stage(Kind::Sound), Some(Stage::NoDriver));
    }

    /// The kind's best device counts: a card that is up beside an AC'97
    /// chip without a driver.
    #[test]
    fn the_best_device_counts() {
        let sys = Sys::new("best");
        owners_pc(&sys);
        sys.device(
            Some("pci"),
            "pci0000:00/0000:00:05.0",
            &[
                ("class", "0x040100"),
                ("modalias", "pci:v00008086d00002415sv*"),
            ],
            None,
        );
        let chain = scan(&sys.0, None, &lookup);
        assert!(chain.to_string().contains("sound 0000:00:05.0 no driver"));
        assert_eq!(chain.stage(Kind::Sound), Some(Stage::Up));
    }

    /// The smoke test's devices: hci_vhci's controllers and
    /// mac80211_hwsim's radios have no bus.
    #[test]
    fn devices_without_a_bus_are_up() {
        let sys = Sys::new("virtual");
        sys.class("bluetooth", "virtual/bluetooth/hci0");
        sys.class("bluetooth", "virtual/bluetooth/hci1");
        sys.class("ieee80211", "virtual/mac80211_hwsim/hwsim0/ieee80211/phy0");
        let chain = scan(&sys.0, None, &lookup);
        assert_eq!(
            chain.to_string(),
            "bluetooth hci0 up, bluetooth hci1 up, wifi phy0 up"
        );
    }
}

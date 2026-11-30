//! Beize knows what is there (ADR 0035 §6): for sound, Bluetooth and Wi-Fi
//! each device goes through a chain – hardware there, driver bound, device
//! up, service sees it – and the control center shows where it breaks, as
//! Windows' Device Manager shows a device without a driver or one that
//! "cannot start" (Code 28, Code 10). Without the hardware there is no tile.
//!
//! The first three links come from `/sys`, as `lspci -k` reads them: the
//! hardware is a PCI function or a USB device of the kind (by the driver
//! that would take it, else by its class code), its driver the `driver`
//! link, the device up once the driver registered it with its subsystem –
//! a sound card, a Bluetooth controller (`hciN`), a wireless PHY. Whether a
//! driver exists for a device without one, libkmod says (the alias lookup
//! udev loads modules by, which `lspci -k` prints as "Kernel modules"):
//!
//! - no module takes it: **no driver** in Beize;
//! - one does, yet nothing is up: the driver gave up – iwlwifi releases the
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
//! have no bus: their class device is the hardware, and up.
//!
//! The chain is read again whenever udev announces a device of these
//! subsystems (`beize_systemd::device`), never on a timer.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr;

/// The subsystems whose events change the chain: the buses its hardware
/// is on, and the classes its devices register with once up.
pub const SUBSYSTEMS: [&str; 5] = ["pci", "usb", "sound", "bluetooth", "ieee80211"];

/// What kind of device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Sound,
    Bluetooth,
    WiFi,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Sound, Kind::Bluetooth, Kind::WiFi];

    /// The class its devices register with once up, and which of its
    /// entries are devices: a sound card's controls, PCMs and timers sit
    /// beside it, a Bluetooth connection is `hciN:handle`.
    fn class(self) -> (&'static str, fn(&str) -> bool) {
        match self {
            Kind::Sound => ("sound", |name| name.starts_with("card")),
            Kind::Bluetooth => ("bluetooth", |name| !name.contains(':')),
            Kind::WiFi => ("ieee80211", |_| true),
        }
    }

    /// By the module that would take a device: where it lies in the
    /// kernel's tree.
    fn of_module(path: &str) -> Option<Kind> {
        if path.contains("/sound/") {
            Some(Kind::Sound)
        } else if path.contains("/drivers/bluetooth/") {
            Some(Kind::Bluetooth)
        } else if path.contains("/drivers/net/wireless/") {
            Some(Kind::WiFi)
        } else {
            None
        }
    }

    /// By a PCI function's class code (PCI Code and ID Assignment
    /// Specification): multimedia audio, HD Audio; wireless "other" network
    /// controllers, which Wi-Fi chips name; Bluetooth.
    fn of_pci_class(class: u32) -> Option<Kind> {
        match class >> 8 {
            0x0401 | 0x0403 => Some(Kind::Sound),
            0x0280 => Some(Kind::WiFi),
            0x0d11 => Some(Kind::Bluetooth),
            _ => None,
        }
    }

    /// By a USB interface's class, subclass and protocol (usb.org's class
    /// codes): Audio Control; Wireless Controller, RF, Bluetooth. A
    /// vendor-specific Wi-Fi stick has none and goes by its driver.
    fn of_usb_interface(class: u8, subclass: u8, protocol: u8) -> Option<Kind> {
        match (class, subclass, protocol) {
            (0x01, 0x01, _) => Some(Kind::Sound),
            (0xe0, 0x01, 0x01) => Some(Kind::Bluetooth),
            _ => None,
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Kind::Sound => "sound",
            Kind::Bluetooth => "bluetooth",
            Kind::WiFi => "wifi",
        })
    }
}

/// How far a device got, worst first: the better of two devices of a kind
/// is the larger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// No driver in Beize takes it.
    NoDriver,
    /// A driver takes it, but the device is not up: it gave up.
    CannotStart,
    /// The driver registered it.
    Up,
}

impl Stage {
    /// As the control center says it.
    pub fn words(self) -> &'static str {
        match self {
            Stage::NoDriver => "No Driver",
            Stage::CannotStart => "Can't Start",
            Stage::Up => "",
        }
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Stage::NoDriver => "no driver",
            Stage::CannotStart => "cannot start",
            Stage::Up => "up",
        })
    }
}

/// One device of a kind and how far it got.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Device {
    pub kind: Kind,
    /// Its name in `/sys`: a PCI function (`0000:00:14.3`), a USB device
    /// (`1-14`), a device without a bus by its class name (`hci0`).
    pub name: String,
    /// The driver bound, else the module that would take it.
    pub driver: Option<String>,
    pub stage: Stage,
}

/// Every device of the three kinds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chain(Vec<Device>);

impl Chain {
    /// Reads `/sys`, asking libkmod which driver would take a device.
    /// Without libkmod (the journal says why) a device without a driver
    /// counts as having none, and devices go by their class codes alone.
    pub fn now(modules: Option<&Modules>) -> Chain {
        scan(Path::new("/sys"), &|alias| {
            modules.map(|m| m.lookup(alias)).unwrap_or_default()
        })
    }

    /// How far the best device of `kind` got; `None` without one: no tile.
    pub fn stage(&self, kind: Kind) -> Option<Stage> {
        self.0
            .iter()
            .filter(|d| d.kind == kind)
            .map(|d| d.stage)
            .max()
    }
}

impl fmt::Display for Chain {
    /// For the journal and the tests: each device, or "none".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("none");
        }
        for (i, d) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{} {} ", d.kind, d.name)?;
            if let Some(driver) = &d.driver {
                write!(f, "({driver}) ")?;
            }
            write!(f, "{}", d.stage)?;
        }
        Ok(())
    }
}

/// A module libkmod found for an alias: its name and, unless it is built
/// into the kernel, its file.
pub struct Module {
    pub name: String,
    pub path: Option<String>,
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

/// The chain of the devices under `sys` (`/sys`, or a tree like it in the
/// tests), with `lookup` resolving a modalias as libkmod does.
fn scan(sys: &Path, lookup: &dyn Fn(&str) -> Vec<Module>) -> Chain {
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
                let kind = Kind::of_module(m.path.as_deref()?)?;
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
        if let Some(kind) = by_module.or(class.and_then(Kind::of_pci_class)) {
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
            (Some(c), Some(s), Some(p)) => Kind::of_usb_interface(c, s, p),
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
        let (class, is_device) = unit.kind.class();
        let up = entries(&sys.join("class").join(class))
            .into_iter()
            .filter(|d| file_name(d).is_some_and(|n| is_device(&n)))
            .find(|d| d.starts_with(&unit.path));
        let stage = match (&up, &unit.driver, &unit.module) {
            (Some(_), ..) => Stage::Up,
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
    for kind in Kind::ALL {
        let (class, is_device) = kind.class();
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
    chain.sort();
    Chain(chain)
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

#[link(name = "kmod")]
unsafe extern "C" {
    fn kmod_new(dirname: *const c_char, config_paths: *const *const c_char) -> *mut c_void;
    fn kmod_unref(ctx: *mut c_void) -> *mut c_void;
    fn kmod_module_new_from_lookup(
        ctx: *mut c_void,
        alias: *const c_char,
        list: *mut *mut c_void,
    ) -> c_int;
    fn kmod_list_next(list: *const c_void, curr: *const c_void) -> *mut c_void;
    fn kmod_module_get_module(entry: *const c_void) -> *mut c_void;
    fn kmod_module_unref(module: *mut c_void) -> *mut c_void;
    fn kmod_module_unref_list(list: *mut c_void) -> c_int;
    fn kmod_module_get_name(module: *const c_void) -> *const c_char;
    fn kmod_module_get_path(module: *const c_void) -> *const c_char;
}

/// libkmod on the running kernel's modules (`/usr/lib/modules/<release>`,
/// with its built-in ones), as udev and `lspci -k` open it.
pub struct Modules(*mut c_void);

impl Modules {
    pub fn new() -> Result<Modules, String> {
        // SAFETY: null asks for the running kernel's directory and the
        // default configuration; the context this returns is owned here.
        let ctx = unsafe { kmod_new(ptr::null(), ptr::null()) };
        if ctx.is_null() {
            return Err("kmod_new failed".into());
        }
        Ok(Modules(ctx))
    }

    /// The modules that take a device with `alias` (its modalias).
    pub fn lookup(&self, alias: &str) -> Vec<Module> {
        let Ok(alias) = CString::new(alias) else {
            return Vec::new();
        };
        let mut list = ptr::null_mut();
        // SAFETY: the context is alive; `alias` outlives the call; `list`
        // is a valid out-pointer, dropped below.
        let r = unsafe { kmod_module_new_from_lookup(self.0, alias.as_ptr(), &mut list) };
        if r < 0 || list.is_null() {
            return Vec::new();
        }
        let mut found = Vec::new();
        let mut entry = list;
        while !entry.is_null() {
            // SAFETY: `entry` is an entry of `list`, alive until the list
            // is dropped; the module's reference is dropped after use, its
            // strings copied before.
            unsafe {
                let module = kmod_module_get_module(entry);
                if !module.is_null() {
                    let text = |p: *const c_char| {
                        (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
                    };
                    if let Some(name) = text(kmod_module_get_name(module)) {
                        found.push(Module {
                            name,
                            path: text(kmod_module_get_path(module)),
                        });
                    }
                    kmod_module_unref(module);
                }
                entry = kmod_list_next(list, entry);
            }
        }
        // SAFETY: the list `lookup` made, dropped once with its references.
        unsafe { kmod_module_unref_list(list) };
        found
    }
}

impl Drop for Modules {
    fn drop(&mut self) {
        // SAFETY: the context `new` made, dropped once.
        unsafe { kmod_unref(self.0) };
    }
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
            let root = std::env::temp_dir()
                .join(format!("beize-shell-devices-{test}-{}", std::process::id()));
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
        } else {
            Vec::new()
        }
    }

    const XHCI: &str = "pci0000:00/0000:00:14.0";

    /// The owner's PC with everything up: HD Audio with its card, the
    /// AX211's Wi-Fi with its PHY, its Bluetooth on USB with two
    /// interfaces and one controller; a keyboard (HID) is none of them.
    fn owners_pc(sys: &Sys) {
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
        let chain = scan(&sys.0, &lookup);
        assert_eq!(
            chain.to_string(),
            "sound 0000:00:1f.3 (snd_hda_intel) up, bluetooth 1-14 (btusb) up, \
             wifi 0000:00:14.3 (iwlwifi) up"
        );
        for kind in Kind::ALL {
            assert_eq!(chain.stage(kind), Some(Stage::Up));
        }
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
        let chain = scan(&sys.0, &lookup);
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
        let chain = scan(&sys.0, &lookup);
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
        let chain = scan(&sys.0, &lookup);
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
        let chain = scan(&sys.0, &lookup);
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
        let chain = scan(&sys.0, &lookup);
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
        let chain = scan(&sys.0, &lookup);
        assert_eq!(
            chain.to_string(),
            "bluetooth hci0 up, bluetooth hci1 up, wifi phy0 up"
        );
    }
}

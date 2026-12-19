//! What is shown of BlueZ' adapters and devices (`Objects`): the model
//! without the bus, changed field by field by BlueZ' signals, which the
//! settings app will share with the shell (ADR 0035 §5).

use super::{ADAPTER, BATTERY, DEVICE};
use crate::bus::Value;
use crate::follow::Model;

/// An adapter: what is shown of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    pub path: String,
    /// Its number, `hciN`: the default adapter is the lowest.
    pub index: u32,
    pub powered: bool,
    /// rfkill holds it off (`PowerState` "off-blocked").
    pub blocked: bool,
}

/// A device an adapter knows, paired or found by a search: what is shown
/// of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub path: String,
    pub adapter: String,
    /// The name to show: the user's, else the device's own, else its
    /// address (BlueZ' `Alias`).
    pub alias: String,
    /// It said its own name: one that never did is no more than an address
    /// to a person.
    pub named: bool,
    /// What it is, as freedesktop's icon names ("audio-headphones",
    /// "phone"), from its class or appearance.
    pub icon: Option<String>,
    pub paired: bool,
    pub connected: bool,
    /// BlueZ has read its services since it connected.
    pub resolved: bool,
    /// Its battery in %, if it says (headsets through PipeWire, keyboards
    /// and mice over HID).
    pub battery: Option<u8>,
    /// What the user asked BlueZ to do with it, until it ends.
    pub doing: Option<Doing>,
}

/// What the user asked BlueZ to do with a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Pairing,
    Connecting,
    Disconnecting,
}

/// What is shown of BlueZ' adapters and devices, as its signals change it:
/// the model without the bus, which the settings app will share.
#[derive(Default)]
pub(super) struct Objects {
    pub(super) adapters: Vec<Adapter>,
    pub(super) devices: Vec<Device>,
}

/// Followed as `follow` follows a service: what changed is what is shown.
impl Model for Objects {
    fn added(&mut self, path: &str, interfaces: &Value) -> bool {
        Objects::added(self, path, interfaces)
    }

    fn signal(&mut self, member: &str, path: &str, args: &[Value]) -> bool {
        Objects::signal(self, member, path, args)
    }
}

impl Objects {
    pub(super) fn device(&self, path: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.path == path)
    }

    pub(super) fn device_mut(&mut self, path: &str) -> Option<&mut Device> {
        self.devices.iter_mut().find(|d| d.path == path)
    }

    /// A signal of BlueZ' objects; whether something shown changed.
    pub(super) fn signal(&mut self, member: &str, path: &str, args: &[Value]) -> bool {
        match (member, args) {
            ("InterfacesAdded", [path, ifaces]) => self.added(path.as_str().unwrap_or(""), ifaces),
            ("InterfacesRemoved", [path, names]) => {
                self.removed(path.as_str().unwrap_or(""), &names.str_list())
            }
            ("PropertiesChanged", [iface, values, gone]) => {
                self.changed(path, iface.as_str().unwrap_or(""), values, &gone.str_list())
            }
            _ => false,
        }
    }

    /// An object's interfaces, `a{sa{sv}}`, came; whether something shown
    /// changed.
    pub(super) fn added(&mut self, path: &str, ifaces: &Value) -> bool {
        let mut changed = false;
        // The device before its battery, whatever the order said.
        for wanted in [ADAPTER, DEVICE, BATTERY] {
            for (name, props) in ifaces.entries() {
                if name.as_str() == Some(wanted) {
                    changed |= self.changed(path, wanted, props, &[]);
                }
            }
        }
        changed
    }

    /// Interfaces of an object went.
    pub(super) fn removed(&mut self, path: &str, names: &[String]) -> bool {
        let mut changed = false;
        for name in names {
            match name.as_str() {
                ADAPTER => {
                    let before = self.adapters.len() + self.devices.len();
                    self.adapters.retain(|a| a.path != path);
                    self.devices.retain(|d| d.adapter != path);
                    changed |= self.adapters.len() + self.devices.len() != before;
                }
                DEVICE => {
                    let before = self.devices.len();
                    self.devices.retain(|d| d.path != path);
                    changed |= self.devices.len() != before;
                }
                BATTERY => {
                    if let Some(d) = self.devices.iter_mut().find(|d| d.path == path) {
                        changed |= d.battery.take().is_some();
                    }
                }
                _ => {}
            }
        }
        changed
    }

    /// Properties of an object's interface, from its first description or
    /// a change: `values` set, `gone` unset. A new adapter or device is
    /// made from its first; a change to an object not known is BlueZ'
    /// before it was read, and the reply has it. Whether something shown
    /// changed.
    pub(super) fn changed(
        &mut self,
        path: &str,
        iface: &str,
        values: &Value,
        gone: &[String],
    ) -> bool {
        let mut changed = false;
        match iface {
            ADAPTER => {
                let i = match self.adapters.iter().position(|a| a.path == path) {
                    Some(i) => i,
                    None => {
                        let index = path
                            .rsplit_once("hci")
                            .and_then(|(_, n)| n.parse().ok())
                            .unwrap_or(u32::MAX);
                        self.adapters.push(Adapter {
                            path: path.to_owned(),
                            index,
                            powered: false,
                            blocked: false,
                        });
                        changed = true;
                        self.adapters.len() - 1
                    }
                };
                let a = &mut self.adapters[i];
                for (name, value) in values.entries() {
                    changed |= adapter_property(a, name.as_str().unwrap_or(""), Some(value));
                }
                for name in gone {
                    changed |= adapter_property(a, name, None);
                }
            }
            DEVICE => {
                let i = match self.devices.iter().position(|d| d.path == path) {
                    Some(i) => i,
                    None => {
                        self.devices.push(Device {
                            path: path.to_owned(),
                            adapter: String::new(),
                            alias: String::new(),
                            named: false,
                            icon: None,
                            paired: false,
                            connected: false,
                            resolved: false,
                            battery: None,
                            doing: None,
                        });
                        changed = true;
                        self.devices.len() - 1
                    }
                };
                let d = &mut self.devices[i];
                for (name, value) in values.entries() {
                    changed |= device_property(d, name.as_str().unwrap_or(""), Some(value));
                }
                for name in gone {
                    changed |= device_property(d, name, None);
                }
                // Its link is up and its services read: connected. The answer
                // to Connect may wait for a profile much longer.
                if d.doing == Some(Doing::Connecting) && d.connected && d.resolved {
                    d.doing = None;
                    changed = true;
                }
            }
            BATTERY => {
                let percent = values
                    .get("Percentage")
                    .and_then(Value::as_u64)
                    .and_then(|n| u8::try_from(n).ok());
                if let Some(d) = self.devices.iter_mut().find(|d| d.path == path)
                    && percent.is_some()
                    && d.battery != percent
                {
                    d.battery = percent;
                    changed = true;
                }
            }
            _ => {}
        }
        changed
    }
}

/// One of an adapter's properties, set or (None) gone; whether something
/// shown changed. What is not shown is passed over.
fn adapter_property(a: &mut Adapter, name: &str, value: Option<&Value>) -> bool {
    let flag = || value.and_then(Value::as_bool).unwrap_or(false);
    match name {
        "Powered" => replace(&mut a.powered, flag()),
        "PowerState" => replace(
            &mut a.blocked,
            value.and_then(Value::as_str) == Some("off-blocked"),
        ),
        _ => false,
    }
}

/// One of a device's properties, set or (None) gone.
fn device_property(d: &mut Device, name: &str, value: Option<&Value>) -> bool {
    let flag = || value.and_then(Value::as_bool).unwrap_or(false);
    let text = || value.and_then(Value::as_str).map(str::to_owned);
    match name {
        "Adapter" => replace(&mut d.adapter, text().unwrap_or_default()),
        "Alias" => replace(&mut d.alias, text().unwrap_or_default()),
        "Name" => replace(&mut d.named, value.is_some()),
        "Icon" => replace(&mut d.icon, text()),
        "Paired" => replace(&mut d.paired, flag()),
        "Connected" => replace(&mut d.connected, flag()),
        "ServicesResolved" => replace(&mut d.resolved, flag()),
        _ => false,
    }
}

/// Sets `field` to `value`; whether it changed.
fn replace<T: PartialEq>(field: &mut T, value: T) -> bool {
    if *field == value {
        return false;
    }
    *field = value;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const HCI0: &str = "/org/bluez/hci0";
    const PODS: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF";

    fn ifaces(entries: Vec<(&str, Value)>) -> Value {
        Value::Array(
            "{sa{sv}}".into(),
            entries
                .into_iter()
                .map(|(k, v)| Value::Entry(Box::new(Value::str(k)), Box::new(v)))
                .collect(),
        )
    }

    #[test]
    fn reads_only_what_is_shown_and_says_when_it_changed() {
        let mut model = Objects::default();
        let pods = ifaces(vec![(
            DEVICE,
            Value::dict(vec![
                ("Address", Value::str("AA:BB:CC:DD:EE:FF")),
                ("Adapter", Value::path(HCI0)),
                ("Alias", Value::str("AirPods")),
                ("Name", Value::str("AirPods")),
                ("Icon", Value::str("audio-headphones")),
                ("Paired", Value::Bool(true)),
                ("RSSI", Value::I16(-52)),
            ]),
        )]);
        assert!(model.added(PODS, &pods));
        assert_eq!(
            model.devices,
            [Device {
                path: PODS.into(),
                adapter: HCI0.into(),
                alias: "AirPods".into(),
                named: true,
                icon: Some("audio-headphones".into()),
                paired: true,
                connected: false,
                resolved: false,
                battery: None,
                doing: None,
            }]
        );
        // A search's signal strength and advertising data: nothing shown.
        let noise = Value::dict(vec![
            ("RSSI", Value::I16(-40)),
            ("ManufacturerData", Value::dict(vec![])),
        ]);
        assert!(!model.changed(PODS, DEVICE, &noise, &["TxPower".into()]));
        // Connected, then the same again: one change.
        let on = Value::dict(vec![("Connected", Value::Bool(true))]);
        assert!(model.changed(PODS, DEVICE, &on, &[]));
        assert!(!model.changed(PODS, DEVICE, &on, &[]));
        // Its name gone: an address again, to a person.
        assert!(model.changed(PODS, DEVICE, &Value::dict(vec![]), &["Name".into()]));
        assert!(!model.devices[0].named);
    }

    /// A link alone is not yet connected: the device may refuse its key.
    #[test]
    fn connecting_ends_with_the_services_read() {
        let mut model = Objects::default();
        let set = |name, on| Value::dict(vec![(name, Value::Bool(on))]);
        model.changed(PODS, DEVICE, &set("Paired", true), &[]);
        model.devices[0].doing = Some(Doing::Connecting);
        model.changed(PODS, DEVICE, &set("Connected", true), &[]);
        assert_eq!(model.devices[0].doing, Some(Doing::Connecting));
        assert!(model.changed(PODS, DEVICE, &set("ServicesResolved", true), &[]));
        assert_eq!(model.devices[0].doing, None);
    }

    #[test]
    fn an_adapter_blocked_by_rfkill_is_off() {
        let mut a = Adapter {
            path: HCI0.into(),
            index: 0,
            powered: true,
            blocked: false,
        };
        assert!(adapter_property(
            &mut a,
            "Powered",
            Some(&Value::Bool(false))
        ));
        assert!(adapter_property(
            &mut a,
            "PowerState",
            Some(&Value::str("off-blocked"))
        ));
        assert!(!a.powered && a.blocked);
        assert!(!adapter_property(&mut a, "Address", Some(&Value::str("x"))));
    }

    #[test]
    fn a_battery_comes_and_goes_and_an_adapter_takes_its_devices() {
        let mut model = Objects::default();
        let hci0 = ifaces(vec![(
            ADAPTER,
            Value::dict(vec![("Powered", Value::Bool(true))]),
        )]);
        assert!(model.added(HCI0, &hci0));
        assert_eq!(model.adapters[0].index, 0);
        // Device and battery in one description, the battery first.
        let pods = ifaces(vec![
            (BATTERY, Value::dict(vec![("Percentage", Value::Byte(80))])),
            (
                DEVICE,
                Value::dict(vec![
                    ("Adapter", Value::path(HCI0)),
                    ("Alias", Value::str("AirPods")),
                ]),
            ),
        ]);
        assert!(model.added(PODS, &pods));
        assert_eq!(model.devices[0].battery, Some(80));
        assert!(model.signal(
            "InterfacesRemoved",
            "/",
            &[Value::path(PODS), Value::strs(&[BATTERY.into()])]
        ));
        assert_eq!(model.devices[0].battery, None);
        assert!(model.signal(
            "InterfacesRemoved",
            "/",
            &[Value::path(HCI0), Value::strs(&[ADAPTER.into()])]
        ));
        assert!(model.adapters.is_empty() && model.devices.is_empty());
    }
}

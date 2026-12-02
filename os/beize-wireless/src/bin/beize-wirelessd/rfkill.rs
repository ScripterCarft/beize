//! Radios off and on through the kernel's rfkill (ADR 0035 §2, §7), as
//! GNOME's gsd-rfkill switches them: one `RFKILL_OP_CHANGE_ALL` event on
//! `/dev/rfkill` for every radio of a kind. The kernel keeps it as that
//! kind's state, so a radio plugged in later starts as switched
//! (`rfkill_update_global_state`); systemd-rfkill, woken by the change on
//! its socket, saves each radio's state and restores it when the radio
//! appears on the next start (`systemd-rfkill.c`). iwd and BlueZ follow
//! rfkill by themselves: blocked, the radio is off; unblocked, iwd raises
//! its device again and BlueZ powers its adapter (`btd_adapter_restore_powered`).
//!
//! The service may write `/dev/rfkill` through the group `rfkill`
//! (`60-beize-rfkill.rules`, its unit's `SupplementaryGroups=`), as
//! `kvm`'s group gives its device: no capability, nothing else of `/dev`.

use std::fs::OpenOptions;
use std::io::{self, Write};

use beize_wireless::Radio;

const DEVICE: &str = "/dev/rfkill";

/// `enum rfkill_type` (`linux/rfkill.h`).
const TYPE_WLAN: u8 = 1;
const TYPE_BLUETOOTH: u8 = 2;
/// `enum rfkill_operation`: every radio of the event's type.
const OP_CHANGE_ALL: u8 = 3;

/// Switches every radio of `radio` on or off.
pub fn switch(radio: Radio, on: bool) -> io::Result<()> {
    let mut device = OpenOptions::new().write(true).open(DEVICE)?;
    let event = event(radio, on);
    // The kernel acts on the event and says how much of it it read
    // (`rfkill_fop_write`); this version all of it.
    let written = device.write(&event)?;
    if written != event.len() {
        return Err(io::Error::other(format!(
            "{DEVICE} took {written} of {} bytes",
            event.len()
        )));
    }
    Ok(())
}

/// `struct rfkill_event` as its first version (`RFKILL_EVENT_SIZE_V1`,
/// which every kernel takes): index (none: all), type, operation, soft
/// block, hard block (the kernel ignores it here).
fn event(radio: Radio, on: bool) -> [u8; 8] {
    let kind = match radio {
        Radio::Wifi => TYPE_WLAN,
        Radio::Bluetooth => TYPE_BLUETOOTH,
    };
    let [a, b, c, d] = 0u32.to_ne_bytes();
    [a, b, c, d, kind, OP_CHANGE_ALL, u8::from(!on), 0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_the_kernels() {
        assert_eq!(event(Radio::Wifi, false), [0, 0, 0, 0, 1, 3, 1, 0]);
        assert_eq!(event(Radio::Bluetooth, true), [0, 0, 0, 0, 2, 3, 0, 0]);
    }
}

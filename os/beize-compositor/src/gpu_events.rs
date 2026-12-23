//! What udev tells of the GPU: its screens may have changed, or it is gone.
//!
//! Smithay's `UdevBackend` reports every change of the device. logind causes
//! one at each switch of the session (it asks udev to set the access of the
//! seat's devices anew, `logind-seat.c`), so every sign-in asked the screens
//! again, a picture that stood 60 to 110 ms on the owner's PC. The kernel
//! marks those that concern screens, plugs and broken links with `HOTPLUG=1`
//! (`drm_sysfs.c`), which `mutter` and `wlroots` look at too.

use std::ffi::OsStr;

use smithay::reexports::rustix::fs::Dev;
use smithay::reexports::udev::{EventType, MonitorBuilder, MonitorSocket};

/// What an event says of the GPU.
#[derive(Debug, PartialEq, Eq)]
pub enum GpuEvent {
    /// A screen came or went, or a link broke.
    Screens,
    /// The GPU itself went.
    Gone,
}

/// udev's events of all GPUs.
pub fn monitor() -> std::io::Result<MonitorSocket> {
    MonitorBuilder::new()?.match_subsystem("drm")?.listen()
}

/// The events waiting on `monitor` that concern `gpu`.
pub fn waiting(monitor: &MonitorSocket, gpu: Dev) -> Vec<GpuEvent> {
    monitor
        .iter()
        .filter(|event| event.devnum() == Some(gpu))
        .filter_map(|event| said(event.event_type(), event.property_value("HOTPLUG")))
        .collect()
}

fn said(kind: EventType, hotplug: Option<&OsStr>) -> Option<GpuEvent> {
    match kind {
        EventType::Remove => Some(GpuEvent::Gone),
        EventType::Change if hotplug == Some(OsStr::new("1")) => Some(GpuEvent::Screens),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_hotplug_concerns_the_screens() {
        let plugged = Some(OsStr::new("1"));
        assert_eq!(said(EventType::Change, plugged), Some(GpuEvent::Screens));
        // logind's, at each switch of the session.
        assert_eq!(said(EventType::Change, None), None);
        assert_eq!(said(EventType::Remove, None), Some(GpuEvent::Gone));
    }
}

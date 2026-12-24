//! Which screen Beize shows, in which mode and on which CRTC. One rule for
//! the light of the start (`beize-splash`) and the compositor: where both
//! choose the same, the change from one to the other is a new picture and
//! no new mode – the monitor does not go dark in between (ADR 0036 §1.1).
//! And how one leaves its picture to the next (`leave`).

use std::ffi::{c_int, c_ulong};
use std::io;
use std::os::fd::AsRawFd;

use drm::control::{Device, Mode, ModeFlags, ModeTypeFlags, connector, crtc, framebuffer};

struct Candidate {
    size: (u16, u16),
    millihertz: u32,
    preferred: bool,
    interlaced: bool,
}

/// The refresh rate in millihertz, from the mode's timings: `vrefresh` is
/// rounded (143.9 Hz reads 144).
pub fn millihertz(mode: &Mode) -> u32 {
    let (htotal, vtotal) = (u64::from(mode.hsync().2), u64::from(mode.vsync().2));
    let total = htotal * vtotal;
    if total == 0 {
        return mode.vrefresh() * 1000;
    }
    u32::try_from(u64::from(mode.clock()) * 1_000_000 / total).unwrap_or(u32::MAX)
}

/// The screen's mode: the size of the preferred one (the panel's own) at
/// the highest refresh rate it has, as KWin chooses. A monitor's preferred
/// mode is often not its fastest (a 240 Hz panel may prefer 60 Hz, or list
/// 240 Hz only in DisplayID). No interlaced modes; without a preferred
/// mode, the first one's size.
pub fn mode(connector: &connector::Info) -> Option<Mode> {
    let modes = connector.modes();
    let candidates: Vec<Candidate> = modes
        .iter()
        .map(|m| Candidate {
            size: m.size(),
            millihertz: millihertz(m),
            preferred: m.mode_type().contains(ModeTypeFlags::PREFERRED),
            interlaced: m.flags().contains(ModeFlags::INTERLACE),
        })
        .collect();
    modes.get(best(&candidates)).copied()
}

fn best(modes: &[Candidate]) -> usize {
    let size = modes
        .iter()
        .find(|m| m.preferred)
        .or(modes.first())
        .map(|m| m.size);
    modes
        .iter()
        .enumerate()
        .filter(|(_, m)| Some(m.size) == size && !m.interlaced)
        // Equally fast: the preferred, then the first listed.
        .max_by_key(|(i, m)| (m.millihertz, m.preferred, std::cmp::Reverse(*i)))
        .map_or(0, |(i, _)| i)
}

/// A screen is connected there and names its modes.
pub fn connected(connector: &connector::Info) -> bool {
    connector.state() == connector::State::Connected && !connector.modes().is_empty()
}

/// Of the connectors, the screen to show: a laptop's own (eDP) first, else
/// the first one connected.
pub fn to_show(connectors: &[connector::Info]) -> Option<&connector::Info> {
    let shown: Vec<&connector::Info> = connectors.iter().filter(|c| connected(c)).collect();
    shown
        .iter()
        .find(|c| c.interface() == connector::Interface::EmbeddedDisplayPort)
        .or(shown.first())
        .copied()
}

/// The first CRTC that can drive the connector.
pub fn crtc(card: &impl Device, connector: &connector::Info) -> io::Result<Option<crtc::Handle>> {
    let resources = card.resource_handles()?;
    Ok(connector
        .encoders()
        .iter()
        .filter_map(|&e| card.get_encoder(e).ok())
        .flat_map(|e| resources.filter_crtcs(e.possible_crtcs()))
        .next())
}

/// The framebuffer is no longer this program's: it stays for as long as the
/// screen shows it, also when the program is gone. Removed the usual way, or
/// left to the end of the program, it would take the picture with it
/// (`drm_fb_release` turns the CRTC off). Someone has to hold the card open:
/// the last to close it brings the console back.
pub fn leave(card: &impl Device, framebuffer: framebuffer::Handle) -> io::Result<()> {
    /// `struct drm_mode_closefb`.
    #[repr(C)]
    struct CloseFb {
        fb_id: u32,
        pad: u32,
    }
    /// `DRM_IOWR(0xD0, struct drm_mode_closefb)`.
    const DRM_IOCTL_MODE_CLOSEFB: c_ulong = 0xc008_64d0;
    unsafe extern "C" {
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    }
    let mut close = CloseFb {
        fb_id: framebuffer.into(),
        pad: 0,
    };
    let fd = card.as_fd().as_raw_fd();
    // SAFETY: an open card, and the struct this ioctl reads.
    if unsafe { ioctl(fd, DRM_IOCTL_MODE_CLOSEFB, &mut close) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Leaves all that `crtc` shows (`leave`).
pub fn leave_all(card: &impl Device, crtc: crtc::Handle) -> io::Result<()> {
    for plane in card.plane_handles()? {
        let plane = card.get_plane(plane)?;
        if let (Some(on), Some(framebuffer)) = (plane.crtc(), plane.framebuffer())
            && on == crtc
        {
            leave(card, framebuffer)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(size: (u16, u16), hz: u32, preferred: bool, interlaced: bool) -> Candidate {
        Candidate {
            size,
            millihertz: hz * 1000,
            preferred,
            interlaced,
        }
    }

    #[test]
    fn takes_the_preferred_size_at_its_fastest() {
        let qhd = (2560, 1440);
        // The AW2723DF on DisplayPort: 1440p preferred at 60 Hz, 144 and
        // 240 Hz further down, a faster mode only at a lower size.
        let modes = [
            mode(qhd, 60, true, false),
            mode((1920, 1080), 360, false, false),
            mode(qhd, 144, false, false),
            mode(qhd, 240, false, false),
            mode(qhd, 300, false, true),
        ];
        assert_eq!(best(&modes), 3);
        // Equally fast: the preferred one.
        let modes = [mode(qhd, 60, false, false), mode(qhd, 60, true, false)];
        assert_eq!(best(&modes), 1);
        // No preferred mode: the first one's size.
        let modes = [
            mode(qhd, 60, false, false),
            mode((800, 600), 75, false, false),
        ];
        assert_eq!(best(&modes), 0);
    }
}

//! The screen's scale (ADR 0034): how many pixels of the screen a logical
//! point is. Windows, panels, the pointer and every place the compositor
//! keeps are logical; a frame is drawn in pixels, each length turned into
//! pixels where it is drawn, with the factor of the output it lies on
//! (`State::scale`). The tokens (ADR 0033) are logical: on the owner's
//! 27" 1440p the factor is 1 and every pixel stays as it was.
//!
//! Until the settings choose it, `BEIZE_SCALE` in the desktop's
//! environment sets it (`bz debug --scale`); a default from the screen's
//! EDID follows (ADR 0034, step 4). Never below 1 – under a pixel per
//! point everything blurs –, and snapped, as Mutter's
//! `get_closest_scale_factor_for_resolution`, to the nearest factor at
//! which the screen is a whole number of points wide and high: no half
//! points at its edges.

use beize_draw::tokens::Elevation;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale, Size, Transform};
use smithay::wayland::compositor::{SurfaceData, send_surface_state, with_states};
use smithay::wayland::fractional_scale::with_fractional_scale;
use tracing::{info, warn};

use crate::state::State;

impl State {
    /// Tells `surface` the screen's scale (ADR 0034 §5, §6): exact over
    /// wp_fractional_scale_v1, which Beize UI, GTK 4, Qt 6 and Chromium
    /// draw at; rounded up as wl_surface's preferred buffer scale for apps
    /// without it, whose buffers the compositor makes smaller, as Mutter
    /// and KWin do. Each told once per change (Smithay keeps what was said).
    pub fn tell_scale(&self, surface: &WlSurface) {
        let scale = self.scale().x;
        with_states(surface, |states| tell(surface, states, scale));
    }

    /// Tells every surface the screen's scale, after it changed.
    pub fn tell_scales(&self) {
        let scale = self.scale().x;
        self.each_surface(|surface, states| tell(surface, states, scale));
    }
}

fn tell(surface: &WlSurface, states: &SurfaceData, scale: f64) {
    with_fractional_scale(states, |fractional| fractional.set_preferred_scale(scale));
    send_surface_state(surface, states, scale.ceil() as i32, Transform::Normal);
}

/// The factor `BEIZE_SCALE` asks for on a screen of `size` pixels,
/// snapped; 1 without it.
pub fn chosen(size: (i32, i32)) -> f64 {
    let Ok(asked) = std::env::var("BEIZE_SCALE") else {
        return 1.0;
    };
    match asked.trim().parse::<f64>() {
        Ok(factor) if factor.is_finite() && factor > 0.0 => {
            let snapped = snapped(factor, size);
            info!(
                "scale {snapped} on {}x{} (BEIZE_SCALE {factor})",
                size.0, size.1
            );
            snapped
        }
        _ => {
            warn!("BEIZE_SCALE \"{asked}\" is no factor; scale 1");
            1.0
        }
    }
}

/// The factor nearest `factor`, at least 1, at which a screen of `size`
/// pixels is a whole number of points wide and high (`w / factor` and
/// `h / factor` whole); `factor` itself, at least 1, where none lies
/// within a fiftieth of it.
pub fn snapped(factor: f64, (w, h): (i32, i32)) -> f64 {
    let factor = factor.max(1.0);
    if w <= 0 || h <= 0 {
        return factor;
    }
    // Points across: the factor is w / points, whole down too when
    // h * points is a multiple of w. Nearest first, outward.
    let points = (f64::from(w) / factor).round() as i64;
    let (w, h) = (i64::from(w), i64::from(h));
    // Within a fiftieth of the factor lie the points within about a
    // fiftieth of `points` either way.
    for d in 0..=points / 40 + 1 {
        let near: Vec<f64> = [points - d, points + d]
            .into_iter()
            .filter(|&p| p > 0 && p <= w)
            .map(|p| (p, w as f64 / p as f64))
            .filter(|&(_, s)| (s - factor).abs() <= factor / 50.0)
            .filter(|&(p, _)| (h * p) % w == 0)
            .map(|(_, s)| s)
            .collect();
        if let Some(s) = near
            .into_iter()
            .min_by(|a, b| (a - factor).abs().total_cmp(&(b - factor).abs()))
        {
            return s;
        }
    }
    factor
}

/// `rect` in pixels: its corner and size each on whole pixels, as
/// Smithay places a surface (`to_physical_precise_round`).
pub fn rect(rect: Rectangle<i32, Logical>, scale: Scale<f64>) -> Rectangle<i32, Physical> {
    rect.to_physical_precise_round(scale)
}

/// `point` in pixels, on a whole pixel.
pub fn point(point: Point<i32, Logical>, scale: Scale<f64>) -> Point<i32, Physical> {
    point.to_physical_precise_round(scale)
}

/// `size` in pixels, on whole pixels.
pub fn size(size: Size<i32, Logical>, scale: Scale<f64>) -> Size<i32, Physical> {
    size.to_physical_precise_round(scale)
}

/// A length of `points` in pixels.
pub fn length(points: f32, scale: Scale<f64>) -> f32 {
    points * scale.x as f32
}

/// A length of `points` in whole pixels.
pub fn pixels(points: i32, scale: Scale<f64>) -> i32 {
    (f64::from(points) * scale.x).round() as i32
}

/// A shadow's look (ADR 0033 §7) in pixels: its fall, inset and blur
/// grow with the factor, its darkness stays.
pub fn elevation(look: Elevation, scale: Scale<f64>) -> Elevation {
    Elevation {
        offset: pixels(look.offset, scale),
        sigma: length(look.sigma, scale),
        alpha: look.alpha,
        inset: pixels(look.inset, scale),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_to_whole_points() {
        // 4K at 1.5 is 2560 x 1440 points, whole.
        assert_eq!(snapped(1.5, (3840, 2160)), 1.5);
        // 1440p at 1.25: 2048 x 1152.
        assert_eq!(snapped(1.25, (2560, 1440)), 1.25);
        // 4K at 1.7 is not whole (2258.8 points): the nearest that is.
        let s = snapped(1.7, (3840, 2160));
        assert!((s - 1.7).abs() <= 1.7 / 50.0, "{s}");
        assert_eq!((3840.0 / s).fract(), 0.0);
        assert_eq!((2160.0 / s).fract(), 0.0);
    }

    #[test]
    fn never_below_one() {
        assert_eq!(snapped(0.8, (1920, 1080)), 1.0);
        assert_eq!(snapped(1.0, (2560, 1440)), 1.0);
    }

    #[test]
    fn one_changes_nothing() {
        let r = Rectangle::<i32, Logical>::new((13, -7).into(), (301, 29).into());
        let one = Scale::from(1.0);
        assert_eq!(rect(r, one), r.to_physical(1));
        assert_eq!(pixels(17, one), 17);
        assert_eq!(length(15.7, one), 15.7);
    }
}

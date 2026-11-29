//! The screen's scale (ADR 0034): how many pixels of the screen a logical
//! point is. Windows, panels, the pointer and every place the compositor
//! keeps are logical; a frame is drawn in pixels, each length turned into
//! pixels where it is drawn, with the factor of the output it lies on
//! (`State::scale`). The tokens (ADR 0033) are logical: on the owner's
//! 27" 1440p the factor is 1 and every pixel stays as it was.
//!
//! By default the factor follows the screen's size in the EDID, so that
//! Beize looks as big on every screen as on the owner's ([`default`],
//! ADR 0034 §2). Until the settings choose it, `BEIZE_SCALE` in the
//! desktop's environment overrides it (`bz debug --scale`), as Mutter's
//! global scaling factor does its own. Never below 1 – under a pixel per
//! point everything blurs –, and snapped to a factor at which the screen
//! is a whole number of points wide and high: no half points at its
//! edges.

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

/// The factor for a screen of `size` pixels and `mm` millimetres: the
/// one `BEIZE_SCALE` asks for, snapped; without it the [`default`].
pub fn chosen(size: (i32, i32), mm: (i32, i32)) -> f64 {
    if let Ok(asked) = std::env::var("BEIZE_SCALE") {
        match asked.trim().parse::<f64>() {
            Ok(factor) if factor.is_finite() && factor > 0.0 => {
                let snapped = snapped(factor, size);
                info!(
                    "scale {snapped} on {}x{} (BEIZE_SCALE {factor})",
                    size.0, size.1
                );
                return snapped;
            }
            _ => warn!("BEIZE_SCALE \"{asked}\" is no factor; the default"),
        }
    }
    let factor = default(size, mm);
    info!(
        "scale {factor} on {}x{}, {}x{} mm (default)",
        size.0, size.1, mm.0, mm.1
    );
    factor
}

/// Pixels per inch at which Beize is drawn at 1 (ADR 0034 §2): the
/// owner's 27" 1440p, on which the looks were approved. Mutter's
/// counterpart is `UI_SCALE_LARGE_TARGET_DPI`, 110.
const PPI: f64 = 109.0;

/// The same for a screen under [`SMALL_INCHES`], seen from closer (a
/// laptop's): Mutter's ratio of `UI_SCALE_MOBILE_TARGET_DPI` (135) to its
/// large target (110), on Beize's reference – about 134.
const SMALL_PPI: f64 = PPI * 135.0 / 110.0;

/// Mutter's `UI_SCALE_LARGE_MIN_SIZE_INCHES`: "the largest mainstream
/// laptops have screens ~17in, and HiDPI external monitors start at
/// ~23in".
const SMALL_INCHES: f64 = 20.0;

/// The factor at which a screen of `size` pixels and `mm` millimetres
/// shows Beize as big as the owner's does: its pixel density over
/// [`PPI`] (or [`SMALL_PPI`]), the nearest of the [`supported`] factors –
/// Mutter's `calculate_scale`. 1 where the screen says no size or a
/// size that is none: 0 mm (projectors, many VMs) or its aspect ratio
/// in place of the size, as Mutter's `meta_monitor_has_aspect_as_size`;
/// neither Mutter nor KWin guess from the resolution then.
pub fn default((w, h): (i32, i32), (w_mm, h_mm): (i32, i32)) -> f64 {
    let aspect = matches!(
        (w_mm, h_mm),
        (1600, 900) | (1600, 1000) | (160, 90) | (160, 100) | (16, 9) | (16, 10)
    );
    if w <= 0 || h <= 0 || w_mm <= 0 || h_mm <= 0 || aspect {
        return 1.0;
    }
    let inches = f64::from(w_mm).hypot(f64::from(h_mm)) / 25.4;
    let ppi = f64::from(w).hypot(f64::from(h)) / inches;
    let perfect = ppi
        / if inches < SMALL_INCHES {
            SMALL_PPI
        } else {
            PPI
        };
    // Ascending, so an equal distance keeps the smaller, as Mutter.
    supported((w, h))
        .into_iter()
        .min_by(|a, b| (a - perfect).abs().total_cmp(&(b - perfect).abs()))
        .unwrap_or(1.0)
}

/// Mutter's `meta_monitor_calculate_supported_scales`: the factors from 1
/// to 4 in steps of up to quarters (`MAX_DENOMINATOR`) at which a screen
/// of `size` pixels is a whole number of points wide and high and at
/// least 600 x 600 points (`MINIMUM_LOGICAL_AREA`), ascending; 1 where
/// none is. A tiny difference in what the EDID says thus never moves
/// the owner's screen off 1 (1.0127 would be whole too, but no quarter).
fn supported((w, h): (i32, i32)) -> Vec<f64> {
    let (w, h) = (i64::from(w), i64::from(h));
    let mut scales: Vec<f64> = (1..=4_i64)
        .flat_map(|d| (d..=4 * d).map(move |n| (n, d)))
        .filter(|&(n, d)| (w * d) % n == 0 && (h * d) % n == 0)
        .filter(|&(n, d)| gcd(n, d) == 1)
        .filter(|&(n, d)| (w * d / n) * (h * d / n) >= 600 * 600)
        .map(|(n, d)| n as f64 / d as f64)
        .collect();
    scales.sort_by(f64::total_cmp);
    if scales.is_empty() {
        scales.push(1.0);
    }
    scales
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a } else { gcd(b, a % b) }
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

    /// ADR 0034 §2, with the millimetres such screens' EDIDs say.
    #[test]
    fn default_follows_the_screens_size() {
        // 24" HD, 92 ppi: coarser than the owner's, never below 1.
        assert_eq!(default((1920, 1080), (531, 299)), 1.0);
        // The owner's 27" 1440p: 1, also where its EDID rounds otherwise
        // (590 x 330 mm is 110 ppi, 1.0127 would be whole points).
        assert_eq!(default((2560, 1440), (597, 336)), 1.0);
        assert_eq!(default((2560, 1440), (590, 330)), 1.0);
        // 27" 4K, 163 ppi: looks like 1440p.
        assert_eq!(default((3840, 2160), (597, 336)), 1.5);
        // 32" 4K, 138 ppi.
        assert_eq!(default((3840, 2160), (708, 399)), 1.25);
        // 24" 4K, 185 ppi: 1.70, the nearest supported is 5/3.
        assert!((default((3840, 2160), (527, 296)) - 5.0 / 3.0).abs() < 1e-9);
    }

    /// Under 20" the screen is seen from closer (Mutter's mobile target):
    /// at the desktop's 109 ppi these two would be 2 and 1.5.
    #[test]
    fn small_screens_are_seen_from_closer() {
        // 13.3" 2560 x 1600, 227 ppi.
        assert!((default((2560, 1600), (286, 179)) - 5.0 / 3.0).abs() < 1e-9);
        // 14" 1920 x 1200, 161 ppi.
        assert_eq!(default((1920, 1200), (302, 189)), 1.25);
    }

    /// No size, or the aspect ratio in its place: 1, as Mutter.
    #[test]
    fn no_size_is_one() {
        assert_eq!(default((3840, 2160), (0, 0)), 1.0);
        assert_eq!(default((3840, 2160), (597, 0)), 1.0);
        assert_eq!(default((3840, 2160), (160, 90)), 1.0);
        assert_eq!(default((3840, 2160), (16, 10)), 1.0);
    }

    #[test]
    fn supported_are_whole_and_large_enough() {
        // 1440p: 1, 5/4 (2048 x 1152), 4/3 (1920 x 1080), 2, 8/3, 4 ...
        let s = supported((2560, 1440));
        assert_eq!(&s[..3], &[1.0, 1.25, 4.0 / 3.0]);
        for f in &s {
            let (w, h) = (2560.0 / f, 1440.0 / f);
            assert_eq!((w.fract(), h.fract()), (0.0, 0.0), "{f}");
            assert!(w * h >= 600.0 * 600.0, "{f}");
        }
        // 4 would leave 480 x 270 points of 1920 x 1080: too small.
        assert!(!supported((1920, 1080)).contains(&4.0));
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

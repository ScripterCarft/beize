//! Beize's measures for the shell (ADR 0028 §3, §4): the shell draws its
//! menu bar and dock in them, the compositor lays the scrim and glass below
//! them in the same. All in points, as every measure of Beize's: the
//! screen's scale (ADR 0034) makes them pixels when they are drawn.
//!
//! macOS' at scale 1, times `MACOS_TO_BEIZE`. The owner (25.10., on his 27"/1440p
//! after 0.5.104): macOS' menu bar looks larger on a Mac, Beize's must be
//! larger at its 100 % too. Physically macOS' 1× is no larger (109 ppi is
//! Apple's 1× and Beize's screen alike), but a desktop screen is further
//! from the eye than a laptop's; `MACOS_TO_BEIZE` is chosen, not measured, judged on
//! screenshots by the owner. The dock grows with the bar, so both stay in
//! proportion. Title bars do not: they follow their buttons (`titlebar`).

/// Beize's shell against macOS at scale 1: a design choice, not the
/// screen's scale (ADR 0034 §8).
pub const MACOS_TO_BEIZE: f32 = 1.25;

/// A length of macOS at scale 1 in Beize's shell, in whole points.
pub const fn scaled(macos: f32) -> u32 {
    (macos * MACOS_TO_BEIZE + 0.5) as u32
}

/// The menu bar's height: as high as a title bar, more than macOS' 24 at
/// `MACOS_TO_BEIZE` – without a background only the space above its text shows, and
/// that looked tight (the owner, 25.10.).
pub const MENU_BAR: u32 = 32;

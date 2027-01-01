//! Beize's design values (ADR 0033 §9): the grid, the radii, the type, the
//! colours by role, the glass's tint and densities, the heights. No other
//! file names a number for one of these roles; what the building blocks
//! keep are derivations ("a capsule is an element", "text starts at the
//! capsule's edge plus its padding").
//!
//! The contrast test below holds the values to WCAG over the hardest case
//! of each appearance – light glass over black (a terminal behind it), dark
//! glass over white (a light window behind it) –, mixed in linear light as
//! the compositor mixes.

use crate::{Appearance, Color};

/// One appearance's colours by role (ADR 0033 §5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Text and symbols.
    pub ink: Color,
    /// Secondary text, shortcuts, second lines, a field's placeholder: a
    /// colour of its own, not the ink faded – faded ink, mixed in linear
    /// light, keeps too little contrast over the hardest case (the test).
    pub ink_secondary: Color,
    /// Disabled entries; exempt from the contrast test.
    pub ink_disabled: Color,
    /// A neutral tile or button on glass.
    pub fill: Color,
    /// The same, chosen: an open button of the bar, a switch that is off.
    pub fill_chosen: Color,
    /// Choice and the main action; white on it.
    pub accent: Color,
    /// The dot of an app in the dock with a window that waits for the person: lighter
    /// than the accent, which so small is hard to tell from the ink.
    pub waits: Color,
    /// Error text, a destructive action.
    pub danger: Color,
    /// A separator in menus and surfaces.
    pub line: Color,
    /// A text field on glass and its rim (the owner's mock-up, 15.11.; in
    /// the dark as dense as `fill`, which the test asks).
    pub field: Color,
    pub field_rim: Color,
}

/// A window's title bar (ADR 0028 §2); its title and active marks are the
/// palette's ink.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chrome {
    pub bar: Color,
    /// The title and marks of a window that is not active.
    pub ink_inactive: Color,
    /// A button under the pointer, held down.
    pub hover: Color,
    pub pressed: Color,
    /// macOS' circle of a window that is not active, and its rim.
    pub idle: Color,
    pub idle_rim: Color,
}

/// The menu bar without a background lies on the picture, not on glass:
/// its ink follows the background measured behind it (ADR 0028 §3), one set
/// for a light background, one for a dark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub ink: Color,
    /// The pill below an open menu's button, flat, no glass (the owner,
    /// 31.10., on mock-ups: subtle as macOS').
    pub menu_pill: Color,
    /// The control center's button (the owner's on hardware, 31.10.:
    /// lighter than the bar, as Apple's, and opaque enough to show).
    pub control_center_pill: Color,
}

/// Beize glass's tint for one appearance (ADR 0033 §6): one neutral colour
/// over the blurred, saturated backdrop, at one of three densities. The
/// rim along its edge is the same at every density.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    pub color: Color,
    /// Everything that carries text: menus, dialogs, Alt+Tab, the control
    /// center's tiles, the menu bar over a fullscreen window.
    pub dense: f32,
    /// The dock.
    pub medium: f32,
    /// The menu bar with a background.
    pub thin: f32,
    /// The rim's alpha (premultiplied white): a line of light just inside
    /// the edge.
    pub rim: f32,
    /// Black's alpha on the outermost pixel, outside the rim: the hairline
    /// that sets light glass off light ground and dark glass off dark, as
    /// Apple's dock and menus have one.
    pub edge: f32,
}

/// A shadow: how far down, how soft (a Gaussian's sigma), how dark
/// (black's alpha), and how far its caster is narrowed at either side, so
/// none falls beside it (ADR 0033 §7).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Elevation {
    pub offset: i32,
    pub sigma: f32,
    pub alpha: f32,
    pub inset: i32,
}

/// What lies around a group of tiles, blurred (ADR 0033 §6, "Rauch"): in
/// points, `reach` from its edge to where nothing is blurred any more, and
/// the Gaussian's sigma deep between the tiles, half of it at a side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Smoke {
    pub reach: f32,
    pub sigma: f32,
}

const fn rgba(hex: u32, a: u8) -> Color {
    Color {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
        a,
    }
}

/// Every space and size is a multiple of this (§2).
pub const GRID: f32 = 4.0;
/// Large floating surfaces: dialog, Alt+Tab, notifications; a two by two
/// tile (§3).
pub const RADIUS_SURFACE: f32 = 28.0;
/// Windows, menus, capsules and tiles in a surface: the surface's less the
/// space between them.
pub const RADIUS_ELEMENT: f32 = 16.0;
/// A menu row's highlight, a field, thumbnails: the element's less 4.
pub const RADIUS_DETAIL: f32 = 12.0;
/// Between a surface's edge and what lies in it, and between tiles: outer
/// = inner + space.
pub const INSET: f32 = RADIUS_SURFACE - RADIUS_ELEMENT;
/// Buttons are capsules this high (radius = element).
pub const CAPSULE: f32 = 32.0;
/// A capsule's padding: free text starts at `INSET + CAPSULE_PADDING`, in
/// line with a button's label.
pub const CAPSULE_PADDING: f32 = 8.0;
/// The dock as approved on hardware (the owner, 25.10.): from its icons to
/// its rim 17 pt all round, its corners 24 (macOS 27's proportion).
pub const DOCK_INSET: f32 = 17.0;
pub const DOCK_RADIUS: f32 = 24.0;

/// Two sizes, three weights (§4).
pub const TEXT: f32 = 15.0;
pub const TEXT_SMALL: f32 = 13.0;
pub const REGULAR: f32 = 400.0;
pub const MEDIUM: f32 = 500.0;
pub const SEMIBOLD: f32 = 600.0;

pub const LIGHT: Palette = Palette {
    ink: rgba(0x1d1d1d, 255),
    ink_secondary: rgba(0x5e5e5e, 255),
    ink_disabled: rgba(0x1d1d1d, 77),
    fill: rgba(0x000000, 18),
    fill_chosen: rgba(0x000000, 31),
    accent: rgba(0x0064d2, 255),
    waits: rgba(0x0a6cff, 255),
    danger: rgba(0xc4001a, 255),
    line: rgba(0x000000, 20),
    field: rgba(0xffffff, 200),
    field_rim: rgba(0x000000, 30),
};
pub const DARK: Palette = Palette {
    ink: rgba(0xf2f2f2, 255),
    ink_secondary: rgba(0xa3a3a3, 255),
    ink_disabled: rgba(0xf2f2f2, 89),
    fill: rgba(0xffffff, 20),
    fill_chosen: rgba(0xffffff, 41),
    accent: rgba(0x0064d2, 255),
    waits: rgba(0x4a9dff, 255),
    danger: rgba(0xffb3ae, 255),
    line: rgba(0xffffff, 26),
    field: rgba(0xffffff, 20),
    field_rim: rgba(0xffffff, 40),
};

/// The palette of `appearance`.
pub const fn palette(appearance: Appearance) -> Palette {
    match appearance {
        Appearance::Light => LIGHT,
        Appearance::Dark => DARK,
    }
}

/// Who hears the microphone or films, in the menu bar (ADR 0039 §4): macOS'
/// orange and green, darker, for the white symbol on them (4.5 : 1, the test).
pub const HEARS: Color = rgba(0xb84a00, 255);
pub const FILMS: Color = rgba(0x1c7a35, 255);
/// The dot the capsule becomes, macOS' own: nothing stands on it.
pub const HEARS_DOT: Color = rgba(0xff9500, 255);
pub const FILMS_DOT: Color = rgba(0x34c759, 255);

/// White on the accent: 5.6 : 1 (the test).
pub const ON_ACCENT: Color = rgba(0xffffff, 255);
/// The keyboard's focus around a field or a button the keys picked: the
/// accent at 90 %, 2 pt wide, 2 pt off its edge (the owner, on mock-ups,
/// 31.10.).
pub const FOCUS: Color = Color {
    a: 230,
    ..LIGHT.accent
};
/// Behind the marked part of a field's text: the accent, thin enough that
/// the ink reads on it.
pub const SELECTION: Color = Color {
    a: 77,
    ..LIGHT.accent
};
pub const FOCUS_SPACE: f32 = 2.0;
pub const FOCUS_WIDTH: f32 = 2.0;

/// Title bars as approved (25.10.), their ink the palette's.
pub const CHROME_LIGHT: Chrome = Chrome {
    bar: rgba(0xf3f3f3, 255),
    ink_inactive: rgba(0x9a9a9a, 255),
    hover: rgba(0x000000, 0x10),
    pressed: rgba(0x000000, 0x20),
    idle: rgba(0xd6d6d6, 255),
    idle_rim: rgba(0xc4c4c4, 255),
};
pub const CHROME_DARK: Chrome = Chrome {
    bar: rgba(0x2b2b2b, 255),
    ink_inactive: rgba(0x8a8a8a, 255),
    hover: rgba(0xffffff, 0x10),
    pressed: rgba(0xffffff, 0x20),
    idle: rgba(0x4a4a4a, 255),
    idle_rim: rgba(0x404040, 255),
};

/// The title bar of `appearance`.
pub const fn chrome(appearance: Appearance) -> Chrome {
    match appearance {
        Appearance::Light => CHROME_LIGHT,
        Appearance::Dark => CHROME_DARK,
    }
}

/// The menu bar over a light background: black ink, black 10 % below it.
pub const BAR_ON_LIGHT: Bar = Bar {
    ink: rgba(0x1d1d1d, 255),
    menu_pill: rgba(0x000000, 26),
    control_center_pill: rgba(0x000000, 26),
};
/// Over a dark one: white ink, white 12 % below a menu's title, light grey
/// 34 % below the control center's button.
pub const BAR_ON_DARK: Bar = Bar {
    ink: rgba(0xffffff, 255),
    menu_pill: rgba(0xffffff, 31),
    control_center_pill: rgba(0xe1e1e1, 87),
};

/// The menu bar over a background that is light or dark as `appearance`.
pub const fn bar(background: Appearance) -> Bar {
    match background {
        Appearance::Light => BAR_ON_LIGHT,
        Appearance::Dark => BAR_ON_DARK,
    }
}

/// The menu glass the owner loves (#F2F2F2 / #2D2D2D), dense: light 80 %
/// as approved, dark as dense as the test asks.
pub const TINT_LIGHT: Tint = Tint {
    color: rgba(0xf2f2f2, 255),
    dense: 0.80,
    medium: 0.55,
    thin: 0.30,
    rim: 0.30,
    edge: 0.16,
};
pub const TINT_DARK: Tint = Tint {
    color: rgba(0x2d2d2d, 255),
    dense: 0.94,
    medium: 0.70,
    thin: 0.30,
    rim: 0.12,
    edge: 0.30,
};

pub const WINDOW_ACTIVE: Elevation = Elevation {
    offset: 10,
    sigma: 14.0,
    alpha: 0.35,
    inset: 0,
};
pub const WINDOW_INACTIVE: Elevation = Elevation {
    offset: 4,
    sigma: 8.0,
    alpha: 0.20,
    inset: 0,
};
/// What floats above windows and goes when clicked beside: menus, dialogs,
/// Alt+Tab. Apple's menus' (black about 15 % at the edge in the HIG's
/// images, fading over some 8 pt).
pub const FLOATING: Elevation = Elevation {
    offset: 6,
    sigma: 12.0,
    alpha: 0.25,
    inset: 0,
};
/// What rests on the desktop as part of it: the dock, the control center's
/// tiles. Tight and only below it, as macOS 26's dock on a Mac's screen:
/// nothing above its top edge nor beside it (the caster narrowed), some
/// 10 % darker within 2 pt below it over light (the owner, 30.10., on
/// hardware: subtler than Apple's).
pub const RESTING: Elevation = Elevation {
    offset: 3,
    sigma: 1.5,
    alpha: 0.12,
    inset: 2,
};

/// Around the control center's tiles: a window behind them does not show
/// sharp beside them; in macOS 26's press image an edge there looks soft too
/// (by some 6 pt, though that may be the wallpaper's own). Only a hint of a
/// blur, no edge and no corner of it to be seen, and not far (the owner,
/// 26.12.): the group's box as a Gaussian of 45 pt blurs it, 3 pt of blur at a
/// side, gone to the eye some 60 px out. By the distance from the box
/// (27.12.) it was seen as a box with soft sides, "like PowerPoint's effects".
pub const SMOKE: Smoke = Smoke {
    reach: 120.0,
    sigma: 6.0,
};

// The radii follow "outer = inner + space", on the grid; a capsule is an
// element: checked when it builds.
const _: () = {
    assert!(RADIUS_SURFACE > RADIUS_ELEMENT && RADIUS_ELEMENT > RADIUS_DETAIL);
    let on_grid = [
        RADIUS_SURFACE,
        RADIUS_ELEMENT,
        RADIUS_DETAIL,
        INSET,
        RADIUS_ELEMENT - RADIUS_DETAIL,
        DOCK_RADIUS,
    ];
    let mut i = 0;
    while i < on_grid.len() {
        assert!(on_grid[i] % GRID == 0.0, "a radius is off the grid");
        i += 1;
    }
    assert!(CAPSULE == 2.0 * RADIUS_ELEMENT);
};

#[cfg(test)]
mod tests {
    use super::*;

    fn linear(c: u8) -> f64 {
        let c = f64::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    /// A colour in linear light, its alpha over `under` (linear).
    fn over(c: Color, under: [f64; 3]) -> [f64; 3] {
        let a = f64::from(c.a) / 255.0;
        let rgb = [linear(c.r), linear(c.g), linear(c.b)];
        std::array::from_fn(|i| rgb[i] * a + under[i] * (1.0 - a))
    }

    fn luminance(c: [f64; 3]) -> f64 {
        0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
    }

    fn contrast(a: [f64; 3], b: [f64; 3]) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Dense glass over `behind`, as the backdrop's last pass mixes it
    /// (saturation keeps the luminance; grey stays grey).
    fn dense(tint: &Tint, behind: [f64; 3]) -> [f64; 3] {
        let t = Color {
            a: (tint.dense * 255.0).round() as u8,
            ..tint.color
        };
        over(t, behind)
    }

    /// The background's darkest colour in the light, lightest in the dark
    /// (`backdrop.frag`, its points and bands).
    const WALLPAPER_LIGHT: Color = rgba(0x5d8fe6, 255);
    const WALLPAPER_DARK: Color = rgba(0x8a3f95, 255);

    fn check(name: &str, p: &Palette, tint: &Tint, behind: [f64; 3], wallpaper: Color) {
        let glass = dense(tint, behind);
        let fill = over(p.fill, glass);
        let chosen = over(p.fill_chosen, glass);
        let ink = over(p.ink, glass);
        let field = over(p.field, glass);
        let on_wallpaper = dense(tint, over(wallpaper, [0.0; 3]));
        let pairs = [
            ("ink on glass", contrast(ink, glass), 4.5),
            ("ink on a fill", contrast(over(p.ink, fill), fill), 4.5),
            // What is typed. A placeholder in the secondary ink holds
            // only 2 : 1 in the dark's hardest case (STATUS, for the
            // facelift); over a dark window far more.
            ("ink in a field", contrast(over(p.ink, field), field), 4.5),
            // A chosen fill carries controls' labels; WCAG's 3:1 for
            // components in the hardest case, far more in any other.
            (
                "ink on a chosen fill",
                contrast(over(p.ink, chosen), chosen),
                3.0,
            ),
            (
                "secondary ink on glass",
                contrast(over(p.ink_secondary, glass), glass),
                3.0,
            ),
            (
                "secondary ink on glass over the background",
                contrast(over(p.ink_secondary, on_wallpaper), on_wallpaper),
                4.5,
            ),
            (
                "danger on glass",
                contrast(over(p.danger, glass), glass),
                4.5,
            ),
            (
                "white on the accent",
                contrast([1.0; 3], over(p.accent, glass)),
                4.5,
            ),
            (
                "white on who hears",
                contrast([1.0; 3], over(HEARS, glass)),
                4.5,
            ),
            (
                "white on who films",
                contrast([1.0; 3], over(FILMS, glass)),
                4.5,
            ),
        ];
        for (pair, ratio, least) in pairs {
            assert!(
                ratio >= least,
                "{name}: {pair} {ratio:.2} : 1, below {least} : 1"
            );
        }
    }

    #[test]
    fn the_values_hold_their_contrast_over_the_hardest_case() {
        check("light", &LIGHT, &TINT_LIGHT, [0.0; 3], WALLPAPER_LIGHT);
        check("dark", &DARK, &TINT_DARK, [1.0; 3], WALLPAPER_DARK);
    }
}

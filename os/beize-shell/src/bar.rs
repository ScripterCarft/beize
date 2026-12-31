//! The menu bar (ADR 0028 §3): its measures, what lies behind it, and
//! drawing it – Beize's mark, the active app's name and menus, the
//! status and the clock – with where its buttons are.

use super::*;

pub(super) const HEIGHT: u32 = measures::MENU_BAR;
/// Its text (`tokens`; macOS' 13 a little larger, the owner chose between 15
/// and 16.25, macOS' at `MACOS_TO_BEIZE`), its ink and pills on a light background
/// and on a dark one `tokens::bar`. The space at the bar's ends: macOS' 12
/// at `MACOS_TO_BEIZE` was 15, the owner wanted the ends further in (28.10.: 20).
/// The control center's right edge lies on it too, under the clock's.
pub(super) const TEXT_SIZE: f32 = tokens::TEXT;
pub(super) const MARGIN: f32 = 20.0;
/// The bar's symbols: Beize's mark and Phosphor's, as the mock-ups the
/// owner approved (28.10.); the space between the mark and the app's name.
/// The globe larger, its circle about 16 pt (the owner's, 28.10.).
pub(super) const SYMBOL: u32 = 18;
pub(super) const SYMBOL_GAP: f32 = 22.0;
pub(super) const GLOBE: u32 = 20;
/// The dot of a waiting update: its size, and its middle from the mark's edge.
const DOT_RADIUS: f32 = 2.5;
const DOT_BESIDE: f32 = 2.0;
/// The pill below an open menu's button, round at the ends, flat, no
/// glass (its colours `tokens::Bar`); below the control center's button
/// lighter than the bar, as Apple's (its open control-center button: the
/// backdrop about 1.45 times as light, measured). 36 pt wide under the Beize menu (measured in
/// the HIG's menu-bar image); under the control center's the owner's
/// 54 × 28 pt (28.10.; Apple's 46.5 × 24 pt at `MACOS_TO_BEIZE`, 58 × 30, filled
/// the bar). The control center's button is its pill: the clock and the
/// globe keep Apple's space from it, about 6 pt to their ink in Apple's
/// image of it (2 px per pt), at `MACOS_TO_BEIZE`.
pub(super) const PILL_HEIGHT: f32 = 28.0;
pub(super) const MENU_PILL: f32 = 36.0 * measures::MACOS_TO_BEIZE;
pub(super) const CONTROL_CENTER_PILL: f32 = 54.0;
pub(super) const BUTTON_SPACE: f32 = 8.0;
/// The space either side of an app's menu title, which its open pill fills:
/// 21 to 22 pt between titles on a Mac (measured on the owner's image at 2 px
/// per pt, 31.10.), at `MACOS_TO_BEIZE`.
pub(super) const MENU_PADDING: f32 = 13.0;

/// What lies behind the menu bar (ADR 0028 §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BarLook {
    /// No background, as macOS' since 26.
    Transparent,
    /// Base glass, as macOS' with "Show menu bar background".
    Glass,
}

impl BarLook {
    /// Transparent, as macOS starts. Until Beize's settings hold the
    /// choice, `BEIZE_MENU_BAR=glass` in the desktop's environment shows
    /// the background (like `BEIZE_APPEARANCE`).
    pub(super) fn from_environment() -> BarLook {
        match std::env::var("BEIZE_MENU_BAR").as_deref() {
            Ok("glass") => BarLook::Glass,
            _ => BarLook::Transparent,
        }
    }
}

/// The bar's glass (`BarLook::Glass`): all of it, square, without a rim –
/// it runs along the screen's edge –, thin.
pub(super) fn bar_glass((w, h): (u32, u32)) -> Glass {
    let all = Rect {
        x: 0.0,
        y: 0.0,
        w: w as f32,
        h: h as f32,
    };
    Glass::one(all, 0.0, false, Density::Thin)
}

/// What the bar shows.
pub(super) struct BarContent<'a> {
    pub(super) app: Option<&'a str>,
    /// The titles of the menus the active app describes.
    pub(super) menus: &'a [String],
    pub(super) time: Option<String>,
    pub(super) network: network::Status,
    /// Whether an app hears the microphone, and whether one films.
    pub(super) hears: bool,
    /// How much of a capsule it is that says so, 0 to 1.
    pub(super) wide: f32,
    pub(super) films: bool,
    /// Do Not Disturb is on: a moon.
    pub(super) quiet: bool,
    pub(super) open: Option<Open>,
    /// An update waits or failed (ADR 0020): a dot at Beize's mark.
    pub(super) dot: bool,
    /// While the level shows a moment (`hud`): the device's symbol in the
    /// control center's button, and how far it has come in, 0 to 1.
    pub(super) level: Option<(&'a str, f32)>,
}

/// The bar's buttons as drawn: where each lies (its pill), for a press.
#[derive(Default)]
pub(super) struct Buttons {
    pub(super) beize_menu: Option<Rect>,
    pub(super) control_center: Option<Rect>,
    /// The clock, which opens the notifications.
    pub(super) clock: Option<Rect>,
    /// Who hears or films (`in_use`).
    pub(super) in_use: Option<Rect>,
    pub(super) width: f32,
    /// The menus along the bar's left side, in order, and how each opens.
    pub(super) along: Vec<(Open, Rect, Align)>,
}

impl Buttons {
    /// Each button's centre, in whole points.
    pub(super) fn centres(&self) -> [Option<(i32, i32)>; 2] {
        let centre = |r: Option<Rect>| {
            r.map(|r| {
                (
                    (r.x + r.w / 2.0).round() as i32,
                    (r.y + r.h / 2.0).round() as i32,
                )
            })
        };
        [centre(self.beize_menu), centre(self.control_center)]
    }

    /// The menus along the bar's left side, in order.
    pub(super) fn along_bar(&self) -> Vec<(Open, Rect, Align)> {
        self.along.clone()
    }

    /// The button at `(x, y)` on the bar, what its menu opens below and
    /// how it lines up: the Beize menu from its button's left edge, the
    /// control center a gap from the screen's right edge.
    pub(super) fn at(&self, (x, y): (f64, f64)) -> Option<(Open, Rect, Align)> {
        let (x, y) = (x as f32, y as f32);
        let inside = |r: &Rect| x >= r.x && x < r.x + r.w && y >= 0.0 && y < HEIGHT as f32;
        if let Some(found) = self.along.iter().find(|(_, r, _)| inside(r)) {
            return Some(*found);
        }
        if self.control_center.is_some_and(|r| inside(&r)) {
            return Some(self.control_center_opens());
        }
        if let Some(r) = self.in_use.filter(|r| inside(r)) {
            let below = Rect {
                y: 0.0,
                h: HEIGHT as f32,
                ..r
            };
            return Some((Open::InUse, below, Align::Centre));
        }
        if self.clock.is_some_and(|r| inside(&r)) {
            return Some(self.clock_opens());
        }
        None
    }

    /// Where the control center opens: a gap from the screen's right edge.
    pub(super) fn control_center_opens(&self) -> (Open, Rect, Align) {
        self.at_the_right(Open::ControlCenter)
    }

    /// Where the notifications open: in the same place.
    pub(super) fn clock_opens(&self) -> (Open, Rect, Align) {
        self.at_the_right(Open::Notifications)
    }

    fn at_the_right(&self, what: Open) -> (Open, Rect, Align) {
        let right = self.width - MARGIN;
        let anchor = Rect {
            x: right - 1.0,
            y: 0.0,
            w: 1.0,
            h: HEIGHT as f32,
        };
        (what, anchor, Align::Right)
    }
}

/// The bar in `size`, on a `backdrop` light or dark: Beize's mark and the
/// active app's name on the left, the network, the control center and the
/// time on the right, all centred in the height; the rest transparent. And
/// where its buttons lie.
pub(super) fn menu_bar(
    text: &mut Text,
    (w, h): (u32, u32),
    content: &BarContent<'_>,
    backdrop: Appearance,
) -> (Scene, Buttons) {
    let (w, h) = (w as f32, h as f32);
    let mut scene = Scene::new();
    scene.clear(Rect {
        x: 0.0,
        y: 0.0,
        w,
        h,
    });
    let tokens::Bar {
        ink,
        menu_pill,
        control_center_pill: pill_color,
    } = tokens::bar(backdrop);
    let symbol = SYMBOL as f32;
    let symbol_y = ((h - symbol) / 2.0).round();
    // A pill `width` wide centred on a symbol at `x`, for its button.
    let pill = |x: f32, width: f32| Rect {
        x: (x + symbol / 2.0 - width / 2.0).round(),
        y: ((h - PILL_HEIGHT) / 2.0).round(),
        w: width.round(),
        h: PILL_HEIGHT.round(),
    };
    let style = |weight| Style {
        family: Family::Sans,
        size: TEXT_SIZE,
        weight,
        color: ink,
    };
    let centred = |height: f32| ((h - height) / 2.0).round();

    let logo_x = (MARGIN + 4.0).round();
    let beize_button = pill(logo_x, MENU_PILL);
    if content.open == Some(Open::BeizeMenu) {
        scene.rounded(beize_button, beize_button.h / 2.0, menu_pill);
    }
    logo(&mut scene, logo_x, symbol_y, symbol, ink);
    if content.dot {
        // At the mark's upper right, clear of it, in its ink: it is there to
        // be found, not to call (the danger and accent colours would).
        let centre = [logo_x + symbol + DOT_BESIDE, symbol_y + DOT_RADIUS];
        scene.circle(centre, DOT_RADIUS, ink);
    }
    let bar_anchor = |r: Rect| Rect {
        x: r.x,
        y: 0.0,
        w: r.w,
        h,
    };
    let mut along = vec![(Open::BeizeMenu, bar_anchor(beize_button), Align::Left)];
    if let Some(app) = content.app {
        // Bold, as macOS names the active app; then its menus, each its text
        // on a pill wider by `MENU_PADDING` a side.
        let mut x = logo_x + symbol + SYMBOL_GAP;
        let mut item =
            |title: &str, weight: f32, which: Open, text: &mut Text, scene: &mut Scene| {
                let layout = text.layout(title, &style(weight), None);
                let button = Rect {
                    x: (x - MENU_PADDING).round(),
                    y: ((h - PILL_HEIGHT) / 2.0).round(),
                    w: (layout.width() + 2.0 * MENU_PADDING).round(),
                    h: PILL_HEIGHT,
                };
                if content.open == Some(which) {
                    scene.rounded(button, button.h / 2.0, menu_pill);
                }
                scene.text(&layout, x.round(), centred(layout.height()));
                along.push((which, bar_anchor(button), Align::Left));
                x += layout.width() + 2.0 * MENU_PADDING;
            };
        item(app, tokens::SEMIBOLD, Open::AppName, text, &mut scene);
        for (i, title) in content.menus.iter().enumerate() {
            item(title, tokens::MEDIUM, Open::AppMenu(i), text, &mut scene);
        }
        item("Window", tokens::MEDIUM, Open::WindowMenu, text, &mut scene);
    }

    let mut right = w - MARGIN;
    let mut clock = None;
    if let Some(time) = &content.time {
        let layout = text.layout(time, &style(tokens::MEDIUM), None);
        right -= layout.width();
        let button = Rect {
            x: (right - BUTTON_SPACE).round(),
            y: ((h - PILL_HEIGHT) / 2.0).round(),
            w: (layout.width() + 2.0 * BUTTON_SPACE).round(),
            h: PILL_HEIGHT,
        };
        if content.open == Some(Open::Notifications) {
            scene.rounded(button, button.h / 2.0, pill_color);
        }
        clock = Some(button);
        scene.text(&layout, right.round(), centred(layout.height()));
        right -= BUTTON_SPACE;
    }
    let cc_button = Rect {
        x: (right - CONTROL_CENTER_PILL).round(),
        y: ((h - PILL_HEIGHT) / 2.0).round(),
        w: CONTROL_CENTER_PILL,
        h: PILL_HEIGHT,
    };
    // While the level shows a moment, the button is lit and holds the
    // device's symbol, where the display comes from (macOS 26 lights its
    // sound item): the two symbols cross-fade, one always there.
    let (device, came) = content
        .level
        .map_or(("", 0.0), |(s, t)| (s, t.clamp(0.0, 1.0)));
    if content.open == Some(Open::ControlCenter) {
        scene.rounded(cc_button, cc_button.h / 2.0, pill_color);
    } else if came > 0.0 {
        let faded = Color {
            a: (f32::from(pill_color.a) * came).round() as u8,
            ..pill_color
        };
        scene.rounded(cc_button, cc_button.h / 2.0, faded);
    }
    let cc_x = (cc_button.x + (cc_button.w - symbol) / 2.0).round();
    let with = |a: f32| Color {
        a: (f32::from(ink.a) * a).round() as u8,
        ..ink
    };
    if came < 1.0 {
        scene.symbol("toggle-left-fill", cc_x, symbol_y, SYMBOL, with(1.0 - came));
    }
    if came > 0.0 {
        scene.symbol(device, cc_x, symbol_y, SYMBOL, with(came));
    }
    let globe = GLOBE as f32;
    let network_x = (cc_button.x - BUTTON_SPACE - globe).round();
    let network_symbol = if content.network.connected {
        "globe-simple"
    } else {
        "globe-simple-x"
    };
    scene.symbol(
        network_symbol,
        network_x,
        ((h - globe) / 2.0).round(),
        GLOBE,
        ink,
    );
    let mut left = network_x;
    if content.quiet {
        left = (left - 2.0 * BUTTON_SPACE - symbol).round();
        scene.symbol("moon-fill", left, symbol_y, SYMBOL, ink);
    }
    let in_use = (content.hears || content.films).then(|| {
        let width = in_use_size(content.hears, content.films).0 as f32;
        let at = Rect {
            x: (left - 2.0 * BUTTON_SPACE - width).round(),
            y: ((h - IN_USE_HEIGHT) / 2.0).round(),
            w: width,
            h: IN_USE_HEIGHT,
        };
        in_use(
            &mut scene,
            at,
            content.hears,
            content.films,
            content.wide,
            false,
        );
        at
    });
    let buttons = Buttons {
        beize_menu: Some(beize_button),
        control_center: Some(cc_button),
        clock,
        in_use,
        width: w,
        along,
    };
    (scene, buttons)
}

/// The capsule that says that an app hears or films: a symbol for each, on
/// the camera's green as soon as one films, as macOS. In colour, unlike all else
/// in the bar: it is there to be seen. After a moment it is a dot (`InUse::wide`).
pub(super) const IN_USE_HEIGHT: f32 = 24.0;
const IN_USE_SYMBOL: u32 = 16;
const IN_USE_SIDE: f32 = 9.0;
const IN_USE_BETWEEN: f32 = 6.0;
const IN_USE_DOT: f32 = 8.0;

pub(super) fn in_use_size(hears: bool, films: bool) -> (u32, u32) {
    let symbol = IN_USE_SYMBOL as f32;
    let more = if hears && films {
        symbol + IN_USE_BETWEEN
    } else {
        0.0
    };
    (
        (2.0 * IN_USE_SIDE + symbol + more) as u32,
        IN_USE_HEIGHT as u32,
    )
}

/// In the middle of `place`, which is as large as the capsule, or in its upper right
/// `corner`; `wide` is 1 for the capsule, 0 for the dot it becomes.
pub(super) fn in_use(
    scene: &mut Scene,
    place: Rect,
    hears: bool,
    films: bool,
    wide: f32,
    corner: bool,
) {
    let between = |dot: f32, capsule: f32| dot + (capsule - dot) * wide;
    let (w, h) = (between(IN_USE_DOT, place.w), between(IN_USE_DOT, place.h));
    let (right, below) = (place.w - w, place.h - h);
    let (x, y) = if corner {
        // Its edge is within, too.
        (right - (1.0 - wide), 1.0 - wide)
    } else {
        (right / 2.0, below / 2.0)
    };
    let around = |edge: f32| Rect {
        x: place.x + x - edge,
        y: place.y + y - edge,
        w: w + 2.0 * edge,
        h: h + 2.0 * edge,
    };
    let (capsule, dot) = if films {
        (tokens::FILMS, tokens::FILMS_DOT)
    } else {
        (tokens::HEARS, tokens::HEARS_DOT)
    };
    if wide < 1.0 {
        scene.rounded(
            around(1.0),
            h / 2.0 + 1.0,
            faded(tokens::DOT_EDGE, 1.0 - wide),
        );
    }
    scene.rounded(around(0.0), h / 2.0, dot);
    scene.rounded(around(0.0), h / 2.0, faded(capsule, wide));
    // Gone before the capsule is too small for them.
    let shows = (2.0 * wide - 1.0).max(0.0);
    let symbol = IN_USE_SYMBOL as f32;
    let (mut x, y) = (place.x + IN_USE_SIDE, place.y + (place.h - symbol) / 2.0);
    for (name, shown) in [("video-camera-fill", films), ("microphone-fill", hears)] {
        if shown && shows > 0.0 {
            scene.symbol(name, x, y, IN_USE_SYMBOL, faded(tokens::ON_ACCENT, shows));
            x += symbol + IN_USE_BETWEEN;
        }
    }
}

fn faded(color: Color, shows: f32) -> Color {
    Color {
        a: (f32::from(color.a) * shows).round() as u8,
        ..color
    }
}

/// Beize's mark (the owner, 28.10.: two bars with round ends, slanting up,
/// one above the other like a B) in a square of `size` at `(x, y)`: two
/// strokes with round caps, sharp at any size. Drawn on a 16-unit grid.
pub(super) fn logo(scene: &mut Scene, x: f32, y: f32, size: f32, color: Color) {
    let k = size / 16.0;
    let at = |u: f32, v: f32| [x + u * k, y + v * k];
    let width = 3.8 * k;
    scene.stroke(at(4.0, 6.6), at(11.0, 3.8), width, Cap::Round, color);
    scene.stroke(at(4.0, 12.4), at(12.6, 9.0), width, Cap::Round, color);
}

//! How the greeter looks (the owner, 20.12.: direction A, the clock and the
//! date white in both appearances): the bar's symbols at the top right, the
//! date and a large time below, the account at the bottom, its password
//! field once it is wanted, and the power button in the corner. Text that
//! lies on the background is white, over the shade the compositor lays on
//! it there (its `backdrop`); what can be used lies on Beize glass (ADR 0033 §6).

use beize_ui::card::{self, Icon};
use beize_ui::field::Field;
use beize_ui::{
    Appearance, Color, Density, Family, Glass, GlassShape, Rect, Scene, Shadow, Style, Text, tokens,
};

use crate::accounts::Account;
use crate::time;

const INK: Color = Color::rgb(0xffffff);
/// The time's size, a share of the screen's height, on the grid: 168 at
/// 1440, 124 at 1080 – macOS' share was too large on the owner's 27-inch
/// screen (hardware test 21.12.); the date's from it; where the date begins.
const CLOCK: f32 = 0.116;
const DATE: f32 = 0.184;
const DATE_SMALLEST: f32 = 20.0;
const TIME_TOP: f32 = 0.092;
/// Large figures stand closer than text's.
const CLOCK_SPACING: f32 = -0.045;
const DATE_SPACING: f32 = -0.01;
/// The line the bar's symbols are centred in, as high as the desktop's, and
/// how far in they lie.
const BAR: f32 = 32.0;
const EDGE: f32 = 20.0;
const SYMBOL: u32 = 20;
const SYMBOLS_APART: f32 = 22.0;
const LABEL_APART: f32 = 8.0;
/// The field, its lower edge above the screen's, and its width as it comes.
const FIELD: (f32, f32) = (240.0, 36.0);
const FIELD_BOTTOM: f32 = 100.0;
const FIELD_NARROW: f32 = 0.86;
const FIELD_INSET: f32 = 16.0;
/// The line why it did not work, its top above the screen's lower edge.
const NOTE_TOP: f32 = 88.0;
const NOTE_WIDTH: f32 = 360.0;
/// The cards of what came, below the time: at most so many of them whole, and
/// clear of the account. From one to the next, by which the wheel scrolls.
const CAME_GAP: f32 = 24.0;
const CAME: usize = 4;
const CAME_HIGH: f32 = 2.0 * card::PADDING + card::ICON as f32;
pub const CAME_PITCH: f32 = CAME_HIGH + card::GAP;
/// Those that wait below: how many are seen, how far each shows and how much
/// narrower it is, as a stack in the desktop's list.
const PEEKS: usize = 2;
const PEEK: f32 = 7.0;
const NARROWER: f32 = 12.0;
/// Scrolled this far above the first's place, one is gone.
const CAME_FADE: f32 = 36.0;
/// The offer of the recovery key below it, clear of a note of two lines.
const FORGOTTEN_TOP: f32 = 44.0;
const FORGOTTEN_WIDTH: f32 = 480.0;
const FORGOTTEN: &str = "Forgot your password? Press Tab to use your recovery key.";
/// The accounts' discs: the chosen one's, the others', between them.
const ACCOUNT: f32 = 80.0;
const OTHER_ACCOUNT: f32 = 56.0;
const ACCOUNTS_APART: f32 = 40.0;
const OTHER_OPACITY: f32 = 0.8;
const GAP: f32 = 12.0;
/// The initial's size in its disc.
const INITIAL: f32 = 0.425;
/// A line of text's height.
const LINE: f32 = 20.0;
const POWER: f32 = 40.0;
/// The dots while PAM decides (`Field::content`).
const WAITING: u8 = 0x60;
/// The sign that it goes on: dots on a circle, its middle this far from the
/// field's end, or left of the Caps Lock symbol.
const BUSY_DOTS: u32 = 8;
const BUSY_RADIUS: f32 = 6.0;
const BUSY_DOT: f32 = 1.25;
const BUSY_INSET: f32 = 20.0;
const BUSY_BY_CAPS: f32 = 42.0;
/// A wrong password: red over the field's glass, at most this much.
const WRONG: Color = Color::rgb(0xd42030);
const WRONG_SHOWS: f32 = 0.45;
/// An app that sent notifications while it is locked, and how many: what they
/// say shows only unlocked, as with macOS' previews off.
pub struct Came {
    pub name: String,
    pub icon: Icon,
    pub many: usize,
}

/// What there is to show.
pub struct Shown<'a> {
    pub accounts: &'a [Account],
    pub chosen: usize,
    pub field: &'a Field,
    /// How far the field is there, 0 to 1; before, a line says how it comes.
    pub open: f32,
    /// How red the field is, 0 to 1, and how far it swings aside.
    pub wrong: f32,
    pub aside: f32,
    pub note: Option<&'a str>,
    pub noted: f32,
    /// The recovery key is offered.
    pub forgotten: bool,
    pub waiting: bool,
    /// How much of the sign that it goes on shows, and how far it has turned.
    pub busy: Option<(f32, f32)>,
    /// Locked: from which apps something came (ADR 0040).
    pub came: &'a [Came],
    /// How far their list is scrolled.
    pub came_scrolled: f32,
    pub caps_lock: bool,
    pub keyboard: &'a str,
    pub online: bool,
    /// The power button: at the greeter, and locked (asking first there).
    pub power: bool,
    pub power_open: bool,
    pub appearance: Appearance,
}

/// The power button on a screen of `(w, h)`.
pub fn power((w, h): (f32, f32)) -> Rect {
    Rect {
        x: w - EDGE - POWER,
        y: h - EDGE - POWER,
        w: POWER,
        h: POWER,
    }
}

/// The line that offers the recovery key: a click there takes it.
pub fn forgotten((w, h): (f32, f32)) -> Rect {
    Rect {
        x: (w - FORGOTTEN_WIDTH) / 2.0,
        y: h - FORGOTTEN_TOP - GAP / 2.0,
        w: FORGOTTEN_WIDTH,
        h: LINE + GAP,
    }
}

/// The disc of account `i` of `n`.
pub fn account((w, h): (f32, f32), i: usize, n: usize, chosen: usize) -> Rect {
    let size = |j: usize| if j == chosen { ACCOUNT } else { OTHER_ACCOUNT };
    let wide = ACCOUNT + (n.max(1) - 1) as f32 * (OTHER_ACCOUNT + ACCOUNTS_APART);
    let before: f32 = (0..i).map(|j| size(j) + ACCOUNTS_APART).sum();
    let middle = name_top(h) - GAP - ACCOUNT / 2.0;
    Rect {
        x: ((w - wide) / 2.0 + before).round(),
        y: (middle - size(i) / 2.0).round(),
        w: size(i),
        h: size(i),
    }
}

fn field_top(h: f32) -> f32 {
    h - FIELD_BOTTOM - FIELD.1
}

fn name_top(h: f32) -> f32 {
    field_top(h) - GAP - LINE
}

fn style(size: f32, weight: f32, color: Color) -> Style {
    Style {
        family: Family::Sans,
        size,
        weight,
        color,
    }
}

/// On the grid (ADR 0033 §2).
fn on_grid(size: f32) -> f32 {
    (size / tokens::GRID).round() * tokens::GRID
}

/// The screen, and the glass below it.
pub fn draw(text: &mut Text, (w, h): (f32, f32), shown: &Shown<'_>) -> (Scene, Glass) {
    let mut scene = Scene::new();
    // All transparent: the background shows.
    scene.clear(Rect {
        x: 0.0,
        y: 0.0,
        w,
        h,
    });
    clock(&mut scene, text, (w, h));
    bar(&mut scene, text, w, shown);
    let mut glass = Glass {
        shapes: Vec::new(),
        density: Density::Dense,
        shadow: Shadow::Resting,
        smoke: None,
    };
    let palette = tokens::palette(shown.appearance);
    let n = shown.accounts.len();
    came(&mut scene, &mut glass, text, (w, h), shown);
    // Whole points: a glyph's picture is kept per quarter of one.
    let aside = shown.aside.round();
    for (i, person) in shown.accounts.iter().enumerate() {
        let mut disc = account((w, h), i, n, shown.chosen);
        disc.x += aside;
        let opacity = if i == shown.chosen {
            1.0
        } else {
            OTHER_OPACITY
        };
        glass.shapes.push(GlassShape {
            opacity,
            ..GlassShape::new(disc, disc.w / 2.0, true)
        });
        // Its initial, until accounts have pictures (ADR 0036, step 4).
        let from = scene.len();
        let initial: String = person.shown.chars().take(1).collect();
        let size = (disc.w * INITIAL).round();
        let look = style(size, tokens::SEMIBOLD, palette.ink);
        let layout = text.layout(&initial.to_uppercase(), &look, None);
        scene.text(
            &layout,
            (disc.x + (disc.w - layout.width()) / 2.0).round(),
            (disc.y + (disc.h - layout.height()) / 2.0).round(),
        );
        scene.fade_since(from, opacity);
    }
    let middle = (w / 2.0 + aside, w);
    if let Some(chosen) = shown.accounts.get(shown.chosen) {
        let look = style(tokens::TEXT, tokens::SEMIBOLD, INK);
        line(&mut scene, text, &chosen.shown, &look, middle, name_top(h));
    }
    if shown.open < 1.0 {
        let from = scene.len();
        let hint = if n > 1 {
            "Use ← → to choose an account"
        } else {
            "Click or start typing"
        };
        let look = style(tokens::TEXT_SMALL, tokens::MEDIUM, INK);
        let y = field_top(h) + (FIELD.1 - LINE) / 2.0;
        line(&mut scene, text, hint, &look, middle, y);
        scene.fade_since(from, 1.0 - shown.open);
    }
    if let Some(note) = shown.note {
        let from = scene.len();
        let look = style(tokens::TEXT, tokens::MEDIUM, INK);
        let within = (middle.0, NOTE_WIDTH);
        line(&mut scene, text, note, &look, within, h - NOTE_TOP);
        scene.fade_since(from, shown.noted);
    }
    if shown.forgotten {
        let look = style(tokens::TEXT_SMALL, tokens::MEDIUM, INK);
        let within = (w / 2.0, FORGOTTEN_WIDTH);
        line(
            &mut scene,
            text,
            FORGOTTEN,
            &look,
            within,
            h - FORGOTTEN_TOP,
        );
    }
    if shown.open > 0.0 {
        let wide = FIELD.0 * (FIELD_NARROW + (1.0 - FIELD_NARROW) * shown.open);
        let rect = Rect {
            x: (w - wide) / 2.0 + aside,
            y: field_top(h),
            w: wide,
            h: FIELD.1,
        };
        glass.shapes.push(GlassShape {
            opacity: shown.open,
            ..GlassShape::new(rect, rect.h / 2.0, true)
        });
        let from = scene.len();
        if shown.wrong > 0.0 {
            let red = Color {
                a: (255.0 * WRONG_SHOWS * shown.wrong).round() as u8,
                ..WRONG
            };
            scene.rounded(rect, rect.h / 2.0, red);
        }
        shown.field.content(
            &mut scene,
            text,
            rect,
            FIELD_INSET,
            shown.appearance,
            Some(palette.ink),
            shown.caps_lock,
            shown.waiting.then_some(WAITING),
        );
        if let Some((there, turned)) = shown.busy {
            let inset = if shown.caps_lock {
                BUSY_BY_CAPS
            } else {
                BUSY_INSET
            };
            let middle = (rect.x + rect.w - inset, rect.y + rect.h / 2.0);
            busy(&mut scene, middle, there, turned, palette.ink);
        }
        scene.fade_since(from, shown.open);
    }
    if shown.power {
        let button = power((w, h));
        glass
            .shapes
            .push(GlassShape::new(button, button.w / 2.0, true));
        if shown.power_open {
            scene.rounded(button, button.w / 2.0, palette.fill_chosen);
        }
        let inset = (POWER - SYMBOL as f32) / 2.0;
        scene.symbol(
            "power",
            button.x + inset,
            button.y + inset,
            SYMBOL,
            palette.ink,
        );
    }
    (scene, glass)
}

/// Where the cards of what came begin on a screen of `(w, h)` with `n`
/// accounts, and how many lie there whole, the stack below them clear of the
/// account.
fn came_room((w, h): (f32, f32), n: usize) -> (f32, usize) {
    let top = clock_ends(h) + CAME_GAP;
    let bottom = account((w, h), 0, n, 0).y - CAME_GAP;
    let room = bottom - top - PEEKS as f32 * PEEK + card::GAP;
    (top, ((room / CAME_PITCH).max(0.0) as usize).min(CAME))
}

/// How far `came` cards scroll, on a screen of `size` with `n` accounts.
pub fn came_scrolls(size: (f32, f32), n: usize, came: usize) -> f32 {
    match came_room(size, n).1 {
        0 => 0.0,
        whole => came.saturating_sub(whole) as f32 * CAME_PITCH,
    }
}

/// Where the `i`th card lies of those that begin at `top`, `whole` of them in
/// full, `scrolled` so far: its upper edge, how much narrower it is at each
/// side, and how much of it shows. The next ones wait below the last whole
/// one, each a little of it seen, and come out from under it (macOS, iOS);
/// above, they fade before the clock.
fn lies(i: usize, top: f32, whole: usize, scrolled: f32) -> (f32, f32, f32) {
    let y = top + i as f32 * CAME_PITCH - scrolled;
    let last = top + (whole - 1) as f32 * CAME_PITCH;
    let deep = ((y - last) / CAME_PITCH).max(0.0);
    if deep > 0.0 {
        let peeks = deep.min(PEEKS as f32 + 1.0);
        let shows = (PEEKS as f32 + 1.0 - deep).clamp(0.0, 1.0);
        return (last + peeks * PEEK, peeks * NARROWER, shows);
    }
    (y, 0.0, (1.0 - (top - y) / CAME_FADE).clamp(0.0, 1.0))
}

/// What came while it is locked, a card for each app, centred below the time.
fn came(
    scene: &mut Scene,
    glass: &mut Glass,
    text: &mut Text,
    (w, h): (f32, f32),
    shown: &Shown<'_>,
) {
    let all = shown.came.len();
    let (top, whole) = came_room((w, h), shown.accounts.len());
    if all == 0 {
        return;
    }
    if whole == 0 {
        let look = style(tokens::TEXT, tokens::MEDIUM, INK);
        let many = shown.came.iter().map(|c| c.many).sum();
        line(scene, text, &notifications(many), &look, (w / 2.0, w), top);
        return;
    }
    let palette = tokens::palette(shown.appearance);
    let left = ((w - card::WIDTH) / 2.0).round();
    // Those below first: each lies under the one before it.
    for (i, one) in shown.came.iter().enumerate().rev() {
        let (y, narrower, shows) = lies(i, top, whole, shown.came_scrolled);
        if shows <= 0.0 {
            continue;
        }
        let rect = Rect {
            x: left + narrower,
            y: y.round(),
            w: card::WIDTH - 2.0 * narrower,
            h: CAME_HIGH,
        };
        glass.shapes.push(GlassShape {
            opacity: shows,
            ..GlassShape::new(rect, tokens::RADIUS_SURFACE, true)
        });
        let start = scene.len();
        let (x, y) = (rect.x + card::PADDING, rect.y + card::PADDING);
        one.icon.draw(scene, x.round(), y);
        let to = (x + card::ICON as f32 + card::ICON_GAP).round();
        let look = style(tokens::TEXT, tokens::SEMIBOLD, palette.ink);
        let wide = rect.x + rect.w - card::PADDING_RIGHT - to;
        let name = beize_ui::menu::fitted(text, &one.name, &look, wide);
        let name = text.layout(&name, &look, None);
        let look = style(tokens::TEXT, tokens::REGULAR, palette.ink);
        let what = text.layout(&notifications(one.many), &look, None);
        let high = name.height() + card::LINE_GAP + what.height();
        let first = rect.y + ((CAME_HIGH - high) / 2.0).round();
        scene.text(&name, to, first);
        scene.text(&what, to, (first + name.height() + card::LINE_GAP).round());
        // What the card before it covers.
        if i > 0 {
            let (above, ..) = lies(i - 1, top, whole, shown.came_scrolled);
            let covered = above.round() + CAME_HIGH;
            if covered > rect.y {
                let seen = Rect {
                    y: covered,
                    h: (rect.y + rect.h - covered).max(0.0),
                    ..rect
                };
                scene.cut_since(start, seen);
            }
        }
        if shows < 1.0 {
            scene.fade_since(start, shows);
        }
    }
}

/// "Notification", or how many.
fn notifications(many: usize) -> String {
    match many {
        1 => "Notification".to_owned(),
        many => format!("{many} Notifications"),
    }
}

/// The dots that turn about the point `(x, y)`.
fn busy(scene: &mut Scene, (x, y): (f32, f32), there: f32, turned: f32, ink: Color) {
    for i in 0..BUSY_DOTS {
        let part = i as f32 / BUSY_DOTS as f32;
        let (sin, cos) = (part * std::f32::consts::TAU).sin_cos();
        // The first is the brightest, those it passed fade behind it.
        let behind = (turned - part).rem_euclid(1.0);
        let opacity = there * (1.0 - 0.8 * behind);
        let dot = Rect {
            x: x + BUSY_RADIUS * sin - BUSY_DOT,
            y: y - BUSY_RADIUS * cos - BUSY_DOT,
            w: 2.0 * BUSY_DOT,
            h: 2.0 * BUSY_DOT,
        };
        let color = Color {
            a: (f32::from(ink.a) * opacity).round() as u8,
            ..ink
        };
        scene.rounded(dot, BUSY_DOT, color);
    }
}

/// `words` centred about `middle`, no wider than `width`, in a line of
/// `LINE` at `y`; more lines follow below it, each centred too.
fn line(
    scene: &mut Scene,
    text: &mut Text,
    words: &str,
    style: &Style,
    (middle, width): (f32, f32),
    y: f32,
) {
    let mut layout = text.layout(words, style, Some(width));
    let mut wide = layout.width();
    if layout.len() > 1 {
        layout = text.centred(words, style, width);
        wide = width;
    }
    let first = layout
        .lines()
        .next()
        .map_or(LINE, |l| l.metrics().line_height);
    scene.text(
        &layout,
        (middle - wide / 2.0).round(),
        (y + (LINE - first) / 2.0).round(),
    );
}

/// The date's line and the time's: each one's size, its letters' spacing, and
/// how high it is, a share of its size.
fn clock_lines(h: f32) -> [(f32, f32, f32); 2] {
    let size = on_grid(h * CLOCK);
    let date = on_grid(size * DATE).max(DATE_SMALLEST);
    [(date, DATE_SPACING, 1.25), (size, CLOCK_SPACING, 0.98)]
}

/// Where the time ends.
fn clock_ends(h: f32) -> f32 {
    let lines = clock_lines(h).map(|(size, _, height)| (size * height).round());
    (h * TIME_TOP).round() + lines.iter().sum::<f32>()
}

/// The date and below it the time, centred.
fn clock(scene: &mut Scene, text: &mut Text, (w, h): (f32, f32)) {
    let mut y = (h * TIME_TOP).round();
    let Some((date, clock)) = time::now() else {
        return;
    };
    for (words, (size, spacing, height)) in [date, clock].iter().zip(clock_lines(h)) {
        let look = style(size, tokens::SEMIBOLD, INK);
        let layout = text.display(words, &look, spacing);
        // The last letter's spacing stands after it: not part of what is
        // centred.
        let wide = layout.width() - spacing * size;
        scene.text(
            &layout,
            ((w - wide) / 2.0).round(),
            (y + (size * height - layout.height()) / 2.0).round(),
        );
        y += (size * height).round();
    }
}

/// The keyboard's layout and the network, where the desktop's bar has its
/// symbols; they only tell.
fn bar(scene: &mut Scene, text: &mut Text, w: f32, shown: &Shown<'_>) {
    let size = SYMBOL as f32;
    let y = (BAR - size) / 2.0;
    let mut x = w - EDGE - size;
    let network = if shown.online {
        "globe-simple"
    } else {
        "globe-simple-x"
    };
    scene.symbol(network, x, y, SYMBOL, INK);
    x -= SYMBOLS_APART + size;
    scene.symbol("keyboard", x, y, SYMBOL, INK);
    let look = style(tokens::TEXT, tokens::MEDIUM, INK);
    let layout = text.layout(shown.keyboard, &look, None);
    scene.text(
        &layout,
        (x - LABEL_APART - layout.width()).round(),
        ((BAR - layout.height()) / 2.0).round(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accounts_stand_centred_side_by_side() {
        let screen = (1280.0, 800.0);
        let one = account(screen, 0, 1, 0);
        assert_eq!((one.x, one.w), (600.0, ACCOUNT));
        let discs: Vec<Rect> = (0..3).map(|i| account(screen, i, 3, 1)).collect();
        assert_eq!(discs[0].x + discs[2].x + discs[2].w, 1280.0);
        assert_eq!(discs[1].x - (discs[0].x + discs[0].w), ACCOUNTS_APART);
        assert_eq!(discs[1].w, ACCOUNT);
    }

    #[test]
    fn cards_stay_clear_of_the_account() {
        for size in [
            (1280.0, 720.0),
            (1280.0, 800.0),
            (1920.0, 1080.0),
            (2560.0, 1440.0),
        ] {
            let (top, whole) = came_room(size, 1);
            let deepest = (0..9).map(|i| match whole {
                0 => top,
                _ => lies(i, top, whole, 0.0).0 + CAME_HIGH,
            });
            let lowest = deepest.fold(0.0, f32::max);
            assert!(lowest <= account(size, 0, 1, 0).y, "{size:?}: {lowest}");
            assert!((1..=CAME).contains(&whole), "{size:?}: {whole}");
        }
    }

    #[test]
    fn cards_come_out_from_under_the_last_whole_one() {
        let at = |i, scrolled| lies(i, 100.0, 3, scrolled);
        let last = 100.0 + 2.0 * CAME_PITCH;
        assert_eq!(at(2, 0.0), (last, 0.0, 1.0));
        assert_eq!(at(3, 0.0), (last + PEEK, NARROWER, 1.0));
        assert_eq!(at(4, 0.0), (last + 2.0 * PEEK, 2.0 * NARROWER, 1.0));
        assert_eq!(at(5, 0.0).2, 0.0, "only two wait to be seen");
        // Half a card on, it is half out, in one line with the one above.
        let half = CAME_PITCH / 2.0;
        assert_eq!(at(3, half), (last + PEEK / 2.0, NARROWER / 2.0, 1.0));
        assert_eq!(at(3, CAME_PITCH), (last, 0.0, 1.0));
        // The first goes before the clock.
        assert_eq!(at(0, CAME_FADE).2, 0.0);
        // Five, three of them whole: two cards to go.
        let size = (1280.0, 800.0);
        let whole = came_room(size, 1).1;
        assert_eq!(came_scrolls(size, 1, whole), 0.0);
        assert_eq!(came_scrolls(size, 1, whole + 2), 2.0 * CAME_PITCH);
    }

    #[test]
    fn the_clock_stays_clear_of_the_account_on_a_small_screen() {
        let h = 600.0;
        let clock_ends = h * (TIME_TOP + CLOCK * (DATE * 1.25 + 0.98));
        let clock_ends = clock_ends + CAME_GAP + LINE;
        assert!(clock_ends < account((800.0, h), 0, 1, 0).y);
    }
}

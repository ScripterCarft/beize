//! A notification's card (ADR 0040), as the shell has it on the screen and in
//! its list, and the lock screen: its measures, the icon at its left, and how
//! a column of them scrolls. What is written on it is each one's own.

use beize_draw::{Color, IconFiles, Rect, Scene, icon, tokens};

use crate::AppIcon;
use crate::dialog::Badge;

/// As the mock-ups the owner approved (28.12.): a card's width, what lies in
/// it, and between two of them.
pub const WIDTH: f32 = 360.0;
pub const PADDING: f32 = 14.0;
pub const PADDING_RIGHT: f32 = 16.0;
pub const ICON: u32 = 38;
pub const ICON_GAP: f32 = 12.0;
pub const LINE_GAP: f32 = 2.0;
pub const GAP: f32 = tokens::INSET;
/// Those below another, of its stack or waiting to be scrolled to: how many
/// are seen, how far each shows and how much narrower it is at each side.
pub const PEEKS: usize = 2;
pub const PEEK: f32 = 7.0;
pub const NARROWER: f32 = 12.0;

/// "Notification", or how many.
pub fn count(many: usize) -> String {
    match many {
        1 => "Notification".to_owned(),
        many => format!("{many} Notifications"),
    }
}

/// A card of a column that scrolls.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lies {
    /// All of it, for what is written on it.
    pub rect: Rect,
    /// Its glass, no higher than the card's that it waits below.
    pub glass: Rect,
    /// What the one above it leaves to be seen.
    pub seen: Rect,
    /// How much of it shows, 0 to 1.
    pub shows: f32,
    /// How deep below the last whole one it waits, in cards; 0 is whole.
    pub waits: f32,
}

/// Cards below each other in a room too small for all of them. It rests with
/// any of them first, those that fit below it whole, and glides from one rest
/// to the next. The others wait below the last whole one, each a little of it
/// seen, and come out from under it (macOS, iOS); above, one is gone `fade`
/// past the top.
pub struct Column {
    /// The left edge, and the room's upper and lower one.
    pub x: f32,
    pub top: f32,
    pub bottom: f32,
    pub fade: f32,
    /// How high each card is, and how far its stack shows below it.
    pub cards: Vec<(f32, f32)>,
}

impl Column {
    /// Each card's upper edge and how deep it waits, the `first`th at the top.
    fn rests(&self, first: usize) -> Vec<(f32, f32)> {
        let above: f32 = self
            .cards
            .iter()
            .take(first)
            .map(|(h, s)| h + s + GAP)
            .sum();
        let mut y = self.top - above;
        let (mut ends, mut waits) = (self.bottom, 0.0);
        let place = |(i, &(h, stack)): (usize, &(f32, f32))| {
            if waits > 0.0 || (i > first && y + h > self.bottom) {
                waits += 1.0;
                return (ends + peeks(waits) * PEEK - h, waits);
            }
            let at = y;
            ends = y + h;
            y += h + stack + GAP;
            (at, 0.0)
        };
        self.cards.iter().enumerate().map(place).collect()
    }

    /// The last that comes to the top: from there on all are whole.
    pub fn last(&self) -> usize {
        let whole = |first: &usize| self.rests(*first).last().is_none_or(|(_, w)| *w == 0.0);
        (0..self.cards.len()).find(whole).unwrap_or(0)
    }

    /// How far the `i`th begins below the first, in points.
    pub fn begins(&self, i: usize) -> f32 {
        self.cards.iter().take(i).map(|(h, s)| h + s + GAP).sum()
    }

    /// In cards, how far one is that scrolled `points` from the first: evenly
    /// in points it goes evenly for the eye, however high the cards are.
    pub fn at(&self, points: f32) -> f32 {
        let mut left = points.max(0.0);
        for (i, (h, stack)) in self.cards.iter().enumerate() {
            let pitch = h + stack + GAP;
            if left < pitch {
                return i as f32 + left / pitch;
            }
            left -= pitch;
        }
        self.cards.len() as f32
    }

    /// `points` on from `scrolled`, as fingers go: in cards, no further than
    /// it goes.
    pub fn on(&self, scrolled: f32, points: f32) -> f32 {
        let first = self.cards.get(scrolled.max(0.0) as usize);
        let pitch = first.map_or(1.0, |(h, stack)| h + stack + GAP);
        (scrolled + points / pitch).clamp(0.0, self.last() as f32)
    }

    /// Where each lies, `scrolled` so far, in cards.
    pub fn lie(&self, scrolled: f32) -> Vec<Lies> {
        let first = scrolled.max(0.0) as usize;
        let on = scrolled.max(0.0) - first as f32;
        let (from, to) = (self.rests(first), self.rests(first + 1));
        let lies = self.cards.iter().zip(from.iter().zip(to));
        let lies = lies.map(|(&(h, _), (from, to))| {
            let y = from.0 + (to.0 - from.0) * on;
            let waits = from.1 + (to.1 - from.1) * on;
            let narrower = peeks(waits) * NARROWER;
            let rect = Rect {
                x: self.x + narrower,
                y: y.round(),
                w: WIDTH - 2.0 * narrower,
                h,
            };
            let shows = if waits > 0.0 {
                PEEKS as f32 + 1.0 - waits
            } else {
                1.0 - (self.top - y) / self.fade
            };
            Lies {
                rect,
                glass: rect,
                seen: rect,
                shows: shows.clamp(0.0, 1.0),
                waits,
            }
        });
        let mut lies: Vec<Lies> = lies.collect();
        self.cover(&mut lies);
        lies
    }

    /// Each of `lies` lies below the ones before it, wherever it is: what of
    /// it they leave.
    pub fn cover(&self, lies: &mut [Lies]) {
        let mut top = f32::NEG_INFINITY;
        let mut covered = f32::NEG_INFINITY;
        for (lies, (_, stack)) in lies.iter_mut().zip(&self.cards) {
            let rect = lies.rect;
            let below = |from: f32| {
                let y = rect.y.max(from);
                Rect {
                    y,
                    h: (rect.y + rect.h - y).max(0.0),
                    ..rect
                }
            };
            lies.glass = below(top);
            lies.seen = below(covered);
            top = lies.glass.y;
            let ends = rect.y + rect.h + if lies.waits > 0.0 { 0.0 } else { *stack };
            covered = covered.max(ends);
        }
    }
}

/// So many of those that wait lie below each other where one waits so deep.
fn peeks(waits: f32) -> f32 {
    waits.min(PEEKS as f32 + 1.0)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Icon {
    App(Badge),
    /// A symbol on Beize's blue: its own, and a program without an icon.
    Symbol(&'static str),
    /// What came while Do Not Disturb was on: a moon on indigo.
    Quiet,
}

impl Icon {
    pub fn of(app_id: Option<&str>, files: Option<IconFiles>) -> Icon {
        let own = app_id.and_then(AppIcon::of).map(Badge::Own);
        own.or(files.map(Badge::File))
            .map_or(Icon::Symbol("app-window-fill"), Icon::App)
    }

    pub fn draw(&self, scene: &mut Scene, x: f32, y: f32) {
        const BLUE: (u32, u32) = (0x3b97ff, 0x0064d2);
        const INDIGO: (u32, u32) = (0x7f79ea, 0x4f49bd);
        const SYMBOL: u32 = 24;
        let (name, (top, bottom)) = match self {
            Icon::App(badge) => return badge.draw(scene, x, y, ICON),
            Icon::Symbol(name) => (*name, BLUE),
            Icon::Quiet => ("moon-fill", INDIGO),
        };
        let side = ICON as f32;
        let rect = Rect {
            x,
            y,
            w: side,
            h: side,
        };
        let radius = side * icon::RADIUS;
        scene.gradient(rect, radius, Color::rgb(top), Color::rgb(bottom));
        let to = (side - SYMBOL as f32) / 2.0;
        scene.symbol(name, x + to, y + to, SYMBOL, tokens::ON_ACCENT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HIGH: f32 = 66.0;
    const PITCH: f32 = HIGH + GAP;
    const TOP: f32 = 100.0;

    fn column(cards: &[(f32, f32)], room: f32) -> Column {
        Column {
            x: 8.0,
            top: TOP,
            bottom: TOP + room,
            fade: 36.0,
            cards: cards.to_vec(),
        }
    }

    #[test]
    fn cards_come_out_from_under_the_last_whole_one() {
        let six = column(&[(HIGH, 0.0); 6], 2.0 * PITCH + HIGH);
        let last = TOP + 2.0 * PITCH;
        let is = |i: usize, scrolled, y: f32, narrower: f32, shows| {
            let one = six.lie(scrolled)[i];
            assert_eq!(
                (one.rect.y, one.shows),
                (y.round(), shows),
                "{i} {scrolled}"
            );
            assert_eq!(one.rect.x, 8.0 + narrower);
            assert_eq!(one.rect.w, WIDTH - 2.0 * narrower);
        };
        is(2, 0.0, last, 0.0, 1.0);
        is(3, 0.0, last + PEEK, NARROWER, 1.0);
        is(4, 0.0, last + 2.0 * PEEK, 2.0 * NARROWER, 1.0);
        assert_eq!(six.lie(0.0)[5].shows, 0.0, "only two wait to be seen");
        // Half a card on, it is half out, in one line with the one above.
        is(3, 0.5, last + PEEK / 2.0, NARROWER / 2.0, 1.0);
        is(3, 1.0, last, 0.0, 1.0);
        // The first goes above.
        assert_eq!(six.lie(0.5)[0].shows, 0.0);
        assert_eq!(six.last(), 3);
    }

    #[test]
    fn at_rest_cards_of_any_height_begin_at_the_top_and_leave_no_gap() {
        let high = [66.0, 102.0, 66.0, 150.0, 66.0, 85.0, 66.0, 102.0];
        let cards: Vec<(f32, f32)> = high.map(|h| (h, 0.0)).to_vec();
        let column = column(&cards, 300.0);
        for first in 0..=column.last() {
            let lie = column.lie(first as f32);
            assert_eq!((lie[first].rect.y, lie[first].shows), (TOP, 1.0));
            assert!(lie[..first].iter().all(|l| l.shows == 0.0));
            let whole = lie[first..].iter().filter(|l| l.waits == 0.0);
            for (one, next) in whole.clone().zip(whole.clone().skip(1)) {
                assert_eq!(next.rect.y, one.rect.y + one.rect.h + GAP);
            }
            // The next one shows right below the last whole one.
            let whole = first + whole.count();
            if let Some(next) = lie.get(whole) {
                let ends = |l: &Lies| l.rect.y + l.rect.h;
                assert_eq!(ends(next), ends(&lie[whole - 1]) + PEEK);
            }
        }
        assert_eq!(column.lie(column.last() as f32)[7].waits, 0.0);
    }

    #[test]
    fn a_high_card_waits_out_of_sight_below_a_low_one() {
        let column = column(&[(60.0, 0.0), (60.0, 0.0), (150.0, 0.0)], 132.0);
        for i in 0..=200 {
            let lie = column.lie(i as f32 / 100.0);
            let (low, high) = (lie[1], lie[2]);
            assert!(high.glass.y >= low.glass.y, "above the one that covers it");
            assert!(high.seen.y >= low.rect.y + low.rect.h, "written over it");
        }
    }

    #[test]
    fn evenly_in_points_the_first_goes_evenly() {
        let high = [66.0, 102.0, 85.0, 66.0, 150.0, 66.0, 66.0];
        let cards: Vec<(f32, f32)> = high.map(|h| (h, 0.0)).to_vec();
        let column = column(&cards, 260.0);
        assert_eq!(column.at(column.begins(3)), 3.0);
        for points in 0..column.begins(column.last()) as u32 {
            let scrolled = column.at(points as f32);
            let first = column.lie(scrolled)[scrolled as usize].rect.y;
            let at = TOP + column.begins(scrolled as usize) - points as f32;
            assert!((first - at).abs() <= 1.0, "{points}: {first} for {at}");
        }
    }

    #[test]
    fn a_stack_covers_what_waits_below_it() {
        let lie = column(&[(60.0, 14.0), (60.0, 0.0)], 60.0).lie(0.0);
        assert_eq!((lie[1].waits, lie[1].seen.h), (1.0, 0.0));
    }
}

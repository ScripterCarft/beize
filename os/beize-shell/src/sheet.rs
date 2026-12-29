//! The list of notifications below the clock (ADR 0040 §1), as it is laid out
//! and drawn: several of one app lie behind a cover, as on the lock screen; the
//! cover pressed, they come out from behind it. As high as the screen has room;
//! what does not fit waits below the last. What a press does is `shell::notes`.

use std::time::Duration;

use beize_systemd::notify::Notice;
use beize_ui::button;
use beize_ui::card::{self, Column, Lies, NARROWER, PEEK, PEEKS};
use beize_ui::field::Field;
use beize_ui::{
    Appearance, Color, Density, Glass, GlassShape, Motion, Rect, Scene, Shadow, Spring, Text,
    tokens,
};

use crate::notifications::{
    self as cards, BUTTONS, CROSS_SYMBOL, GAP, Icon, Id, List, Note, OUT, Shows, Stack, WIDTH,
    Words, style,
};

/// The list's heading, white on no glass, in line with the cards' edge and
/// larger than a card's title, as macOS 26 has it, and the button that takes
/// all of them away.
const HEAD: f32 = 28.0;
const HEADING: &str = "Notifications";
const HEAD_TEXT: f32 = 18.0;
/// So white reads over a white window too, the heading has a soft shadow of
/// its own, and what lies behind is a little darker where it is light
/// (`Glass::smoke`). That alone was a grey box at 0.5 (hardware test 28.12.).
const SHADE: f32 = 0.1;
/// How far out the heading's shadow falls, and how dark each step of it is.
const HEAD_SHADOW: [(f32, u8); 3] = [(1.0, 16), (2.5, 15), (5.0, 10)];
/// As the list opens, each card comes down to its place, out of the clock, a
/// little after the one above it; from the `TOGETHER`th on together.
const DROP: f32 = 20.0;
const AFTER: f32 = 0.2;
const TOGETHER: usize = 5;
/// The menu bar above it.
const BAR: f32 = 32.0;
const HEAD_GAP: f32 = 10.0;
/// Where the first card lies.
const TOP: f32 = GAP + HEAD + HEAD_GAP;
const EMPTY: f32 = 76.0;
/// Left free below the last whole card: for those that wait, and for the
/// buttons of the one under the pointer, which push the others down.
const BELOW: f32 = PEEKS as f32 * PEEK + BUTTONS + GAP;
/// Scrolled this far above the first's place, one is gone: before it comes
/// to the heading.
const FADE: f32 = 16.0;
/// Fingers pull it no further than this past its ends (UIKit's rubber band).
const BAND: f64 = 90.0;
const GIVES: f64 = 0.55;

/// What a press in the list is on: of a stack behind its cover the newest
/// stands for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    ClearAll,
    Cover(Id),
    Card(Id),
    Button(Id, usize),
    /// The field an answer is typed into.
    Field(Id),
    Cross(Id),
    /// One that waits below the others.
    Waiting,
}

impl Hit {
    fn on(self, card: Id) -> bool {
        match self {
            Hit::ClearAll | Hit::Waiting => false,
            Hit::Cover(id)
            | Hit::Card(id)
            | Hit::Button(id, _)
            | Hit::Field(id)
            | Hit::Cross(id) => id == card,
        }
    }
}

/// What the pointer is on and the button it holds, and the field an answer is
/// typed into (`Sheet::typing`).
#[derive(Clone, Copy, Default)]
pub struct Touched<'a> {
    pub over: Option<Hit>,
    pub held: Option<Hit>,
    pub field: Option<&'a Field>,
}

/// The list as laid out, and where its cards are (`stand`).
pub struct Sheet {
    pub size: (u32, u32),
    cards: Vec<Laid>,
    column: Column,
    /// The one whose buttons are open.
    open: Option<Id>,
    /// In place of its buttons it has the field for an answer.
    pub typing: bool,
}

struct Laid {
    /// What is written on it: a notification, or a stack's cover.
    note: Note,
    cover: Option<Stack>,
    /// Its own, or all that lie behind the cover, the newest first.
    ids: Vec<Id>,
    /// It lay behind a cover that is open.
    opened: bool,
    words: Words,
    /// When its time was looked at last.
    kept: u64,
    /// On the way to its place: how far below it, how much narrower at each
    /// side, how far its buttons are open, how much of it shows.
    off: Motion,
    inset: Motion,
    opens: Motion,
    shows: Motion,
    /// Where it was as the list last stood, and its last two then.
    lies: Lies,
    open: f32,
}

/// What stands for `stack` as long as it is closed.
fn cover(stack: &[&Note], of: &Stack) -> Note {
    let newest = stack[0];
    let many = card::count(stack.len());
    let (icon, notice) = match of {
        Stack::Quiet => {
            let mut from: Vec<&str> = Vec::new();
            for note in stack {
                if !from.contains(&note.from()) {
                    from.push(note.from());
                }
            }
            let notice = Notice {
                title: "While in Do Not Disturb".to_owned(),
                text: from.join(", "),
                origin: Some(many),
                ..Notice::default()
            };
            (Icon::Quiet, notice)
        }
        Stack::Of(..) => {
            let notice = Notice {
                title: newest.from().to_owned(),
                text: many,
                ..Notice::default()
            };
            (newest.icon.clone(), notice)
        }
    };
    Note {
        icon,
        notice,
        ..newest.clone()
    }
}

impl Laid {
    fn new(note: Note, ids: Vec<Id>, words: Words) -> Laid {
        Laid {
            note,
            cover: None,
            ids,
            opened: false,
            words,
            kept: 0,
            off: Motion::new(0.0, 0.4),
            inset: Motion::new(0.0, 0.4),
            opens: Motion::new(0.0, 0.004),
            shows: Motion::new(1.0, 0.004),
            lies: Lies::default(),
            open: 0.0,
        }
    }

    /// How far its stack shows below it.
    fn stack(&self) -> f32 {
        self.behind() as f32 * PEEK
    }

    fn behind(&self) -> usize {
        self.ids.len().saturating_sub(1).min(PEEKS)
    }

    /// It without its buttons.
    fn card(&self) -> Rect {
        Rect {
            h: self.words.height,
            ..self.lies.rect
        }
    }

    fn buttons(&self) -> usize {
        self.note.notice.buttons.len()
    }

    fn moving(&self) -> bool {
        [self.off, self.inset, self.opens, self.shows]
            .iter()
            .any(Motion::moving)
    }
}

impl Sheet {
    /// `opened` are the stacks without their cover; `height` is the room there
    /// is; `before` the list as it was laid out; it is `now`, after 1970.
    /// `words` says a card's, as `cards::words`.
    pub fn new(
        mut words: impl FnMut(&Note, Option<u64>) -> Words,
        list: &List,
        opened: &[Stack],
        height: u32,
        before: Option<&Sheet>,
        now: u64,
    ) -> Sheet {
        let mut laid = Vec::new();
        for stack in list.stacks() {
            let of = stack[0].stack();
            let covers = |of: &Stack| stack.len() > 1 || *of == Stack::Quiet;
            match of.filter(covers) {
                Some(of) if !opened.contains(&of) => {
                    let ids = stack.iter().map(|n| n.id).collect();
                    laid.push((cover(&stack, &of), Some(of), ids, false));
                }
                of => {
                    let one = |note: &&Note| ((*note).clone(), None, vec![note.id], of.is_some());
                    laid.extend(stack.iter().map(one));
                }
            }
        }
        let cards = laid.into_iter().map(|(note, cover, ids, opened)| {
            let same = |c: &&Laid| {
                c.ids[0] == ids[0]
                    && c.cover == cover
                    && c.note.at == note.at
                    && c.note.notice == note.notice
            };
            let known = before.and_then(|b| b.cards.iter().find(same));
            let (words, kept) = match known {
                Some(known) => (known.words.clone(), known.kept),
                None => {
                    let time = cover.is_none().then_some(now);
                    (words(&note, time), now)
                }
            };
            Laid {
                cover,
                opened,
                kept,
                ..Laid::new(note, ids, words)
            }
        });
        let open = before.and_then(|b| b.open);
        let mut sheet = Sheet::of(cards.collect(), open, height);
        sheet.typing = sheet.open.is_some() && before.is_some_and(|b| b.typing);
        sheet
    }

    /// Closed: it opens again as new, only the words are kept.
    pub fn closed(&mut self) {
        (self.open, self.typing, self.size.1) = (None, false, 0);
    }

    fn of(cards: Vec<Laid>, open: Option<Id>, height: u32) -> Sheet {
        let single = |id: &Id| cards.iter().any(|c| c.cover.is_none() && c.ids[0] == *id);
        let mut sheet = Sheet {
            size: ((OUT + WIDTH) as u32, height),
            open: open.filter(single),
            typing: false,
            cards,
            column: Column {
                x: OUT,
                top: TOP,
                bottom: 0.0,
                fade: FADE,
                cards: Vec::new(),
            },
        };
        sheet.arrange();
        for card in &mut sheet.cards {
            let open = sheet.open == Some(card.ids[0]) && card.cover.is_none();
            card.opens.jump(if open { 1.0 } else { 0.0 });
        }
        sheet
    }

    /// The column, with the buttons that are open: they take room of their
    /// own, so which cards lie there whole does not change with them.
    fn arrange(&mut self) {
        let open = self.open;
        let opens = |c: &Laid| open == Some(c.ids[0]) && c.cover.is_none();
        let more = |yes| if yes { BUTTONS } else { 0.0 };
        self.column.cards = self
            .cards
            .iter()
            .map(|c| (c.words.height + more(opens(c)), c.stack()))
            .collect();
        self.column.bottom = self.size.1 as f32 - BELOW + more(open.is_some());
    }

    /// How far it scrolls, in points.
    pub fn scrolls(&self) -> f64 {
        self.column.begins(self.column.last()).into()
    }

    /// Where it rests that is scrolled to `points`, or `by` cards on.
    pub fn rest(&self, points: f64, by: isize) -> f64 {
        let i = self.column.at(points as f32).round() as isize + by;
        self.column.begins(i.max(0) as usize).into()
    }

    /// Where it shows with the fingers at `points`: past its ends it follows
    /// them less and less.
    pub fn pulled(&self, points: f64) -> f64 {
        let to = points.clamp(0.0, self.scrolls());
        let past = points - to;
        to + past.signum() * BAND * (1.0 - 1.0 / (past.abs() * GIVES / BAND + 1.0))
    }

    /// Where to scroll to, so the first of `stack` is seen.
    pub fn shows(&self, stack: &Stack) -> f64 {
        let of_it = |c: &Laid| c.note.stack().as_ref() == Some(stack);
        let Some(i) = self.cards.iter().position(of_it) else {
            return 0.0;
        };
        if self.column.lie(0.0)[i].waits == 0.0 {
            return 0.0;
        }
        self.scrolls().min(self.column.begins(i).into())
    }

    /// Where it is scrolled to if `before` was to `points`: the first card
    /// seen stays the first. One at the top stays there.
    pub fn follows(&self, before: &Sheet, points: f64) -> f64 {
        let on = before.column.at(points as f32);
        let Some(first) = before.cards.get(on as usize).filter(|_| points > 0.0) else {
            return points.min(self.scrolls());
        };
        let same = |c: &Laid| c.ids.iter().any(|id| first.ids.contains(id));
        let i = self.cards.iter().position(same).unwrap_or(on as usize);
        self.points(i as f32 + on.fract())
    }

    /// Scrolled to `on`, in cards: in points.
    fn points(&self, on: f32) -> f64 {
        let i = on as usize;
        let (from, to) = (self.column.begins(i), self.column.begins(i + 1));
        (from + (to - from) * on.fract()).into()
    }

    /// Where each card is `now`, `scrolled` so far.
    pub fn stand(&mut self, scrolled: f64, now: Duration) {
        let on = self.column.at(scrolled as f32);
        // Pulled past its beginning, all of it comes down.
        let down = -scrolled.min(0.0) as f32;
        let mut lie = self.column.lie(on);
        for (lies, card) in lie.iter_mut().zip(&mut self.cards) {
            card.open = card.opens.at(now) as f32;
            let inset = card.inset.at(now) as f32;
            lies.rect = Rect {
                x: lies.rect.x + inset,
                y: lies.rect.y + (down + card.off.at(now) as f32).round(),
                w: lies.rect.w - 2.0 * inset,
                h: card.words.height + BUTTONS * card.open,
            };
            lies.shows *= card.shows.at(now) as f32;
        }
        self.column.cover(&mut lie);
        for (lies, card) in lie.into_iter().zip(&mut self.cards) {
            card.lies = lies;
        }
    }

    /// Whether a card is on the way to its place.
    pub fn moving(&self) -> bool {
        self.cards.iter().any(Laid::moving)
    }

    /// Its cards go on from where they stood `before`, those of a cover from
    /// behind it, and a new one from a little above. Both stand.
    pub fn glides(&mut self, before: &Sheet, spring: Spring, now: Duration) {
        for card in &mut self.cards {
            let of_it = |id: &Id| card.ids.contains(id);
            let was = before.cards.iter().find_map(|was| {
                let nth = was.ids.iter().position(of_it)?;
                Some((was, nth))
            });
            let Some((was, nth)) = was else {
                card.shows.jump(0.0);
                card.shows.to(1.0, spring, now);
                card.off.carry(f64::from(-DROP), 0.0, now);
                card.off.to(0.0, spring, now);
                continue;
            };
            if was.lies.shows == 0.0 && card.lies.shows == 0.0 {
                continue;
            }
            let mut from = was.lies.rect;
            if was.cover.is_some() && card.cover.is_none() {
                // As its stack showed below the cover.
                let deep = nth.min(PEEKS) as f32;
                let ends = from.y + from.h + deep * PEEK;
                from = Rect {
                    x: from.x + deep * NARROWER,
                    y: if nth == 0 {
                        from.y
                    } else {
                        ends - card.lies.rect.h
                    },
                    ..from
                };
            } else {
                (card.off, card.inset) = (was.off, was.inset);
                (card.opens, card.shows) = (was.opens, was.shows);
            }
            card.goes_on(from, spring, now);
        }
        self.buttons_open(spring, now);
    }

    /// `id`'s buttons open, any others close; it stays `scrolled` to the same
    /// card.
    pub fn opens(&mut self, id: Option<Id>, scrolled: &mut Motion, spring: Spring, now: Duration) {
        let id = id.filter(|id| {
            let mut cards = self.cards.iter();
            cards.any(|c| c.cover.is_none() && c.ids[0] == *id && c.buttons() > 0)
        });
        if id == self.open {
            return;
        }
        let (at, to) = (scrolled.at(now), scrolled.target());
        self.stand(at, now);
        let stood: Vec<Rect> = self.cards.iter().map(|c| c.lies.rect).collect();
        let on = [at, to].map(|points| self.column.at(points as f32));
        self.open = id;
        self.arrange();
        if at > 0.0 {
            let [at, to] = on.map(|on| self.points(on));
            scrolled.carry(at, to, now);
        }
        for card in &mut self.cards {
            card.off.jump(0.0);
            card.inset.jump(0.0);
        }
        self.stand(scrolled.at(now), now);
        for (card, from) in self.cards.iter_mut().zip(stood) {
            card.goes_on(from, spring, now);
        }
        self.buttons_open(spring, now);
    }

    fn buttons_open(&mut self, spring: Spring, now: Duration) {
        for card in &mut self.cards {
            let open = self.open == Some(card.ids[0]) && card.cover.is_none();
            let to = if open { 1.0 } else { 0.0 };
            if card.opens.target() != to {
                card.opens.to(to, spring, now);
            }
        }
    }

    /// The one whose buttons are open.
    pub fn open(&self) -> Option<Id> {
        self.open
    }

    /// The times of those that are seen go on.
    pub fn keep_up(&mut self, text: &mut Text, now: u64) {
        let seen = |c: &&mut Laid| c.kept != now && c.cover.is_none() && c.lies.shows > 0.0;
        for card in self.cards.iter_mut().filter(seen) {
            card.kept = now;
            card.words.keep_up(text, &card.note, now);
        }
    }

    /// Those that are seen.
    fn seen(&self) -> impl DoubleEndedIterator<Item = &Laid> + Clone {
        let bottom = self.size.1 as f32;
        let seen = move |c: &&Laid| c.lies.shows > 0.0 && c.lies.rect.y < bottom;
        self.cards.iter().filter(seen)
    }

    fn clear_all() -> Rect {
        Rect {
            x: OUT + WIDTH - HEAD,
            y: GAP,
            w: HEAD,
            h: HEAD,
        }
    }

    fn nothing() -> Rect {
        Rect {
            x: OUT,
            y: TOP,
            w: WIDTH,
            h: EMPTY,
        }
    }

    /// Where the last that is seen ends.
    fn ends(&self) -> f32 {
        if self.cards.is_empty() {
            return TOP + EMPTY;
        }
        let ends = |c: &Laid| c.lies.glass.y + c.lies.glass.h + c.stack();
        self.seen().map(ends).fold(TOP, f32::max)
    }

    /// Whether `at` is below all of it.
    pub fn below(&self, at: (f64, f64)) -> bool {
        at.1 > (self.ends() + GAP).into()
    }

    /// What is at `at`.
    pub fn hit(&self, at: (f64, f64)) -> Option<Hit> {
        if !self.cards.is_empty() && button::holds(Sheet::clear_all(), at) {
            return Some(Hit::ClearAll);
        }
        let mut whole = self.seen().filter(|c| c.lies.waits == 0.0);
        let cross = |c: &&Laid| button::holds(cards::cross(c.lies.rect, c.cover.is_some()), at);
        if let Some(card) = whole.clone().find(cross) {
            return Some(Hit::Cross(card.ids[0]));
        }
        if let Some(card) = whole.find(|c| button::holds(c.lies.seen, at)) {
            let id = card.ids[0];
            if card.cover.is_some() {
                return Some(Hit::Cover(id));
            }
            if self.typing && self.open == Some(id) {
                let on = button::holds(cards::field_at(card.card()), at);
                return Some(if on { Hit::Field(id) } else { Hit::Card(id) });
            }
            let mut buttons = cards::buttons(card.card(), card.buttons()).into_iter();
            let on = buttons.position(|r| button::holds(r, at));
            let on = on.filter(|_| self.open == Some(id));
            return Some(on.map_or(Hit::Card(id), |i| Hit::Button(id, i)));
        }
        let mut waits = self.seen().filter(|c| c.lies.waits > 0.0);
        waits
            .any(|c| button::holds(c.lies.glass, at))
            .then_some(Hit::Waiting)
    }

    /// `id`, or all behind the cover it stands for: they go with it
    /// (`Hit::Cross`).
    pub fn with(&self, id: Id) -> Vec<Id> {
        let card = self.cards.iter().find(|c| c.ids[0] == id);
        card.map_or(vec![id], |c| c.ids.clone())
    }

    /// The stack behind the cover that `id` stands for.
    pub fn behind(&self, id: Id) -> Option<Stack> {
        self.cards.iter().find(|c| c.ids[0] == id)?.cover.clone()
    }

    /// How far the `i`th card seen has come, 0 to 1, and how far above its
    /// place it is, the list `open` so far.
    fn comes(&self, i: usize, open: f32) -> (f32, f32) {
        let last = self.cards.len().min(TOGETHER).saturating_sub(1);
        let (i, last) = (i.min(last), last as f32);
        let there = (open * (1.0 + AFTER * last) - AFTER * i as f32).clamp(0.0, 1.0);
        (there, ((there - 1.0) * DROP).round())
    }

    pub fn glass(&self, open: f32) -> Glass {
        let radius = tokens::RADIUS_SURFACE;
        let mut shapes = Vec::new();
        // Those below first, each a little of it seen.
        let seen: Vec<&Laid> = self.seen().collect();
        for (i, card) in seen.into_iter().enumerate().rev() {
            let (there, above) = self.comes(i, open);
            let lies = card.lies;
            let mut push = |rect: Rect| {
                let rect = Rect {
                    y: rect.y + above,
                    ..rect
                };
                shapes.push(GlassShape {
                    opacity: there * lies.shows,
                    ..GlassShape::new(rect, radius, true)
                });
            };
            // Its stack's, once it has come up itself.
            if lies.waits == 0.0 {
                for below in (1..=card.behind()).rev() {
                    let by = below as f32;
                    push(Rect {
                        x: lies.rect.x + by * NARROWER,
                        y: lies.rect.y + by * PEEK,
                        w: lies.rect.w - 2.0 * by * NARROWER,
                        h: lies.rect.h,
                    });
                }
            }
            push(lies.glass);
        }
        if self.cards.is_empty() {
            shapes.push(GlassShape::new(Sheet::nothing(), radius, true));
        } else {
            shapes.push(GlassShape::new(Sheet::clear_all(), HEAD / 2.0, true));
        }
        Glass {
            shapes,
            density: Density::Dense,
            shadow: Shadow::Resting,
            smoke: Some((
                // From the screen's top edge, and past the one beside it.
                Rect {
                    x: OUT - 2.0 * GAP,
                    y: -BAR,
                    w: WIDTH + 8.0 * GAP,
                    h: self.ends() + BAR,
                },
                SHADE,
            )),
        }
    }

    /// The list is `open` so far.
    pub fn draw(
        &self,
        text: &mut Text,
        touched: Touched<'_>,
        open: f32,
        appearance: Appearance,
    ) -> Scene {
        let Touched { over, held, field } = touched;
        let p = tokens::palette(appearance);
        let mut scene = Scene::new();
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w: self.size.0 as f32,
            h: self.size.1 as f32,
        });
        heading(&mut scene, text);
        if self.cards.is_empty() {
            let r = Sheet::nothing();
            let nothing = style(tokens::TEXT, tokens::REGULAR, p.ink_secondary);
            let nothing = text.layout("Nothing new", &nothing, None);
            scene.text(
                &nothing,
                (r.x + (r.w - nothing.width()) / 2.0).round(),
                (r.y + (r.h - nothing.height()) / 2.0).round(),
            );
            return scene;
        }
        let all = Sheet::clear_all();
        if over == Some(Hit::ClearAll) {
            scene.rounded(all, HEAD / 2.0, p.fill_chosen);
        }
        let to = ((HEAD - CROSS_SYMBOL as f32) / 2.0).round();
        scene.symbol("x-bold", all.x + to, all.y + to, CROSS_SYMBOL, p.ink);
        for (i, laid) in self.seen().enumerate() {
            let (there, above) = self.comes(i, open);
            let start = scene.len();
            let (id, lies) = (laid.ids[0], laid.lies);
            // Nothing of one that waits whole can be read, or of one that is
            // still behind another.
            if lies.waits >= 1.0 || lies.seen.h <= 0.0 {
                continue;
            }
            let shows = Shows {
                held: match held {
                    Some(Hit::Button(of, i)) if of == id => Some(i),
                    _ => None,
                },
                field: field
                    .filter(|_| self.typing && self.open == Some(id))
                    .map(|f| (f, true)),
                buttons: laid.open,
                cross: if over.is_some_and(|o| o.on(id)) {
                    1.0
                } else {
                    0.0
                },
                cover: laid.cover.is_some(),
            };
            let lower = |rect: Rect| Rect {
                y: rect.y + above,
                ..rect
            };
            let what = (&laid.note, &laid.words);
            cards::card(
                &mut scene,
                text,
                what,
                lower(laid.card()),
                shows,
                appearance,
            );
            if lies.seen != lies.rect {
                scene.cut_since(start, lower(lies.seen));
            }
            if there * lies.shows < 1.0 {
                scene.fade_since(start, there * lies.shows);
            }
        }
        scene
    }

    /// Where to press, for the log and the tests: each whole card's app, what
    /// it covers and its middle, then its buttons that are open; and how many
    /// wait.
    pub fn places(&self) -> String {
        let middle = |r: Rect| format!("{},{}", (r.x + r.w / 2.0) as i32, (r.y + r.h / 2.0) as i32);
        let whole = self.seen().filter(|c| c.lies.waits == 0.0);
        let cards = whole.map(|c| {
            let app = c.note.app.as_deref().unwrap_or("-");
            let what = match &c.cover {
                Some(Stack::Quiet) => format!("quiet of {}", c.ids.len()),
                Some(_) => format!("{app} of {}", c.ids.len()),
                None if c.opened => format!("{app} opened"),
                None => app.to_owned(),
            };
            let mut said = format!("{what} {}", middle(c.card()));
            if self.open == Some(c.ids[0]) && c.cover.is_none() {
                let many = if self.typing { 1 } else { c.buttons() };
                let buttons = cards::buttons(c.card(), many).into_iter();
                let buttons: Vec<String> = buttons.map(middle).collect();
                said += &format!(" [{}]", buttons.join(" "));
            }
            said
        });
        let mut all: Vec<String> = cards.collect();
        match self.cards.iter().filter(|c| c.lies.waits > 0.0).count() {
            0 => {}
            waits => all.push(format!("{waits} wait")),
        }
        format!("{}: {}", self.size.0, all.join(" | "))
    }
}

impl Laid {
    /// Goes to where it stands from where it was.
    fn goes_on(&mut self, from: Rect, spring: Spring, now: Duration) {
        let to = self.lies.rect;
        self.off.carry((from.y - to.y).into(), 0.0, now);
        self.off.to(0.0, spring, now);
        self.inset.carry((from.x - to.x).into(), 0.0, now);
        self.inset.to(0.0, spring, now);
    }
}

fn heading(scene: &mut Scene, text: &mut Text) {
    let mut look = style(HEAD_TEXT, tokens::SEMIBOLD, Color::rgb(0xffffff));
    let head = text.layout(HEADING, &look, None);
    let y = GAP + ((HEAD - head.height()) / 2.0).round();
    for (out, dark) in HEAD_SHADOW {
        look.color = Color {
            a: dark,
            ..Color::rgb(0)
        };
        let shadow = text.layout(HEADING, &look, None);
        for i in 0..8 {
            let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            scene.text(&shadow, OUT + out * cos, y + out * sin);
        }
    }
    scene.text(&head, OUT, y);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notifications::tests::note;

    const ROOM: u32 = 600;
    const SPRING: Spring = Spring::new(0.3, 0.0);

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// Singles as high as `high`, standing at the top.
    fn sheet(high: &[f32]) -> Sheet {
        let laid = (0..).zip(high).map(|(id, &high)| {
            let mut note = note(id, &format!("app{id}"), None);
            note.notice.buttons = vec![("a".to_owned(), "A".to_owned())];
            Laid::new(note, vec![Id::App(id)], Words::high(high))
        });
        let mut sheet = Sheet::of(laid.collect(), None, ROOM);
        sheet.stand(0.0, at(0));
        sheet
    }

    fn y(sheet: &Sheet, i: usize) -> f32 {
        sheet.cards[i].lies.rect.y
    }

    fn words(_: &Note, _: Option<u64>) -> Words {
        Words::high(60.0)
    }

    fn list(apps: &[(u32, &str)]) -> List {
        let mut list = List::default();
        for (id, app) in apps {
            list.add(note(*id, app, None));
        }
        list
    }

    #[test]
    fn several_of_one_lie_behind_a_cover_until_it_is_opened() {
        let mut list = list(&[(1, "chat"), (2, "mail"), (3, "mail"), (4, "mail")]);
        let laid = |list: &List, opened: &[Stack]| {
            let mut sheet = Sheet::new(words, list, opened, ROOM, None, 0);
            sheet.stand(0.0, at(0));
            sheet
        };
        let closed = laid(&list, &[]);
        assert_eq!(closed.cards.len(), 2);
        let notice = &closed.cards[0].note.notice;
        assert_eq!((&*notice.title, &*notice.text), ("mail", "3 Notifications"));
        assert_eq!(closed.with(Id::App(4)), [4, 3, 2].map(Id::App));
        let mail = closed.behind(Id::App(4)).expect("a stack");
        let mut opened = laid(&list, std::slice::from_ref(&mail));
        assert_eq!(opened.cards.len(), 4);
        // Out from behind the cover: the first in its place, the others below
        // it as its stack showed.
        opened.glides(&closed, SPRING, at(0));
        opened.stand(0.0, at(0));
        assert_eq!(y(&opened, 0), y(&closed, 0));
        assert_eq!(opened.cards[1].lies.rect.x, OUT + NARROWER);
        assert!(opened.cards[1].lies.seen.h <= PEEK);
        opened.stand(0.0, at(5000));
        assert!(!opened.moving());
        assert_eq!(opened.cards[2].lies.rect.x, OUT);
        // The cross takes the one alone, and the rest stays open.
        assert_eq!(opened.with(Id::App(3)), [Id::App(3)]);
        list.take(Id::App(4));
        assert_eq!(laid(&list, &[mail]).cards.len(), 3);
    }

    #[test]
    fn what_came_quietly_has_a_cover_even_alone() {
        let mut list = list(&[(1, "chat")]);
        for (id, app) in [(2, "mail"), (3, "chat"), (4, "mail")] {
            list.add(Note {
                quiet: true,
                ..note(id, app, None)
            });
        }
        let quiet = Sheet::new(words, &list, &[], ROOM, None, 0);
        let notice = &quiet.cards[0].note.notice;
        assert_eq!(notice.text, "mail, chat");
        assert_eq!(notice.origin.as_deref(), Some("3 Notifications"));
        assert_eq!(quiet.behind(Id::App(4)), Some(Stack::Quiet));
        list.take(Id::App(2));
        list.take(Id::App(3));
        let alone = Sheet::new(words, &list, &[], ROOM, None, 0);
        assert_eq!(alone.behind(Id::App(4)), Some(Stack::Quiet));
        assert_eq!(alone.cards.len(), 2);
    }

    #[test]
    fn a_short_list_does_not_scroll() {
        for n in 0..=6 {
            let sheet = sheet(&vec![60.0; n]);
            assert_eq!((sheet.scrolls(), sheet.seen().count()), (0.0, n));
        }
    }

    #[test]
    fn a_long_list_stays_in_its_window() {
        let mut sheet = sheet(&[66.0, 102.0, 85.0].repeat(5));
        assert!(sheet.scrolls() > 0.0);
        for points in 0..=sheet.scrolls() as u32 {
            sheet.stand(points.into(), at(0));
            for c in sheet.seen() {
                assert!(c.lies.glass.y + c.lies.glass.h <= ROOM as f32);
            }
        }
        assert_eq!(sheet.cards[14].lies.waits, 0.0);
        // A rest begins with a whole card, the last is the end.
        assert_eq!(sheet.rest(0.0, 1), f64::from(66.0 + GAP));
        assert_eq!(sheet.rest(40.0, 0), f64::from(66.0 + GAP));
        assert_eq!(sheet.rest(0.0, -3), 0.0);
    }

    #[test]
    fn past_its_ends_it_follows_the_fingers_less_and_less() {
        let sheet = sheet(&[60.0; 20]);
        let ends = sheet.scrolls();
        assert_eq!(sheet.pulled(100.0), 100.0);
        for past in [10.0, 100.0, 5000.0] {
            let by = -sheet.pulled(-past);
            assert!(by > 0.0 && by < past && by < BAND, "{past}: {by}");
            assert!((sheet.pulled(ends + past) - ends - by).abs() < 1e-9);
        }
    }

    #[test]
    fn a_press_finds_what_is_seen() {
        let mut sheet = sheet(&[60.0; 12]);
        let x = f64::from(OUT + WIDTH / 2.0);
        let first = f64::from(TOP + 30.0);
        assert_eq!(sheet.hit((x, first)), Some(Hit::Card(Id::App(0))));
        let below = f64::from(sheet.ends() - 2.0);
        assert_eq!(sheet.hit((x, below)), Some(Hit::Waiting));
        assert!(!sheet.below((x, below)));
        assert!(sheet.below((x, below + 40.0)));
        sheet.stand(sheet.rest(0.0, 1), at(0));
        assert_eq!(sheet.hit((x, first)), Some(Hit::Card(Id::App(1))));
    }

    #[test]
    fn buttons_open_below_a_card_and_push_the_others_down() {
        let mut sheet = sheet(&[60.0; 12]);
        let whole = |s: &Sheet| s.cards.iter().filter(|c| c.lies.waits == 0.0).count();
        let (rests, lie) = (whole(&sheet), y(&sheet, 5));
        for (n, i) in (0..).zip([0, 4, rests as u32 - 1]) {
            sheet.opens(
                Some(Id::App(i)),
                &mut Motion::new(0.0, 0.4),
                SPRING,
                at(5000 * n),
            );
            let pushed = if i < 5 { BUTTONS } else { 0.0 };
            sheet.stand(0.0, at(5000 * n + 4999));
            assert!(!sheet.moving());
            assert_eq!(y(&sheet, 5), lie + pushed);
            assert_eq!(whole(&sheet), rests, "{i}");
        }
        let id = Id::App(rests as u32 - 1);
        let card = sheet.cards[rests - 1].card();
        let r = cards::buttons(card, 1)[0];
        let on = (f64::from(r.x + 5.0), f64::from(r.y + 5.0));
        assert_eq!(sheet.hit(on), Some(Hit::Button(id, 0)));
        // At its end it stays there, the last one's open.
        let mut end = super::tests::sheet(&[60.0; 12]);
        let ends = end.scrolls();
        end.opens(
            Some(Id::App(11)),
            &mut Motion::new(ends, 0.4),
            SPRING,
            at(0),
        );
        end.stand(ends, at(5000));
        assert_eq!((end.scrolls(), end.cards[11].lies.waits), (ends, 0.0));
        // Nothing jumps as they close.
        sheet.opens(None, &mut Motion::new(0.0, 0.4), SPRING, at(15_000));
        sheet.stand(0.0, at(15_000));
        assert_eq!(sheet.cards[rests - 1].lies.rect.h, 60.0 + BUTTONS);
    }

    #[test]
    fn one_that_goes_leaves_the_others_where_they_were_and_they_close_up() {
        let apps: Vec<(u32, String)> = (0..20).map(|i| (i, format!("app{i}"))).collect();
        let apps: Vec<(u32, &str)> = apps.iter().map(|(i, a)| (*i, &**a)).collect();
        let mut list = list(&apps);
        let mut before = Sheet::new(words, &list, &[], ROOM, None, 0);
        let scrolled = before.rest(0.0, 4);
        before.stand(scrolled, at(0));
        // Above what is seen: nothing moves.
        list.take(Id::App(19));
        let mut after = Sheet::new(words, &list, &[], ROOM, Some(&before), 0);
        let to = after.follows(&before, scrolled);
        assert_eq!(to, after.rest(0.0, 3));
        after.stand(to, at(0));
        assert_eq!(y(&after, 5), y(&before, 6));
        // Of those seen: the next one is still in its place.
        list.take(Id::App(14));
        let mut last = Sheet::new(words, &list, &[], ROOM, Some(&after), 0);
        let to = last.follows(&after, to);
        last.stand(to, at(0));
        last.glides(&after, SPRING, at(0));
        last.stand(to, at(0));
        assert_eq!(last.cards[4].ids, after.cards[5].ids);
        assert_eq!(y(&last, 4), y(&after, 5));
        assert!(last.moving());
    }

    #[test]
    fn the_list_comes_down_to_its_places() {
        let sheet = sheet(&[60.0; 3]);
        assert_eq!(sheet.comes(0, 0.0), (0.0, -DROP));
        // Whole and in place at the end, the first before the last.
        assert_eq!([0, 1, 2].map(|i| sheet.comes(i, 1.0)), [(1.0, 0.0); 3]);
        assert!(sheet.comes(0, 0.5).0 > sheet.comes(2, 0.5).0);
    }
}

//! The notifications as the shell keeps and draws them (ADR 0040): the list,
//! newest first and in memory alone, and a card for each – on the screen as
//! it comes, and in the list below the clock. What moves and what a press
//! does is `shell::notes`.

use std::hash::{DefaultHasher, Hash, Hasher};

use beize_systemd::notify::Notice;
use beize_ui::button::{self, Kind, Look};
use beize_ui::card::{
    self, Column, ICON, ICON_GAP, LINE_GAP, Lies, NARROWER, PADDING, PADDING_RIGHT, PEEK, PEEKS,
};
pub use beize_ui::card::{GAP, Icon, WIDTH};
use beize_ui::menu::fitted;
use beize_ui::{
    Appearance, Color, Density, Family, Glass, GlassShape, Rect, Scene, Shadow, Style, Text, tokens,
};

const LINES: usize = 2;
/// The buttons below it, with the space above them.
pub const BUTTONS: f32 = 12.0 + button::HEIGHT;
/// The cross at a card's corner, and how far it stands out.
const CROSS: f32 = 24.0;
const CROSS_SYMBOL: u32 = 12;
pub const OUT: f32 = 8.0;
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
/// little after the one above it.
const DROP: f32 = 20.0;
const AFTER: f32 = 0.2;
/// The menu bar above it.
const BAR: f32 = 32.0;
const HEAD_GAP: f32 = 10.0;
/// Where the first card lies.
const TOP: f32 = GAP + HEAD + HEAD_GAP;
const EMPTY: f32 = 76.0;
/// Cards that lie there whole at once; the others wait below them, and the
/// wheel or two fingers bring them, as on the lock screen.
const AT_ONCE: usize = 5;
/// Scrolled this far above the first's place, one is gone: before it comes
/// to the heading.
const FADE: f32 = 16.0;

/// Kept of one app, and of all.
const OF_ONE: usize = 20;
const OF_ALL: usize = 200;

/// Whose a notification is: an app's, by the number it got, or Beize's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Id {
    App(u32),
    Own(Own),
}

/// What Beize says itself (ADR 0040 §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Own {
    /// An update has waited for days.
    Update,
    /// The last one did not start.
    FellBack,
    /// The computer started without its firewall.
    Firewall,
    /// This app was ended, the memory was full (`full_memory`).
    Memory(u64),
}

/// `app`, called `name`, was ended because the memory was full.
pub fn full_memory(app: String, name: &str, icon: Icon, at: u64) -> Note {
    let mut which = DefaultHasher::new();
    app.hash(&mut which);
    Note {
        id: Id::Own(Own::Memory(which.finish())),
        app: Some(app),
        icon,
        notice: Notice {
            title: format!("{name} was closed"),
            text: "It needed more memory than this computer has.".to_owned(),
            ..Notice::default()
        },
        at,
        stays: false,
    }
}

/// The button of Beize's own that asks for a restart; any other closes it.
pub const RESTART: &str = "restart";

impl Own {
    /// It, about `version` where that has one, come at `at`; an app's end
    /// has more to say (`full_memory`).
    pub fn note(self, version: &str, at: u64) -> Note {
        let restart = (RESTART, "Restart…");
        let (symbol, title, text, buttons, stays) = match self {
            Own::Update => (
                "arrow-circle-down-fill",
                "Update waiting",
                format!("Beize {version} has been ready for {WAITS} days."),
                vec![("later", "Later"), restart],
                false,
            ),
            Own::FellBack => (
                "warning-fill",
                "The update did not start",
                format!("Beize {version} did not start. The version before runs again."),
                vec![],
                true,
            ),
            Own::Firewall | Own::Memory(_) => (
                "shield-warning-fill",
                "The firewall is off",
                "It did not start. A restart usually brings it back.".to_owned(),
                vec![restart],
                true,
            ),
        };
        let owned = |(key, label): (&str, &str)| (key.to_owned(), label.to_owned());
        Note {
            id: Id::Own(self),
            app: None,
            icon: Icon::Symbol(symbol),
            notice: Notice {
                title: title.to_owned(),
                text,
                buttons: buttons.into_iter().map(owned).collect(),
                ..Notice::default()
            },
            at,
            stays,
        }
    }
}

/// How many days an update waits before Beize says so, and says so again.
const WAITS: u64 = 3;

/// Since when the version that is ready has waited, and whether it is time to
/// say so.
#[derive(Default)]
pub struct Waiting(Option<(String, u64)>);

impl Waiting {
    /// `ready` waits, at `now`: the version, each time it is time.
    pub fn due(&mut self, ready: Option<&str>, now: u64) -> Option<String> {
        let version = ready?;
        match &mut self.0 {
            Some((of, since)) if of == version => {
                let due = now.saturating_sub(*since) >= WAITS * 86_400;
                if due {
                    *since = now;
                }
                due.then(|| version.to_owned())
            }
            other => {
                *other = Some((version.to_owned(), now));
                None
            }
        }
    }
}

/// The app or web page whose notifications lie in one stack.
pub type Stack = (Option<String>, Option<String>);

impl Note {
    /// The stack it lies in; Beize's own each stand by themselves.
    pub fn stack(&self) -> Option<Stack> {
        let origin = self.notice.origin.clone();
        matches!(self.id, Id::App(_)).then(|| (self.app.clone(), origin))
    }

    /// Whose it is, as the lock screen hears it
    /// (`beize_shell_v1.set_lock_notes`).
    pub fn lock_name(&self) -> &str {
        match (self.id, &self.app) {
            (Id::Own(_), _) => "beize",
            (_, app) => app.as_deref().unwrap_or("-"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Note {
    pub id: Id,
    /// The app's id, none for Beize's own and a program of no app.
    pub app: Option<String>,
    pub icon: Icon,
    pub notice: Notice,
    /// When it came, in seconds after 1970.
    pub at: u64,
    /// It stays on the screen until it is closed: Beize's own alone may.
    pub stays: bool,
}

/// The notifications there are, newest first.
#[derive(Default)]
pub struct List(Vec<Note>);

impl List {
    /// Takes `note`, in place of the one with its id; the ids of those that
    /// no longer have room. What Beize says itself stays: no app pushes it out.
    pub fn add(&mut self, note: Note) -> Vec<Id> {
        self.0.retain(|n| n.id != note.id);
        let app = note.app.clone();
        self.0.insert(0, note);
        let (mut of_it, mut of_all, mut gone) = (0, 0, Vec::new());
        self.0.retain(|n| {
            if matches!(n.id, Id::Own(_)) {
                return true;
            }
            of_it += usize::from(n.app == app);
            of_all += 1;
            let room = of_all <= OF_ALL && (n.app != app || of_it <= OF_ONE);
            if !room {
                gone.push(n.id);
            }
            room
        });
        gone
    }

    pub fn take(&mut self, id: Id) -> Option<Note> {
        let at = self.0.iter().position(|n| n.id == id)?;
        Some(self.0.remove(at))
    }

    /// Those of `ids` that are still there, the newest first.
    pub fn of(&self, ids: &[Id]) -> impl Iterator<Item = &Note> {
        self.0.iter().filter(|n| ids.contains(&n.id))
    }

    pub fn take_all(&mut self) -> Vec<Note> {
        std::mem::take(&mut self.0)
    }

    /// Those of one app or web page together, the newest first.
    fn stacks(&self) -> Vec<Vec<&Note>> {
        let mut stacks: Vec<Vec<&Note>> = Vec::new();
        for note in &self.0 {
            let same = |other: &Note| {
                let stack = note.stack();
                stack.is_some() && stack == other.stack()
            };
            match stacks.iter_mut().find(|s| same(s[0])) {
                Some(stack) => stack.push(note),
                None => stacks.push(vec![note]),
            }
        }
        stacks
    }
}

/// How long ago `at` was, or on which day.
pub fn when(at: u64, now: u64) -> String {
    match now.saturating_sub(at) / 60 {
        0 => "now".to_owned(),
        minutes @ 1..60 => format!("{minutes} min"),
        minutes @ 60..1440 => format!("{} h", minutes / 60),
        _ => crate::clock::at(at, c"%a").unwrap_or_default(),
    }
}

fn style(size: f32, weight: f32, color: Color) -> Style {
    Style {
        family: Family::Sans,
        size,
        weight,
        color,
    }
}

/// `line` as far as it fits into `LINES` lines of `room`.
fn clamped(text: &mut Text, line: &str, style: &Style, room: f32) -> String {
    let mut fits = |line: &str| text.layout(line, style, Some(room)).len() <= LINES;
    if fits(line) {
        return line.to_owned();
    }
    let ends: Vec<usize> = line.char_indices().map(|(at, _)| at).collect();
    let cut = |letters: usize| line[..ends[letters]].trim_end().to_owned() + "…";
    let (mut fit, mut over) = (0, ends.len());
    while over - fit > 1 {
        let middle = usize::midpoint(fit, over);
        if fits(&cut(middle)) {
            fit = middle;
        } else {
            over = middle;
        }
    }
    cut(fit)
}

/// A card's words, cut to it, and how high it is without its buttons. Cutting
/// them is most of the work of a card: they are kept, not cut in each frame.
#[derive(Clone)]
pub struct Words {
    title: String,
    when: String,
    text: String,
    below: String,
    pub height: f32,
}

impl Words {
    /// As they are at `now`: its time goes on.
    pub fn keep_up(&mut self, text: &mut Text, note: &Note, more: usize, now: u64) {
        if self.when != when(note.at, now) {
            *self = words(text, note, more, now);
        }
    }
}

/// The words of `note`, on top of `more` of its stack, at `now`.
pub fn words(text: &mut Text, note: &Note, more: usize, now: u64) -> Words {
    let ink = tokens::LIGHT.ink;
    let (large, bold, small) = (
        style(tokens::TEXT, tokens::REGULAR, ink),
        style(tokens::TEXT, tokens::SEMIBOLD, ink),
        style(tokens::TEXT_SMALL, tokens::REGULAR, ink),
    );
    let room = WIDTH - PADDING - ICON as f32 - ICON_GAP - PADDING_RIGHT;
    let when = when(note.at, now);
    let beside = text.layout(&when, &small, None).width() + 8.0;
    let title = fitted(text, &note.notice.title, &bold, room - beside);
    let body = clamped(text, &note.notice.text, &large, room);
    let mut below = note.notice.origin.clone().unwrap_or_default();
    if more > 0 {
        if !below.is_empty() {
            below.push_str(" · ");
        }
        below.push_str(&card::count(more + 1));
    }
    let below = fitted(text, &below, &small, room);
    let mut height = text.layout(&title, &bold, None).height();
    if !body.is_empty() {
        height += LINE_GAP + text.layout(&body, &large, Some(room)).height();
    }
    if !below.is_empty() {
        height += LINE_GAP + text.layout(&below, &small, None).height();
    }
    Words {
        title,
        when,
        text: body,
        below,
        height: 2.0 * PADDING + height.max(ICON as f32).ceil(),
    }
}

/// Where the buttons of a card of `count` lie, `rect` without them.
pub fn buttons(rect: Rect, count: usize) -> Vec<Rect> {
    let room = rect.w - PADDING - PADDING_RIGHT;
    let w = (room - (count.max(1) - 1) as f32 * button::SPACE) / count.max(1) as f32;
    (0..count)
        .map(|i| Rect {
            x: rect.x + PADDING + i as f32 * (w + button::SPACE),
            y: rect.y + rect.h - PADDING + (BUTTONS - button::HEIGHT),
            w,
            h: button::HEIGHT,
        })
        .collect()
}

/// The cross at the corner of the card at `rect`.
pub fn cross(rect: Rect) -> Rect {
    Rect {
        x: rect.x - OUT,
        y: rect.y - OUT,
        w: CROSS,
        h: CROSS,
    }
}

/// How a card shows: the button held, if one is; how far its buttons and the
/// cross have come.
#[derive(Clone, Copy, Default)]
pub struct Shows {
    pub held: Option<usize>,
    pub buttons: f32,
    pub cross: f32,
}

/// Draws `note` with its `words` at `rect`, which is without its buttons.
pub fn card(
    scene: &mut Scene,
    text: &mut Text,
    (note, words): (&Note, &Words),
    rect: Rect,
    shows: Shows,
    appearance: Appearance,
) {
    let p = tokens::palette(appearance);
    let icon_y = rect.y + ((rect.h - ICON as f32) / 2.0).round();
    note.icon.draw(scene, rect.x + PADDING, icon_y);
    let x = rect.x + PADDING + ICON as f32 + ICON_GAP;
    let right = rect.x + rect.w - PADDING_RIGHT;
    let small = style(tokens::TEXT_SMALL, tokens::REGULAR, p.ink_secondary);
    let title = style(tokens::TEXT, tokens::SEMIBOLD, p.ink);
    let title = text.layout(&words.title, &title, None);
    let body = style(tokens::TEXT, tokens::REGULAR, p.ink);
    let body = text.layout(&words.text, &body, Some(right - x));
    let below = text.layout(&words.below, &small, None);
    let mut high = title.height();
    if !words.text.is_empty() {
        high += LINE_GAP + body.height();
    }
    if !words.below.is_empty() {
        high += LINE_GAP + below.height();
    }
    let mut y = rect.y + ((rect.h - high) / 2.0).round();
    scene.text(&title, x, y);
    let when = text.layout(&words.when, &small, None);
    let level = (title.height() - when.height()).round();
    scene.text(&when, (right - when.width()).round(), y + level);
    y += title.height() + LINE_GAP;
    if !words.text.is_empty() {
        scene.text(&body, x, y.round());
        y += body.height() + LINE_GAP;
    }
    if !words.below.is_empty() {
        scene.text(&below, x, y.round());
    }
    if shows.buttons > 0.0 {
        let start = scene.len();
        let labels = &note.notice.buttons;
        for (i, (at, (_, label))) in buttons(rect, labels.len())
            .into_iter()
            .zip(labels)
            .enumerate()
        {
            let look = if shows.held == Some(i) {
                Look::Held
            } else {
                Look::Rest
            };
            let label = fitted(
                text,
                label,
                &style(tokens::TEXT, tokens::MEDIUM, p.ink),
                at.w - 24.0,
            );
            button::push(scene, text, at, &label, Kind::Neutral, look, appearance);
        }
        scene.fade_since(start, shows.buttons);
    }
    if shows.cross > 0.0 {
        let start = scene.len();
        let at = cross(rect);
        let (fill, dark) = match appearance {
            Appearance::Light => (Color::rgb(0xf4f4f4), 90),
            Appearance::Dark => (Color::rgb(0x4a4a4a), 120),
        };
        let black = Color {
            a: dark,
            ..Color::rgb(0)
        };
        scene.shadow(at, CROSS / 2.0, 1.0, 2.5, black);
        scene.rounded(at, CROSS / 2.0, fill);
        let to = (CROSS - CROSS_SYMBOL as f32) / 2.0;
        scene.symbol("x-bold", at.x + to, at.y + to, CROSS_SYMBOL, p.ink);
        scene.fade_since(start, shows.cross);
    }
}

/// What the lock screen hears of notifications from `apps`, the newest first:
/// a line for each app, how many came and its id, never what they say
/// (`beize_shell_v1.set_lock_notes`).
pub fn lock_notes<'a>(apps: impl Iterator<Item = &'a str>) -> String {
    let mut came: Vec<(&str, usize)> = Vec::new();
    for app in apps {
        match came.iter_mut().find(|(of, _)| *of == app) {
            Some((_, many)) => *many += 1,
            None => came.push((app, 1)),
        }
    }
    let lines = came.iter().map(|(app, many)| format!("{many} {app}\n"));
    lines.collect()
}

/// What a press in the list is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    ClearAll,
    /// The card itself, and whether it is a stack's.
    Card(Id, bool),
    Cross(Id),
    /// One that waits below the others.
    Waiting,
}

/// How far a stack shows below its top card, with `more` in it.
fn stacked(more: usize) -> f32 {
    more.min(PEEKS) as f32 * PEEK
}

/// The list as laid out: where each stack's top card lies.
pub struct Sheet {
    pub size: (u32, u32),
    cards: Vec<Laid>,
    column: Column,
}

struct Laid {
    note: Note,
    /// Those of its stack below it.
    below: Vec<Id>,
    more: usize,
    words: Words,
    /// Its text's, not its stack's: opened, its notes stand by themselves.
    opened: bool,
}

impl Sheet {
    /// `opened` is the stack that is opened, if one is; `before` the list as
    /// it was laid out.
    pub fn new(
        text: &mut Text,
        list: &List,
        opened: Option<&Stack>,
        before: Option<&Sheet>,
    ) -> Sheet {
        let mut rows: Vec<(&Note, Vec<Id>, bool)> = Vec::new();
        for stack in list.stacks() {
            if stack.len() > 1 && opened.is_some() && stack[0].stack().as_ref() == opened {
                rows.extend(stack.iter().map(|&n| (n, Vec::new(), true)));
            } else {
                let below = stack[1..].iter().map(|n| n.id).collect();
                rows.push((stack[0], below, false));
            }
        }
        let laid = rows.into_iter().map(|(note, below, opened)| {
            let more = below.len();
            let same = |c: &&Laid| {
                c.note.id == note.id
                    && c.more == more
                    && c.note.at == note.at
                    && c.note.notice == note.notice
            };
            let known = before.and_then(|b| b.cards.iter().find(same));
            Laid {
                words: known.map_or_else(
                    || words(text, note, more, note.at),
                    |known| known.words.clone(),
                ),
                note: note.clone(),
                below,
                more,
                opened,
            }
        });
        Sheet::of(laid.collect())
    }

    fn of(cards: Vec<Laid>) -> Sheet {
        let high: Vec<(f32, f32)> = cards
            .iter()
            .map(|c| (c.words.height, stacked(c.more)))
            .collect();
        let whole = high.iter().take(AT_ONCE);
        let ends = whole.fold(TOP - GAP, |y, (h, stack)| y + GAP + h + stack);
        // Below the last whole one its stack shows, or those that wait.
        let last = cards.get(..AT_ONCE).unwrap_or(&cards).last();
        let below = last.map_or(0.0, |c| stacked(c.more));
        let room = if cards.len() > AT_ONCE {
            stacked(PEEKS)
        } else {
            below
        };
        let size = if cards.is_empty() {
            TOP + EMPTY
        } else {
            ends - below + room
        };
        Sheet {
            size: ((OUT + WIDTH) as u32, size.ceil() as u32),
            cards,
            column: Column {
                x: OUT,
                top: TOP,
                bottom: ends - below,
                fade: FADE,
                cards: high,
            },
        }
    }

    /// How far it scrolls, in cards.
    pub fn scrolls(&self) -> f64 {
        self.column.last() as f64
    }

    /// `points` on from `scrolled`, as fingers go.
    pub fn on(&self, scrolled: f64, points: f64) -> f64 {
        self.column.on(scrolled as f32, points as f32).into()
    }

    /// Which card `id`'s is, from above.
    pub fn index(&self, id: Id) -> Option<usize> {
        self.cards.iter().position(|c| c.note.id == id)
    }

    /// The first card of `stack`.
    pub fn index_of(&self, stack: &Stack) -> Option<usize> {
        let of_it = |c: &Laid| c.note.stack().as_ref() == Some(stack);
        self.cards.iter().position(of_it)
    }

    /// How far to scroll from the top to see card `i` whole.
    pub fn shows(&self, i: usize) -> f64 {
        let whole = self.column.lie(0.0).get(i).is_none_or(|l| l.waits == 0.0);
        let to = if whole { 0.0 } else { i as f64 };
        to.min(self.scrolls())
    }

    /// The cards' times go on.
    pub fn keep_up(&mut self, text: &mut Text, now: u64) {
        for card in &mut self.cards {
            card.words.keep_up(text, &card.note, card.more, now);
        }
    }

    /// Those that are seen, `scrolled` so far.
    fn lie(&self, scrolled: f64) -> Vec<(&Laid, Lies)> {
        let lie = self.cards.iter().zip(self.column.lie(scrolled as f32));
        lie.filter(|(_, l)| l.shows > 0.0).collect()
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

    /// What is at `at`, `scrolled` so far.
    pub fn hit(&self, at: (f64, f64), scrolled: f64) -> Option<Hit> {
        if !self.cards.is_empty() && button::holds(Sheet::clear_all(), at) {
            return Some(Hit::ClearAll);
        }
        let lie = self.lie(scrolled);
        let mut whole = lie.iter().filter(|(_, l)| l.waits == 0.0);
        if let Some((card, _)) = whole
            .clone()
            .find(|(_, l)| button::holds(cross(l.rect), at))
        {
            return Some(Hit::Cross(card.note.id));
        }
        if let Some((card, _)) = whole.find(|(_, l)| button::holds(l.rect, at)) {
            return Some(Hit::Card(card.note.id, card.more > 0));
        }
        let mut waits = lie.iter().filter(|(_, l)| l.waits > 0.0);
        waits
            .any(|(_, l)| button::holds(l.glass, at))
            .then_some(Hit::Waiting)
    }

    /// `id` and those of the stack it is on top of: they go with it
    /// (`Hit::Cross`).
    pub fn with(&self, id: Id) -> Vec<Id> {
        let below = self.cards.iter().find(|c| c.note.id == id);
        let below = below.into_iter().flat_map(|c| c.below.iter().copied());
        [id].into_iter().chain(below).collect()
    }

    /// How far the `i`th card seen has come, 0 to 1, and how far above its
    /// place it is, the list `open` so far.
    fn comes(&self, i: usize, open: f32) -> (f32, f32) {
        // Those that wait come with the last.
        let last = self.cards.len().min(AT_ONCE).saturating_sub(1);
        let (i, last) = (i.min(last), last as f32);
        let there = (open * (1.0 + AFTER * last) - AFTER * i as f32).clamp(0.0, 1.0);
        (there, ((there - 1.0) * DROP).round())
    }

    pub fn glass(&self, open: f32, scrolled: f64) -> Glass {
        let radius = tokens::RADIUS_SURFACE;
        let mut shapes = Vec::new();
        // Those below first, each a little of it seen.
        for (i, (card, lies)) in self.lie(scrolled).into_iter().enumerate().rev() {
            let (there, above) = self.comes(i, open);
            let mut push = |rect: Rect, shows: f32| {
                let rect = Rect {
                    y: rect.y + above,
                    ..rect
                };
                shapes.push(GlassShape {
                    opacity: there * shows,
                    ..GlassShape::new(rect, radius, true)
                });
            };
            // Its stack's, once it has come up itself.
            if lies.waits == 0.0 {
                for below in (1..=card.more.min(PEEKS)).rev() {
                    let by = below as f32;
                    let rect = Rect {
                        x: lies.rect.x + by * NARROWER,
                        y: lies.rect.y + by * PEEK,
                        w: lies.rect.w - 2.0 * by * NARROWER,
                        h: lies.rect.h,
                    };
                    push(rect, lies.shows);
                }
            }
            push(lies.glass, lies.shows);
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
                    h: self.size.1 as f32 + BAR,
                },
                SHADE,
            )),
        }
    }

    /// `over` is what the pointer is on.
    pub fn draw(
        &self,
        text: &mut Text,
        over: Option<Hit>,
        (open, scrolled): (f32, f64),
        appearance: Appearance,
    ) -> Scene {
        let p = tokens::palette(appearance);
        let mut scene = Scene::new();
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w: self.size.0 as f32,
            h: self.size.1 as f32,
        });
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
        for (i, (laid, lies)) in self.lie(scrolled).into_iter().enumerate() {
            let (there, above) = self.comes(i, open);
            let start = scene.len();
            let id = laid.note.id;
            let on = matches!(over, Some(Hit::Card(o, _) | Hit::Cross(o)) if o == id);
            let shows = Shows {
                cross: if on { 1.0 } else { 0.0 },
                ..Shows::default()
            };
            let what = (&laid.note, &laid.words);
            let lower = |rect: Rect| Rect {
                y: rect.y + above,
                ..rect
            };
            // Nothing of one that waits whole can be read.
            if lies.waits >= 1.0 {
                continue;
            }
            card(&mut scene, text, what, lower(lies.rect), shows, appearance);
            if lies.waits > 0.0 {
                scene.cut_since(start, lower(lies.seen));
            }
            if there * lies.shows < 1.0 {
                scene.fade_since(start, there * lies.shows);
            }
        }
        scene
    }

    /// Where to press, for the log and the tests: each whole card's app,
    /// whether it is a stack, and its middle; and how many wait.
    pub fn places(&self, scrolled: f64) -> String {
        let lie = self.lie(scrolled);
        let whole = lie.iter().filter(|(_, l)| l.waits == 0.0);
        let cards = whole.clone().map(|(c, l)| {
            let app = c.note.app.as_deref().unwrap_or("-");
            let stack = match (c.more, c.opened) {
                (0, false) => String::new(),
                (0, true) => " opened".to_owned(),
                (more, _) => format!(" +{more}"),
            };
            let (x, y) = (l.rect.x + l.rect.w / 2.0, l.rect.y + l.rect.h / 2.0);
            format!("{app}{stack} {},{}", x as i32, y as i32)
        });
        let mut all: Vec<String> = cards.collect();
        let all_lie = self.column.lie(scrolled as f32);
        match all_lie.iter().filter(|l| l.waits > 0.0).count() {
            0 => {}
            waits => all.push(format!("{waits} wait")),
        }
        format!("{}: {}", self.size.0, all.join(" | "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u32, app: &str, origin: Option<&str>) -> Note {
        Note {
            id: Id::App(id),
            app: Some(app.to_owned()),
            icon: Icon::Symbol("app-window-fill"),
            notice: Notice {
                title: format!("Title {id}"),
                text: "Some text".to_owned(),
                origin: origin.map(str::to_owned),
                ..Notice::default()
            },
            at: 0,
            stays: false,
        }
    }

    fn ids(list: &List) -> Vec<Id> {
        list.0.iter().map(|n| n.id).collect()
    }

    #[test]
    fn an_app_keeps_its_last_and_leaves_the_others_theirs() {
        let mut list = List::default();
        assert!(list.add(note(1000, "quiet", None)).is_empty());
        for id in 0..OF_ONE as u32 {
            assert!(list.add(note(id, "loud", None)).is_empty());
        }
        assert_eq!(list.add(note(500, "loud", None)), [Id::App(0)]);
        assert!(ids(&list).contains(&Id::App(1000)));
        // The same again: in its place, nothing more.
        assert!(list.add(note(500, "loud", None)).is_empty());
        assert_eq!(ids(&list)[0], Id::App(500));
        assert_eq!(list.0.len(), OF_ONE + 1);
    }

    #[test]
    fn no_app_pushes_out_what_beize_says() {
        let mut list = List::default();
        list.add(Own::Firewall.note("", 0));
        for id in 0..=OF_ONE as u32 {
            let mut one = note(id, "", None);
            // A program of no app, as Beize's own is of none.
            one.app = None;
            list.add(one);
        }
        for id in 0..2 * OF_ALL as u32 {
            list.add(note(1000 + id, &format!("app{id}"), None));
        }
        assert!(ids(&list).contains(&Id::Own(Own::Firewall)));
        assert_eq!(list.0.len(), OF_ALL + 1);
    }

    #[test]
    fn two_apps_ended_for_memory_are_both_said() {
        let mut list = List::default();
        for app in ["mail", "music", "mail"] {
            let icon = Icon::Symbol("app-window-fill");
            list.add(full_memory(app.to_owned(), app, icon, 0));
        }
        assert_eq!(list.0.len(), 2);
    }

    #[test]
    fn an_opened_stack_stays_open_without_its_top_one() {
        let Ok(mut text) = Text::new() else {
            return;
        };
        let mut list = List::default();
        for id in 0..4 {
            list.add(note(id, "mail", None));
        }
        let stack = list.0[0].stack();
        let sheet = Sheet::new(&mut text, &list, stack.as_ref(), None);
        assert_eq!(sheet.cards.len(), 4);
        list.take(Id::App(3));
        let sheet = Sheet::new(&mut text, &list, stack.as_ref(), Some(&sheet));
        assert_eq!(sheet.cards.len(), 3);
        // The cross takes the one alone.
        assert_eq!(sheet.with(Id::App(2)), [Id::App(2)]);
    }

    #[test]
    fn stacks_are_of_an_app_and_of_a_page() {
        let mut list = List::default();
        for (id, app, origin) in [
            (1, "brave", Some("a.example")),
            (2, "brave", Some("b.example")),
            (3, "brave", Some("a.example")),
            (4, "terminal", None),
        ] {
            list.add(note(id, app, origin));
        }
        let stacks: Vec<Vec<Id>> = list
            .stacks()
            .iter()
            .map(|s| s.iter().map(|n| n.id).collect())
            .collect();
        assert_eq!(
            stacks,
            [
                vec![Id::App(4)],
                vec![Id::App(3), Id::App(1)],
                vec![Id::App(2)]
            ]
        );
    }

    #[test]
    fn an_update_is_spoken_of_after_days_and_not_each_minute() {
        const DAY: u64 = 86_400;
        let mut waiting = Waiting::default();
        assert_eq!(waiting.due(None, 0), None);
        assert_eq!(waiting.due(Some("0.6"), 100), None);
        assert_eq!(waiting.due(Some("0.6"), 100 + 3 * DAY - 1), None);
        let said = Some("0.6".to_owned());
        assert_eq!(waiting.due(Some("0.6"), 100 + 3 * DAY), said);
        assert_eq!(waiting.due(Some("0.6"), 160 + 3 * DAY), None);
        assert_eq!(waiting.due(Some("0.6"), 100 + 6 * DAY), said);
        // Another version waits anew.
        assert_eq!(waiting.due(Some("0.7"), 100 + 7 * DAY), None);
    }

    #[test]
    fn the_lock_screen_hears_of_each_app_once() {
        let said = |apps: &[&str]| lock_notes(apps.iter().copied());
        assert_eq!(said(&[]), "");
        assert_eq!(said(&["brave", "beize", "brave"]), "2 brave\n1 beize\n");
    }

    /// Cards as high as `high`, none a stack.
    fn sheet(high: &[f32]) -> Sheet {
        let laid = (0..).zip(high).map(|(id, &high)| Laid {
            note: note(id, "app", None),
            below: Vec::new(),
            more: 0,
            words: Words {
                title: String::new(),
                when: String::new(),
                text: String::new(),
                below: String::new(),
                height: high,
            },
            opened: false,
        });
        Sheet::of(laid.collect())
    }

    #[test]
    fn a_short_list_does_not_scroll() {
        for n in 0..=AT_ONCE {
            let sheet = sheet(&vec![60.0; n]);
            assert_eq!((sheet.scrolls(), sheet.on(0.0, 300.0)), (0.0, 0.0));
            assert_eq!(sheet.lie(0.0).len(), n);
        }
    }

    #[test]
    fn a_long_list_stays_in_its_window() {
        let sheet = sheet(&[66.0, 102.0, 66.0, 85.0, 66.0, 102.0, 66.0, 85.0]);
        assert!(sheet.scrolls() >= 3.0);
        for i in 0..=sheet.scrolls() as u32 {
            for (_, lies) in sheet.lie(i.into()) {
                assert!(lies.glass.y + lies.glass.h <= sheet.size.1 as f32);
            }
        }
        let last = sheet
            .lie(sheet.scrolls())
            .last()
            .map(|(c, l)| (c.note.id, l.waits));
        assert_eq!(last, Some((Id::App(7), 0.0)));
    }

    #[test]
    fn a_press_finds_what_is_seen() {
        let sheet = sheet(&[60.0; 7]);
        assert_eq!([0, 4, 5, 6].map(|i| sheet.shows(i)), [0.0, 0.0, 2.0, 2.0]);
        let x = f64::from(OUT + WIDTH / 2.0);
        let first = f64::from(TOP + 30.0);
        let card = |id| Some(Hit::Card(Id::App(id), false));
        assert_eq!(sheet.hit((x, first), 0.0), card(0));
        assert_eq!(sheet.hit((x, first), 1.0), card(1));
        let below = f64::from(sheet.column.bottom + 3.0);
        assert_eq!(sheet.hit((x, below), 0.0), Some(Hit::Waiting));
        assert_eq!(sheet.hit((x, below), sheet.scrolls()), None);
    }

    #[test]
    fn the_list_comes_down_to_its_places() {
        let sheet = sheet(&[60.0; 3]);
        assert_eq!(sheet.comes(0, 0.0), (0.0, -DROP));
        // Whole and in place at the end, the first before the last.
        assert_eq!([0, 1, 2].map(|i| sheet.comes(i, 1.0)), [(1.0, 0.0); 3]);
        assert!(sheet.comes(0, 0.5).0 > sheet.comes(2, 0.5).0);
    }

    #[test]
    fn says_how_long_ago() {
        let at = 1_000_000;
        assert_eq!(when(at, at + 59), "now");
        assert_eq!(when(at, at + 60), "1 min");
        assert_eq!(when(at, at + 3600 * 23), "23 h");
        // Set back meanwhile: not a time to come.
        assert_eq!(when(at, 0), "now");
        assert_eq!(when(at, at + 86_400 * 3).len(), 3);
    }
}

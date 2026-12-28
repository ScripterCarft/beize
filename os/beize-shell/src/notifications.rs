//! The notifications as the shell keeps and draws them (ADR 0040): the list,
//! newest first and in memory alone, and a card for each – on the screen as
//! it comes, and in the list below the clock. What moves and what a press
//! does is `shell::notes`.

use beize_systemd::notify::Notice;
use beize_ui::button::{self, Kind, Look};
pub use beize_ui::card::{GAP, Icon, WIDTH};
use beize_ui::card::{ICON, ICON_GAP, LINE_GAP, PADDING, PADDING_RIGHT};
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
/// A stack: how far each card below the top one shows, and is narrower.
const PEEK: f32 = 7.0;
const NARROWER: f32 = 12.0;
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
const EMPTY: f32 = 76.0;
/// Stacks shown at once; the wheel goes on from there.
const AT_ONCE: usize = 5;
const MORE: f32 = 26.0;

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
    /// An app was ended, the memory was full (`full_memory`).
    Memory,
}

/// `app`, called `name`, was ended because the memory was full.
pub fn full_memory(app: String, name: &str, icon: Icon, at: u64) -> Note {
    Note {
        id: Id::Own(Own::Memory),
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
            Own::Firewall | Own::Memory => (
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
    /// no longer have room.
    pub fn add(&mut self, note: Note) -> Vec<Id> {
        self.0.retain(|n| n.id != note.id);
        let app = note.app.clone();
        self.0.insert(0, note);
        let (mut of_it, mut of_all, mut gone) = (0, 0, Vec::new());
        self.0.retain(|n| {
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
                matches!((note.id, other.id), (Id::App(_), Id::App(_)))
                    && note.app == other.app
                    && note.notice.origin == other.notice.origin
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

/// A card's words, cut to it, and how high it is without its buttons.
struct Words {
    title: String,
    when: String,
    text: String,
    below: String,
    height: f32,
}

fn words(text: &mut Text, note: &Note, more: usize, now: u64) -> Words {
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
        below.push_str(&format!("{more} more"));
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

/// How high `note`'s card is without its buttons.
pub fn height(text: &mut Text, note: &Note) -> f32 {
    words(text, note, 0, note.at).height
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

/// Draws `note` at `rect`, which is without its buttons.
pub fn card(
    scene: &mut Scene,
    text: &mut Text,
    (note, more, now): (&Note, usize, u64),
    rect: Rect,
    shows: Shows,
    appearance: Appearance,
) {
    let p = tokens::palette(appearance);
    let words = words(text, note, more, now);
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
    More,
}

/// The list as laid out: where each stack's top card lies.
pub struct Sheet {
    pub size: (u32, u32),
    cards: Vec<Laid>,
    /// Stacks before the first shown, and after the last.
    pub first: usize,
    after: usize,
    empty: bool,
    /// How wide the capsule with how many follow is.
    follow: f32,
}

struct Laid {
    note: Note,
    /// Those of its stack below it.
    below: Vec<Id>,
    more: usize,
    rect: Rect,
    /// Its text's, not its stack's: opened, its notes stand by themselves.
    opened: bool,
}

impl Sheet {
    /// `opened` names a note of the stack that is opened, if one is; `first`
    /// is how many stacks the wheel went past.
    pub fn new(text: &mut Text, list: &List, opened: Option<Id>, first: usize) -> Sheet {
        let mut rows: Vec<(&Note, Vec<Id>, bool)> = Vec::new();
        for stack in list.stacks() {
            if stack.len() > 1 && stack.iter().any(|n| Some(n.id) == opened) {
                rows.extend(stack.iter().map(|&n| (n, Vec::new(), true)));
            } else {
                let below = stack[1..].iter().map(|n| n.id).collect();
                rows.push((stack[0], below, false));
            }
        }
        let first = first.min(rows.len().saturating_sub(AT_ONCE));
        let after = rows.len().saturating_sub(first + AT_ONCE);
        let mut y = GAP + HEAD + HEAD_GAP;
        let mut cards = Vec::new();
        for (note, below, opened) in rows.into_iter().skip(first).take(AT_ONCE) {
            let more = below.len();
            let rect = Rect {
                x: OUT,
                y,
                w: WIDTH,
                h: words(text, note, more, note.at).height,
            };
            y += rect.h + more.min(2) as f32 * PEEK + GAP;
            cards.push(Laid {
                note: note.clone(),
                below,
                more,
                rect,
                opened,
            });
        }
        let empty = cards.is_empty();
        let bottom = match (empty, after) {
            (true, _) => y + EMPTY,
            (false, 0) => y - GAP,
            (false, _) => y + MORE,
        };
        let look = style(tokens::TEXT_SMALL, tokens::MEDIUM, tokens::LIGHT.ink);
        let follow = text.layout(&format!("{after} more"), &look, None);
        let follow = (follow.width() + 2.0 * GAP).ceil();
        Sheet {
            follow,
            size: ((OUT + WIDTH) as u32, bottom.ceil() as u32),
            cards,
            first,
            after,
            empty,
        }
    }

    fn clear_all() -> Rect {
        Rect {
            x: OUT + WIDTH - HEAD,
            y: GAP,
            w: HEAD,
            h: HEAD,
        }
    }

    fn nothing(&self) -> Rect {
        Rect {
            x: OUT,
            y: GAP + HEAD + HEAD_GAP,
            w: WIDTH,
            h: EMPTY,
        }
    }

    fn more(&self) -> Rect {
        Rect {
            x: OUT + ((WIDTH - self.follow) / 2.0).round(),
            y: self.size.1 as f32 - MORE,
            w: self.follow,
            h: MORE,
        }
    }

    /// Where it takes the pointer: beside that, a press closes it.
    pub fn input(&self) -> Vec<Rect> {
        let mut rects = vec![Rect {
            x: 0.0,
            y: 0.0,
            w: self.size.0 as f32,
            h: GAP + HEAD + HEAD_GAP,
        }];
        rects.extend(self.cards.iter().map(|c| Rect {
            x: 0.0,
            y: c.rect.y - OUT,
            w: self.size.0 as f32,
            h: c.rect.h + OUT + GAP,
        }));
        if self.empty {
            rects.push(self.nothing());
        }
        if self.after > 0 {
            rects.push(self.more());
        }
        rects
    }

    pub fn hit(&self, at: (f64, f64)) -> Option<Hit> {
        if !self.empty && button::holds(Sheet::clear_all(), at) {
            return Some(Hit::ClearAll);
        }
        if self.after > 0 && button::holds(self.more(), at) {
            return Some(Hit::More);
        }
        let over = |c: &&Laid| button::holds(cross(c.rect), at);
        if let Some(card) = self.cards.iter().find(over) {
            return Some(Hit::Cross(card.note.id));
        }
        let on = |c: &&Laid| button::holds(c.rect, at);
        let card = self.cards.iter().find(on)?;
        Some(Hit::Card(card.note.id, card.more > 0))
    }

    /// `id` and those of the stack it is on top of: they go with it
    /// (`Hit::Cross`).
    pub fn with(&self, id: Id) -> Vec<Id> {
        let below = self.cards.iter().find(|c| c.note.id == id);
        let below = below.into_iter().flat_map(|c| c.below.iter().copied());
        [id].into_iter().chain(below).collect()
    }

    /// How far card `i` has come, 0 to 1, and how far above its place it is,
    /// the list `open` so far.
    fn comes(&self, i: usize, open: f32) -> (f32, f32) {
        let last = self.cards.len().saturating_sub(1) as f32;
        let there = (open * (1.0 + AFTER * last) - AFTER * i as f32).clamp(0.0, 1.0);
        (there, ((there - 1.0) * DROP).round())
    }

    pub fn glass(&self, open: f32) -> Glass {
        let radius = tokens::RADIUS_SURFACE;
        let mut shapes = Vec::new();
        if self.empty {
            shapes.push(GlassShape::new(self.nothing(), radius, true));
        } else {
            shapes.push(GlassShape::new(Sheet::clear_all(), HEAD / 2.0, true));
        }
        if self.after > 0 {
            let more = self.more();
            shapes.push(GlassShape::new(more, more.h / 2.0, true));
        }
        for (i, card) in self.cards.iter().enumerate() {
            let (there, above) = self.comes(i, open);
            let mut push = |rect: Rect| {
                shapes.push(GlassShape {
                    opacity: there,
                    ..GlassShape::new(rect, radius, true)
                });
            };
            // Those below first, each a little of it seen.
            for below in (1..=card.more.min(2)).rev() {
                let by = below as f32;
                let rect = Rect {
                    x: card.rect.x + by * NARROWER,
                    y: card.rect.y + above + by * PEEK,
                    w: card.rect.w - 2.0 * by * NARROWER,
                    h: card.rect.h,
                };
                push(rect);
            }
            push(Rect {
                y: card.rect.y + above,
                ..card.rect
            });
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
        (now, open): (u64, f32),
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
        if self.empty {
            let r = self.nothing();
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
        for (i, laid) in self.cards.iter().enumerate() {
            let (there, above) = self.comes(i, open);
            let start = scene.len();
            let id = laid.note.id;
            let on = matches!(over, Some(Hit::Card(o, _) | Hit::Cross(o)) if o == id);
            let shows = Shows {
                cross: if on { 1.0 } else { 0.0 },
                ..Shows::default()
            };
            let what = (&laid.note, laid.more, now);
            let rect = Rect {
                y: laid.rect.y + above,
                ..laid.rect
            };
            card(&mut scene, text, what, rect, shows, appearance);
            if there < 1.0 {
                scene.fade_since(start, there);
            }
        }
        if self.after > 0 {
            let r = self.more();
            let more = style(tokens::TEXT_SMALL, tokens::MEDIUM, p.ink);
            let more = text.layout(&format!("{} more", self.after), &more, None);
            let x = (r.x + (r.w - more.width()) / 2.0).round();
            let y = (r.y + (r.h - more.height()) / 2.0).round();
            scene.text(&more, x, y);
        }
        scene
    }

    /// Where to press, for the log and the tests: each card's app, whether
    /// it is a stack, and its middle.
    pub fn places(&self) -> String {
        let cards = self.cards.iter().map(|c| {
            let app = c.note.app.as_deref().unwrap_or("-");
            let stack = match (c.more, c.opened) {
                (0, false) => String::new(),
                (0, true) => " opened".to_owned(),
                (more, _) => format!(" +{more}"),
            };
            let (x, y) = (c.rect.x + c.rect.w / 2.0, c.rect.y + c.rect.h / 2.0);
            format!("{app}{stack} {},{}", x as i32, y as i32)
        });
        let all: Vec<String> = cards.collect();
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

    #[test]
    fn the_list_comes_down_to_its_places() {
        let laid = |id| Laid {
            note: note(id, "app", None),
            below: Vec::new(),
            more: 0,
            rect: Sheet::clear_all(),
            opened: false,
        };
        let sheet = Sheet {
            follow: 0.0,
            size: (0, 0),
            cards: (0..3).map(laid).collect(),
            first: 0,
            after: 0,
            empty: false,
        };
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

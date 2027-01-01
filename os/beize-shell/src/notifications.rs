//! The notifications as the shell keeps and draws them (ADR 0040): newest
//! first and in memory alone, and a card for each – on the screen as it comes
//! (`shell::notes`), and in the list below the clock (`sheet`).

use std::hash::{DefaultHasher, Hash, Hasher};

use beize_app_client::Right;
use beize_systemd::notify::Notice;
use beize_ui::button::{self, Kind, Look};
pub use beize_ui::card::{GAP, Icon, WIDTH};
use beize_ui::card::{ICON, ICON_GAP, LINE_GAP, PADDING, PADDING_RIGHT};
use beize_ui::field::Field;
use beize_ui::menu::fitted;
use beize_ui::{Appearance, Color, Family, Rect, Scene, Style, Text, tokens};

const LINES: usize = 2;
/// The width of its text.
const ROOM: f32 = WIDTH - PADDING - ICON as f32 - ICON_GAP - PADDING_RIGHT;
/// The buttons below it, with the space above them.
pub const BUTTONS: f32 = 12.0 + button::HEIGHT;
/// The cross at a card's corner, and how far it stands out.
const CROSS: f32 = 24.0;
pub const CROSS_SYMBOL: u32 = 12;
pub const OUT: f32 = 8.0;
/// On a stack's cover it says that all of them go (macOS): so wide, and its
/// words.
const CLEAR_ALL: f32 = 88.0;
const CLEARS_ALL: &str = "Clear All";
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
    /// The last one runs since this start.
    Updated,
    /// The last one did not start.
    FellBack,
    /// The computer started without its firewall.
    Firewall,
    /// This app was ended, the memory was full (`full_memory`).
    Memory(u64),
    /// What the person let this app do could not be kept (`answer_lost`).
    Answer(u64),
    /// This app may not hear or film, and wanted to (`was_refused`).
    Refused(u64),
    /// This app did not get what was copied (`paste_needs_keys`).
    Paste(u64),
}

/// `app`, called `name`, was ended because the memory was full.
pub fn full_memory(app: String, name: &str, icon: Icon, at: u64) -> Note {
    let title = format!("{name} was closed");
    let text = "It needed more memory than this computer has.".to_owned();
    about(Own::Memory, app, icon, title, text, at)
}

/// What the person said about `right` for `app`, called `name`, could not be
/// kept.
pub fn answer_lost(app: String, right: Right, name: &str, icon: Icon, at: u64) -> Note {
    let title = "Your choice was not saved".to_owned();
    let text = format!(
        "For the {} and {name} it holds until you log out.",
        right.name()
    );
    about(Own::Answer, app, icon, title, text, at)
}

/// `app`, called `name`, wanted `right` and may not, which it does not say itself. No
/// button that allows it: it would come whenever the app likes, under a click meant
/// for something else.
pub fn was_refused(app: String, right: Right, name: &str, icon: Icon, at: u64) -> Note {
    // Short, as a card cuts it: what it is about is never cut off.
    let title = match right {
        Right::Microphone => "Microphone not allowed",
        Right::Camera => "Camera not allowed",
    };
    let text = format!("To let {name} use it, right-click its icon in the dock.");
    about(Own::Refused, app, icon, title.to_owned(), text, at)
}

/// `app`, called `name`, asked for what was copied without the keys that
/// paste.
pub fn paste_needs_keys(app: String, name: &str, icon: Icon, at: u64) -> Note {
    let title = "Press Ctrl+V to paste".to_owned();
    let text = format!("{name} gets what you copied only when you press the keys.");
    about(Own::Paste, app, icon, title, text, at)
}

fn about(
    own: impl Fn(u64) -> Own,
    app: String,
    icon: Icon,
    title: String,
    text: String,
    at: u64,
) -> Note {
    let mut which = DefaultHasher::new();
    (&app, &title, &text).hash(&mut which);
    Note {
        id: Id::Own(own(which.finish())),
        app: Some(app),
        name: OWN.to_owned(),
        icon,
        quiet: false,
        notice: Notice {
            title,
            text,
            ..Notice::default()
        },
        at,
        stays: false,
    }
}

/// Whose Beize's own are.
const OWN: &str = "Beize";

/// The button of Beize's own that asks for a restart; any other closes it.
pub const RESTART: &str = "restart";

impl Own {
    /// It, about `version` where that has one, come at `at`; an app's end
    /// has more to say (`about`).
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
            Own::Updated => (
                "check-circle-fill",
                "Beize was updated",
                format!("This computer now runs version {version}."),
                vec![],
                false,
            ),
            Own::FellBack => (
                "warning-fill",
                "The update did not start",
                format!("Beize {version} did not start. The version before runs again."),
                vec![],
                true,
            ),
            Own::Firewall | Own::Memory(_) | Own::Answer(_) | Own::Refused(_) | Own::Paste(_) => (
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
            name: OWN.to_owned(),
            icon: Icon::Symbol(symbol),
            quiet: false,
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

/// What lies in the list as one, below a cover once there are several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stack {
    /// All that came while Do Not Disturb is on, below a cover even alone: it
    /// says why nothing showed (iOS).
    Quiet,
    /// Of an app, or of a web page in it.
    Of(Option<String>, Option<String>),
}

impl Note {
    /// The stack it lies in; Beize's own each stand by themselves.
    pub fn stack(&self) -> Option<Stack> {
        if self.quiet {
            return Some(Stack::Quiet);
        }
        let origin = self.notice.origin.clone();
        matches!(self.id, Id::App(_)).then(|| Stack::Of(self.app.clone(), origin))
    }

    /// The app or the web page it is from.
    pub fn from(&self) -> &str {
        self.notice.origin.as_deref().unwrap_or(&self.name)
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
    /// As people know it.
    pub name: String,
    pub icon: Icon,
    pub notice: Notice,
    /// It came while Do Not Disturb was on, which still is.
    pub quiet: bool,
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

    /// Do Not Disturb is off: what came meanwhile lies with its app's.
    pub fn heard(&mut self) {
        for note in &mut self.0 {
            note.quiet = false;
        }
    }

    /// Those that lie as one together, the newest first.
    pub fn stacks(&self) -> Vec<Vec<&Note>> {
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

/// How long ago `at` was; before today, on which day and at what time.
pub fn when(at: u64, now: u64) -> String {
    use crate::clock;
    let minutes = now.saturating_sub(at) / 60;
    let days = clock::day(now)
        .zip(clock::day(at))
        .map_or(0, |(a, b)| a - b);
    let time = |format| clock::at(at, format).unwrap_or_default();
    match (minutes, days) {
        (0, _) => "now".to_owned(),
        (1..60, _) => format!("{minutes} min"),
        (_, ..=0) => format!("{} h", minutes / 60),
        (_, 1) => time(c"Yesterday, %H:%M"),
        (_, 2..7) => time(c"%a %H:%M"),
        _ => time(c"%-d %b %H:%M"),
    }
}

pub fn style(size: f32, weight: f32, color: Color) -> Style {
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
    /// None, on a card as `high`.
    #[cfg(test)]
    pub fn high(high: f32) -> Words {
        Words {
            title: String::new(),
            when: String::new(),
            text: String::new(),
            below: String::new(),
            height: high,
        }
    }

    /// As they are at `now`: its time goes on, and leaves the title its room.
    pub fn keep_up(&mut self, text: &mut Text, note: &Note, now: u64) {
        let when = when(note.at, now);
        if self.when != when {
            self.title = titled(text, note, &when);
            self.when = when;
        }
    }
}

/// The title of `note`, cut to its room beside `when`.
fn titled(text: &mut Text, note: &Note, when: &str) -> String {
    let ink = tokens::LIGHT.ink;
    let small = style(tokens::TEXT_SMALL, tokens::REGULAR, ink);
    let bold = style(tokens::TEXT, tokens::SEMIBOLD, ink);
    let beside = text.layout(when, &small, None).width() + 8.0;
    fitted(text, &note.notice.title, &bold, ROOM - beside)
}

/// The words of `note` at `now`; a stack's cover has no time.
pub fn words(text: &mut Text, note: &Note, now: Option<u64>) -> Words {
    let ink = tokens::LIGHT.ink;
    let (large, bold, small) = (
        style(tokens::TEXT, tokens::REGULAR, ink),
        style(tokens::TEXT, tokens::SEMIBOLD, ink),
        style(tokens::TEXT_SMALL, tokens::REGULAR, ink),
    );
    let room = ROOM;
    let when = now.map_or(String::new(), |now| when(note.at, now));
    let title = titled(text, note, &when);
    let body = clamped(text, &note.notice.text, &large, room);
    let below = note.notice.origin.as_deref().unwrap_or_default();
    let below = fitted(text, below, &small, room);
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

/// Where an answer is typed, in place of the buttons.
pub fn field_at(rect: Rect) -> Rect {
    buttons(rect, 1)[0]
}

/// The cross at the corner of the card at `rect`, or of a stack's `cover`.
pub fn cross(rect: Rect, cover: bool) -> Rect {
    Rect {
        x: rect.x - OUT,
        y: rect.y - OUT,
        w: if cover { CLEAR_ALL } else { CROSS },
        h: CROSS,
    }
}

/// How a card shows: the button held, if one is; how far its buttons and the
/// cross have come.
#[derive(Clone, Copy, Default)]
pub struct Shows<'a> {
    pub held: Option<usize>,
    /// In place of its buttons the field for an answer, and whether it has
    /// the keyboard.
    pub field: Option<(&'a Field, bool)>,
    pub buttons: f32,
    pub cross: f32,
    /// It is a stack's cover.
    pub cover: bool,
}

/// Draws `note` with its `words` at `rect`, which is without its buttons.
pub fn card(
    scene: &mut Scene,
    text: &mut Text,
    (note, words): (&Note, &Words),
    rect: Rect,
    shows: Shows<'_>,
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
    // Its lines stay as they are while it is narrower, behind others.
    let body = text.layout(&words.text, &body, Some(ROOM));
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
        let mut labels = &note.notice.buttons[..];
        if let Some((field, focused)) = shows.field {
            labels = &[];
            let at = field_at(rect);
            field.draw(scene, text, at, appearance, focused, false, None);
        }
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
        let at = cross(rect, shows.cover);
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
        if shows.cover {
            let words = style(tokens::TEXT_SMALL, tokens::MEDIUM, p.ink);
            let words = text.layout(CLEARS_ALL, &words, None);
            let y = at.y + (CROSS - words.height()) / 2.0;
            scene.text(&words, at.x + CROSS, y.round());
        }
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

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn note(id: u32, app: &str, origin: Option<&str>) -> Note {
        Note {
            id: Id::App(id),
            app: Some(app.to_owned()),
            name: app.to_owned(),
            quiet: false,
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

    #[test]
    fn a_call_refused_both_says_both() {
        let icon = || Icon::Symbol("app-window-fill");
        let id = |right| was_refused("brave".to_owned(), right, "Brave", icon(), 0).id;
        assert_ne!(id(Right::Microphone), id(Right::Camera));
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
    fn what_came_quietly_lies_as_one_until_it_is_heard() {
        let mut list = List::default();
        for (id, app, quiet) in [(1, "mail", false), (2, "chat", true), (3, "mail", true)] {
            list.add(Note {
                quiet,
                ..note(id, app, None)
            });
        }
        let stacks = |list: &List| -> Vec<Vec<Id>> {
            let ids = |s: &Vec<&Note>| s.iter().map(|n| n.id).collect();
            list.stacks().iter().map(ids).collect()
        };
        let [one, two, three] = [1, 2, 3].map(Id::App);
        assert_eq!(stacks(&list), [vec![three, two], vec![one]]);
        list.heard();
        assert_eq!(stacks(&list), [vec![three, one], vec![two]]);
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
    fn says_how_long_ago() {
        let at = 1_000_000;
        assert_eq!(when(at, at + 59), "now");
        assert_eq!(when(at, at + 60), "1 min");
        // Set back meanwhile: not a time to come.
        assert_eq!(when(at, 0), "now");
        // From a day's first second on, wherever this runs.
        let day = crate::clock::day(at).expect("a local day");
        let midnight = (at..)
            .step_by(60)
            .find(|&t| crate::clock::day(t) != Some(day));
        let midnight = midnight.expect("the next day") / 60 * 60;
        let of = |at: u64, now: u64| when(midnight + at, midnight + now);
        assert_eq!(of(60, 3600 * 23), "22 h");
        assert_eq!(of(3600 * 21, 3600 * 26), "Yesterday, 21:00");
        // An hour is not over: not yet a matter of days.
        assert_eq!(of(3600 * 24 - 60, 3600 * 24 + 60), "2 min");
        let days_ago = of(3600 * 17 + 1800, 86_400 * 4);
        assert!(
            days_ago.ends_with(" 17:30") && days_ago.len() == 9,
            "{days_ago}"
        );
        let long_ago = of(3600 * 17, 86_400 * 9);
        assert!(long_ago.ends_with(" Jan 17:00"), "{long_ago}");
    }
}

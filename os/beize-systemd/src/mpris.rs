//! The media players of the session (MPRIS, `org.mpris.MediaPlayer2.*` on
//! the session bus; ADR 0035 §5): what the one Beize shows plays, and its
//! buttons. A model without a surface, as `bluez`.
//!
//! A player is an app's connection that owns such a name – some own two
//! (VLC: `.vlc` and `.vlc.instance123`), and are still one player. They are
//! followed by their names (`NameOwnerChanged`, `arg0namespace`) and never
//! activated. The matches stand before the names are listed, and the
//! broker's messages arrive in the order it sent them, so nothing is missed
//! between. A player's properties are read once (`GetAll`, to its unique
//! name), then kept by its `PropertiesChanged`: MPRIS has no ObjectManager,
//! so `follow` does not fit. A player that says only that a property is no
//! longer what it was (`invalidated`) is read again.
//!
//! Shown is the player that last began to play, as macOS' Now Playing: it
//! stays while paused, so the buttons never change under the pointer;
//! stopped, it plays nothing, and the one before it shows.
//!
//! What a player says is any app's – a web page's title –: only what is
//! shown is kept, in one line and cut to `LONGEST`.

use std::os::fd::BorrowedFd;
use std::time::Duration;

use super::bus::{Bus, Event, Signal, Value, Wait};

const BROKER: (&str, &str, &str) = (
    "org.freedesktop.DBus",
    "/org/freedesktop/DBus",
    "org.freedesktop.DBus",
);
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// The namespace of the players' names, and the interface of the app.
const MPRIS: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PATH: &str = "/org/mpris/MediaPlayer2";

/// The characters kept of a title or name: more than a tile ever shows.
const LONGEST: usize = 200;
/// The players followed at most; the session's apps are few, and one that
/// takes names without end fills nothing.
const PLAYERS: usize = 32;

/// Whether a player plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Playback {
    Playing,
    Paused,
    #[default]
    Stopped,
}

/// A button of the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
}

impl Press {
    /// The method of the player's interface.
    fn method(self) -> &'static str {
        match self {
            Press::PlayPause => "PlayPause",
            Press::Play => "Play",
            Press::Pause => "Pause",
            Press::Stop => "Stop",
            Press::Next => "Next",
            Press::Previous => "Previous",
        }
    }
}

/// A player: what is shown of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Player {
    /// Its connection's unique name.
    owner: String,
    /// The MPRIS names it owns.
    names: Vec<String>,
    /// When it last began to play, as a count; 0: not since it was seen.
    began: u64,
    /// The app's name, and its desktop file's id.
    pub identity: String,
    pub desktop_entry: Option<String>,
    pub playback: Playback,
    pub title: String,
    pub artist: String,
    can_control: bool,
    can_play: bool,
    can_pause: bool,
    can_next: bool,
    can_previous: bool,
}

impl Player {
    fn new(owner: &str) -> Player {
        Player {
            owner: owner.to_owned(),
            // As the specification has it: a player that does not say may
            // be controlled.
            can_control: true,
            ..Player::default()
        }
    }

    /// Whether `press` does something.
    pub fn can(&self, press: Press) -> bool {
        self.can_control
            && match press {
                Press::PlayPause if self.playback == Playback::Playing => self.can_pause,
                Press::PlayPause | Press::Play => self.can_play,
                Press::Pause => self.can_pause,
                Press::Stop => true,
                Press::Next => self.can_next,
                Press::Previous => self.can_previous,
            }
    }

    /// One of its properties; whether something shown changed.
    fn property(&mut self, interface: &str, name: &str, value: &Value) -> bool {
        let flag = || value.as_bool().unwrap_or(false);
        let text = || value.as_str().map(one_line).unwrap_or_default();
        match (interface, name) {
            (MPRIS, "Identity") => replace(&mut self.identity, text()),
            (MPRIS, "DesktopEntry") => replace(
                &mut self.desktop_entry,
                Some(text()).filter(|t| !t.is_empty()),
            ),
            (PLAYER, "PlaybackStatus") => replace(
                &mut self.playback,
                match value.as_str() {
                    Some("Playing") => Playback::Playing,
                    Some("Paused") => Playback::Paused,
                    _ => Playback::Stopped,
                },
            ),
            (PLAYER, "Metadata") => {
                let title = value.get("xesam:title").and_then(Value::as_str);
                // A list; some players say one string.
                let artist = value.get("xesam:artist").map(|a| match a.as_str() {
                    Some(one) => one.to_owned(),
                    None => a.str_list().join(", "),
                });
                let title = replace(&mut self.title, title.map(one_line).unwrap_or_default());
                let artist = artist.as_deref().map(one_line).unwrap_or_default();
                replace(&mut self.artist, artist) || title
            }
            (PLAYER, "CanControl") => replace(&mut self.can_control, flag()),
            (PLAYER, "CanPlay") => replace(&mut self.can_play, flag()),
            (PLAYER, "CanPause") => replace(&mut self.can_pause, flag()),
            (PLAYER, "CanGoNext") => replace(&mut self.can_next, flag()),
            (PLAYER, "CanGoPrevious") => replace(&mut self.can_previous, flag()),
            _ => false,
        }
    }
}

/// Whether what is shown depends on the property: read again when a player
/// says only that it changed.
fn shown(name: &str) -> bool {
    matches!(
        name,
        "Identity"
            | "DesktopEntry"
            | "PlaybackStatus"
            | "Metadata"
            | "CanControl"
            | "CanPlay"
            | "CanPause"
            | "CanGoNext"
            | "CanGoPrevious"
    )
}

/// `text` in one line, `LONGEST` characters at most.
fn one_line(text: &str) -> String {
    let line: String = text
        .chars()
        .take(LONGEST)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    line.trim().to_owned()
}

/// Sets `field` to `value`; whether it changed.
fn replace<T: PartialEq>(field: &mut T, value: T) -> bool {
    if *field == value {
        return false;
    }
    *field = value;
    true
}

/// The players, as the bus' signals change them: the model without the bus.
#[derive(Default)]
struct Players {
    players: Vec<Player>,
    /// Counts each time a player began to play.
    began: u64,
}

impl Players {
    fn player_mut(&mut self, owner: &str) -> Option<&mut Player> {
        self.players.iter_mut().find(|p| p.owner == owner)
    }

    /// The player shown.
    fn now(&self) -> Option<&Player> {
        self.players
            .iter()
            .filter(|p| p.playback != Playback::Stopped)
            .max_by_key(|p| p.began)
    }

    /// `name` has `owner` now, or none. The owner to read, if it is a new
    /// player; and whether a player went.
    fn named(&mut self, name: &str, owner: Option<&str>) -> (Option<String>, bool) {
        for player in &mut self.players {
            if Some(player.owner.as_str()) != owner {
                player.names.retain(|n| n != name);
            }
        }
        let before = self.players.len();
        self.players.retain(|p| !p.names.is_empty());
        let went = self.players.len() != before;
        let Some(owner) = owner else {
            return (None, went);
        };
        if let Some(player) = self.player_mut(owner) {
            if !player.names.iter().any(|n| n == name) {
                player.names.push(name.to_owned());
            }
            return (None, went);
        }
        if self.players.len() >= PLAYERS {
            return (None, went);
        }
        let mut player = Player::new(owner);
        player.names.push(name.to_owned());
        self.players.push(player);
        (Some(owner.to_owned()), went)
    }

    /// Properties of `interface` of the player `owner`; whether something
    /// shown changed.
    fn changed(&mut self, owner: &str, interface: &str, values: &Value) -> bool {
        let next = self.began + 1;
        let Some(player) = self.player_mut(owner) else {
            return false;
        };
        let played = player.playback == Playback::Playing;
        let mut changed = false;
        for (name, value) in values.entries() {
            changed |= player.property(interface, name.as_str().unwrap_or(""), value);
        }
        if !played && player.playback == Playback::Playing {
            player.began = next;
            self.began = next;
        }
        changed
    }
}

/// A call on its way, by what it is for.
#[derive(Debug)]
enum Call {
    Names,
    /// Who owns this name.
    Owner(String),
    /// A player's properties of an interface.
    Properties(String, &'static str),
    /// A button pressed.
    Press(&'static str),
}

/// The session's media players.
pub struct Mpris {
    bus: Bus,
    players: Players,
    calls: Vec<(u64, Call)>,
}

impl Mpris {
    /// On the session bus: the players' names followed.
    pub fn new() -> Result<Mpris, String> {
        let mut bus = Bus::session()?;
        for rule in [
            format!(
                "type='signal',sender='org.freedesktop.DBus',path='/org/freedesktop/DBus',\
                 interface='org.freedesktop.DBus',member='NameOwnerChanged',\
                 arg0namespace='{MPRIS}'"
            ),
            format!(
                "type='signal',path='{PATH}',interface='{PROPERTIES}',member='PropertiesChanged'"
            ),
        ] {
            bus.add_match(&rule)
                .map_err(|e| format!("following the media players: {e}"))?;
        }
        let mut mpris = Mpris {
            bus,
            players: Players::default(),
            calls: Vec::new(),
        };
        mpris.call(BROKER, "ListNames", &[], Call::Names);
        Ok(mpris)
    }

    /// The connection, to wait on until it can be read – and written,
    /// while `wants_write`.
    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.bus.fd()
    }

    pub fn wants_write(&self) -> bool {
        self.bus.wants_write()
    }

    /// When `process` must run even if nothing arrives.
    pub fn timeout(&self) -> Option<Duration> {
        self.bus.timeout()
    }

    /// The player to show: the last that began to play, unless it stopped.
    pub fn now(&self) -> Option<&Player> {
        self.players.now()
    }

    /// Presses a button of the player shown; whether it can.
    pub fn press(&mut self, press: Press) -> bool {
        let Some(player) = self.players.now().filter(|p| p.can(press)) else {
            return false;
        };
        let owner = player.owner.clone();
        let method = press.method();
        self.call((&owner, PATH, PLAYER), method, &[], Call::Press(method));
        true
    }

    /// Handles what arrived; whether the caller should look again. An
    /// error: the connection is gone.
    pub fn process(&mut self) -> Result<bool, String> {
        let arrived = self
            .bus
            .process()
            .map_err(|e| format!("the session bus: {e}"))?;
        let mut changed = false;
        for event in arrived {
            changed |= match event {
                Event::Signal(signal) => self.signal(&signal),
                Event::Reply { cookie, result } => {
                    let Some(i) = self.calls.iter().position(|(c, _)| *c == cookie) else {
                        continue;
                    };
                    let (_, call) = self.calls.swap_remove(i);
                    match result {
                        Ok(values) => self.replied(call, &values),
                        Err(e) => {
                            // A name or player gone meanwhile, too.
                            match call {
                                Call::Press(method) => tracing::info!("media: {method}: {e}"),
                                call => tracing::info!("media: {call:?}: {e}"),
                            }
                            false
                        }
                    }
                }
                Event::Call(_) => false,
            };
        }
        Ok(changed)
    }

    fn call(&mut self, to: (&str, &str, &str), member: &str, args: &[Value], call: Call) {
        match self.bus.call_async(to, member, args, Wait::Default) {
            Ok(cookie) => self.calls.push((cookie, call)),
            Err(e) => tracing::warn!("media: {member}: {e}"),
        }
    }

    fn signal(&mut self, signal: &Signal) -> bool {
        match (signal.member.as_str(), signal.args.as_slice()) {
            ("NameOwnerChanged", [name, _, owner]) => {
                let owner = owner.as_str().filter(|o| !o.is_empty());
                self.named(name.as_str().unwrap_or(""), owner)
            }
            ("PropertiesChanged", [interface, values, gone]) => {
                let interface = interface.as_str().unwrap_or("");
                let owner = signal.sender.as_str();
                let changed = self.players.changed(owner, interface, values);
                if gone.items().iter().filter_map(Value::as_str).any(shown)
                    && self.players.player_mut(owner).is_some()
                {
                    for wanted in [MPRIS, PLAYER] {
                        if wanted == interface {
                            self.read(owner, wanted);
                        }
                    }
                }
                changed
            }
            _ => false,
        }
    }

    fn replied(&mut self, call: Call, values: &[Value]) -> bool {
        match call {
            Call::Names => {
                let names = values.first().map(Value::str_list).unwrap_or_default();
                for name in names.into_iter().filter(|n| is_player(n)) {
                    let args = [Value::str(&name)];
                    self.call(BROKER, "GetNameOwner", &args, Call::Owner(name));
                }
                false
            }
            Call::Owner(name) => self.named(&name, values.first().and_then(Value::as_str)),
            Call::Properties(owner, interface) => values
                .first()
                .is_some_and(|values| self.players.changed(&owner, interface, values)),
            Call::Press(_) => false,
        }
    }

    /// `name` has `owner` now, or none: a new player is read.
    fn named(&mut self, name: &str, owner: Option<&str>) -> bool {
        if !is_player(name) {
            return false;
        }
        let (new, went) = self.players.named(name, owner);
        if let Some(owner) = new {
            for interface in [MPRIS, PLAYER] {
                self.read(&owner, interface);
            }
        }
        went
    }

    /// Asks the player `owner` for its properties of `interface`, unless
    /// that is under way: the reply still to come was sent after any
    /// signal that came before it, so it holds that too.
    fn read(&mut self, owner: &str, interface: &'static str) {
        let under_way = self
            .calls
            .iter()
            .any(|(_, c)| matches!(c, Call::Properties(o, i) if o == owner && *i == interface));
        if under_way {
            return;
        }
        self.call(
            (owner, PATH, PROPERTIES),
            "GetAll",
            &[Value::str(interface)],
            Call::Properties(owner.to_owned(), interface),
        );
    }
}

/// Whether a name on the bus is a media player's.
fn is_player(name: &str) -> bool {
    name.strip_prefix(MPRIS)
        .is_some_and(|rest| rest.starts_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VLC: &str = "org.mpris.MediaPlayer2.vlc";

    fn playing(status: &str) -> Value {
        Value::dict(vec![("PlaybackStatus", Value::str(status))])
    }

    fn shown_owner(players: &Players) -> Option<&str> {
        players.now().map(|p| p.owner.as_str())
    }

    #[test]
    fn the_one_that_last_began_to_play_shows_until_it_stops() {
        let mut players = Players::default();
        assert_eq!(
            players.named("org.mpris.MediaPlayer2.a", Some(":1.1")).0,
            Some(":1.1".into())
        );
        players.named("org.mpris.MediaPlayer2.b", Some(":1.2"));
        assert_eq!(shown_owner(&players), None);
        assert!(players.changed(":1.1", PLAYER, &playing("Playing")));
        assert_eq!(shown_owner(&players), Some(":1.1"));
        players.changed(":1.2", PLAYER, &playing("Playing"));
        assert_eq!(shown_owner(&players), Some(":1.2"));
        // Paused it stays, though the other plays; saying so again is no
        // new beginning.
        players.changed(":1.2", PLAYER, &playing("Paused"));
        assert!(!players.changed(":1.1", PLAYER, &playing("Playing")));
        assert_eq!(shown_owner(&players), Some(":1.2"));
        players.changed(":1.2", PLAYER, &playing("Stopped"));
        assert_eq!(shown_owner(&players), Some(":1.1"));
        assert_eq!(
            players.named("org.mpris.MediaPlayer2.a", None),
            (None, true)
        );
        assert_eq!(shown_owner(&players), None);
    }

    #[test]
    fn an_app_with_two_names_is_one_player() {
        let mut players = Players::default();
        let second = format!("{VLC}.instance7");
        assert_eq!(players.named(VLC, Some(":1.5")).0, Some(":1.5".into()));
        assert_eq!(players.named(&second, Some(":1.5")), (None, false));
        assert_eq!(players.players.len(), 1);
        assert_eq!(players.named(VLC, None), (None, false));
        assert_eq!(players.named(&second, None), (None, true));
    }

    #[test]
    fn a_name_that_changes_hands_is_the_new_owners() {
        let mut players = Players::default();
        players.named(VLC, Some(":1.5"));
        assert_eq!(
            players.named(VLC, Some(":1.6")),
            (Some(":1.6".into()), true)
        );
        assert_eq!(players.players.len(), 1);
        // The old one's late signal changes nothing.
        assert!(!players.changed(":1.5", PLAYER, &playing("Playing")));
    }

    #[test]
    fn what_a_player_says_is_one_short_line() {
        let mut player = Player::new(":1.1");
        let title = format!("a\nb\u{1b}{}", "x".repeat(100_000));
        let metadata = Value::dict(vec![
            ("xesam:title", Value::str(&title)),
            ("xesam:artist", Value::strs(&["One".into(), "Two".into()])),
            ("mpris:length", Value::I64(1)),
        ]);
        assert!(player.property(PLAYER, "Metadata", &metadata));
        assert!(player.title.starts_with("a b x"));
        assert!(player.title.chars().count() <= LONGEST);
        assert_eq!(player.artist, "One, Two");
        // Said again, nothing changed; gone, it is empty.
        assert!(!player.property(PLAYER, "Metadata", &metadata));
        assert!(player.property(PLAYER, "Metadata", &Value::dict(vec![])));
        assert_eq!((player.title.as_str(), player.artist.as_str()), ("", ""));
    }

    #[test]
    fn presses_what_the_player_can() {
        let mut player = Player::new(":1.1");
        assert!(!player.can(Press::PlayPause));
        player.property(PLAYER, "CanPause", &Value::Bool(true));
        player.property(PLAYER, "PlaybackStatus", &Value::str("Playing"));
        assert!(player.can(Press::PlayPause) && !player.can(Press::Next));
        // Paused it needs to play.
        player.property(PLAYER, "PlaybackStatus", &Value::str("Paused"));
        assert!(!player.can(Press::PlayPause));
        player.property(PLAYER, "CanControl", &Value::Bool(false));
        assert!(!player.can(Press::Pause));
    }

    #[test]
    fn only_mpris_names_are_players() {
        assert!(is_player(VLC));
        assert!(!is_player("org.mpris.MediaPlayer2"));
        assert!(!is_player("org.mpris.MediaPlayer2x.y"));
    }
}

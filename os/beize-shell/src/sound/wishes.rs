//! Which apps want to hear the microphone or to film (ADR 0039 §4).
//! WirePlumber's `scripts/beize/apps.lua` writes it into a metadata object only
//! the session sees: for each stream that wants to record `microphone.wish`, its
//! serial and the process of the app's sound server; for one that wants to film
//! `camera.wish`, its serial and the app. The answer goes back the same way. A
//! stream without one hears silence and sees nothing.

use std::collections::BTreeMap;

use beize_app_client::Right;

use super::pods::{Fields, int, message, pod_struct, string};

/// The metadata's name, and its interface in the registry.
const NAME: &str = "beize-apps";
pub(super) const METADATA: &str = "PipeWire:Interface:Metadata";
const VERSION_METADATA: i32 = 3;
const EVENT_PROPERTY: u8 = 0;
const SET_PROPERTY: u8 = 1;

/// Who has the stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Whose {
    /// The app with this sound server, as PipeWire says it, not the server.
    Server(u32),
    /// The app, as xdg-desktop-portal says it.
    App(String),
}

/// A stream that wants to record or film.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wish {
    /// No other stream ever has it, while another may get its number.
    pub serial: u64,
    pub right: Right,
    pub whose: Whose,
}

/// By the stream's number.
pub type Open = BTreeMap<u32, Wish>;

#[derive(Default)]
pub struct Wishes {
    /// The shell's id for the metadata, and its global one.
    bound: Option<(u32, u32)>,
    open: Open,
    /// The serials of the streams that were let, by their number: by this shell or
    /// one before it, for WirePlumber keeps that as long as the stream.
    let_in: BTreeMap<u32, u64>,
    changed: bool,
}

impl Wishes {
    /// Whether a metadata object with these properties is the one.
    pub fn is(properties: &[(String, String)]) -> bool {
        properties
            .iter()
            .any(|(key, value)| key == "metadata.name" && value == NAME)
    }

    pub fn bind(&mut self, object: u32, global: u32) {
        self.bound = Some((object, global));
        self.none();
    }

    pub const fn version() -> i32 {
        VERSION_METADATA
    }

    /// The global went: WirePlumber did, if it was this one.
    pub fn removed(&mut self, global: u32) {
        if self.bound.is_some_and(|(_, g)| g == global) {
            self.gone();
        }
    }

    pub fn gone(&mut self) {
        self.bound = None;
        self.none();
    }

    fn none(&mut self) {
        self.changed |= !self.open.is_empty();
        self.open.clear();
        self.let_in.clear();
    }

    /// Whether WirePlumber can be heard: else what is open is not known.
    pub fn known(&self) -> bool {
        self.bound.is_some()
    }

    /// Whether the stream was let have its `wish`.
    pub fn has(&self, stream: u32, wish: &Wish) -> bool {
        self.let_in.get(&stream) == Some(&wish.serial)
    }

    /// An event to the shell's `object`; whether it was for this.
    pub fn event(&mut self, object: u32, opcode: u8, fields: &mut Fields) -> bool {
        if self.bound.is_none_or(|(o, _)| o != object) {
            return false;
        }
        if opcode != EVENT_PROPERTY {
            return true;
        }
        let Some(stream) = fields.int() else {
            return true;
        };
        let (key, _, value) = (fields.string(), fields.string(), fields.string());
        if key.as_deref().is_none_or(|key| key.ends_with(".answer")) {
            let serial = value.as_deref().and_then(|v| v.strip_suffix(" allow"));
            match serial.and_then(|serial| serial.parse().ok()) {
                Some(serial) => self.let_in.insert(stream as u32, serial),
                None => self.let_in.remove(&(stream as u32)),
            };
        }
        // Without a key, all of the stream's went.
        let right = key.as_deref().map(wished);
        if right != Some(None) {
            let stream = stream as u32;
            let right = right.flatten();
            let now = right.and_then(|right| wish(right, value.as_deref()?));
            // A stream has one wish: another right's that goes is not it.
            let has = self.open.get(&stream);
            let other = now.is_none() && right.is_some() && has.map(|w| w.right) != right;
            if has != now.as_ref() && !other {
                self.changed = true;
                match now {
                    Some(wish) => self.open.insert(stream, wish),
                    None => self.open.remove(&stream),
                };
            }
        }
        true
    }

    /// All that are open, if that changed since asked.
    pub fn take(&mut self) -> Option<Open> {
        std::mem::take(&mut self.changed).then(|| self.open.clone())
    }

    /// The message that lets the stream have its `wish`, or ends it.
    pub fn answer(&self, stream: u32, wish: &Wish, allow: bool) -> Option<Vec<u8>> {
        let (object, _) = self.bound?;
        let answer = if allow { "allow" } else { "deny" };
        let mut out = Vec::new();
        message(
            &mut out,
            object,
            SET_PROPERTY,
            &pod_struct(|b| {
                int(b, stream as i32);
                string(b, &format!("{}.answer", wish.right.name()));
                string(b, "Spa:String");
                string(b, &format!("{} {answer}", wish.serial));
            }),
        );
        Some(out)
    }
}

/// The right a key of the metadata is a wish for.
fn wished(key: &str) -> Option<Right> {
    Right::named(key.strip_suffix(".wish")?)
}

fn wish(right: Right, value: &str) -> Option<Wish> {
    let (serial, whose) = value.split_once(' ')?;
    Some(Wish {
        serial: serial.parse().ok()?,
        right,
        whose: match right {
            Right::Microphone => Whose::Server(whose.parse().ok()?),
            Right::Camera => Whose::App(whose.to_owned()),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::pods::{NONE, next_message, pod};

    const WISH: &str = "microphone.wish";
    const ANSWER: &str = "microphone.answer";

    fn records(serial: u64) -> Wish {
        Wish {
            serial,
            right: Right::Microphone,
            whose: Whose::Server(500),
        }
    }

    fn said(wishes: &mut Wishes, stream: i32, key: Option<&str>, value: Option<&str>) {
        let body = pod_struct(|b| {
            int(b, stream);
            for text in [key, Some("Spa:String"), value] {
                match text {
                    Some(text) => string(b, text),
                    None => pod(b, NONE, &[]),
                }
            }
        });
        assert!(wishes.event(7, EVENT_PROPERTY, &mut Fields::of_struct(&body)));
    }

    #[test]
    fn a_stream_wants_to_record_until_it_goes() {
        let mut wishes = Wishes::default();
        wishes.bind(7, 40);
        assert_eq!(wishes.take(), None);
        said(&mut wishes, 80, Some(WISH), Some("1234 500"));
        assert_eq!(wishes.take(), Some(BTreeMap::from([(80, records(1234))])));
        // The answer is nobody's wish, nor the same said again.
        said(&mut wishes, 80, Some(ANSWER), Some("1234 allow"));
        said(&mut wishes, 80, Some(WISH), Some("1234 500"));
        assert_eq!(wishes.take(), None);
        // Let by a shell before this one, it has it still.
        assert!(wishes.has(80, &records(1234)) && !wishes.has(80, &records(1300)));
        said(&mut wishes, 80, Some(ANSWER), Some("1234 deny"));
        assert!(!wishes.has(80, &records(1234)));
        said(&mut wishes, 80, Some(ANSWER), Some("1234 allow"));
        said(&mut wishes, 80, Some(ANSWER), None);
        assert!(!wishes.has(80, &records(1234)));
        said(&mut wishes, 80, Some(WISH), None);
        assert_eq!(wishes.take(), Some(BTreeMap::new()));
        // Its number has another now.
        said(&mut wishes, 80, Some(WISH), Some("1300 500"));
        said(&mut wishes, 81, Some(WISH), Some("odd"));
        assert_eq!(wishes.take().map(|w| w[&80].serial), Some(1300));
        said(&mut wishes, 80, None, None);
        assert_eq!(wishes.take(), Some(BTreeMap::new()));
        // WirePlumber goes, and with it all that were open.
        said(&mut wishes, 80, Some(WISH), Some("1300 500"));
        wishes.removed(41);
        assert_eq!(wishes.take().map(|w| w.len()), Some(1));
        wishes.removed(40);
        assert_eq!(wishes.take().map(|w| w.len()), Some(0));
        assert_eq!(wishes.answer(80, &records(1300), true), None);
    }

    #[test]
    fn one_that_wants_to_film_says_which_app_it_is() {
        let mut wishes = Wishes::default();
        wishes.bind(7, 40);
        said(
            &mut wishes,
            90,
            Some("camera.wish"),
            Some("77 brave-origin"),
        );
        let films = Wish {
            serial: 77,
            right: Right::Camera,
            whose: Whose::App("brave-origin".into()),
        };
        // Nothing of the other right's changes it.
        said(&mut wishes, 90, Some(WISH), None);
        assert_eq!(wishes.take(), Some(BTreeMap::from([(90, films.clone())])));
        let out = wishes.answer(90, &films, true).unwrap();
        let (_, _, body, _) = next_message(&out).unwrap().unwrap();
        let mut fields = Fields::of_struct(body);
        assert_eq!(fields.int(), Some(90));
        assert_eq!(fields.string().as_deref(), Some("camera.answer"));
        said(&mut wishes, 90, Some("camera.wish"), None);
        assert_eq!(wishes.take(), Some(BTreeMap::new()));
    }

    #[test]
    fn an_answer_names_the_streams_serial() {
        let mut wishes = Wishes::default();
        wishes.bind(7, 40);
        for (allow, text) in [(true, "1234 allow"), (false, "1234 deny")] {
            let out = wishes.answer(80, &records(1234), allow).unwrap();
            let (id, opcode, body, _) = next_message(&out).unwrap().unwrap();
            assert_eq!((id, opcode), (7, SET_PROPERTY));
            let mut fields = Fields::of_struct(body);
            assert_eq!(fields.int(), Some(80));
            assert_eq!(fields.string().as_deref(), Some(ANSWER));
            assert_eq!(fields.string().as_deref(), Some("Spa:String"));
            assert_eq!(fields.string().as_deref(), Some(text));
        }
    }
}

//! Which apps want to hear the microphone (ADR 0039 §4). WirePlumber's
//! `scripts/beize/apps.lua` writes it into a metadata object only the session
//! sees: for each stream that wants to record `microphone.wish`, its serial
//! and the process of the app's sound server. The answer goes back the same
//! way. A stream without one hears silence.

use std::collections::BTreeMap;

use super::pods::{Fields, int, message, pod_struct, string};

/// The metadata's name, and its interface in the registry.
const NAME: &str = "beize-apps";
pub(super) const METADATA: &str = "PipeWire:Interface:Metadata";
const VERSION_METADATA: i32 = 3;
const EVENT_PROPERTY: u8 = 0;
const SET_PROPERTY: u8 = 1;

const WISH: &str = "microphone.wish";
const ANSWER: &str = "microphone.answer";

/// A stream that wants to record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wish {
    /// No other stream ever has it, while another may get its number.
    pub serial: u64,
    /// The app's sound server, as PipeWire says it, not the server.
    pub pid: u32,
}

/// By the stream's number.
pub type Open = BTreeMap<u32, Wish>;

#[derive(Default)]
pub(super) struct Wishes {
    /// The shell's id for the metadata, and its global one.
    bound: Option<(u32, u32)>,
    open: Open,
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
        // Without a key, all of the stream's went.
        if key.as_deref().is_none_or(|key| key == WISH) {
            let stream = stream as u32;
            let now = value.as_deref().and_then(wish);
            if self.open.get(&stream) != now.as_ref() {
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

    /// The message that lets the stream record, or ends it.
    pub fn answer(&self, stream: u32, serial: u64, allow: bool) -> Option<Vec<u8>> {
        let (object, _) = self.bound?;
        let answer = if allow { "allow" } else { "deny" };
        let mut out = Vec::new();
        message(
            &mut out,
            object,
            SET_PROPERTY,
            &pod_struct(|b| {
                int(b, stream as i32);
                string(b, ANSWER);
                string(b, "Spa:String");
                string(b, &format!("{serial} {answer}"));
            }),
        );
        Some(out)
    }
}

fn wish(value: &str) -> Option<Wish> {
    let (serial, pid) = value.split_once(' ')?;
    Some(Wish {
        serial: serial.parse().ok()?,
        pid: pid.parse().ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::pods::{NONE, next_message, pod};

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
        let wish = Wish {
            serial: 1234,
            pid: 500,
        };
        assert_eq!(wishes.take(), Some(BTreeMap::from([(80, wish)])));
        // The answer is nobody's wish, nor the same said again.
        said(&mut wishes, 80, Some(ANSWER), Some("1234 allow"));
        said(&mut wishes, 80, Some(WISH), Some("1234 500"));
        assert_eq!(wishes.take(), None);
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
        assert_eq!(wishes.answer(80, 1300, true), None);
    }

    #[test]
    fn an_answer_names_the_streams_serial() {
        let mut wishes = Wishes::default();
        wishes.bind(7, 40);
        for (allow, text) in [(true, "1234 allow"), (false, "1234 deny")] {
            let out = wishes.answer(80, 1234, allow).unwrap();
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

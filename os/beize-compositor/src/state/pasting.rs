//! Who reads what was copied (ADR 0039 §4). Wayland gives the clipboard to
//! whichever app has the keyboard: a password, a letter, to every app the
//! person switches to. So an app in its sandbox gets it only once the person
//! presses the keys that paste, in that app: no app can press them. That holds
//! for what is copied now; to read it again tells the app nothing new, so it
//! needs no end of its own.
//!
//! An app's own "Paste", in a menu, cannot be told from any other click in
//! it. It gets nothing, and the person is told how it goes – not when an app
//! looks by itself, before they did anything in it.

/// May it?
#[derive(Debug, PartialEq)]
pub enum Read {
    Yes,
    No,
    /// No, and the person is to know.
    Say,
}

/// `S` is what was copied, `C` a client.
pub struct Pasting<S, C> {
    now: Option<S>,
    /// Pasted into these.
    pasted: Vec<C>,
    /// Said of these apps, whatever their number of connections.
    said: Vec<String>,
    /// The client with the keyboard, once something was pressed in it since
    /// the last copy.
    used: Option<C>,
}

impl<S, C> Default for Pasting<S, C> {
    fn default() -> Pasting<S, C> {
        Pasting {
            now: None,
            pasted: Vec::new(),
            said: Vec::new(),
            used: None,
        }
    }
}

impl<S: PartialEq, C: PartialEq + Clone> Pasting<S, C> {
    /// Something was copied, or the clipboard is empty.
    pub fn copied(&mut self, source: Option<S>) {
        self.now = source;
        self.pasted.clear();
        self.said.clear();
        self.used = None;
    }

    /// What was copied is the same, but `source` offers it from now on: who has
    /// it already may still read it.
    pub fn moved(&mut self, source: S) {
        self.now = Some(source);
    }

    /// Whether `source` is what the clipboard holds.
    pub fn is_now(&self, source: &S) -> bool {
        self.now.as_ref() == Some(source)
    }

    /// The keyboard is `client`'s now.
    pub fn focused(&mut self, client: Option<&C>) {
        self.used.take_if(|used| Some(&*used) != client);
    }

    /// A button was pressed in `client`, which had the keyboard before.
    pub fn pressed(&mut self, client: &C) {
        self.used = Some(client.clone());
    }

    /// A key, no modifier, goes to `client`; with `paste` it is one that pastes.
    pub fn key(&mut self, client: &C, paste: bool) {
        self.pressed(client);
        if paste && self.now.is_some() && !self.pasted.contains(client) {
            self.pasted.push(client.clone());
        }
    }

    /// `client`, of `app`, wants to read what `source` offers – perhaps
    /// one from before, whose offer it kept.
    pub fn read(&mut self, source: &S, client: &C, app: &str) -> Read {
        if !self.is_now(source) {
            return Read::No;
        }
        if self.pasted.contains(client) {
            return Read::Yes;
        }
        if self.used.as_ref() != Some(client) || self.said.iter().any(|a| a == app) {
            return Read::No;
        }
        self.said.push(app.to_owned());
        Read::Say
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copied() -> Pasting<u32, char> {
        let mut pasting = Pasting::default();
        pasting.copied(Some(1));
        pasting.focused(Some(&'a'));
        pasting
    }

    #[test]
    fn an_app_in_front_reads_nothing_until_the_person_pastes() {
        let mut pasting = copied();
        assert_eq!(pasting.read(&1, &'a', "app"), Read::No);
        pasting.key(&'a', true);
        assert_eq!(pasting.read(&1, &'a', "app"), Read::Yes);
        assert_eq!(pasting.read(&1, &'a', "app"), Read::Yes);
        // Not another app, neither behind it nor in front next.
        assert_eq!(pasting.read(&1, &'b', "app"), Read::No);
        pasting.focused(Some(&'b'));
        assert_eq!(pasting.read(&1, &'b', "app"), Read::No);
    }

    #[test]
    fn a_paste_is_for_one_copy() {
        let mut pasting = copied();
        pasting.key(&'a', true);
        pasting.copied(Some(2));
        assert_eq!(pasting.read(&2, &'a', "app"), Read::No);
        pasting.key(&'a', true);
        assert_eq!(pasting.read(&2, &'a', "app"), Read::Yes);
        // Nor for the one before, whose offer the app kept.
        assert_eq!(pasting.read(&1, &'a', "app"), Read::No);
    }

    #[test]
    fn who_pasted_may_still_read_when_the_app_that_copied_ends() {
        let mut pasting = copied();
        pasting.key(&'a', true);
        pasting.moved(2);
        assert_eq!(pasting.read(&2, &'a', "app"), Read::Yes);
        assert_ne!(pasting.read(&2, &'b', "other"), Read::Yes);
    }

    #[test]
    fn keys_pressed_before_anything_was_copied_give_nothing() {
        let mut pasting = Pasting::default();
        pasting.key(&'a', true);
        pasting.copied(Some(1));
        assert_ne!(pasting.read(&1, &'a', "app"), Read::Yes);
    }

    #[test]
    fn it_is_said_once_and_only_after_the_person_did_something() {
        let mut pasting = copied();
        assert_eq!(pasting.read(&1, &'a', "app"), Read::No);
        pasting.pressed(&'a');
        assert_eq!(pasting.read(&1, &'a', "app"), Read::Say);
        assert_eq!(pasting.read(&1, &'a', "app"), Read::No);
        // Nor by another connection of the same app.
        pasting.pressed(&'b');
        assert_eq!(pasting.read(&1, &'b', "app"), Read::No);
        // Back in front, it looks by itself again.
        pasting.copied(Some(2));
        pasting.focused(None);
        pasting.focused(Some(&'a'));
        assert_eq!(pasting.read(&2, &'a', "app"), Read::No);
    }

    #[test]
    fn a_menu_of_the_same_app_keeps_what_was_pressed() {
        let mut pasting = copied();
        pasting.pressed(&'a');
        pasting.focused(Some(&'a'));
        assert_eq!(pasting.read(&1, &'a', "app"), Read::Say);
    }
}

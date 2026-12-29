//! What the lock decides, apart from what it does to the screen: which
//! program is the lock screen now, which of its surfaces has the keyboard,
//! whose word unlocks, and what systemd is asked for. The test walks every
//! order in which that can happen (`walk`).
//!
//! `S` is a surface, `C` a client: in the walk, numbers.

/// What is to be done about the lock screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Do {
    /// A new process, also where that of the lock before still leaves.
    Anew,
    /// One, unless it runs or starts already.
    Start,
    /// None any more, nor one that systemd is starting again.
    Stop,
    /// The greeter unlocks instead; its answer counts for this locking.
    AskGreeter(u64),
}

/// The program that is the lock screen now, with what it put up.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Screen<S, C> {
    client: C,
    cover: Option<S>,
    /// Over the cover (Shut Down… asks first).
    dialog: Option<S>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Lock<S, C> {
    locked: bool,
    /// Counts the lockings: an answer for an earlier one unlocks nothing.
    period: u64,
    /// Of this locking alone. One of the locking before may live on for a
    /// moment; it is no lock screen any more.
    screen: Option<Screen<S, C>>,
    /// systemd was asked for a lock screen and not yet to end it.
    wanted: bool,
    /// The lock screens that connected since it locked.
    starts: u32,
    greeter_asked: bool,
    /// So many may end without unlocking, then the greeter is asked.
    failures: u32,
}

impl<S: PartialEq, C: PartialEq> Lock<S, C> {
    pub fn new(failures: u32) -> Self {
        Lock {
            locked: false,
            period: 0,
            screen: None,
            wanted: false,
            starts: 0,
            greeter_asked: false,
            failures,
        }
    }

    pub fn locked(&self) -> bool {
        self.locked
    }

    #[cfg(test)]
    fn period(&self) -> u64 {
        self.period
    }

    /// The lock screen's cover, once it asked for the keyboard.
    pub fn cover(&self) -> Option<&S> {
        self.screen.as_ref()?.cover.as_ref()
    }

    /// The surface with the keyboard while locked: the dialog while one is
    /// open, else the cover.
    pub fn keyboard(&self) -> Option<&S> {
        let screen = self.screen.as_ref()?;
        screen.dialog.as_ref().or(screen.cover.as_ref())
    }

    /// Lock. Already locked but without a lock screen, as after a start that
    /// failed, it is asked for once more.
    pub fn lock(&mut self) -> Option<Do> {
        if self.locked {
            return self.cover().is_none().then_some(Do::Start);
        }
        self.locked = true;
        self.period += 1;
        self.screen = None;
        self.wanted = true;
        self.starts = 0;
        self.greeter_asked = false;
        Some(Do::Anew)
    }

    /// A lock screen connected: from now on it is the one. Each after the
    /// first means that the one before ended without unlocking. Not locked,
    /// none is wanted: crashed as it left and started again, or by hand.
    pub fn connected(&mut self, client: C) -> Option<Do> {
        if !self.locked {
            self.wanted = false;
            return Some(Do::Stop);
        }
        self.screen = Some(Screen {
            client,
            cover: None,
            dialog: None,
        });
        self.starts += 1;
        if self.starts <= self.failures || self.greeter_asked {
            return None;
        }
        self.greeter_asked = true;
        Some(Do::AskGreeter(self.period))
    }

    /// `client` wants the keyboard for `surface`: its first is its cover,
    /// any other lies over that. Not one that is no lock screen any more.
    pub fn takes_keyboard(&mut self, client: &C, surface: S) {
        let Some(screen) = self.screen.as_mut().filter(|s| s.client == *client) else {
            return;
        };
        match &screen.cover {
            None => screen.cover = Some(surface),
            Some(cover) if *cover == surface => {}
            Some(_) => screen.dialog = Some(surface),
        }
    }

    /// `client` says the password was right; whether that unlocks.
    pub fn unlock(&mut self, client: &C) -> bool {
        self.is_screen(client) && std::mem::take(&mut self.locked)
    }

    /// Whether `client` is the lock screen there is now.
    pub fn is_screen(&self, client: &C) -> bool {
        self.screen.as_ref().is_some_and(|s| s.client == *client)
    }

    /// The greeter took the password for the locking `period`, or could not
    /// be asked: then the next failure asks again. Whether it unlocks.
    pub fn greeter_said(&mut self, period: u64, unlocked: bool) -> bool {
        if period != self.period {
            return false;
        }
        self.greeter_asked = unlocked;
        unlocked && std::mem::take(&mut self.locked)
    }

    /// `surface` is gone; whether it was the cover.
    pub fn gone(&mut self, surface: &S) -> bool {
        let Some(screen) = &mut self.screen else {
            return false;
        };
        screen.dialog.take_if(|s| s == surface);
        screen.cover.take_if(|s| s == surface).is_some()
    }

    /// Unlocked, and the cover passed by: the lock screen may end.
    pub fn passed(&mut self) -> Option<Do> {
        (!self.locked && std::mem::take(&mut self.wanted)).then(|| {
            self.screen = None;
            Do::Stop
        })
    }
}

#[cfg(test)]
mod walk;

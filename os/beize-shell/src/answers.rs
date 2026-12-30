//! What the person answered, on its way to `beize-appsd`, which keeps it. It
//! holds from the moment it is said: until it is kept it is held here, and for
//! as long as this shell runs where that fails. One at a time goes out for an
//! app, always the newest: an "Allow" may not arrive after the "Don't Allow"
//! that took it back.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use beize_app_client::{self as answers, Answer, INTERFACE, Right, SOCKET};
use beize_systemd::polkit;
use beize_varlink::client::call;
use beize_varlink::json;
use tracing::warn;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Said {
    answer: Answer,
    /// Which start of the app a "once" is for; for the others none.
    start: String,
}

struct Entry {
    said: Said,
    /// A thread has it, and looks for a newer one when it is done.
    sending: bool,
}

/// An app, and what it asked for.
pub type About = (String, Right);

#[derive(Default)]
struct Held {
    entries: HashMap<About, Entry>,
    /// Those whose answer could not be kept, until somebody is told.
    lost: Vec<About>,
}

impl Held {
    /// Whether a thread is to be started for it.
    fn say(&mut self, about: &About, said: Said) -> bool {
        let sending = self.entries.get(about).is_some_and(|e| e.sending);
        let entry = Entry {
            said,
            sending: true,
        };
        self.entries.insert(about.clone(), entry);
        !sending
    }

    fn said(&self, about: &About) -> Option<&Said> {
        self.entries.get(about).map(|e| &e.said)
    }

    /// `sent` arrived, or did not. Whether a newer one is to go out.
    fn done(&mut self, about: &About, sent: &Said, kept: bool) -> bool {
        let Some(entry) = self.entries.get_mut(about) else {
            return false;
        };
        if entry.said != *sent {
            return true;
        }
        if kept {
            self.entries.remove(about);
        } else {
            entry.sending = false;
            // A "once" is over with the app anyway.
            if sent.answer != Answer::Once {
                self.lost.push(about.clone());
            }
        }
        false
    }
}

pub struct Answers {
    uid: u32,
    held: Arc<Mutex<Held>>,
    /// Wakes the shell when one is lost.
    wakes: Option<(UnixStream, Arc<UnixStream>)>,
}

fn locked(held: &Mutex<Held>) -> MutexGuard<'_, Held> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Answers {
    pub fn new() -> Answers {
        let wakes = UnixStream::pair().and_then(|(ours, theirs)| {
            ours.set_nonblocking(true)?;
            theirs.set_nonblocking(true)?;
            Ok((ours, Arc::new(theirs)))
        });
        Answers {
            uid: polkit::own_uid(),
            held: Arc::default(),
            wakes: wakes
                .inspect_err(|e| warn!("answers that are lost are told late: {e}"))
                .ok(),
        }
    }

    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.wakes.as_ref().map(|(ours, _)| ours.as_fd())
    }

    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// Which start of the app runs now, if it does.
    pub fn start(&self, id: &str) -> Option<String> {
        answers::invocation(self.uid, id)
    }

    /// What the person said about the app's `right`, if anything holds.
    pub fn of(&self, id: &str, right: Right) -> Option<Answer> {
        let said = locked(&self.held).said(&(id.to_owned(), right)).cloned();
        match said {
            Some(said) if said.answer != Answer::Once => Some(said.answer),
            Some(said) if self.start(id).as_ref() == Some(&said.start) => Some(Answer::Once),
            _ => answers::read(self.uid, id, right),
        }
    }

    /// It holds from now on; `start` is the app's that a "once" is for.
    pub fn say(&self, id: &str, right: Right, answer: Answer, start: &str) {
        let start = if answer == Answer::Once { start } else { "" };
        let said = Said {
            answer,
            start: start.to_owned(),
        };
        let about = (id.to_owned(), right);
        if !locked(&self.held).say(&about, said) {
            return;
        }
        let (uid, held) = (self.uid, Arc::clone(&self.held));
        let wakes = self.wakes.as_ref().map(|(_, theirs)| Arc::clone(theirs));
        let sent = about.clone();
        let job = move || {
            while let Some(said) = { locked(&held).said(&sent).cloned() } {
                let kept = keep(uid, &sent, &said);
                if !locked(&held).done(&sent, &said, kept) {
                    break;
                }
            }
            if let Some(wakes) = wakes {
                // Full, it wakes already.
                let _ = (&*wakes).write(&[0]);
            }
        };
        if let Err(e) = std::thread::Builder::new().spawn(job) {
            warn!("starting a thread: {e}");
            let mut held = locked(&self.held);
            if let Some(said) = held.said(&about).cloned() {
                held.done(&about, &said, false);
            }
        }
    }

    /// These are installed: what was said about another went with it.
    pub fn installed(&self, apps: &[String]) {
        locked(&self.held)
            .entries
            .retain(|(id, _), _| apps.contains(id));
    }

    /// Whose answer holds only until the person signs out, once each.
    pub fn take_lost(&mut self) -> Vec<About> {
        if let Some((ours, _)) = &mut self.wakes {
            while matches!(ours.read(&mut [0; 16]), Ok(n) if n > 0) {}
        }
        std::mem::take(&mut locked(&self.held).lost)
    }
}

/// Whether nothing is left to do about it.
fn keep(uid: u32, (id, right): &About, said: &Said) -> bool {
    let params = format!(
        "\"id\":{},\"right\":{},\"answer\":{},\"start\":{}",
        json::string(id),
        json::string(right.name()),
        json::string(said.answer.name()),
        json::string(&said.start),
    );
    // However long it takes: one given up here might still be written, after a
    // newer one. It holds meanwhile.
    let Err(e) = call(SOCKET, INTERFACE, "Answer", &params, |_| ()) else {
        return true;
    };
    // Its app ended meanwhile, and "once" with it.
    if said.answer == Answer::Once && answers::invocation(uid, id).as_ref() != Some(&said.start) {
        return true;
    }
    warn!("{}: the answer for {id} is not kept: {e:?}", right.name());
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(answer: Answer) -> Said {
        Said {
            answer,
            start: String::new(),
        }
    }

    fn about(id: &str) -> About {
        (id.to_owned(), Right::Microphone)
    }

    #[test]
    fn the_newest_answer_is_the_last_to_go_out() {
        let mut held = Held::default();
        let a = about("a");
        let (yes, no) = (said(Answer::Allow), said(Answer::Deny));
        assert!(held.say(&a, yes.clone()));
        // Said while the first is on its way: no second thread beside it.
        assert!(!held.say(&a, no.clone()));
        assert_eq!(held.said(&a), Some(&no));
        assert!(held.done(&a, &yes, true), "the newer one has to go, too");
        assert!(!held.done(&a, &no, true));
        assert_eq!(held.said(&a), None);
        assert!(held.lost.is_empty());
        // Another app's are its own, and so is another right.
        let (b, films) = (about("b"), (a.0.clone(), Right::Camera));
        assert!(held.say(&films, yes.clone()));
        assert!(held.say(&a, yes) && held.say(&b, no));
    }

    #[test]
    fn a_no_that_cannot_be_kept_still_holds() {
        let mut held = Held::default();
        let a = about("a");
        let no = said(Answer::Deny);
        held.say(&a, no.clone());
        assert!(!held.done(&a, &no, false));
        assert_eq!(held.said(&a), Some(&no));
        assert_eq!(held.lost, std::slice::from_ref(&a));
        // The next one goes out again.
        let yes = said(Answer::Allow);
        assert!(held.say(&a, yes.clone()));
        assert!(!held.done(&a, &yes, true));
        assert_eq!(held.said(&a), None);
    }

    #[test]
    fn one_that_failed_after_a_newer_one_was_said_is_not_lost() {
        let mut held = Held::default();
        let a = about("a");
        let (yes, no) = (said(Answer::Allow), said(Answer::Deny));
        held.say(&a, yes.clone());
        held.say(&a, no.clone());
        assert!(held.done(&a, &yes, false));
        assert!(held.lost.is_empty());
        assert!(!held.done(&a, &no, true));
    }
}

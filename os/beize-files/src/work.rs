//! What takes longer than a frame, on threads beside the windows: looking for
//! files, and reading pictures. What nobody waits for any more is not begun,
//! or ends early: every job has a ticket, and only a window's last one counts.

use std::collections::{HashSet, VecDeque};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use beize_ui::Photo;
use rustix::event::{EventfdFlags, eventfd};
use tracing::{debug, warn};

use crate::folder::Entry;
use crate::pictures;

/// Pictures at once: two leave the desktop the rest of any computer it runs
/// on.
const READERS: usize = 2;

pub enum Done {
    Found {
        ticket: u64,
        entries: Vec<Entry>,
        /// What it says if there are none.
        empty: &'static str,
    },
    Photo {
        ticket: u64,
        at: usize,
        photo: Photo,
    },
}

/// What it found, and what it says if that is nothing.
type Search = Box<dyn FnOnce(&dyn Fn() -> bool) -> (Vec<Entry>, &'static str) + Send>;

/// One window's jobs.
#[derive(Clone)]
pub struct Ticket {
    last: Arc<AtomicU64>,
    number: u64,
}

impl Ticket {
    pub fn number(&self) -> u64 {
        self.number
    }

    fn over(&self) -> bool {
        self.last.load(Ordering::Relaxed) != self.number
    }
}

/// Gives a window its tickets; dropped with it, all are over.
#[derive(Default)]
pub struct Tickets(Arc<AtomicU64>);

impl Tickets {
    /// A new one: those before are over.
    pub fn next(&self) -> Ticket {
        static NUMBER: AtomicU64 = AtomicU64::new(1);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        self.0.store(number, Ordering::Relaxed);
        Ticket {
            last: self.0.clone(),
            number,
        }
    }
}

impl Drop for Tickets {
    fn drop(&mut self) {
        self.0.store(0, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Queue {
    photos: VecDeque<(Ticket, usize, PathBuf)>,
    /// Those begun, by ticket and place: asked for again, they are on their
    /// way or done.
    begun: HashSet<(u64, usize)>,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    more: Condvar,
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        // Nothing in it is half done if a thread fell over.
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Work {
    shared: Arc<Shared>,
    sender: Sender<Done>,
    done: Receiver<Done>,
    wake: Arc<OwnedFd>,
}

impl Work {
    pub fn new() -> std::io::Result<Work> {
        let (sender, done) = channel();
        let wake = Arc::new(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?);
        let work = Work {
            shared: Arc::default(),
            sender,
            done,
            wake,
        };
        for _ in 0..READERS {
            let (shared, sender, wake) =
                (work.shared.clone(), work.sender.clone(), work.wake.clone());
            thread::Builder::new()
                .name("pictures".into())
                .spawn(move || read_pictures(&shared, &sender, &wake))?;
        }
        Ok(work)
    }

    /// Readable once something is done.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.wake.as_fd()
    }

    /// What is done since.
    pub fn take(&self) -> Vec<Done> {
        let _ = rustix::io::read(&*self.wake, &mut [0; 8]);
        self.done.try_iter().collect()
    }

    /// Looks for files with `search`, which ends when it is told to.
    pub fn find(&self, ticket: Ticket, search: Search) {
        let (sender, wake) = (self.sender.clone(), self.wake.clone());
        let found = thread::Builder::new().name("search".into()).spawn(move || {
            let (entries, empty) = search(&|| ticket.over());
            if !ticket.over() {
                let ticket = ticket.number;
                let found = Done::Found {
                    ticket,
                    entries,
                    empty,
                };
                say(&sender, &wake, found);
            }
        });
        if let Err(e) = found {
            warn!("looking for files: {e}");
        }
    }

    /// Reads these pictures next, in place of those of the ticket not begun:
    /// what is in sight now.
    pub fn read(&self, ticket: &Ticket, pictures: Vec<(usize, PathBuf)>) {
        let mut queue = self.shared.queue();
        queue
            .photos
            .retain(|(t, ..)| t.number != ticket.number && !t.over());
        for (at, path) in pictures {
            if !queue.begun.contains(&(ticket.number, at)) {
                queue.photos.push_back((ticket.clone(), at, path));
            }
        }
        drop(queue);
        self.shared.more.notify_all();
    }

    /// The picture at `at` was let go: it can be asked for again.
    pub fn forget(&self, ticket: &Ticket, at: usize) {
        self.shared.queue().begun.remove(&(ticket.number, at));
    }
}

fn say(sender: &Sender<Done>, wake: &OwnedFd, done: Done) {
    if sender.send(done).is_ok() {
        // Its counter is never full.
        let _ = rustix::io::write(wake, &1u64.to_ne_bytes());
    }
}

fn read_pictures(shared: &Shared, sender: &Sender<Done>, wake: &OwnedFd) {
    loop {
        let (ticket, at, path) = {
            let mut queue = shared.queue();
            loop {
                if let Some(next) = queue.photos.pop_front() {
                    if next.0.over() {
                        continue;
                    }
                    let number = next.0.number;
                    // Those of windows long gone go too.
                    if queue.begun.len() > 10_000 {
                        queue.begun.retain(|(ticket, _)| *ticket == number);
                    }
                    queue.begun.insert((number, next.1));
                    break next;
                }
                queue = shared
                    .more
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        // A decoder that gives up on a broken file with a panic costs the
        // picture, not the thread.
        let read = std::panic::catch_unwind(|| pictures::thumbnail(&path));
        match read.unwrap_or_else(|_| Err("its decoder gave up".to_owned())) {
            Ok(photo) if !ticket.over() => {
                let ticket = ticket.number;
                say(sender, wake, Done::Photo { ticket, at, photo });
            }
            Ok(_) => {}
            // Which file is the person's own business: not in the journal.
            Err(e) => debug!("a picture stays a symbol: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn wait(work: &Work) -> Done {
        work.done.recv_timeout(Duration::from_secs(20)).unwrap()
    }

    #[test]
    fn only_the_last_ticket_counts() {
        let work = Work::new().unwrap();
        let tickets = Tickets::default();
        let old = tickets.next();
        let new = tickets.next();
        assert!(old.over() && !new.over());
        let number = new.number();
        work.find(
            old,
            Box::new(|stop| {
                assert!(stop());
                (Vec::new(), "")
            }),
        );
        work.find(new.clone(), Box::new(|_| (Vec::new(), "")));
        assert!(matches!(wait(&work), Done::Found { ticket, .. } if ticket == number));
        drop(tickets);
        assert!(new.over());
    }

    #[test]
    fn reads_a_picture_once_until_it_is_let_go() {
        let dir = std::env::temp_dir().join(format!("beize-files-work-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 1 × 1, black: the smallest PNG.
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\0\0\0\0\x3a\x7e\x9b\x55\
            \0\0\0\nIDAT\x78\x9c\x63\x60\0\0\0\x02\0\x01\x48\xaf\xa4\x71\0\0\0\0IEND\xae\x42\x60\x82";
        let path = dir.join("a.png");
        std::fs::write(&path, png).unwrap();
        let work = Work::new().unwrap();
        let tickets = Tickets::default();
        let ticket = tickets.next();
        let ask = || work.read(&ticket, vec![(7, path.clone())]);
        ask();
        assert!(matches!(wait(&work), Done::Photo { at: 7, .. }));
        ask();
        assert!(work.shared.queue().photos.is_empty());
        work.forget(&ticket, 7);
        ask();
        assert!(matches!(wait(&work), Done::Photo { at: 7, .. }));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

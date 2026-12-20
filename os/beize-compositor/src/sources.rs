//! Letting go of event sources from within the event loop.
//!
//! One dispatch takes all events that are ready, then calls their sources one
//! after the other. A source removed by one of them may have its own event
//! waiting further back: a key let go just as a timer runs out. calloop drops
//! that event, rightly, but warns of it (`Received an event for non-existent
//! source`), and a warning in the journal says that something is wrong. So a
//! source stays known until the dispatch is over.

use smithay::reexports::calloop::{LoopHandle, RegistrationToken};

/// Ends a timer or a file's source (`Generic`) from somewhere else than its
/// own callback: from now on the callback is not called, not even for an
/// event of this dispatch.
pub fn retire<D: 'static>(handle: &LoopHandle<'static, D>, token: RegistrationToken) {
    // It fails if the source is gone already.
    if handle.disable(&token).is_err() {
        return;
    }
    let later = handle.clone();
    handle.insert_idle(move |_| {
        // Removing takes a file out of the poll, and warns if it is not in
        // there: back in for that moment, in which nothing is polled.
        let _ = later.enable(&token);
        remove(&later, token);
    });
}

/// Removes a source once this dispatch is over; until then its callback may
/// still be called. For a source that does not take being disabled: Smithay's
/// sync points call back all the same and then take themselves out of the
/// poll, which they are not in any more.
pub fn remove_later<D: 'static>(handle: &LoopHandle<'static, D>, token: RegistrationToken) {
    let later = handle.clone();
    handle.insert_idle(move |_| remove(&later, token));
}

#[expect(
    clippy::disallowed_methods,
    reason = "after the dispatch, when no event waits"
)]
fn remove<D: 'static>(handle: &LoopHandle<'static, D>, token: RegistrationToken) {
    handle.remove(token);
}

#[cfg(test)]
mod tests {
    use std::os::fd::OwnedFd;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use smithay::reexports::calloop::generic::Generic;
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    use smithay::reexports::calloop::{EventLoop, Interest, Mode, PostAction};
    use tracing::{Event, Level, Subscriber};
    use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

    use super::*;

    /// Counts what is logged as a warning or worse.
    struct Warnings(Arc<AtomicUsize>);

    impl<S: Subscriber> Layer<S> for Warnings {
        fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
            if *event.metadata().level() <= Level::WARN {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    struct Two {
        handle: LoopHandle<'static, Two>,
        tokens: Vec<RegistrationToken>,
        ran: usize,
    }

    impl Two {
        /// The callback of the source `me`: it ends the other one.
        fn ends_the_other(&mut self, me: usize) {
            self.ran += 1;
            retire(&self.handle, self.tokens[1 - me]);
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Kind {
        Timer,
        File,
    }

    /// A source that is ready at once.
    fn insert(two: &mut Two, kind: Kind) {
        let me = two.tokens.len();
        let token = match kind {
            Kind::Timer => two
                .handle
                .insert_source(Timer::immediate(), move |_, _, two| {
                    two.ends_the_other(me);
                    TimeoutAction::Drop
                })
                .unwrap(),
            Kind::File => {
                let (read, write): (OwnedFd, OwnedFd) = rustix::pipe::pipe().unwrap();
                rustix::io::write(&write, b"x").unwrap();
                let source = Generic::new(read, Interest::READ, Mode::Level);
                two.handle
                    .insert_source(source, move |_, _, two: &mut Two| {
                        // Held open: a pipe without a writer is ready, too.
                        let _ = &write;
                        two.ends_the_other(me);
                        Ok(PostAction::Remove)
                    })
                    .unwrap()
            }
        };
        two.tokens.push(token);
    }

    /// Whichever comes first ends the other, whose event waits in the same
    /// dispatch.
    #[test]
    fn a_source_ended_with_its_event_waiting_is_silent_and_gone() {
        for kinds in [
            [Kind::Timer, Kind::Timer],
            [Kind::Timer, Kind::File],
            [Kind::File, Kind::File],
        ] {
            let warned = Arc::new(AtomicUsize::new(0));
            let log = tracing_subscriber::registry().with(Warnings(warned.clone()));
            tracing::subscriber::with_default(log, || {
                let mut events = EventLoop::<Two>::try_new().unwrap();
                let mut two = Two {
                    handle: events.handle(),
                    tokens: Vec::new(),
                    ran: 0,
                };
                for kind in kinds {
                    insert(&mut two, kind);
                }
                for _ in 0..3 {
                    events.dispatch(Some(Duration::ZERO), &mut two).unwrap();
                }
                assert_eq!(two.ran, 1, "{kinds:?}: the one ended was called");
                for token in &two.tokens {
                    assert!(two.handle.disable(token).is_err(), "{kinds:?}: one stayed");
                }
            });
            assert_eq!(warned.load(Ordering::Relaxed), 0, "{kinds:?}: a warning");
        }
    }
}

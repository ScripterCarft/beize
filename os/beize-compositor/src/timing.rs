//! When clients' content may apply: once the GPU has drawn it, and as
//! wp_fifo and wp_commit_timing ask, as Mesa's Vulkan FIFO present mode and
//! video players use them. Smithay holds a commit back with a barrier; the
//! compositor lifts it.
//!
//! - drawn: a commit of a dmabuf waits until the client's GPU has written it
//!   (its implicit write fence, `wait_written`; its acquire point with
//!   explicit sync, `syncobj`), as Mutter, KWin, niri and Smithay's anvil
//!   hold it; till then the surface shows what it showed. Applied at once,
//!   the frame's own submission waited for the client's work on the GPU, and
//!   KMS showed it only then: a slow client held up every window and the
//!   pointer (its plane moves with the frame's commit), a hung one all.
//! - fifo: a commit waits until the one before it was shown. Its barrier is
//!   taken with what a frame draws and lifted at that frame's vblank
//!   (`State::present`), for hidden surfaces with their "frame done" – as
//!   Mesa paced FIFO on frame callbacks before wp_fifo.
//! - commit timing: a commit waits for its time; it is let go when the frame
//!   that shows at the first vblank at or after that time is drawn – in the
//!   draw itself, against the vblank it aims at: let go a
//!   refresh early, a frame drawn at once (the lead is a whole refresh when
//!   idle) would show it a vblank before its time. Nor before KMS counted
//!   the vblank before that one: until then the frame could still show there
//!   (`State::release_due`). A timer wakes the frame loop for it a refresh
//!   before that vblank; a frame that changes nothing costs no commit to KMS.

use std::time::Duration;

use smithay::reexports::calloop::Interest;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Monotonic, Time};
use smithay::wayland::commit_timing::{
    CommitTimerBarrierStateUserData, CommitTimerStateUserData, Timestamp,
};
use smithay::wayland::compositor::{
    BufferAssignment, SurfaceAttributes, SurfaceData, add_blocker, add_pre_commit_hook, with_states,
};
use smithay::wayland::dmabuf::get_dmabuf;
use tracing::{info, warn};

use crate::gpu::Gpu;
use crate::state::State;

/// Watches a new surface's commits for a time they wait for – this hook
/// comes before Smithay's, which takes the time and holds the commit back.
pub fn watch(surface: &WlSurface) {
    add_pre_commit_hook::<State, _>(surface, |state, _, surface| {
        let time = with_states(surface, |states| {
            states
                .data_map
                .get::<CommitTimerStateUserData>()
                .and_then(|timer| timer.borrow().timestamp)
        });
        if let Some(time) = time {
            state.wake_for(duration(time));
        }
    });
}

/// Holds a commit of a dmabuf back until the GPU has written it, by its
/// implicit fence (`syncobj::watch` calls it for commits without points).
pub fn wait_written(state: &mut State, surface: &WlSurface) {
    let dmabuf = with_states(surface, |states| {
        match states
            .cached_state
            .get::<SurfaceAttributes>()
            .pending()
            .buffer
            .as_ref()
        {
            Some(BufferAssignment::NewBuffer(buffer)) => get_dmabuf(buffer).ok().cloned(),
            _ => None,
        }
    });
    let (Some(dmabuf), Some(client)) = (dmabuf, surface.client()) else {
        return;
    };
    // Err: written already, nothing to wait for.
    let Ok((blocker, source)) = dmabuf.generate_blocker(Interest::READ) else {
        return;
    };
    let inserted = state.handle.insert_source(source, move |_, _, state| {
        state.unblock(vec![client.clone()]);
        Ok(())
    });
    match inserted {
        Ok(_) => add_blocker(surface, blocker),
        Err(e) => warn!("waiting for a client's buffer: {}", e.error),
    }
}

/// How often a draw looks again whether KMS counted the vblank before its
/// own: this part of a refresh, for a refresh at most.
const LOOKS: u32 = 16;

impl State {
    /// Before a draw: lets go what is due by the vblank it is aimed at. Some
    /// if the draw should wait that long first: something is due, but the
    /// vblank before is not counted yet, so the frame could show too early.
    /// That is late by less than a refresh, or the frame goes without it.
    pub fn release_due(&mut self) -> Option<Duration> {
        let aim = self.gpu.as_ref().and_then(Gpu::aim)?;
        let Some(first) = self.next_timed() else {
            self.looked = 0;
            return None;
        };
        if first > aim {
            self.looked = 0;
            self.wake_for(first);
            return None;
        }
        let until = self.gpu.as_ref().and_then(Gpu::releases_until)?;
        if first > until && self.looked < LOOKS {
            self.looked += 1;
            return Some(self.refresh() / LOOKS);
        }
        if self.looked > 0 {
            info!(
                "a vblank was counted late: content waited {} looks for it",
                self.looked
            );
            self.looked = 0;
        }
        self.release_timed(until);
        if first <= until {
            self.timed_due = Some(first);
        }
        None
    }

    /// A frame showed at `vblank`: says if content it took along was for later.
    pub fn check_timed(&mut self, vblank: Option<Duration>) {
        if let (Some(due), Some(vblank)) = (self.timed_due.take(), vblank)
            && vblank + self.refresh() / 8 < due
        {
            warn!(
                "content showed {:.2} ms before its time",
                (due - vblank).as_secs_f64() * 1e3
            );
        }
    }

    /// The first time a client's held-back commit waits for.
    fn next_timed(&mut self) -> Option<Duration> {
        let mut next: Option<Duration> = None;
        let mut look = |_: &WlSurface, states: &SurfaceData| {
            let time = states
                .data_map
                .get::<CommitTimerBarrierStateUserData>()
                .and_then(|timers| timers.lock().ok()?.next_deadline());
            if let Some(time) = time {
                let time = duration(time);
                next = Some(next.map_or(time, |n| n.min(time)));
            }
        };
        self.each_surface(&mut look);
        self.each_pointer_surface(&mut look);
        next
    }

    /// Lets go the commits whose time lies at or before `vblank`, the one
    /// the frame now drawn shows at; their clients' held-back commits apply
    /// at once, in this frame. Then wakes for the next.
    pub fn release_timed(&mut self, vblank: Duration) {
        let mut released = Vec::new();
        let mut next: Option<Duration> = None;
        let mut release = |surface: &WlSurface, states: &SurfaceData| {
            let Some(timers) = states.data_map.get::<CommitTimerBarrierStateUserData>() else {
                return;
            };
            let Ok(mut timers) = timers.lock() else {
                return;
            };
            if timers.signal_until(Time::<Monotonic>::from(vblank))
                && let Some(client) = surface.client()
            {
                released.push(client);
            }
            if let Some(time) = timers.next_deadline() {
                let time = duration(time);
                next = Some(next.map_or(time, |n| n.min(time)));
            }
        };
        self.each_surface(&mut release);
        self.each_pointer_surface(&mut release);
        self.unblock(released);
        if let Some(next) = next {
            self.wake_for(next);
        }
    }

    /// Wakes the frame loop a refresh before the vblank at or after `time`,
    /// unless it wakes earlier already. A later wake is not removed but
    /// left to pass: removed while its event waited in the same dispatch,
    /// calloop warned of an event for a source gone (25.10.).
    pub fn wake_for(&mut self, time: Duration) {
        let now: Duration = self.now();
        let at = self.vblank_from(time).saturating_sub(self.refresh());
        if self.timed_wake.is_some_and(|(_, wakes)| wakes <= at) {
            return;
        }
        self.timed_wakes += 1;
        let wake = self.timed_wakes;
        let token = self.handle.insert_source(
            Timer::from_duration(at.saturating_sub(now)),
            move |_, _, state| {
                if state.timed_wake.is_some_and(|(w, _)| w == wake) {
                    state.timed_wake = None;
                }
                // Drawn at the deadline of the next vblank, where the draw
                // lets go what is due by then (`State::render`).
                state.changed();
                TimeoutAction::Drop
            },
        );
        match token {
            Ok(_) => self.timed_wake = Some((wake, at)),
            Err(e) => warn!("commit timer: {}", e.error),
        }
    }
}

/// Later than any picture is for, and far from where adding to it overflows.
const LATEST: Duration = Duration::from_secs(u32::MAX as u64);

/// A client's `time`, which may be anything: Smithay passes on seconds and
/// nanoseconds unchecked, and their `Duration` panics if it overflows – with
/// the compositor every window was gone.
fn duration(time: Timestamp) -> Duration {
    let time = Time::<Monotonic>::from(time);
    // Seconds beyond i64 come out negative: past, as Smithay's barrier takes them.
    if time < Time::from(Duration::ZERO) {
        Duration::ZERO
    } else if time > Time::from(LATEST) {
        LATEST
    } else {
        time.into()
    }
}

#[cfg(test)]
mod tests {
    use smithay::reexports::rustix::time::Timespec;

    use super::*;

    #[test]
    fn no_time_of_a_client_overflows() {
        let of = |tv_sec, tv_nsec| {
            duration(Timestamp::from(Time::<Monotonic>::from(Timespec {
                tv_sec,
                tv_nsec,
            })))
        };
        assert_eq!(of(5, 7), Duration::new(5, 7));
        let most = i64::from(u32::MAX);
        for (sec, nsec) in [(-1, most), (i64::MIN, most), (i64::MAX, most), (0, most)] {
            let time = of(sec, nsec);
            assert!(time <= LATEST + Duration::from_secs(5), "{sec} s {nsec} ns");
        }
    }
}

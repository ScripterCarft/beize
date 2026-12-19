//! The wait for a frame where the driver has no fences KMS could wait for
//! (lavapipe, `Caps::fences`): on a thread of its own, which wakes the event
//! loop once the frame is drawn; only then does it go to KMS
//! (`Output::show_drawn`), as KWin commits once a frame's fences have
//! signalled. Waited for on the loop, every frame held up the input and the
//! clients for as long as it was drawn – 200 ms and more in a VM, long
//! enough for the kernel to drop the keys typed meanwhile (evdev keeps 64
//! events).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use smithay::reexports::calloop::ping::Ping;
use tracing::warn;

use super::device::Shared;

pub(super) struct Waiter {
    /// None only while it is dropped, which ends the thread.
    ask: Option<Sender<u64>>,
    /// The last submission waited for: done, or lost with the device.
    waited: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

impl Waiter {
    pub(super) fn new(shared: Arc<Shared>, wake: Ping) -> std::io::Result<Waiter> {
        let (ask, asked) = channel::<u64>();
        let waited = Arc::new(AtomicU64::new(0));
        let done = waited.clone();
        let thread = std::thread::Builder::new()
            .name("frame-wait".into())
            .spawn(move || {
                for submission in asked {
                    // Without end, it fails only with the device: the frame
                    // goes on then too, rather than the screen standing still.
                    if let Err(e) = shared.wait(submission) {
                        warn!("waiting for a frame: {e}");
                    }
                    done.store(submission, Ordering::Release);
                    wake.ping();
                }
            })?;
        Ok(Waiter {
            ask: Some(ask),
            waited,
            thread: Some(thread),
        })
    }

    /// Waits for `submission`, then wakes the loop; false if the thread is
    /// gone.
    pub(super) fn ask(&self, submission: u64) -> bool {
        self.ask
            .as_ref()
            .is_some_and(|a| a.send(submission).is_ok())
    }

    pub(super) fn waited(&self, submission: u64) -> bool {
        self.waited.load(Ordering::Acquire) >= submission
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        self.ask = None;
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            warn!("the thread waiting for frames panicked");
        }
    }
}

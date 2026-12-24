//! The light of the start (`beize_mark`; ADR 0036 §1.1), its last part: the
//! greeter's first picture. `beize-splash` drew it until the greeter was
//! prepared. Here it goes on where it was, and once the greeter's screen is
//! ready, its colour shoots through the mark, which comes nearer and goes
//! while the greeter fades in below it.
//!
//! Nothing waits for it: the greeter shows and takes keys from the moment it
//! would without. Only at a start: a greeter that comes after a session fades
//! in from that one's picture.

use std::os::fd::OwnedFd;
use std::time::Duration;

use beize_draw::{Motion, Spring};
use beize_mark::{Mark, Phase, leaving};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::utils::{Buffer, Rectangle, Size, Transform};
use tracing::info;

/// When `beize-splash` began it: CLOCK_MONOTONIC, in nanoseconds.
const BEGAN: &str = "/run/beize-splash";

/// Down in a third of a second: no one waits longer for the computer to go
/// off, and it does not go black at a stroke.
const GOES_DOWN: Spring = Spring::new(0.25, 0.0);
/// Half a step of 8 bits.
const UNSEEN: f64 = 0.5 / 255.0;

pub struct Light {
    mark: Mark,
    pixels: Vec<u32>,
    buffer: MemoryRenderBuffer,
    began: Option<Duration>,
    loaded: Option<Duration>,
    frames: u32,
}

/// The light in a frame: its picture, how much of it shows, and its size on
/// the screen in pixels.
pub struct Shown {
    pub buffer: MemoryRenderBuffer,
    pub alpha: f32,
    pub size: f64,
}

impl Light {
    /// As `beize-splash` left it, else from its start.
    pub fn new() -> Light {
        Light::since(
            std::fs::read_to_string(BEGAN)
                .ok()
                .and_then(|ns| ns.parse().ok())
                .map(Duration::from_nanos),
        )
    }

    fn since(began: Option<Duration>) -> Light {
        let mark = Mark::boot();
        Light {
            pixels: vec![0; mark.side * mark.side],
            buffer: MemoryRenderBuffer::new(
                Fourcc::Argb8888,
                size(&mark),
                1,
                Transform::Normal,
                None,
            ),
            mark,
            began,
            loaded: None,
            frames: 0,
        }
    }

    /// The light in the frame that shows `at`, the greeter's screen `ready`
    /// or not yet; none once it is over.
    pub fn at(&mut self, at: Duration, ready: bool) -> Option<Shown> {
        let after = at.saturating_sub(*self.began.get_or_insert(at));
        let since = ready.then(|| at.saturating_sub(*self.loaded.get_or_insert(at)));
        let phase = match since {
            None => Phase::Loading(after.as_secs_f32()),
            Some(since) => Phase::Loaded {
                since: since.as_secs_f32(),
                after: after.saturating_sub(since).as_secs_f32(),
            },
        };
        let (alpha, near) = leaving(since.unwrap_or_default().as_secs_f32());
        if alpha <= 0.0 {
            info!(
                "the start's light went, {} frames in {} ms",
                self.frames,
                after.as_millis()
            );
            return None;
        }
        self.frames += 1;
        self.mark.draw(phase, &mut self.pixels);
        let whole = Rectangle::from_size(size(&self.mark));
        let pixels = &self.pixels;
        let drawn: Result<(), std::convert::Infallible> = self.buffer.render().draw(|memory| {
            for (to, pixel) in memory.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                *to = pixel.to_ne_bytes();
            }
            Ok(vec![whole])
        });
        let Ok(()) = drawn;
        Some(Shown {
            buffer: self.buffer.clone(),
            alpha,
            size: self.mark.side as f64 * f64::from(near),
        })
    }
}

/// The computer goes down: the desktop goes to the mark, unlit, on black – the
/// picture the next start begins with.
pub struct Down {
    /// How far it is there.
    black: Motion,
    size: f64,
    buffer: MemoryRenderBuffer,
    /// Holds the computer up until it shows (logind's delay).
    waits: Option<OwnedFd>,
    /// The last frame was the mark on black, all of it.
    pub drawn: bool,
    /// It is on the screen and left there: nothing is drawn any more.
    pub left: bool,
}

impl Down {
    /// From `now`; at once if the computer does not wait for it.
    pub fn new(now: Duration, waits: Option<OwnedFd>) -> Down {
        let mark = Mark::boot();
        let mut pixels = vec![0; mark.side * mark.side];
        mark.draw(Phase::Unlit, &mut pixels);
        let bytes: Vec<u8> = pixels.iter().flat_map(|p| p.to_ne_bytes()).collect();
        let mut black = Motion::new(0.0, UNSEEN);
        if waits.is_some() {
            black.to(1.0, GOES_DOWN, now);
        } else {
            black = Motion::new(1.0, UNSEEN);
        }
        Down {
            black,
            size: mark.side as f64,
            buffer: MemoryRenderBuffer::from_slice(
                &bytes,
                Fourcc::Argb8888,
                size(&mark),
                1,
                Transform::Normal,
                None,
            ),
            waits,
            drawn: false,
            left: false,
        }
    }

    /// The mark in the frame that shows `at`, and how black it is behind it.
    pub fn at(&mut self, at: Duration) -> Shown {
        Shown {
            buffer: self.buffer.clone(),
            alpha: self.black.at(at).clamp(0.0, 1.0) as f32,
            size: self.size,
        }
    }

    pub fn moving(&self) -> bool {
        self.black.moving()
    }

    /// It shows, or no screen does: the computer may go down.
    pub fn shown(&mut self) -> bool {
        self.waits.take().is_some()
    }
}

fn size(mark: &Mark) -> Size<i32, Buffer> {
    Size::from((mark.side as i32, mark.side as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It shows as long as the greeter is not ready, and goes on its own
    /// once it is.
    #[test]
    fn the_light_ends_once_the_greeter_is_ready() {
        let ms = Duration::from_millis;
        let mut light = Light::since(None);
        for n in 0..5 {
            let shown = light.at(ms(9000 + n * 700), false).expect("it runs");
            assert_eq!((shown.alpha, shown.size), (1.0, light.mark.side as f64));
        }
        assert!(light.at(ms(12_000), true).is_some_and(|s| s.alpha == 1.0));
        let going = light.at(ms(12_600), true).expect("it goes");
        assert!(going.alpha < 1.0 && going.size > light.mark.side as f64);
        assert!(light.at(ms(12_900), true).is_none());
    }
}

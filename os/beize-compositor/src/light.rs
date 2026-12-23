//! The light of the start (`beize_mark`; ADR 0036 §1.1), its last part: the
//! greeter's first picture. `beize-splash` drew it until the graphics card's
//! driver came. Here it goes on while the greeter's screen gets ready, and
//! once that is, its colour shoots through the mark, which comes nearer and
//! goes while the greeter fades in below it.
//!
//! Nothing waits for it: the greeter shows and takes keys from the moment it
//! would without. Only at a start: a greeter that comes after a session fades
//! in from that one's picture.

use std::time::Duration;

use beize_mark::{Mark, Phase, leaving};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::utils::{Buffer, Rectangle, Size, Transform};
use tracing::info;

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
    pub fn new() -> Light {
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
            began: None,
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
        let mut light = Light::new();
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

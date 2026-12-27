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
                size(mark.side),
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
        let whole = Rectangle::from_size(size(self.mark.side));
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

/// The mark as the next start begins with it. Its picture takes up to 33 ms to
/// make, which no frame waits for: made on the thread that hears of the end.
pub struct Unlit {
    pixels: Vec<u8>,
    side: usize,
}

impl Unlit {
    pub fn new() -> Unlit {
        let mark = Mark::boot();
        let mut pixels = vec![0; mark.side * mark.side];
        mark.draw(Phase::Unlit, &mut pixels);
        Unlit {
            pixels: pixels.iter().flat_map(|p| p.to_ne_bytes()).collect(),
            side: mark.side,
        }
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
    pub fn new(now: Duration, mark: &Unlit, waits: Option<OwnedFd>) -> Down {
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
                &mark.pixels,
                Fourcc::Argb8888,
                size(mark.side),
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

/// The computer goes to sleep: the screen goes black at once, as Windows' and
/// macOS' do, and the lock screen comes up behind it. Until 24.12. it showed
/// for the two seconds the kernel takes to write the disks: that looked like
/// locking, not like sleep. Waking, it fades in.
pub struct Rest {
    black: Motion,
    /// Holds sleep up until it is black and locked (logind's delay).
    waits: Option<OwnedFd>,
    /// The session was open as it began.
    open: bool,
    /// logind says when the computer is awake again, or did not sleep.
    asleep: bool,
    /// How long it had slept before (`login::slept`).
    before: Duration,
    wakes: bool,
    /// The last frame was black, all of it.
    pub drawn: bool,
}

impl Rest {
    /// From `now`, when it is `from` black already; at once if the computer
    /// does not wait for it.
    pub fn new(now: Duration, from: f32, waits: Option<OwnedFd>, open: bool) -> Rest {
        let from = if waits.is_some() { from } else { 1.0 };
        let mut black = Motion::new(from.into(), UNSEEN);
        black.to(1.0, GOES_DOWN, now);
        Rest {
            black,
            asleep: waits.is_some(),
            before: beize_systemd::login::slept(),
            waits,
            open,
            wakes: false,
            drawn: false,
        }
    }

    /// How black the frame that shows `at` is.
    pub fn at(&mut self, at: Duration) -> f32 {
        self.black.at(at).clamp(0.0, 1.0) as f32
    }

    pub fn moving(&self) -> bool {
        self.black.moving()
    }

    /// Below it still shows what was there before the session locked: as of
    /// the last `at`. Never once it was all black, nor where it was locked
    /// before.
    pub fn over_desktop(&self) -> bool {
        self.open && !self.wakes && self.black.moving()
    }

    /// Someone is there, at `now`: the lock screen shows, unless the computer
    /// still goes to sleep: the mouse moves as the hand lets go of it.
    /// Whether it wakes, or did already.
    pub fn wake(&mut self, now: Duration) -> bool {
        if !self.asleep && !std::mem::replace(&mut self.wakes, true) {
            self.black.to(0.0, GOES_DOWN, now);
        }
        self.wakes
    }

    /// The kernel slept meanwhile, and logind has not said yet that it is
    /// over. It does once all of its own work after a sleep is done, seconds
    /// on a busy computer: whatever comes now comes from who woke it, and a
    /// password typed at once was lost (27.12.).
    pub fn slept(&self) -> bool {
        self.asleep && beize_systemd::login::slept_since(self.before)
    }

    /// logind's word that the sleep is over, or the kernel's (`slept`).
    pub fn awake(&mut self) {
        self.asleep = false;
        self.waits = None;
    }

    /// Until it wakes: nobody has seen the screen since, and nothing opens.
    pub fn sleeps(&self) -> bool {
        !self.wakes
    }

    /// Without a screen nothing shows it, and no frame would end it.
    pub fn finish(&mut self) {
        self.black.jump(self.black.target());
    }

    /// Awake again, and nothing of it left.
    pub fn over(&self) -> bool {
        self.wakes && !self.black.moving()
    }

    /// Sleep may come: whether it still waited.
    pub fn let_go(&mut self) -> bool {
        self.waits.take().is_some()
    }
}

fn size(side: usize) -> Size<i32, Buffer> {
    Size::from((side as i32, side as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The desktop shows under it until it is all black, never after; one
    /// that was locked before not at all. Nothing wakes it before logind says
    /// that the sleep is over.
    #[test]
    fn it_goes_black_over_the_desktop_and_wakes_over_the_lock_screen() {
        let ms = Duration::from_millis;
        let held = || Some(OwnedFd::from(std::fs::File::open("/dev/null").expect("it")));
        let mut rest = Rest::new(ms(1000), 0.0, held(), true);
        assert!(rest.at(ms(1000)) == 0.0 && rest.over_desktop());
        assert!(!rest.wake(ms(1050)));
        assert!((0.1..0.9).contains(&rest.at(ms(1080))) && rest.over_desktop());
        assert!(rest.at(ms(1600)) == 1.0 && !rest.over_desktop() && !rest.over());
        assert!(rest.let_go() && !rest.let_go());
        assert!(!rest.wake(ms(1700)) && rest.at(ms(1800)) == 1.0 && rest.sleeps());
        rest.awake();
        assert!(rest.wake(ms(9000)) && rest.wake(ms(9100)) && !rest.sleeps());
        assert!((0.1..0.9).contains(&rest.at(ms(9080))) && !rest.over_desktop());
        assert!(rest.at(ms(9600)) == 0.0 && rest.over());

        // Again while it still wakes: from as black as it is.
        let mut again = Rest::new(ms(0), 0.8, held(), false);
        assert!(again.at(ms(0)) == 0.8 && !again.over());
        // No screen: over with the wake.
        again.finish();
        assert!(!again.moving() && again.at(ms(1)) == 1.0);
        again.awake();
        again.wake(ms(2));
        again.finish();
        assert!(again.over());

        let mut locked = Rest::new(ms(0), 0.0, held(), false);
        assert!(locked.at(ms(50)) < 1.0 && !locked.over_desktop());
        // The greeter, for which nothing waits: whoever is there wakes it.
        let mut at_once = Rest::new(ms(0), 0.0, None, true);
        assert!(at_once.at(ms(0)) == 1.0 && !at_once.over_desktop());
        assert!(at_once.wake(ms(1)));
    }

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

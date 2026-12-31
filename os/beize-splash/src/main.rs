//! `beize-splash`: the light over Beize's mark while Beize starts (ADR 0036
//! §1.1). The boot image brings the mark, unlit, as its picture, and it
//! stands still until the driver of the graphics card is there
//! (`beize-gpu.service` loads it, in the initrd already). From then on the
//! light runs here, in the mode the greeter will have (`beize_screen`), through
//! the change to the system, until the greeter is ready behind it: then
//! `beize-login` ends this and switches, and the greeter's compositor goes on
//! with the light where it was (`BEGAN`).
//!
//! What it showed last stays on the screen when it ends, however it ends
//! (`beize_screen::leave`), and `beize-login` holds the card open.
//!
//! With `--down` it is the last picture of the computer going down
//! (`beize-splash-down.service`): the desktop left the mark, unlit, on black,
//! as the next start begins. This shows the same, holds the card open when no
//! one else is left to, and never ends.
//!
//! It is never in the way:
//!
//! - No driver for the graphics card, or one that comes late: it draws on the
//!   picture the firmware set up (simpledrm) until that is taken away.
//! - Anything writes to the console – the recovery key's question, the first
//!   start's, an emergency –: the kernel's console wakes up then
//!   (`FRAMEBUFFER_CONSOLE_DEFERRED_TAKEOVER`). It ends, and the text shows.
//! - Nothing waits for it, and that it fails stops nothing.

use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::process::ExitCode;
use std::time::Duration;

use beize_mark::{Mark, Phase};
use drm::Device as _;
use drm::buffer::{Buffer as _, DrmFourcc};
use drm::control::dumbbuffer::DumbBuffer;
use drm::control::{ClipRect, Device as _, Event, Mode as Timings, PageFlipFlags, connector, crtc};
use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::{Access, AtFlags, Dir, FileType, Mode, OFlags};
use rustix::io::Errno;
use rustix::time::{ClockId, Timespec, clock_gettime};

/// Where the console on the screen appears once it has something to say, in
/// /sys.
const CONSOLE: &str = "class/vtconsole/vtcon1";
/// What `beize-gpu.service` says of the drivers it loads, in /run: nothing
/// while it does, something once it is done.
const DRIVERS: &str = "beize-gpu";
/// When the light began, in /run: CLOCK_MONOTONIC, in nanoseconds
/// (`beize-compositor`, light.rs).
const BEGAN: &str = "beize-splash";

/// Between two looks at what changed, and two pictures at least.
const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 60);
/// A picture that is not on the screen by then never will be.
const LOST: Duration = Duration::from_secs(1);

struct Card(File);

impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
impl drm::Device for Card {}
impl drm::control::Device for Card {}

type Failed = Box<dyn std::error::Error>;

fn main() -> ExitCode {
    let down = std::env::args().nth(1).as_deref() == Some("--down");
    match if down { stay() } else { run() } {
        Ok(said) => {
            println!("beize-splash: {said}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            println!("beize-splash: no light: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The directories it looks into, held open: after the change to the system
/// their paths lead nowhere here, where the root is still the initrd's.
struct Places {
    sys: OwnedFd,
    dev: OwnedFd,
    run: OwnedFd,
    /// What `DRIVERS` says; none without `beize-gpu.service`.
    drivers: Option<File>,
}

impl Places {
    fn open() -> Result<Places, Failed> {
        let dir = |path: &str| {
            rustix::fs::open(
                path,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|e| format!("{path}: {e}"))
        };
        Ok(Places {
            sys: dir("/sys")?,
            dev: dir("/dev")?,
            run: dir("/run")?,
            drivers: File::open(format!("/run/{DRIVERS}")).ok(),
        })
    }

    /// The console has the screen.
    fn console(&self) -> bool {
        rustix::fs::accessat(&self.sys, CONSOLE, Access::EXISTS, AtFlags::empty()).is_ok()
    }

    /// A graphics card's driver may still come from `beize-gpu.service`.
    fn drivers_come(&self) -> bool {
        self.drivers
            .as_ref()
            .is_some_and(|f| f.metadata().is_ok_and(|m| m.len() == 0))
    }

    /// No screen is connected to `card`: another card may have it. One whose
    /// driver has not looked yet says "unknown".
    fn without_screen(&self, card: &str) -> bool {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let Ok(entries) =
            rustix::fs::openat(&self.sys, format!("class/drm/{card}"), flags, Mode::empty())
                .and_then(Dir::read_from)
        else {
            return false;
        };
        let connectors = format!("{card}-");
        entries
            .filter_map(|entry| {
                let name = entry.ok()?.file_name().to_str().ok()?.to_owned();
                name.starts_with(&connectors).then_some(name)
            })
            .all(|connector| {
                let path = format!("class/drm/{card}/{connector}/status");
                let mut status = [0; 16];
                rustix::fs::openat(&self.sys, path, OFlags::RDONLY, Mode::empty())
                    .and_then(|file| rustix::io::read(file, &mut status))
                    .is_ok_and(|n| status[..n].trim_ascii() == b"disconnected")
            })
    }

    /// The card to draw on: a graphics card with a screen, else, once none
    /// comes, the firmware's picture, else any. The firmware's lies on the platform bus, no
    /// graphics card does. Told without opening it: whoever opens a card last
    /// brings the console back.
    fn card(&self) -> Result<Option<(String, bool)>, Failed> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let dri = match rustix::fs::openat(&self.dev, "dri", flags, Mode::empty()) {
            Ok(dir) => dir,
            Err(Errno::NOENT) => return Ok(None),
            Err(e) => return Err(format!("/dev/dri: {e}").into()),
        };
        let (mut firmwares, mut other) = (None, None);
        let mut cards: Vec<String> = Dir::read_from(&dri)?
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let name = entry.file_name().to_str().ok()?;
                (name.starts_with("card") && entry.file_type() == FileType::CharacterDevice)
                    .then(|| name.to_owned())
            })
            .collect();
        cards.sort();
        for card in cards {
            let bus = rustix::fs::readlinkat(
                &self.sys,
                format!("class/drm/{card}/device/subsystem"),
                Vec::new(),
            );
            match bus {
                Ok(bus) if bus.to_bytes().ends_with(b"/platform") => firmwares = Some(card),
                Ok(_) if !self.without_screen(&card) => return Ok(Some((card, false))),
                Ok(_) => {
                    other.get_or_insert(card);
                }
                // It went while it was looked at.
                Err(_) => {}
            }
        }
        Ok(firmwares
            .map(|card| (card, true))
            .or(other.map(|card| (card, false)))
            .filter(|_| !self.drivers_come()))
    }

    fn open_card(&self, name: &str) -> rustix::io::Result<Card> {
        let flags = OFlags::RDWR | OFlags::CLOEXEC;
        rustix::fs::openat(&self.dev, format!("dri/{name}"), flags, Mode::empty())
            .map(|fd| Card(File::from(fd)))
    }

    /// For the greeter's compositor.
    fn tell_began(&self, at: Duration) {
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::TRUNC | OFlags::CLOEXEC;
        let told = rustix::fs::openat(&self.run, BEGAN, flags, Mode::from_raw_mode(0o644))
            .and_then(|file| {
                // Whatever the umask.
                rustix::fs::fchmod(&file, Mode::from_raw_mode(0o644))?;
                rustix::io::write(&file, at.as_nanos().to_string().as_bytes())
            });
        if let Err(e) = told {
            println!("beize-splash: /run/{BEGAN}: {e}");
        }
    }
}

/// The light over all the cards it runs on.
struct Light {
    mark: Mark,
    pixels: Vec<u32>,
    began: Option<Duration>,
    frames: u32,
}

impl Light {
    /// The light at `at`, from its first picture on.
    fn draw(&mut self, places: &Places, at: Duration) {
        let began = *self.began.get_or_insert_with(|| {
            places.tell_began(at);
            at
        });
        let phase = Phase::Loading(at.saturating_sub(began).as_secs_f32());
        self.mark.draw(phase, &mut self.pixels);
        self.frames += 1;
    }
}

fn run() -> Result<String, Failed> {
    let places = Places::open()?;
    let mark = Mark::boot();
    let mut light = Light {
        pixels: vec![0; mark.side * mark.side],
        mark,
        began: None,
        frames: 0,
    };
    loop {
        if places.console() {
            return Ok(format!(
                "the console has something to say, after {} frames",
                light.frames
            ));
        }
        let Some((name, firmwares)) = places.card()? else {
            std::thread::sleep(FRAME);
            continue;
        };
        let card = match places.open_card(&name) {
            Ok(card) => card,
            // It went since.
            Err(Errno::NOENT | Errno::NODEV | Errno::NXIO) => {
                std::thread::sleep(FRAME);
                continue;
            }
            Err(e) => return Err(format!("{name}: {e}").into()),
        };
        let ended = if firmwares {
            on_the_firmwares(&places, &card, &mut light)
        } else {
            on_a_graphics_card(&places, &card, &mut light)
        };
        match ended {
            Ok(()) => {}
            // Taken away: the graphics card's driver came.
            Err(e) if went(&*e) => {
                println!("beize-splash: {name} went, after {} frames", light.frames);
            }
            Err(e) => return Err(e),
        }
    }
}

/// The mark until the computer is off.
fn stay() -> Result<String, Failed> {
    let places = Places::open()?;
    if places.console() {
        return Ok("the console has something to say".to_owned());
    }
    let Some((name, _)) = places.card()? else {
        return Ok("no card".to_owned());
    };
    let open = || places.open_card(&name).map_err(|e| format!("{name}: {e}"));
    let mut card = open()?;
    // Whoever opens a card that is nobody's gets it. logind may still have it
    // for the session that just ended, whose last picture shows meanwhile.
    let mut said = false;
    while card.acquire_master_lock().is_err() {
        if !std::mem::replace(&mut said, true) {
            println!("beize-splash: the card is still taken, the mark waits for it");
        }
        if places.console() {
            return Ok("the console has something to say".to_owned());
        }
        std::thread::sleep(FRAME);
        card = open()?;
    }
    let (connector, mode, crtc) = screen(&card)?;
    let mark = Mark::boot();
    let mut light = Light {
        pixels: vec![0; mark.side * mark.side],
        mark,
        began: None,
        frames: 0,
    };
    light.mark.draw(Phase::Unlit, &mut light.pixels);
    let mut picture = Picture::new(&card, &mode, &light.mark)?;
    picture.draw(&card, &light)?;
    let framebuffer = card.add_framebuffer(&picture.buffer, 24, 32)?;
    card.set_crtc(crtc, Some(framebuffer), (0, 0), &[connector], Some(mode))
        .map_err(|e| format!("showing the mark: {e}"))?;
    println!("beize-splash: the mark stays until the computer is off");
    // Text is worth more, here too.
    while !places.console() {
        std::thread::sleep(FRAME);
    }
    Ok("the console has something to say".to_owned())
}

fn now() -> Duration {
    let now = clock_gettime(ClockId::Monotonic);
    Duration::new(now.tv_sec.unsigned_abs(), now.tv_nsec as u32)
}

/// What `ask` finds of a card's connectors. As a driver comes, the kernel lists a connector, in
/// /sys and on the card, some moments before it can be asked about
/// (`drm_connector_register`), and says until then that there is none (ENOENT).
fn known<T>(pause: Duration, mut ask: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let began = now();
    loop {
        match ask() {
            Err(e)
                if e.raw_os_error() == Some(Errno::NOENT.raw_os_error())
                    && now().saturating_sub(began) < LOST =>
            {
                std::thread::sleep(pause);
            }
            answer => return answer,
        }
    }
}

/// The screen of `card`, its mode and the CRTC for it, as the compositor
/// chooses them.
fn screen(card: &Card) -> Result<(connector::Handle, Timings, crtc::Handle), Failed> {
    let connectors = |probe| {
        known(FRAME, || {
            let resources = card.resource_handles()?;
            let all = resources.connectors().iter();
            all.map(|c| card.get_connector(*c, probe)).collect()
        })
    };
    // As the driver found them as it came; asked anew only if it did not look.
    let mut found: Vec<connector::Info> = connectors(false)?;
    if beize_screen::to_show(&found).is_none() {
        found = connectors(true)?;
    }
    let connector = beize_screen::to_show(&found).ok_or("no screen")?;
    let mode = beize_screen::mode(connector).ok_or("the screen has no mode")?;
    let crtc = beize_screen::crtc(card, connector)?.ok_or("no CRTC for the screen")?;
    Ok((connector.handle(), mode, crtc))
}

/// A picture as large as the screen, black but for the mark in its middle: as
/// large as in the boot image's picture, which nothing scales, and where the
/// boot stub puts it.
struct Picture {
    buffer: DumbBuffer,
    pitch: usize,
    at: (usize, usize),
}

impl Picture {
    fn new(card: &Card, mode: &Timings, mark: &Mark) -> Result<Picture, Failed> {
        let (width, height) = mode.size();
        let (w, h) = (usize::from(width), usize::from(height));
        if mark.side > w || mark.side > h {
            return Err(format!("{width}x{height} is too small").into());
        }
        let size = (width.into(), height.into());
        let mut buffer = card.create_dumb_buffer(size, DrmFourcc::Xrgb8888, 32)?;
        card.map_dumb_buffer(&mut buffer)?.fill(0);
        Ok(Picture {
            pitch: buffer.pitch() as usize,
            buffer,
            at: ((w - mark.side) / 2, (h - mark.side) / 2),
        })
    }

    fn draw(&mut self, card: &Card, light: &Light) -> std::io::Result<()> {
        let mut map = card.map_dumb_buffer(&mut self.buffer)?;
        for (row, pixels) in light.pixels.chunks_exact(light.mark.side).enumerate() {
            let at = (self.at.1 + row) * self.pitch + self.at.0 * 4;
            for (to, pixel) in map[at..].as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                *to = pixel.to_ne_bytes();
            }
        }
        Ok(())
    }
}

/// While it lives, SIGTERM waits.
struct Whole(libc::sigset_t);

impl Whole {
    fn begin() -> std::io::Result<Whole> {
        // SAFETY: a signal set is plain data, set up by sigemptyset(); all
        // three calls only read and write the two sets here.
        unsafe {
            let mut term: libc::sigset_t = std::mem::zeroed();
            let mut before = term;
            libc::sigemptyset(&mut term);
            libc::sigaddset(&mut term, libc::SIGTERM);
            match libc::pthread_sigmask(libc::SIG_BLOCK, &term, &mut before) {
                0 => Ok(Whole(before)),
                e => Err(std::io::Error::from_raw_os_error(e)),
            }
        }
    }
}

impl Drop for Whole {
    fn drop(&mut self) {
        // SAFETY: the set pthread_sigmask() gave.
        unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, &self.0, std::ptr::null_mut()) };
    }
}

/// Whether `e` says that the card is gone; any call to it may.
fn went(e: &(dyn std::error::Error + 'static)) -> bool {
    e.downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.raw_os_error() == Some(Errno::NODEV.raw_os_error()))
}

fn say_runs(card: &Card, mode: &Timings) {
    let driver = card
        .get_driver()
        .map_or_else(|_| "?".into(), |d| d.name().to_string_lossy().into_owned());
    let (w, h) = mode.size();
    let hertz = beize_screen::millihertz(mode) / 1000;
    println!("beize-splash: the light runs on {driver}, {w}x{h} at {hertz} Hz");
}

/// Until the console has something to say, on the picture the firmware set up: one buffer, and what changed in it.
fn on_the_firmwares(places: &Places, card: &Card, light: &mut Light) -> Result<(), Failed> {
    let (connector, mode, crtc) = screen(card)?;
    let mut picture = Picture::new(card, &mode, &light.mark)?;
    let framebuffer = card.add_framebuffer(&picture.buffer, 24, 32)?;
    let (left, top) = (u16::try_from(picture.at.0)?, u16::try_from(picture.at.1)?);
    let side = u16::try_from(light.mark.side)?;
    let damage = ClipRect::new(left, top, left + side, top + side);
    let mut first = true;
    loop {
        let began = now();
        light.draw(places, began);
        picture.draw(card, light)?;
        let shown = if first {
            card.set_crtc(crtc, Some(framebuffer), (0, 0), &[connector], Some(mode))
        } else {
            card.dirty_framebuffer(framebuffer, &[damage])
        };
        shown?;
        if std::mem::take(&mut first) {
            say_runs(card, &mode);
        }
        if places.console() {
            return Ok(());
        }
        std::thread::sleep(FRAME.saturating_sub(now().saturating_sub(began)));
    }
}

/// Until the console has something to say, on a graphics card: two buffers in turn, each shown as the screen begins a
/// new picture.
fn on_a_graphics_card(places: &Places, card: &Card, light: &mut Light) -> Result<(), Failed> {
    let (connector, mode, crtc) = screen(card)?;
    // The second only once the first shows: filling one takes milliseconds, and
    // the monitor is dark from the change of its mode on until it has locked on
    // to the new one – the sooner that begins, the sooner there is a picture.
    let mut pictures = vec![Picture::new(card, &mode, &light.mark)?];
    // A picture every so many of the screen's, some 60 a second.
    let refresh =
        Duration::from_nanos(1_000_000_000_000 / u64::from(beize_screen::millihertz(&mode).max(1)));
    let every = ((FRAME.as_secs_f64() / refresh.as_secs_f64()).round() as u32).max(1);
    let mut shown_at = now();
    for turn in 0.. {
        if turn == 1 {
            pictures.push(Picture::new(card, &mode, &light.mark)?);
        }
        let picture = &mut pictures[turn % 2];
        light.draw(places, shown_at + refresh * every);
        picture.draw(card, light)?;
        // Just after the picture before the one it is for.
        let sleep = (shown_at + refresh * (every - 1)).saturating_sub(now());
        std::thread::sleep(sleep);
        // One of its own each time: given to the kernel once it shows. Ended in
        // between, this would take the picture with it.
        let whole = Whole::begin()?;
        let framebuffer = card.add_framebuffer(&picture.buffer, 24, 32)?;
        let shown = if turn == 0 {
            card.set_crtc(crtc, Some(framebuffer), (0, 0), &[connector], Some(mode))
        } else {
            card.page_flip(crtc, framebuffer, PageFlipFlags::EVENT, None)
        };
        shown?;
        beize_screen::leave(card, framebuffer)?;
        drop(whole);
        if turn == 0 {
            say_runs(card, &mode);
            shown_at = now();
        } else {
            shown_at = wait_until_shown(card)?;
        }
        if places.console() {
            return Ok(());
        }
    }
    unreachable!("the turns do not end")
}

/// The moment the picture given last came to the screen.
fn wait_until_shown(card: &Card) -> Result<Duration, Failed> {
    let wait = Timespec {
        tv_sec: LOST.as_secs() as i64,
        tv_nsec: 0,
    };
    loop {
        match poll(&mut [PollFd::new(card, PollFlags::IN)], Some(&wait)) {
            Ok(0) => return Err("a picture never came to the screen".into()),
            Ok(_) => {}
            Err(Errno::INTR) => continue,
            Err(e) => return Err(e.into()),
        }
        if card
            .receive_events()?
            .any(|event| matches!(event, Event::PageFlip(_)))
        {
            return Ok(now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connector_listed_but_not_known_yet_is_waited_for() {
        let mut asked = 0;
        let found = known(Duration::ZERO, || {
            asked += 1;
            if asked < 4 {
                Err(Errno::NOENT.into())
            } else {
                Ok(asked)
            }
        });
        assert_eq!(found.unwrap(), 4);
        // A card that is gone is not waited for: `went`.
        let gone: std::io::Result<()> = known(Duration::ZERO, || Err(Errno::NODEV.into()));
        assert!(went(&gone.unwrap_err()));
    }
}

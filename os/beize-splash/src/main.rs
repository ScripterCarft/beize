//! `beize-splash`: the light over Beize's mark while Beize starts (ADR 0036
//! §1.1). The boot image brings the mark, unlit, as its picture; as soon as
//! the initrd runs, this draws the light over it, on the picture the firmware
//! set up (simpledrm), and goes on through the change to the system.
//!
//! It is never in the way:
//!
//! - The driver of the graphics card takes the firmware's picture away: it
//!   ends. The greeter comes: systemd ends it before (`Conflicts=`).
//! - Anything writes to the console – the recovery key's question, the first
//!   start's, an emergency –: the kernel's console wakes up then
//!   (`FRAMEBUFFER_CONSOLE_DEFERRED_TAKEOVER`). It ends, and the text shows.
//! - Nothing waits for it, and that it fails stops nothing.

use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use beize_mark::{Mark, Phase};
use drm::Device as _;
use drm::buffer::{Buffer as _, DrmFourcc};
use drm::control::{ClipRect, Device as _, connector};
use rustix::fs::{Access, AtFlags, Mode, OFlags};

/// The card the firmware's picture is; a graphics card's own driver comes
/// later, from the system.
const CARD: &str = "/dev/dri/card0";
const FIRMWARES: &str = "simpledrm";

/// Where the console on the screen appears once it has something to say.
const CONSOLES: &str = "/sys/class/vtconsole";
const CONSOLE: &str = "vtcon1";

const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 60);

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
    match run() {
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

fn run() -> Result<String, Failed> {
    // Held open: after the change to the system the path leads nowhere here,
    // where the root is still the initrd's.
    let consoles = rustix::fs::open(
        CONSOLES,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    let console =
        || rustix::fs::accessat(&consoles, CONSOLE, Access::EXISTS, AtFlags::empty()).is_ok();
    if console() {
        return Ok("no light: the console shows".to_owned());
    }
    let card = match File::options().read(true).write(true).open(CARD) {
        Ok(file) => Card(file),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok("no light: the firmware left no picture".to_owned());
        }
        Err(e) => return Err(format!("{CARD}: {e}").into()),
    };
    let driver = card.get_driver()?;
    if driver.name() != FIRMWARES {
        return Ok(format!(
            "no light: {} drives the screen",
            driver.name().display()
        ));
    }

    let resources = card.resource_handles()?;
    let connector = resources
        .connectors()
        .iter()
        .filter_map(|c| card.get_connector(*c, false).ok())
        .find(|c| c.state() == connector::State::Connected)
        .ok_or("no screen")?;
    let mode = *connector.modes().first().ok_or("the screen has no mode")?;
    let crtc = *resources.crtcs().first().ok_or("no CRTC")?;
    let (width, height) = mode.size();
    let mut buffer =
        card.create_dumb_buffer((width.into(), height.into()), DrmFourcc::Xrgb8888, 32)?;
    let framebuffer = card.add_framebuffer(&buffer, 24, 32)?;

    // As large as in the boot image's picture, which nothing scales, and
    // where the boot stub puts it: in the middle.
    let mark = Mark::boot();
    let (screen_w, screen_h) = (usize::from(width), usize::from(height));
    if mark.side > screen_w || mark.side > screen_h {
        return Ok(format!("no light: {width}x{height} is too small"));
    }
    let (x, y) = ((screen_w - mark.side) / 2, (screen_h - mark.side) / 2);
    let (left, top) = (u16::try_from(x)?, u16::try_from(y)?);
    let side = u16::try_from(mark.side)?;
    let damage = ClipRect::new(left, top, left + side, top + side);
    let pitch = buffer.pitch() as usize;
    let mut frame = vec![0; mark.side * mark.side];
    let mut map = card.map_dumb_buffer(&mut buffer)?;
    map.fill(0);

    let began = Instant::now();
    let mut frames = 0u32;
    let why = loop {
        let now = began.elapsed();
        mark.draw(Phase::Loading(now.as_secs_f32()), &mut frame);
        for (row, pixels) in frame.chunks_exact(mark.side).enumerate() {
            let at = (y + row) * pitch + x * 4;
            for (to, pixel) in map[at..].as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                *to = pixel.to_ne_bytes();
            }
        }
        // The first frame shows the buffer, the others what changed in it.
        let shown = if frames == 0 {
            card.set_crtc(
                crtc,
                Some(framebuffer),
                (0, 0),
                &[connector.handle()],
                Some(mode),
            )
        } else {
            card.dirty_framebuffer(framebuffer, &[damage])
        };
        if let Err(e) = shown {
            // The card is gone (ENODEV) once the graphics card's driver came.
            break if e.raw_os_error() == Some(rustix::io::Errno::NODEV.raw_os_error()) {
                "the graphics card's driver took over".to_owned()
            } else {
                return Err(format!("showing a frame: {e}").into());
            };
        }
        if frames == 0 {
            println!("beize-splash: the light runs, {width}x{height}");
        }
        frames += 1;
        if console() {
            break "the console has something to say".to_owned();
        }
        // The next frame's moment; those missed are left out.
        let next = FRAME * (began.elapsed().as_nanos() / FRAME.as_nanos() + 1) as u32;
        std::thread::sleep(next.saturating_sub(began.elapsed()));
    };
    Ok(format!(
        "{why}, after {frames} frames in {:.2} s",
        began.elapsed().as_secs_f32()
    ))
}

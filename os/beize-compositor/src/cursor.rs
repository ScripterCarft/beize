//! The pointer's image. The screen shows it on the cursor plane (`output`),
//! so moving the pointer draws nothing: the display engine places the
//! image, as on every Mac and in KWin and Mutter. Images are premultiplied
//! ARGB8888, the format of the cursor plane – and of Xcursor files.
//!
//! A client sets its own image (a surface with an shm buffer) or names one
//! (cursor-shape-v1, as GTK 4, Qt 6 and Chromium do). Its own is as large
//! as its surface in points, whatever its buffer's scale: shown at the
//! screen's scale, made smaller or larger to it (as Mutter scales a
//! cursor surface by its buffer scale against the monitor's). Where no client is
//! under the pointer, the compositor names one: the arrow, or a resize
//! arrow on a window's edge (`input`). Named images come from the cursor
//! theme "default" – Bibata Modern Classic (recipes/bibata-cursor.toml,
//! ADR 0028 §8) – read once each at `SIZE`; one the theme lacks is the
//! arrow. An animated one (waiting) shows each frame for its delay: the
//! state draws again when the next is due (`next_frame`).
//!
//! Without a cursor plane that fits the image, the pointer is drawn into
//! the frame instead (`Cursor::drawn`): then a move redraws the two small
//! rectangles it left and entered. That is the case in VMs: virtio-gpu
//! shows its cursor plane only to compositors that set the cursor's
//! hotspot (DRM_CLIENT_CAP_CURSOR_PLANE_HOTSPOT, Linux 6.8), which
//! Smithay's KMS layer cannot yet.

use std::collections::HashMap;
use std::time::Duration;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::input::pointer::{CursorIcon, CursorImageAttributes, CursorImageStatus};
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::Transform;
use smithay::wayland::compositor::with_states;
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::shm::with_buffer_contents;
use tracing::{debug, info, warn};
use xcursor::CursorTheme;

/// The theme's name: "default" inherits Beize's (recipes/bibata-cursor.toml),
/// as libXcursor and wayland-cursor look it up.
/// The largest image a client may name for the pointer, a side in pixels.
const MOST_SIZE: u32 = 512;

const THEME: &str = "default";
/// The pointer's size in points: GNOME's and KDE's default. Read from the
/// theme at this times the screen's scale (ADR 0034 §4).
const SIZE: u32 = 24;

/// A cursor image: premultiplied ARGB8888, rows without padding. `id`
/// changes with the pixels, so the screen copies them only then.
#[derive(Debug)]
pub struct Image {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub hotspot: (i32, i32),
    pub pixels: Vec<u8>,
}

/// A named cursor's frames, each with how long it shows; one for a still
/// one.
#[derive(Debug, Default)]
struct Frames(Vec<(Image, Duration)>);

impl Frames {
    /// The frame shown `elapsed` after it started, and when the next is
    /// due (from the start); none for a still one.
    fn at(&self, elapsed: Duration) -> Option<(&Image, Option<Duration>)> {
        let (first, _) = self.0.first()?;
        let cycle: Duration = self.0.iter().map(|(_, delay)| *delay).sum();
        if self.0.len() == 1 || cycle.is_zero() {
            return Some((first, None));
        }
        let cycles = elapsed.as_nanos() / cycle.as_nanos();
        let mut end = cycle * u32::try_from(cycles).unwrap_or(u32::MAX);
        let into = elapsed.saturating_sub(end);
        let mut shown = Duration::ZERO;
        for (image, delay) in &self.0 {
            shown += *delay;
            if into < shown {
                end += shown;
                return Some((image, Some(end)));
            }
        }
        Some((first, None))
    }
}

pub struct Cursor {
    pub status: CursorImageStatus,
    theme: CursorTheme,
    /// Named images, read on first use; empty where the theme has none.
    named: HashMap<CursorIcon, Frames>,
    /// When the named image was set: its animation counts from there.
    since: Duration,
    /// The client's image, from its cursor surface's last commit.
    surface: Option<Image>,
    /// The greeter's while its pointer is hidden: the arrow without a pixel,
    /// so that the plane still says where it is to the desktop that takes
    /// the screen over (`Output::cursor_stands`).
    keeps_place: bool,
    blank: Option<Image>,
    next_id: u64,
    /// The image drawn into the frame (`drawn`), by its id.
    drawn: Option<(u64, MemoryRenderBuffer)>,
    /// The screen's scale the named images are read for.
    scale: f64,
}

impl Cursor {
    pub fn new(keeps_place: bool) -> Cursor {
        let mut cursor = Cursor {
            status: CursorImageStatus::Hidden,
            theme: CursorTheme::load(THEME),
            named: HashMap::new(),
            since: Duration::ZERO,
            surface: None,
            keeps_place,
            blank: None,
            next_id: 1,
            drawn: None,
            scale: 1.0,
        };
        cursor.set(CursorImageStatus::default_named(), Duration::ZERO);
        cursor
    }

    /// The image to show `now`, or none (hidden, unless it keeps its place, or
    /// a client's surface without a usable buffer yet).
    pub fn image(&self, now: Duration) -> Option<&Image> {
        match &self.status {
            CursorImageStatus::Hidden => self.blank.as_ref(),
            CursorImageStatus::Named(icon) => self
                .frames(*icon)
                .at(now.saturating_sub(self.since))
                .map(|(image, _)| image),
            CursorImageStatus::Surface(_) => self.surface.as_ref(),
        }
    }

    /// When an animated image shows its next frame, after `now`.
    pub fn next_frame(&self, now: Duration) -> Option<Duration> {
        let CursorImageStatus::Named(icon) = &self.status else {
            return None;
        };
        let (_, next) = self.frames(*icon).at(now.saturating_sub(self.since))?;
        next.map(|next| self.since + next)
    }

    /// The named image, else the arrow.
    fn frames(&self, icon: CursorIcon) -> &Frames {
        static NONE: Frames = Frames(Vec::new());
        [icon, CursorIcon::Default]
            .iter()
            .filter_map(|icon| self.named.get(icon))
            .find(|frames| !frames.0.is_empty())
            .unwrap_or(&NONE)
    }

    /// Shows `status` from `now`; the same named image again changes
    /// nothing, so an animation runs on.
    pub fn set(&mut self, status: CursorImageStatus, now: Duration) {
        if let (CursorImageStatus::Named(old), CursorImageStatus::Named(new)) =
            (&self.status, &status)
            && old == new
        {
            return;
        }
        let surface = match &status {
            CursorImageStatus::Surface(surface) => Some(surface.clone()),
            _ => None,
        };
        if let CursorImageStatus::Named(icon) = &status {
            for icon in [*icon, CursorIcon::Default] {
                if !self.named.contains_key(&icon) {
                    let frames = self.load(icon);
                    self.named.insert(icon, frames);
                }
            }
        }
        self.status = status;
        self.since = now;
        self.surface = None;
        self.leave_place();
        if let Some(surface) = surface {
            self.committed(&surface);
        }
    }

    /// The hidden pointer's image, if it is to have one.
    fn leave_place(&mut self) {
        self.blank = None;
        if !self.keeps_place || self.status != CursorImageStatus::Hidden {
            return;
        }
        if !self.named.contains_key(&CursorIcon::Default) {
            let frames = self.load(CursorIcon::Default);
            self.named.insert(CursorIcon::Default, frames);
        }
        let id = self.next_id;
        let blank = self
            .frames(CursorIcon::Default)
            .at(Duration::ZERO)
            .map(|(arrow, _)| Image {
                id,
                pixels: vec![0; arrow.pixels.len()],
                ..*arrow
            });
        self.blank = blank;
        self.next_id += 1;
    }

    /// For a screen of `scale`: the named images are read again at their
    /// size there, the one showing at once.
    pub fn set_scale(&mut self, scale: f64) {
        if scale == self.scale {
            return;
        }
        self.scale = scale;
        self.named.clear();
        self.drawn = None;
        // The client's image too, from its buffer still attached.
        if let CursorImageStatus::Surface(surface) = &self.status {
            let id = self.next_id;
            self.next_id += 1;
            self.surface = surface_image(surface, id, scale);
        }
        if let CursorImageStatus::Named(icon) = &self.status {
            for icon in [*icon, CursorIcon::Default] {
                if !self.named.contains_key(&icon) {
                    let frames = self.load(icon);
                    self.named.insert(icon, frames);
                }
            }
        }
        self.leave_place();
    }

    /// The theme's frames for `icon` at `SIZE` times the scale, by its name
    /// or an older one (X11's cursor font, which themes link).
    fn load(&mut self, icon: CursorIcon) -> Frames {
        let names = std::iter::once(icon.name()).chain(icon.alt_names().iter().copied());
        let Some(file) = names.clone().find_map(|name| self.theme.load_icon(name)) else {
            let names: Vec<&str> = names.collect();
            warn!("the cursor theme has no {}", names.join(" or "));
            return Frames::default();
        };
        let images = std::fs::read(&file)
            .ok()
            .and_then(|data| xcursor::parser::parse_xcursor(&data))
            .unwrap_or_default();
        // `SIZE` in pixels: the smallest size the file has at least as
        // large, else its largest; its frames in the file's order, made
        // smaller to the size wanted (Mutter scales the theme's image for
        // a fractional scale too: Beize's theme keeps 24 and 48 px).
        let want = (f64::from(SIZE) * self.scale).round() as u32;
        let size = images
            .iter()
            .map(|i| i.size)
            .filter(|&size| size >= want)
            .min()
            .or_else(|| images.iter().map(|i| i.size).max());
        let Some(size) = size else {
            warn!("the cursor {} cannot be read", file.display());
            return Frames::default();
        };
        let mut frames = Vec::new();
        for image in images.into_iter().filter(|i| i.size == size) {
            let id = self.next_id;
            self.next_id += 1;
            let (Ok(x), Ok(y)) = (i32::try_from(image.xhot), i32::try_from(image.yhot)) else {
                continue;
            };
            let read = Image {
                id,
                width: image.width,
                height: image.height,
                hotspot: (x, y),
                // The file's bytes: premultiplied ARGB, little-endian.
                pixels: image.pixels_rgba,
            };
            let shown = if size > want {
                resized(&read, f64::from(want) / f64::from(size))
            } else {
                read
            };
            frames.push((shown, Duration::from_millis(image.delay.into())));
        }
        // Once each, for the smoke test (tools/bz, `desktop`).
        let n = frames.len();
        let s = if n == 1 { "" } else { "s" };
        let shown = want.min(size);
        if shown == size {
            info!("cursor {}: {n} frame{s} at {size} px", icon.name());
        } else {
            info!(
                "cursor {}: {n} frame{s} at {shown} px (of {size})",
                icon.name()
            );
        }
        Frames(frames)
    }

    /// The surface committed: if it is the cursor, its new image.
    pub fn committed(&mut self, surface: &WlSurface) -> bool {
        if !matches!(&self.status, CursorImageStatus::Surface(s) if s == surface) {
            return false;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.surface = surface_image(surface, id, self.scale);
        true
    }

    /// The client's surface if its image lies in the GPU's memory (a dmabuf):
    /// its pixels are not copied, so the frame draws the surface itself. With
    /// its hotspot, in points.
    pub fn on_gpu(&self) -> Option<(&WlSurface, (i32, i32))> {
        let surface = self.surface().filter(|_| self.surface.is_none())?;
        let most = MOST_SIZE as i32;
        with_renderer_surface_state(surface, |s| {
            let size = s.surface_size()?;
            get_dmabuf(s.buffer()?).ok()?;
            (size.w <= most && size.h <= most).then_some(())
        })
        .flatten()?;
        Some((surface, hotspot(surface)))
    }

    pub fn surface(&self) -> Option<&WlSurface> {
        match &self.status {
            CursorImageStatus::Surface(surface) => Some(surface),
            _ => None,
        }
    }

    /// The image `now` as a buffer to draw into the frame, where the
    /// screen has no cursor plane for it; kept while the image stays, so
    /// the renderer uploads it once. With its hotspot.
    pub fn drawn(&mut self, now: Duration) -> Option<(MemoryRenderBuffer, (i32, i32))> {
        let (id, hotspot) = self.image(now).map(|i| (i.id, i.hotspot))?;
        if self.drawn.as_ref().is_none_or(|(drawn, _)| *drawn != id) {
            let image = self.image(now)?;
            let buffer = MemoryRenderBuffer::from_slice(
                &image.pixels,
                Fourcc::Argb8888,
                (image.width as i32, image.height as i32),
                1,
                Transform::Normal,
                None,
            );
            self.drawn = Some((id, buffer));
        }
        self.drawn
            .as_ref()
            .map(|(_, buffer)| (buffer.clone(), hotspot))
    }
}

/// `image` resized by `factor`: each new pixel the mean of the old pixels
/// it covers, weighted by how much – premultiplied, so that is right for
/// colour and alpha alike; larger, each old pixel spreads over the new ones
/// it covers. The hotspot goes with it.
fn resized(image: &Image, factor: f64) -> Image {
    let (w, h) = (image.width as usize, image.height as usize);
    let new = |n: usize| ((n as f64 * factor).round() as usize).max(1);
    let (nw, nh) = (new(w), new(h));
    // How much of each old pixel along an axis falls in each new one.
    let weights = |old: usize, new: usize| -> Vec<Vec<(usize, f64)>> {
        let step = old as f64 / new as f64;
        (0..new)
            .map(|i| {
                let (from, to) = (i as f64 * step, (i + 1) as f64 * step);
                (from.floor() as usize..(to.ceil() as usize).min(old))
                    .map(|j| {
                        let part = (to.min(j as f64 + 1.0) - from.max(j as f64)) / step;
                        (j, part)
                    })
                    .filter(|&(_, part)| part > 0.0)
                    .collect()
            })
            .collect()
    };
    let (across, down) = (weights(w, nw), weights(h, nh));
    let mut pixels = Vec::with_capacity(nw * nh * 4);
    for rows in &down {
        for columns in &across {
            let mut sum = [0.0f64; 4];
            for &(y, wy) in rows {
                for &(x, wx) in columns {
                    let at = (y * w + x) * 4;
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += f64::from(image.pixels.get(at + c).copied().unwrap_or(0)) * wx * wy;
                    }
                }
            }
            pixels.extend(sum.map(|s| s.round().clamp(0.0, 255.0) as u8));
        }
    }
    let at = |v: i32| (f64::from(v) * factor).round() as i32;
    Image {
        id: image.id,
        width: nw as u32,
        height: nh as u32,
        hotspot: (at(image.hotspot.0), at(image.hotspot.1)),
        pixels,
    }
}

/// Where in the client's `surface` the pointer points, in points.
fn hotspot(surface: &WlSurface) -> (i32, i32) {
    let at = with_states(surface, |states| {
        states
            .data_map
            .get::<std::sync::Mutex<CursorImageAttributes>>()
            .and_then(|a| a.lock().ok().map(|a| a.hotspot))
    })
    .unwrap_or_default();
    (at.x, at.y)
}

/// The client's image for a screen of `scale`: its shm buffer, copied
/// (cursors are tiny and change rarely), resized from the buffer's pixels
/// to the surface's size in points times `scale` (`shown`). Other buffers
/// (dmabuf) are drawn as they are (`Cursor::on_gpu`).
fn surface_image(surface: &WlSurface, id: u64, scale: f64) -> Option<Image> {
    let (buffer, points) =
        with_renderer_surface_state(surface, |s| s.buffer().cloned().zip(s.surface_size()))
            .flatten()?;
    let copied = with_buffer_contents(&buffer, |pool, len, data| {
        let opaque = match data.format {
            wl_shm::Format::Argb8888 => false,
            wl_shm::Format::Xrgb8888 => true,
            other => {
                debug!("cursor buffer in {other:?}: not shown");
                return None;
            }
        };
        let (width, height) = (
            u32::try_from(data.width).ok()?,
            u32::try_from(data.height).ok()?,
        );
        // No cursor is this large; copying one would stand the compositor.
        if width > MOST_SIZE || height > MOST_SIZE {
            return None;
        }
        let offset = usize::try_from(data.offset).ok()?;
        let stride = usize::try_from(data.stride).ok()?;
        let row = width as usize * 4;
        let end = offset.checked_add(stride.checked_mul(height as usize)?)?;
        if stride < row || end > len {
            return None;
        }
        // SAFETY: Smithay maps the client's pool for `len` bytes for as long
        // as this closure runs; the rows read lie inside it (checked above).
        // The client may write meanwhile – then the image is torn, which
        // only it sees.
        let pool = unsafe { std::slice::from_raw_parts(pool, len) };
        let mut pixels = Vec::with_capacity(row * height as usize);
        for y in 0..height as usize {
            let start = offset + y * stride;
            pixels.extend_from_slice(&pool[start..start + row]);
        }
        if opaque {
            pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|p| p[3] = 0xff);
        }
        Some(Image {
            id,
            width,
            height,
            hotspot: hotspot(surface),
            pixels,
        })
    });
    let image = copied.ok().flatten()?;
    shown(image, points.w, scale)
}

/// A client's cursor `image` – its hotspot still in the surface's points –
/// for a screen of `scale`, its surface `points` wide: the buffer's pixels
/// per point are its scale (wl_surface.set_buffer_scale, or a viewport),
/// the image resized from them to the screen's, the hotspot in its pixels.
/// None if it would be larger than `MOST_SIZE`: a viewport makes any size of a
/// single pixel.
fn shown(image: Image, points: i32, scale: f64) -> Option<Image> {
    let per_point = f64::from(image.width) / f64::from(points.max(1));
    let at = |v: i32| (f64::from(v) * per_point).round() as i32;
    let image = Image {
        hotspot: (at(image.hotspot.0), at(image.hotspot.1)),
        ..image
    };
    let factor = scale / per_point;
    if f64::from(image.width.max(image.height)) * factor > f64::from(MOST_SIZE) {
        return None;
    }
    Some(if (factor - 1.0).abs() < 1e-9 {
        image
    } else {
        resized(&image, factor)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The desktop that follows reads the place from the plane, with the
    /// arrow's hotspot (`State::pointer_stays`).
    #[test]
    fn hidden_at_the_greeter_the_pointer_keeps_its_place() {
        let mut cursor = Cursor::new(true);
        let arrow = Image {
            id: 7,
            width: 2,
            height: 2,
            hotspot: (1, 0),
            pixels: vec![255; 16],
        };
        let frames = Frames(vec![(arrow, Duration::ZERO)]);
        cursor.named.insert(CursorIcon::Default, frames);
        cursor.set(CursorImageStatus::Hidden, Duration::ZERO);
        let image = cursor.image(Duration::ZERO).expect("an image");
        assert_eq!((image.width, image.height, image.hotspot), (2, 2, (1, 0)));
        assert_eq!(image.pixels, vec![0; 16]);
        assert_ne!(image.id, 7);

        let mut desktop = Cursor::new(false);
        desktop.set(CursorImageStatus::Hidden, Duration::ZERO);
        assert!(desktop.image(Duration::ZERO).is_none());
    }

    #[test]
    fn made_smaller_each_pixel_is_the_mean_it_covers() {
        // 4 x 4 of two columns, white and clear, down to 3 x 3 (48 to 36
        // px, scale 1.5): the middle pixel covers both halves.
        let mut pixels = Vec::new();
        for _ in 0..4 {
            for x in 0..4 {
                let v = if x < 2 { 255 } else { 0 };
                pixels.extend([v, v, v, v]);
            }
        }
        let image = Image {
            id: 1,
            width: 4,
            height: 4,
            hotspot: (4, 2),
            pixels,
        };
        let small = resized(&image, 0.75);
        assert_eq!((small.width, small.height), (3, 3));
        assert_eq!(small.hotspot, (3, 2));
        let row: Vec<u8> = small.pixels[..12].iter().step_by(4).copied().collect();
        assert_eq!(row, vec![255, 128, 0]);
    }

    #[test]
    fn a_client_image_is_as_large_as_its_surface_at_the_screen_scale() {
        // 48 x 48 pixels at buffer scale 2: a surface of 24 points, its
        // hotspot at 4, 2 points.
        let image = |hotspot| Image {
            id: 1,
            width: 48,
            height: 48,
            hotspot,
            pixels: vec![255; 48 * 48 * 4],
        };
        let at_one = shown(image((4, 2)), 24, 1.0).expect("shown");
        assert_eq!((at_one.width, at_one.hotspot), (24, (4, 2)));
        let at_two = shown(image((4, 2)), 24, 2.0).expect("shown");
        assert_eq!((at_two.width, at_two.hotspot), (48, (8, 4)));
        let at_one_and_a_half = shown(image((4, 2)), 24, 1.5).expect("shown");
        assert_eq!(
            (at_one_and_a_half.width, at_one_and_a_half.hotspot),
            (36, (6, 3))
        );
        // Buffer scale 1 on a screen of 2: twice as large, nothing lost.
        let small = Image {
            width: 24,
            height: 24,
            pixels: vec![255; 24 * 24 * 4],
            ..image((4, 2))
        };
        let larger = shown(small, 24, 2.0).expect("shown");
        assert_eq!((larger.width, larger.hotspot), (48, (8, 4)));
        assert!(larger.pixels.iter().all(|&b| b == 255));
        // One pixel stretched by a viewport, wide or tall: not shown.
        let pixel = |(width, height)| Image {
            width,
            height,
            pixels: vec![255; (width * height * 4) as usize],
            ..image((0, 0))
        };
        assert!(shown(pixel((1, 1)), 100_000, 1.0).is_none());
        assert!(shown(pixel((1, 512)), 512, 1.0).is_none());
    }

    fn image(id: u64) -> Image {
        Image {
            id,
            width: 1,
            height: 1,
            hotspot: (0, 0),
            pixels: vec![0; 4],
        }
    }

    #[test]
    fn a_still_image_has_no_next_frame() {
        let frames = Frames(vec![(image(1), Duration::from_millis(40))]);
        let (shown, next) = frames.at(Duration::from_secs(5)).unwrap();
        assert_eq!((shown.id, next), (1, None));
        assert!(Frames::default().at(Duration::ZERO).is_none());
    }

    #[test]
    fn an_animation_shows_each_frame_for_its_delay_and_runs_round() {
        let ms = Duration::from_millis;
        let frames = Frames(vec![(image(1), ms(40)), (image(2), ms(60))]);
        let at = |t| {
            let (image, next) = frames.at(ms(t)).unwrap();
            (image.id, next)
        };
        assert_eq!(at(0), (1, Some(ms(40))));
        assert_eq!(at(39), (1, Some(ms(40))));
        assert_eq!(at(40), (2, Some(ms(100))));
        // The second round.
        assert_eq!(at(100), (1, Some(ms(140))));
        assert_eq!(at(1050), (2, Some(ms(1100))));
    }
}

//! One screen: its mode, its images and Beize's own frame loop (ADR 0027
//! §6) – atomic KMS through Smithay's `DrmSurface`, without GBM. Images
//! come from a swapchain (Vulkan's allocator on a GPU with a Vulkan
//! driver, dumb buffers with lavapipe) and reach KMS as framebuffers.
//!
//! A frame is drawn only when something changed (Smithay's damage tracker,
//! with each image's age), at most one waits for its vblank, and KMS shows
//! it once the GPU's fence signals (IN_FENCE_FD): the CPU never waits for
//! the GPU. lavapipe has no fence KMS could wait for: its frame goes to KMS
//! once a thread saw it finished (`show_drawn`). With nothing changing, nothing is drawn or committed – the
//! display engine keeps scanning out the last image, as on a Mac.
//!
//! The pointer lies on the cursor plane: a move is a commit of that plane
//! alone, without drawing (`CursorPlane`).

use std::cell::RefCell;
use std::os::fd::{AsFd, OwnedFd};
use std::time::Duration;

use smithay::backend::allocator::dmabuf::{AsDmabuf, Dmabuf};
use smithay::backend::allocator::dumb::DumbBuffer;
use smithay::backend::allocator::vulkan::VulkanImage;
use smithay::backend::allocator::{Allocator, Buffer, Fourcc, Modifier, Slot, Swapchain};
use smithay::backend::drm::exporter::{ExportBuffer, ExportFramebuffer};
use smithay::backend::drm::{
    DrmDevice, DrmDeviceFd, DrmEventMetadata, DrmEventTime, DrmSurface, Framebuffer, PlaneConfig,
    PlaneDamageClips, PlaneState,
};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::{RenderElement, RenderElementStates};
use smithay::backend::renderer::{Bind, ExportMem};
use smithay::reexports::drm::buffer::{
    Buffer as _, DrmFourcc, DrmModifier, Handle as BufferHandle, PlanarBuffer,
};
use smithay::reexports::drm::control::{
    Device as _, FbCmd2Flags, Mode, ModeFlags, ModeTypeFlags, connector, dumbbuffer, framebuffer,
    plane,
};
use smithay::reexports::drm::{Device as _, VblankWaitFlags, VblankWaitTarget};
use smithay::utils::{Clock, Monotonic, Physical, Point, Rectangle, Transform};
use tracing::{debug, info, warn};

use crate::cursor;
use crate::error::{Context, Result, error};
use crate::pacing::{Pacing, Parts, Times};
use crate::render::{Target, VkRenderer, pending, signalled_at};
use crate::schedule::{Plan, Schedule};

/// What the screen is, for clients (`wl_output`).
#[derive(Debug, Clone)]
pub struct Info {
    /// The connector, as the kernel names it ("DP-1").
    pub name: String,
    /// Millimetres, if the screen says.
    pub size_mm: (i32, i32),
    pub mode: Mode,
}

/// What [`best_mode`] weighs of a mode.
struct Candidate {
    size: (u16, u16),
    millihertz: u32,
    preferred: bool,
    interlaced: bool,
}

/// The screen's mode: the size of the preferred one (the panel's own) at
/// the highest refresh rate it has, as KWin chooses. A monitor's preferred
/// mode is often not its fastest (a 240 Hz panel may prefer 60 Hz, or list
/// 240 Hz only in DisplayID). No interlaced modes; without a preferred
/// mode, the first one's size.
fn best_mode(modes: &[Candidate]) -> usize {
    let size = modes
        .iter()
        .find(|m| m.preferred)
        .or(modes.first())
        .map(|m| m.size);
    modes
        .iter()
        .enumerate()
        .filter(|(_, m)| Some(m.size) == size && !m.interlaced)
        // Equally fast: the preferred, then the first listed.
        .max_by_key(|(i, m)| (m.millihertz, m.preferred, std::cmp::Reverse(*i)))
        .map_or(0, |(i, _)| i)
}

/// The connector, as the kernel names it ("DP-1").
pub fn name(connector: &connector::Info) -> String {
    format!(
        "{}-{}",
        connector.interface().as_str(),
        connector.interface_id()
    )
}

/// A screen is connected there and names its modes.
pub fn connected(connector: &connector::Info) -> bool {
    connector.state() == connector::State::Connected && !connector.modes().is_empty()
}

/// What the `connector`'s screen is, in its mode ([`best_mode`]): all
/// that clients learn of it, read without taking it.
pub fn info(connector: &connector::Info) -> Result<Info> {
    let modes = connector.modes();
    let mode = *modes
        .get(best_mode(
            &modes
                .iter()
                .map(|m| Candidate {
                    size: m.size(),
                    millihertz: crate::gpu::millihertz(m),
                    preferred: m.mode_type().contains(ModeTypeFlags::PREFERRED),
                    interlaced: m.flags().contains(ModeFlags::INTERLACE),
                })
                .collect::<Vec<_>>(),
        ))
        .context("the screen names no mode")?;
    let size_mm = connector.size().unwrap_or_default();
    Ok(Info {
        name: name(connector),
        size_mm: (
            i32::try_from(size_mm.0).unwrap_or(0),
            i32::try_from(size_mm.1).unwrap_or(0),
        ),
        mode,
    })
}

/// Takes the `connector`'s screen in its mode ([`info`]), on a CRTC that
/// can drive it.
pub fn surface(drm: &mut DrmDevice, connector: &connector::Info) -> Result<(DrmSurface, Info)> {
    let fd = drm.device_fd().clone();
    let resources = fd.resource_handles().context("DRM resources")?;
    let info = info(connector)?;
    let mode = info.mode;
    let crtc = connector
        .encoders()
        .iter()
        .filter_map(|&e| fd.get_encoder(e).ok())
        .flat_map(|e| resources.filter_crtcs(e.possible_crtcs()))
        .next()
        .context("no CRTC for the connector")?;
    let (w, h) = mode.size();
    let name = &info.name;
    // The mode the screen had when taken, the console's: a different
    // one makes the monitor lock on anew (the black gap on the way to
    // the session, as its commit says).
    let had = connector
        .current_encoder()
        .and_then(|e| fd.get_encoder(e).ok())
        .and_then(|e| e.crtc())
        .and_then(|c| fd.get_crtc(c).ok())
        .and_then(|c| c.mode())
        .map_or("none".to_string(), |m| {
            let (w, h) = m.size();
            format!("{w}x{h} at {} Hz", m.vrefresh())
        });
    info!(
        "screen {name}: {w}x{h} at {} Hz, it had {had}",
        mode.vrefresh()
    );
    let surface = drm
        .create_surface(crtc, mode, &[connector.handle()])
        .context("taking the screen")?;
    let planes = surface.planes();
    let handles =
        |p: &[smithay::backend::drm::PlaneInfo]| p.iter().map(|p| p.handle).collect::<Vec<_>>();
    debug!(
        "planes of {crtc:?}: primary {:?}, cursor {:?}, overlay {:?}; all: {:?}",
        handles(&planes.primary),
        handles(&planes.cursor),
        handles(&planes.overlay),
        fd.plane_handles().ok()
    );
    Ok((surface, info))
}

/// A framebuffer for a dmabuf from Vulkan's allocator: each plane imported
/// into KMS (PRIME), added with its modifier. Smithay has this only through
/// GBM (ADR 0027 §6).
#[derive(Debug)]
pub struct DmabufExporter;

#[derive(Debug)]
pub struct DmabufFramebuffer {
    fd: DrmDeviceFd,
    handle: framebuffer::Handle,
    format: smithay::backend::allocator::Format,
}

impl AsRef<framebuffer::Handle> for DmabufFramebuffer {
    fn as_ref(&self) -> &framebuffer::Handle {
        &self.handle
    }
}

impl Framebuffer for DmabufFramebuffer {
    fn format(&self) -> smithay::backend::allocator::Format {
        self.format
    }
}

impl Drop for DmabufFramebuffer {
    fn drop(&mut self) {
        if let Err(e) = self.fd.destroy_framebuffer(self.handle) {
            warn!("removing a framebuffer: {e}");
        }
    }
}

struct Planes {
    size: (u32, u32),
    format: DrmFourcc,
    modifier: Option<DrmModifier>,
    pitches: [u32; 4],
    handles: [Option<BufferHandle>; 4],
    offsets: [u32; 4],
}

impl PlanarBuffer for Planes {
    fn size(&self) -> (u32, u32) {
        self.size
    }
    fn format(&self) -> DrmFourcc {
        self.format
    }
    fn modifier(&self) -> Option<DrmModifier> {
        self.modifier
    }
    fn pitches(&self) -> [u32; 4] {
        self.pitches
    }
    fn handles(&self) -> [Option<BufferHandle>; 4] {
        self.handles
    }
    fn offsets(&self) -> [u32; 4] {
        self.offsets
    }
}

fn add_dmabuf(fd: &DrmDeviceFd, dmabuf: &Dmabuf) -> Result<DmabufFramebuffer> {
    let format = dmabuf.format();
    let mut planes = Planes {
        size: (dmabuf.width(), dmabuf.height()),
        // Opaque: the screen shows no alpha (as Smithay's use_opaque).
        format: match format.code {
            Fourcc::Argb8888 => Fourcc::Xrgb8888,
            code => code,
        },
        modifier: explicit(format.modifier),
        pitches: [0; 4],
        handles: [None; 4],
        offsets: [0; 4],
    };
    for (i, ((plane, stride), offset)) in dmabuf
        .handles()
        .zip(dmabuf.strides())
        .zip(dmabuf.offsets())
        .enumerate()
    {
        planes.handles[i] = Some(fd.prime_fd_to_buffer(plane).context("PRIME import")?);
        planes.pitches[i] = stride;
        planes.offsets[i] = offset;
    }
    let flags = if planes.modifier.is_some() {
        FbCmd2Flags::MODIFIERS
    } else {
        FbCmd2Flags::empty()
    };
    let added = fd.add_planar_framebuffer(&planes, flags);
    // The framebuffer holds the buffer now; our GEM handles go (once each).
    let mut closed = Vec::new();
    for handle in planes.handles.into_iter().flatten() {
        if !closed.contains(&handle) {
            if let Err(e) = fd.close_buffer(handle) {
                warn!("closing a GEM handle: {e}");
            }
            closed.push(handle);
        }
    }
    Ok(DmabufFramebuffer {
        fd: fd.clone(),
        handle: added.context("adding a framebuffer")?,
        format,
    })
}

/// A modifier for AddFB2, or none for linear: KMS takes "no modifier" as
/// linear, and drivers without modifier support (virtio-gpu) refuse even
/// an explicit LINEAR.
fn explicit(modifier: Modifier) -> Option<DrmModifier> {
    match modifier {
        Modifier::Linear | Modifier::Invalid => None,
        m => Some(m),
    }
}

/// A dumb buffer as a framebuffer, through AddFB2 with its own GEM handle,
/// implicitly linear.
fn add_dumb(
    fd: &DrmDeviceFd,
    handle: &dumbbuffer::DumbBuffer,
    format: DrmFourcc,
) -> Result<framebuffer::Handle> {
    let planes = Planes {
        size: handle.size(),
        format,
        modifier: None,
        pitches: [handle.pitch(), 0, 0, 0],
        handles: [Some(handle.handle()), None, None, None],
        offsets: [0; 4],
    };
    fd.add_planar_framebuffer(&planes, FbCmd2Flags::empty())
        .context("adding a framebuffer")
}

/// Dumb buffers through AddFB2 with their own GEM handle, implicitly
/// linear. Smithay's exporter names LINEAR and, refused, falls back to the
/// legacy AddFB with a warning.
#[derive(Debug)]
pub struct DumbExporter;

impl ExportFramebuffer<DumbBuffer> for DumbExporter {
    type Framebuffer = DmabufFramebuffer;
    type Error = crate::error::Error;

    fn add_framebuffer(
        &self,
        drm: &DrmDeviceFd,
        buffer: ExportBuffer<'_, DumbBuffer>,
        _use_opaque: bool,
    ) -> Result<Option<DmabufFramebuffer>> {
        let ExportBuffer::Allocator(dumb) = buffer else {
            return Ok(None);
        };
        Ok(Some(DmabufFramebuffer {
            fd: drm.clone(),
            handle: add_dumb(drm, dumb.handle(), Fourcc::Xrgb8888)?,
            format: dumb.format(),
        }))
    }

    fn can_add_framebuffer(&self, buffer: &ExportBuffer<'_, DumbBuffer>) -> bool {
        matches!(buffer, ExportBuffer::Allocator(_))
    }
}

impl ExportFramebuffer<VulkanImage> for DmabufExporter {
    type Framebuffer = DmabufFramebuffer;
    type Error = crate::error::Error;

    fn add_framebuffer(
        &self,
        drm: &DrmDeviceFd,
        buffer: ExportBuffer<'_, VulkanImage>,
        _use_opaque: bool,
    ) -> Result<Option<DmabufFramebuffer>> {
        match buffer {
            ExportBuffer::Allocator(image) => {
                let dmabuf = image.export().context("exporting a Vulkan image")?;
                add_dmabuf(drm, &dmabuf).map(Some)
            }
            ExportBuffer::Wayland(_) => Ok(None),
        }
    }

    fn can_add_framebuffer(&self, buffer: &ExportBuffer<'_, VulkanImage>) -> bool {
        matches!(buffer, ExportBuffer::Allocator(_))
    }
}

/// One image of the cursor plane: a dumb buffer (linear ARGB8888, which
/// every cursor plane takes) and its framebuffer.
struct CursorBuffer {
    fd: DrmDeviceFd,
    dumb: Option<dumbbuffer::DumbBuffer>,
    framebuffer: framebuffer::Handle,
    /// The `cursor::Image` it holds.
    image: Option<u64>,
}

impl CursorBuffer {
    fn new(fd: &DrmDeviceFd, (w, h): (u32, u32)) -> Result<CursorBuffer> {
        let dumb = fd
            .create_dumb_buffer((w, h), DrmFourcc::Argb8888, 32)
            .context("cursor buffer")?;
        let framebuffer = match add_dumb(fd, &dumb, DrmFourcc::Argb8888) {
            Ok(framebuffer) => framebuffer,
            Err(e) => {
                let _ = fd.destroy_dumb_buffer(dumb);
                return Err(e);
            }
        };
        Ok(CursorBuffer {
            fd: fd.clone(),
            dumb: Some(dumb),
            framebuffer,
            image: None,
        })
    }

    /// Copies `image` in, the rest transparent. Never the buffer on the
    /// screen: the display engine would show it half written.
    fn write(&mut self, image: &cursor::Image) -> Result<()> {
        let dumb = self.dumb.as_mut().context("cursor buffer")?;
        let pitch = dumb.pitch() as usize;
        let mut map = self
            .fd
            .map_dumb_buffer(dumb)
            .context("mapping the cursor buffer")?;
        map.fill(0);
        let row = image.width as usize * 4;
        for (y, line) in image.pixels.chunks_exact(row).enumerate() {
            map[y * pitch..y * pitch + row].copy_from_slice(line);
        }
        self.image = Some(image.id);
        Ok(())
    }
}

impl Drop for CursorBuffer {
    fn drop(&mut self) {
        let _ = self.fd.destroy_framebuffer(self.framebuffer);
        if let Some(dumb) = self.dumb.take()
            && let Err(e) = self.fd.destroy_dumb_buffer(dumb)
        {
            warn!("removing a cursor buffer: {e}");
        }
    }
}

/// Where the cursor plane is and what it shows: top-left corner and image.
type Placement = (Point<i32, Physical>, u64);

/// The cursor plane with two buffers: a new image goes into the one not on
/// the screen, then the two swap.
struct CursorPlane {
    handle: plane::Handle,
    size: (u32, u32),
    buffers: [CursorBuffer; 2],
    front: usize,
    /// On the screen (or committed for the next vblank); None: hidden.
    shown: Option<Placement>,
    /// What is on the plane is another session's, the greeter's pointer say:
    /// the next commit sets it, even to hidden.
    foreign: bool,
    /// Commited, not yet confirmed: becomes `front` and `shown`.
    pending: Option<(usize, Option<Placement>)>,
}

impl CursorPlane {
    fn new(fd: &DrmDeviceFd, size: (u32, u32), surface: &DrmSurface) -> Option<CursorPlane> {
        let handle = surface.planes().cursor.first()?.handle;
        match (CursorBuffer::new(fd, size), CursorBuffer::new(fd, size)) {
            (Ok(a), Ok(b)) => Some(CursorPlane {
                handle,
                size,
                buffers: [a, b],
                front: 0,
                shown: None,
                foreign: true,
                pending: None,
            }),
            (Err(e), _) | (_, Err(e)) => {
                warn!("no cursor plane: {e}");
                None
            }
        }
    }

    fn fits(&self, image: &cursor::Image) -> bool {
        image.width <= self.size.0 && image.height <= self.size.1
    }

    /// The plane's new state, if the cursor changed. An image that does not
    /// fit (`fits`) is drawn into the frame by the caller and hides the plane.
    fn update(
        &mut self,
        cursor: Option<(&cursor::Image, Point<i32, Physical>)>,
    ) -> Result<Option<PlaneState<'static>>> {
        let cursor = cursor.filter(|(image, _)| self.fits(image));
        let wanted = cursor.map(|(image, at)| {
            (
                at - Point::from((image.hotspot.0, image.hotspot.1)),
                image.id,
            )
        });
        if wanted == self.shown && !self.foreign {
            return Ok(None);
        }
        let Some(((at, id), image)) = wanted.zip(cursor.map(|(image, _)| image)) else {
            self.pending = Some((self.front, None));
            return Ok(Some(PlaneState {
                handle: self.handle,
                config: None,
            }));
        };
        let mut buffer = self.front;
        if self.buffers[buffer].image != Some(id) {
            buffer = 1 - self.front;
            self.buffers[buffer].write(image)?;
        }
        self.pending = Some((buffer, wanted));
        let (w, h) = (self.size.0 as i32, self.size.1 as i32);
        Ok(Some(PlaneState {
            handle: self.handle,
            config: Some(PlaneConfig {
                src: Rectangle::from_size((w, h).into()).to_f64(),
                dst: Rectangle::new(at, (w, h).into()),
                transform: Transform::Normal,
                alpha: 1.0,
                damage_clips: None,
                fb: self.buffers[buffer].framebuffer,
                fence: None,
            }),
        }))
    }

    fn committed(&mut self) {
        if let Some((front, shown)) = self.pending.take() {
            self.front = front;
            self.shown = shown;
            self.foreign = false;
        }
    }
}

/// What a swapchain image keeps: its framebuffer and the renderer's target.
struct Image<F> {
    framebuffer: F,
    target: RefCell<Target>,
}

/// What the damage tracker clears to where nothing is drawn: only before
/// the background (`backdrop`) is, or if it cannot be.
const BACKGROUND: [f32; 4] = [0.08, 0.10, 0.14, 1.0];

/// A commit whose vblank has not come after this long is a driver's bug
/// (KWin's `s_pageflipTimeout`, drm_gpu.h): said, and waited for further.
pub const FLIP_TIMEOUT: Duration = Duration::from_secs(1);

/// The time between two vblanks of `mode`.
fn period(mode: &Mode) -> Duration {
    let millihertz = crate::gpu::millihertz(mode).max(1);
    Duration::from_nanos(1_000_000_000_000 / u64::from(millihertz))
}

/// How long a vblank of `mode` lasts: its blank lines (total less shown)
/// at the time a line takes, as Mutter and KWin compute it.
fn blank(mode: &Mode) -> Duration {
    blank_lines(mode.size().1, mode.vsync().2, mode.hsync().2, mode.clock())
}

/// `vtotal - vdisplay` lines of `htotal` pixels at `khz`.
fn blank_lines(vdisplay: u16, vtotal: u16, htotal: u16, khz: u32) -> Duration {
    let lines = u64::from(vtotal.saturating_sub(vdisplay));
    Duration::from_nanos(lines * u64::from(htotal) * 1_000_000 / u64::from(khz).max(1))
}

/// A drawn frame waiting for its vblank: its image, its times, its fence
/// (when the GPU is done), its submission (for its GPU time), whether the
/// schedule learns from it (not from one that also set up a buffer or the
/// mode) and the vblank it was planned for, if one.
struct Pending<B: Buffer> {
    aim: Option<Duration>,
    slot: Slot<B>,
    submission: u64,
    times: Times,
    fence: Option<OwnedFd>,
    learn: bool,
}

/// A frame on its way to KMS: what its commit needs, at once or, where
/// the driver has no fences, once it is drawn (`Output::show_drawn`).
struct Drawn<B: Buffer> {
    slot: Slot<B>,
    /// It brings a new image; else only the cursor moved.
    damaged: bool,
    clips: Option<PlaneDamageClips>,
    cursor: Option<PlaneState<'static>>,
    fence: Option<OwnedFd>,
    submission: u64,
    requested: Duration,
    began: Duration,
    parts: Parts,
    learn: bool,
}

/// What `Output::render` did; with what the frame shows (each element in
/// view, for presentation feedback).
#[derive(Debug)]
pub enum Frame {
    /// A frame (or a cursor move) waits for its vblank.
    Queued(RenderElementStates),
    /// Nothing changed: no frame.
    Unchanged(RenderElementStates),
    /// The last frame is not on the screen yet; the next follows it.
    Deferred,
    /// The screen was taken meanwhile: another session came to the front
    /// (`taken`). Not shown, and not tried again – the session draws anew
    /// once it is back.
    Taken,
}

/// The kernel refused a commit because this compositor is no longer the
/// GPU's master: logind took the screen for another session (a VT switch)
/// between the frame's start and its commit, and says so (PauseDevice)
/// only after (smithay too counts it as a temporary failure,
/// `SwapBuffersError::TemporaryFailure`). No failure, but a race no
/// compositor can close: the master goes in the kernel, the news comes over
/// the bus.
fn taken(e: &smithay::backend::drm::DrmError) -> bool {
    use smithay::backend::drm::DrmError;
    match e {
        DrmError::DeviceInactive => true,
        DrmError::Access(access) => access.source.kind() == std::io::ErrorKind::PermissionDenied,
        _ => false,
    }
}

/// One screen of the GPU (`gpu`), which lends it its renderer.
pub struct Output<A: Allocator, F: ExportFramebuffer<A::Buffer>> {
    /// First, so that it goes first: its CRTC is off before the
    /// framebuffers it showed are removed.
    surface: DrmSurface,
    fd: DrmDeviceFd,
    connector: connector::Handle,
    name: String,
    swapchain: Swapchain<A>,
    exporter: F,
    damage: OutputDamageTracker,
    /// The screen's scale the damage tracker asks the elements' sizes at
    /// (ADR 0034): a surface's element is as large as its points times it.
    scale: f64,
    cursor: Option<CursorPlane>,
    /// The renderer draws straight into the screen's buffers (always on the
    /// GPU; lavapipe where dumb buffers are fast to read).
    direct: bool,
    /// A commit waits for its vblank.
    flipping: bool,
    /// When that commit went to KMS.
    flip_committed: Duration,
    /// Its image, if it brought one, and when it was asked for and drawn.
    pending: Option<Pending<A::Buffer>>,
    /// Drawn without a fence, not finished yet: not at KMS. As with a commit
    /// waiting for its vblank, the next frame follows it.
    drawing: Option<Drawn<A::Buffer>>,
    /// When the next frame is planned to be drawn, and for which vblank
    /// (`draw_at`).
    planned: Option<Plan>,
    /// On the screen.
    shown: Option<Slot<A::Buffer>>,
    modeset: bool,
    frames: u64,
    last: Option<Duration>,
    /// The CRTC's index, for asking KMS its last vblank.
    pipe: u32,
    schedule: Schedule,
    pacing: Pacing,
    clock: Clock<Monotonic>,
}

impl<A, F> Output<A, F>
where
    A: Allocator,
    A::Buffer: AsDmabuf + 'static,
    <A::Buffer as AsDmabuf>::Error: std::fmt::Display,
    A::Error: std::fmt::Display,
    F: ExportFramebuffer<A::Buffer>,
    F::Framebuffer: 'static,
    F::Error: std::fmt::Display,
{
    /// The screen on `surface`, driving `connector` (`name`); its images
    /// from `allocator`, a cursor plane of up to `cursor_size`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        drm: &DrmDevice,
        surface: DrmSurface,
        (connector, name): (connector::Handle, String),
        allocator: A,
        modifiers: Vec<Modifier>,
        exporter: F,
        direct: bool,
    ) -> Output<A, F> {
        let mode = surface.pending_mode();
        let (w, h) = mode.size();
        let fd = drm.device_fd().clone();
        let cursor_size = drm.cursor_size();
        let cursor = CursorPlane::new(&fd, (cursor_size.w, cursor_size.h), &surface);
        if cursor.is_none() {
            info!("no cursor plane: the pointer is drawn into the frame");
        }
        let refresh = period(&mode);
        let pipe = fd
            .resource_handles()
            .ok()
            .and_then(|r| r.crtcs().iter().position(|&c| c == surface.crtc()))
            .and_then(|i| u32::try_from(i).ok())
            .unwrap_or(0);
        Output {
            swapchain: Swapchain::new(allocator, w.into(), h.into(), Fourcc::Xrgb8888, modifiers),
            damage: OutputDamageTracker::new((i32::from(w), i32::from(h)), 1.0, Transform::Normal),
            scale: 1.0,
            surface,
            fd,
            connector,
            name,
            exporter,
            cursor,
            direct,
            flipping: false,
            flip_committed: Duration::ZERO,
            pending: None,
            drawing: None,
            planned: None,
            shown: None,
            modeset: true,
            frames: 0,
            last: None,
            pipe,
            schedule: Schedule::new(refresh, blank(&mode)),
            pacing: Pacing::new(refresh, blank(&mode)),
            clock: Clock::new(),
        }
    }

    /// The connector it drives.
    pub fn connector(&self) -> connector::Handle {
        self.connector
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn crtc(&self) -> smithay::reexports::drm::control::crtc::Handle {
        self.surface.crtc()
    }

    pub fn mode(&self) -> Mode {
        self.surface.pending_mode()
    }

    /// The vblank the frame about to be drawn shows at: the one it is
    /// planned for, or, drawn at once, the next.
    pub fn aim(&self) -> Duration {
        let now: Duration = self.clock.now().into();
        self.planned
            .and_then(|plan| plan.aim)
            .unwrap_or_else(|| self.schedule.next(now))
    }

    /// The first vblank at or after `time`.
    pub fn vblank_from(&self, time: Duration) -> Duration {
        self.schedule.from(time)
    }

    /// A frame is on its way: being drawn, or waiting for its vblank.
    fn busy(&self) -> bool {
        self.flipping || self.drawing.is_some()
    }

    /// When to draw a change there now (`Schedule`); None while a commit
    /// waits for its vblank, which asks again.
    pub fn draw_at(&mut self) -> Option<Duration> {
        if self.busy() {
            return None;
        }
        let now: Duration = self.clock.now().into();
        if self.schedule.stale(now)
            && let Some(time) = self.last_vblank()
        {
            self.schedule.vblank(time);
        }
        let plan = self.schedule.draw_at(now);
        self.planned = Some(plan);
        Some(plan.at)
    }

    /// The commit waiting for its vblank: None if none waits; Some(None)
    /// while the GPU still draws its frame – KMS shows it only then (its
    /// fence), and a client's long GPU work it waits for is no driver's
    /// fault; else since when it could show: its commit, or its fence if
    /// later. KWin commits only once the fences have signalled
    /// (`isReadyFor`), so its timeout too counts from there.
    pub fn flip_since(&self) -> Option<Option<Duration>> {
        if self.drawing.is_some() {
            return Some(None);
        }
        if !self.flipping {
            return None;
        }
        let fence = self.pending.as_ref().and_then(|p| p.fence.as_ref());
        Some(match fence {
            Some(fence) if pending(fence.as_fd()) => None,
            // Signalled – or ended with an error (a GPU reset), which no
            // signal time follows: counted from the commit then.
            Some(fence) => Some(
                signalled_at(fence.as_fd())
                    .map_or(self.flip_committed, |done| done.max(self.flip_committed)),
            ),
            None => Some(self.flip_committed),
        })
    }

    /// How long the commit waiting for its vblank has waited since it could
    /// show (`flip_since`), once that is longer than `FLIP_TIMEOUT`
    /// (`State::watch_flip`).
    pub fn flip_overdue(&self, now: Duration) -> Option<Duration> {
        let waited = now.saturating_sub(self.flip_since()??);
        (waited > FLIP_TIMEOUT).then_some(waited)
    }

    /// The commit waiting for its vblank is on `crtc`.
    pub fn flipping_on(&self, crtc: smithay::reexports::drm::control::crtc::Handle) -> bool {
        self.flipping && self.crtc() == crtc
    }

    /// The last vblank, from KMS: the libdrm query (a wait for none).
    /// Not every driver counts vblanks (virtio-gpu).
    fn last_vblank(&self) -> Option<Duration> {
        match self.fd.wait_vblank(
            VblankWaitTarget::Relative(0),
            VblankWaitFlags::empty(),
            self.pipe,
            0,
        ) {
            Ok(reply) => reply.time(),
            Err(e) => {
                debug!("no vblank time from KMS: {e}");
                None
            }
        }
    }

    /// Where the cursor plane stands that another session left on this
    /// screen: its top-left corner. None if it shows none.
    pub fn cursor_stands(&self) -> Option<Point<i32, Physical>> {
        let plane = self.cursor.as_ref()?.handle;
        let shows = self.fd.get_plane(plane).ok()?;
        if shows.crtc() != Some(self.crtc()) || shows.framebuffer().is_none() {
            return None;
        }
        let props = self.fd.get_properties(plane).ok()?;
        let (handles, values) = props.as_props_and_values();
        let value = |name: &[u8]| {
            handles.iter().zip(values).find_map(|(&handle, &value)| {
                let info = self.fd.get_property(handle).ok()?;
                // A signed range, in the kernel's 64 bits.
                (info.name().to_bytes() == name).then_some(value as i64)
            })
        };
        let at = |name: &[u8]| i32::try_from(value(name)?).ok();
        Some(Point::from((at(b"CRTC_X")?, at(b"CRTC_Y")?)))
    }

    /// The cursor plane can show `image`; otherwise it is drawn.
    pub fn cursor_fits(&self, image: &cursor::Image) -> bool {
        self.cursor.as_ref().is_some_and(|plane| plane.fits(image))
    }

    fn image(
        &self,
        renderer: &VkRenderer,
        slot: &Slot<A::Buffer>,
    ) -> Result<Image<F::Framebuffer>> {
        let framebuffer = self
            .exporter
            .add_framebuffer(&self.fd, ExportBuffer::Allocator(slot), true)
            .context("framebuffer")?
            .context("the buffer cannot be shown")?;
        let dmabuf = slot.export().context("exporting a screen buffer")?;
        let target = if self.direct {
            renderer.import_target(&dmabuf)
        } else {
            renderer.shadow_target(&dmabuf)
        };
        let target = match target {
            Ok(target) => target,
            // lavapipe without format modifiers: only a matching row pitch.
            Err(e) if self.direct => {
                warn!("drawing into the screen buffer directly: {e}; copying instead");
                renderer.shadow_target(&dmabuf)?
            }
            Err(e) => return Err(e),
        };
        Ok(Image {
            framebuffer,
            target: RefCell::new(target),
        })
    }

    /// Draws what changed of `elements` (front to back), places the
    /// cursor (image and its hotspot's position) and hands both to KMS in
    /// one commit; nothing if nothing changed. The change arrived at
    /// `requested`, the caller began at `began` (for `Pacing`).
    pub fn render<E: RenderElement<VkRenderer>>(
        &mut self,
        renderer: &mut VkRenderer,
        elements: &[E],
        cursor: Option<(&cursor::Image, Point<i32, Physical>)>,
        requested: Duration,
        began: Duration,
        parts: Parts,
    ) -> Result<Frame> {
        let frame = self.try_render(renderer, elements, cursor, requested, began, parts);
        if frame.is_err() {
            // The tracker took the frame for shown, but KMS refused it: the
            // next is drawn in full (niri resets the buffers' ages).
            self.damage = self.tracker();
        }
        frame
    }

    fn try_render<E: RenderElement<VkRenderer>>(
        &mut self,
        renderer: &mut VkRenderer,
        elements: &[E],
        cursor: Option<(&cursor::Image, Point<i32, Physical>)>,
        requested: Duration,
        began: Duration,
        mut parts: Parts,
    ) -> Result<Frame> {
        if self.busy() {
            return Ok(Frame::Deferred);
        }
        let slot = self
            .swapchain
            .acquire()
            .context("screen buffer")?
            .context("no free screen buffer")?;
        // Setting up a screen buffer or the mode is done once, not each
        // frame: the schedule does not learn from it.
        let mut setup = self.modeset;
        if slot.userdata().get::<Image<F::Framebuffer>>().is_none() {
            setup = true;
            let image = self.image(renderer, &slot)?;
            if self.frames == 0 {
                let way = if image.target.borrow().copies() {
                    "into its own image, copied to the screen buffer"
                } else {
                    "straight into the screen buffer"
                };
                info!("rendering with {} {way}", renderer.name());
            }
            slot.userdata().insert_if_missing(|| image);
        }
        let image = slot
            .userdata()
            .get::<Image<F::Framebuffer>>()
            .context("screen buffer data")?;
        // What live glass submitted is the glass part's.
        renderer.take_spent();
        let framing: Duration = self.clock.now().into();
        let (damage, fence, shown) = {
            let mut target = image.target.borrow_mut();
            let mut framebuffer = renderer.bind(&mut *target)?;
            let result = self
                .damage
                .render_output(
                    renderer,
                    &mut framebuffer,
                    slot.age().into(),
                    elements,
                    BACKGROUND,
                )
                .map_err(|e| error(format!("rendering: {e:?}")))?;
            (result.damage.cloned(), result.sync.export(), result.states)
        };
        let damaged = damage.is_some();
        // How much of the screen the frame changed: Smithay's tracker gives
        // its damage as rectangles that do not overlap.
        parts.pixels = damage.as_ref().map_or(0, |rects| {
            rects
                .iter()
                .map(|r| (r.size.w * r.size.h).max(0) as usize)
                .sum()
        });
        let placing: Duration = self.clock.now().into();
        let cursor = match &mut self.cursor {
            Some(plane) => plane.update(cursor)?,
            None => None,
        };
        if !damaged {
            // What a hidden window drew: no frame takes it along.
            renderer.flush_uploads()?;
        }
        if !damaged && cursor.is_none() {
            // Nothing changed: no frame, no commit; the slot goes back.
            renderer.free_finished();
            return Ok(Frame::Unchanged(shown));
        }

        let size = slot.size();
        let src = Rectangle::from_size(size).to_f64();
        let dst = Rectangle::from_size((size.w, size.h).into());
        // What the frame changed, for KMS (FB_DAMAGE_CLIPS), as Smithay's
        // DrmCompositor, KWin and Mutter pass it: virtio-gpu sends only that
        // to the host, a panel with self refresh updates only that.
        let clips = damage.and_then(|damage| {
            PlaneDamageClips::from_damage(&self.fd, src, dst, damage)
                .inspect_err(|e| debug!("no damage clips: {e}"))
                .ok()
                .flatten()
        });
        let placed: Duration = self.clock.now().into();
        let spent = renderer.take_spent();
        parts.quads = spent.quads;
        parts.wait = spent.wait;
        parts.begin = spent.begin;
        parts.record = spent.record;
        parts.sync = spent.sync;
        parts.end = spent.end;
        parts.queue = spent.queue;
        parts.quads_drawn = spent.quads_drawn;
        parts.draws = spent.draws;
        parts.pending_writes = spent.pending_writes;
        parts.blurred = spent.blurred;
        parts.planes = placed.saturating_sub(placing);
        parts.damage = placing.saturating_sub(framing).saturating_sub(
            spent.quads
                + spent.wait
                + spent.begin
                + spent.record
                + spent.sync
                + spent.end
                + spent.queue,
        );
        let unfinished = renderer.take_unfinished().filter(|_| damaged);
        let drawn = Drawn {
            slot,
            damaged,
            clips,
            cursor,
            fence,
            submission: renderer.submitted(),
            requested,
            began,
            parts,
            learn: !setup,
        };
        if unfinished.is_some() {
            self.drawing = Some(drawn);
            return Ok(Frame::Queued(shown));
        }
        Ok(if self.commit(renderer, drawn)? {
            Frame::Queued(shown)
        } else {
            Frame::Taken
        })
    }

    /// The frame that was still being drawn, if it is finished now, goes to
    /// KMS: None if there is none, or not yet; false if another session has
    /// the screen (`Frame::Taken`).
    pub fn show_drawn(&mut self, renderer: &mut VkRenderer) -> Option<Result<bool>> {
        let drawn = self
            .drawing
            .take_if(|drawn| renderer.finished(drawn.submission))?;
        let shown = self.copy_and_commit(renderer, drawn);
        if shown.is_err() {
            // As in `render`: the next is drawn in full.
            self.damage = self.tracker();
        }
        Some(shown)
    }

    fn copy_and_commit(
        &mut self,
        renderer: &mut VkRenderer,
        drawn: Drawn<A::Buffer>,
    ) -> Result<bool> {
        drawn
            .slot
            .userdata()
            .get::<Image<F::Framebuffer>>()
            .context("screen buffer data")?
            .target
            .borrow()
            .copy_out()?;
        self.commit(renderer, drawn)
    }

    /// Hands a frame to KMS; false if another session has the screen.
    fn commit(&mut self, renderer: &mut VkRenderer, drawn: Drawn<A::Buffer>) -> Result<bool> {
        let Drawn {
            slot,
            damaged,
            clips,
            cursor,
            fence,
            submission,
            requested,
            began,
            mut parts,
            learn,
        } = drawn;
        let size = slot.size();
        let primary = if damaged {
            let image = slot
                .userdata()
                .get::<Image<F::Framebuffer>>()
                .context("screen buffer data")?;
            Some(PlaneState {
                handle: self.surface.plane(),
                config: Some(PlaneConfig {
                    src: Rectangle::from_size(size).to_f64(),
                    dst: Rectangle::from_size((size.w, size.h).into()),
                    transform: Transform::Normal,
                    alpha: 1.0,
                    damage_clips: clips.as_ref().map(PlaneDamageClips::blob),
                    fb: *image.framebuffer.as_ref(),
                    // KMS shows the frame once the GPU is done with it.
                    fence: fence.as_ref().map(|f| f.as_fd()),
                }),
            })
        } else {
            None
        };
        let planes: Vec<PlaneState<'_>> = primary.into_iter().chain(cursor).collect();
        if self.modeset {
            self.say_mode(&planes);
        }
        let committing: Duration = self.clock.now().into();
        let committed = if self.modeset {
            self.surface.commit(planes, true)
        } else {
            self.surface.page_flip(planes, true)
        };
        match committed {
            Ok(()) => self.modeset = false,
            Err(e) if taken(&e) => return Ok(false),
            Err(e) if self.modeset => return Err(e).context("setting the mode"),
            Err(e) => return Err(e).context("page flip"),
        }
        if let Some(plane) = &mut self.cursor {
            plane.committed();
        }
        self.flipping = true;
        let committed: Duration = self.clock.now().into();
        self.flip_committed = committed;
        parts.commit = committed.saturating_sub(committing);
        // The frame is on its way: now what earlier frames let go of.
        renderer.free_finished();
        // Planned by the timer; a frame drawn without it (after a pause)
        // from when it began, for no vblank.
        let plan = self.planned.take();
        if damaged {
            self.swapchain.submitted(&slot);
            let due = self.schedule.target(requested);
            self.schedule.committed(committed);
            let times = Times {
                requested,
                due,
                planned: plan.map_or(began, |p| p.at.min(began)),
                began,
                committed,
                lead: plan.map(|p| p.lead),
                aimed: plan.is_some_and(|p| p.aim.is_some()),
                parts,
            };
            self.pending = Some(Pending {
                slot,
                submission,
                times,
                fence,
                learn,
                aim: plan.and_then(|p| p.aim),
            });
        }
        Ok(true)
    }

    /// Says whether the commit that sets this screen up takes over the mode
    /// the screen has (what showed before – the greeter, a desktop switched
    /// back to – keeps the monitor locked on) or sets one (ADR 0036 §2).
    /// Smithay commits it with ALLOW_MODESET whatever it is, and the kernel
    /// decides; a test without the flag asks the kernel first, as Mutter's
    /// flicker-free hand-over checks its first commit.
    fn say_mode(&self, planes: &[PlaneState<'_>]) {
        let (w, h) = self.surface.pending_mode().size();
        let hz = self.surface.pending_mode().vrefresh();
        if self.surface.is_legacy() {
            // Legacy KMS cannot test without a modeset (Smithay says Ok).
            info!("mode: unknown, legacy KMS ({w}x{h} at {hz} Hz)");
            return;
        }
        match self.surface.test_state(planes.iter().cloned(), false) {
            Ok(()) => info!("mode: taken over ({w}x{h} at {hz} Hz)"),
            Err(e) => info!("mode: set ({w}x{h} at {hz} Hz; without a modeset: {e})"),
        }
    }

    /// The commit is on the screen; the time of its vblank, if KMS said.
    pub fn vblank(
        &mut self,
        renderer: &VkRenderer,
        metadata: Option<DrmEventMetadata>,
    ) -> Option<Duration> {
        if self.flipping
            && let Some(waited) = self.flip_overdue(self.clock.now().into())
        {
            warn!(
                "page flip arrived after all, {} ms after the frame was committed and drawn",
                waited.as_millis()
            );
        }
        self.flipping = false;
        let sequence = metadata.as_ref().map(|m| m.sequence);
        let time = match metadata.map(|m| m.time) {
            Some(DrmEventTime::Monotonic(time)) => Some(time),
            _ => None,
        };
        if let Some(time) = time {
            self.schedule.vblank(time);
        }
        let Some(Pending {
            slot,
            submission,
            times,
            fence,
            learn,
            aim,
        }) = self.pending.take()
        else {
            debug!("cursor plane only, nothing drawn");
            return time;
        };
        // A frame's: nouveau sends a cursor move's at once (`Pacing::event`).
        if let Some((sequence, time)) = sequence.zip(time) {
            self.pacing.event(sequence, time, self.clock.now().into());
        }
        // KMS showed it, so its fence has signalled: when, the kernel says,
        // and how long the GPU worked on it, its timestamps.
        let gpu = renderer.gpu_time(submission);
        let gpu_done = fence.as_ref().and_then(|f| signalled_at(f.as_fd()));
        if learn {
            let ready = gpu_done.map_or(times.committed, |g| g.max(times.committed));
            self.schedule
                .ready(times.planned, times.committed, ready, aim);
        }
        if let Some(time) = time {
            self.pacing
                .shown(times, time, gpu, gpu_done, self.schedule.estimate());
        }
        self.shown = Some(slot);
        self.frames += 1;
        let since = time.zip(self.last).map(|(t, l)| t.saturating_sub(l));
        self.last = time.or(self.last);
        match self.frames {
            1 => info!("first frame on the screen; idle until something changes"),
            n => debug!(
                "frame {n}: {since:?} after the last, GPU {:?} ms",
                gpu.map(|g| g.ms)
            ),
        }
        time
    }

    /// The time between two vblanks.
    pub fn refresh(&self) -> Duration {
        period(&self.surface.pending_mode())
    }

    /// A run of frames is being measured; ends it after a while without
    /// frames (false then).
    pub fn pacing_idle(&mut self) -> bool {
        self.pacing.idle(self.clock.now().into())
    }

    /// An animation ended in the run being measured (`Pacing::notable`).
    pub fn pacing_notable(&mut self) {
        self.pacing.notable();
    }

    /// What the screen shows now, read back (waiting for the GPU): its
    /// size and its rows from the top, 8-bit RGB as encoded. The pointer
    /// on its own plane is not in it, as in macOS' screenshots.
    pub fn screenshot(&mut self, renderer: &mut VkRenderer) -> Result<((u32, u32), Vec<u8>)> {
        let slot = self.shown.as_ref().context("nothing on the screen yet")?;
        let image = slot
            .userdata()
            .get::<Image<F::Framebuffer>>()
            .context("screen buffer data")?;
        let mut target = image.target.borrow_mut();
        let (size, fourcc) = (target.size(), target.fourcc());
        let framebuffer = renderer.bind(&mut *target)?;
        let mapping =
            renderer.copy_framebuffer(&framebuffer, Rectangle::from_size(size), fourcc)?;
        let pixels = renderer.map_texture(&mapping)?;
        // Bytes in memory: B G R X, or R G B X.
        let order = match fourcc {
            Fourcc::Xrgb8888 | Fourcc::Argb8888 => [2, 1, 0],
            Fourcc::Xbgr8888 | Fourcc::Abgr8888 => [0, 1, 2],
            other => return Err(error(format!("a screen in {other} is not read"))),
        };
        let rgb = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| order.map(|i| p[i]))
            .collect();
        Ok(((size.w as u32, size.h as u32), rgb))
    }

    /// The screen goes off (`idle`): the CRTC, its planes and connector
    /// off in one commit, as Smithay's `clear` makes it and niri powers
    /// its monitors off. Only between frames (false while a commit waits
    /// for its vblank, which the kernel would refuse to change). The next
    /// frame sets the mode again, drawn in full; the vblanks the schedule
    /// knew are gone.
    pub fn sleep(&mut self) -> Result<bool> {
        if self.busy() {
            return Ok(false);
        }
        self.surface.clear().context("turning the screen off")?;
        self.pacing.pause();
        self.schedule.reset();
        self.planned = None;
        self.shown = None;
        self.modeset = true;
        if let Some(plane) = &mut self.cursor {
            plane.shown = None;
            plane.pending = None;
        }
        self.damage = self.tracker();
        Ok(true)
    }

    /// A new renderer draws from now on: the screen's buffers are imported
    /// into it anew. The screen itself stays as it is, on and showing its
    /// last frame until the next, which needs no modeset; taken anew it went
    /// dark for seconds (0.5.147 on hardware).
    pub fn new_renderer(&mut self) {
        self.swapchain.reset_buffers();
        self.drawing = None;
        self.planned = None;
        if let Some(pending) = &mut self.pending {
            // Its times are the old device's, which no one can ask any more.
            pending.submission = u64::MAX;
            pending.learn = false;
        }
        self.damage = self.tracker();
    }

    /// Another session took the screen (logind).
    pub fn pause(&mut self) {
        self.pacing.pause();
    }

    /// The link was trained anew (`gpu::retrain`), a modeset: the vblanks
    /// the schedule knew are no longer the screen's.
    pub fn retrained(&mut self) {
        self.schedule.reset();
        self.pacing.retrained();
    }

    /// The screen is ours again: everything is set anew; the caller draws.
    pub fn resume(&mut self) -> Result<()> {
        self.schedule.reset();
        self.surface.reset_state().context("screen state")?;
        self.swapchain.reset_buffers();
        self.flipping = false;
        self.pending = None;
        self.drawing = None;
        self.planned = None;
        self.shown = None;
        self.modeset = true;
        self.last = None;
        if let Some(plane) = &mut self.cursor {
            plane.foreign = true;
            plane.shown = None;
            plane.pending = None;
        }
        // Whatever the other session left is drawn over in full.
        self.damage = self.tracker();
        Ok(())
    }

    /// For a screen of `scale`: a new factor is drawn in full.
    pub fn set_scale(&mut self, scale: f64) {
        if scale != self.scale {
            self.scale = scale;
            self.damage = self.tracker();
        }
    }

    /// A damage tracker for the whole screen at its scale: everything is
    /// drawn with the next frame.
    fn tracker(&self) -> OutputDamageTracker {
        let (w, h) = self.surface.pending_mode().size();
        OutputDamageTracker::new((i32::from(w), i32::from(h)), self.scale, Transform::Normal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(size: (u16, u16), hz: u32, preferred: bool, interlaced: bool) -> Candidate {
        Candidate {
            size,
            millihertz: hz * 1000,
            preferred,
            interlaced,
        }
    }

    #[test]
    fn takes_the_preferred_size_at_its_fastest() {
        let qhd = (2560, 1440);
        // The AW2723DF on DisplayPort: 1440p preferred at 60 Hz, 144 and
        // 240 Hz further down, a faster mode only at a lower size.
        let modes = [
            mode(qhd, 60, true, false),
            mode((1920, 1080), 360, false, false),
            mode(qhd, 144, false, false),
            mode(qhd, 240, false, false),
            mode(qhd, 300, false, true),
        ];
        assert_eq!(best_mode(&modes), 3);
        // Equally fast: the preferred one.
        let modes = [mode(qhd, 60, false, false), mode(qhd, 60, true, false)];
        assert_eq!(best_mode(&modes), 1);
        // No preferred mode: the first one's size.
        let modes = [
            mode(qhd, 60, false, false),
            mode((800, 600), 75, false, false),
        ];
        assert_eq!(best_mode(&modes), 0);
    }

    #[test]
    fn the_vblank_lasts_its_blank_lines() {
        // The AW2723DF's 2560x1440 at 240 Hz, as KMS listed it on the
        // owner's PC: 179 blank lines of 2720 pixels at 1056.75 MHz.
        assert_eq!(
            blank_lines(1440, 1619, 2720, 1_056_750),
            Duration::from_nanos(460_733)
        );
        assert_eq!(blank_lines(800, 800, 1280, 0), Duration::ZERO);
    }
}

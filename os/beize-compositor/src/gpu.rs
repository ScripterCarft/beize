//! The GPU and its screens (ADR 0029): the GPU udev names primary for the
//! seat, opened through logind, the Vulkan device behind it and the screen
//! it shows. A GPU without a Vulkan driver in Beize (a VM, for now Intel and
//! AMD) gets lavapipe, which draws into the KMS driver's dumb buffers (ADR
//! 0027 §6).
//!
//! Screens come and go (`scan`, at each udev change of the GPU, as Mutter
//! and KWin read the connectors anew): one that goes rests its frame loop,
//! one that comes – again or another – gets its best mode. Beize shows one
//! screen until it shows several (ADR 0029 §6): a laptop's own (eDP) first,
//! else the first one found.

use std::path::Path;
use std::time::Duration;

use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufFlags};
use smithay::backend::allocator::dumb::DumbAllocator;
use smithay::backend::allocator::format::{FormatSet, get_opaque};
use smithay::backend::allocator::vulkan::{ImageUsageFlags, VulkanAllocator};
use smithay::backend::allocator::{Fourcc, Modifier};
use smithay::backend::drm::{DrmDevice, DrmDeviceFd, DrmDeviceNotifier, DrmEventMetadata, DrmNode};
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::element::texture::TextureBuffer;
use smithay::backend::renderer::element::{RenderElement, RenderElementStates};
use smithay::backend::session::Session;
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::udev;
use smithay::backend::vulkan::{AppInfo, Instance, PhysicalDevice, version::Version};
use smithay::reexports::ash::vk;
use smithay::reexports::calloop::ping::Ping;
use smithay::reexports::drm::control::atomic::AtomicModeReq;
use smithay::reexports::drm::control::{AtomicCommitFlags, Device as _, connector, crtc, property};
use smithay::reexports::drm::{Device as _, DriverCapability};
use smithay::reexports::rustix::fs::OFlags;
use smithay::utils::{DeviceFd, Physical, Point, Transform};
use tracing::{info, warn};

use crate::cursor;
use crate::error::{Context, Result, error};
use crate::output::{self, DmabufExporter, DumbExporter, Frame, Info, Moved, Output};
use crate::pacing::Parts;
use crate::render::{VkRenderer, VkTexture};

/// `DRM_CLOEXEC`, for exported buffers.
const CLOEXEC: u32 = OFlags::CLOEXEC.bits();

/// A screen, by the way its images are made.
enum Screen {
    /// The GPU's own Vulkan driver allocates them (NVK).
    Gpu(Box<Output<VulkanAllocator, DmabufExporter>>),
    /// Dumb buffers of the KMS driver, drawn by lavapipe.
    Cpu(Box<Output<DumbAllocator, DumbExporter>>),
}

/// `$body` with `$o`, the screen's `Output` of either kind.
macro_rules! each {
    ($screen:expr, $o:ident => $body:expr) => {
        match $screen {
            Screen::Gpu($o) => $body,
            Screen::Cpu($o) => $body,
        }
    };
}

/// Where a screen's images come from.
enum Images {
    /// Vulkan's allocator on the GPU's own driver; made ahead for the first
    /// screen, for it takes 73 ms on the owner's PC, in which a sign-in would
    /// stand still.
    Vulkan(Box<PhysicalDevice>, Option<Box<VulkanAllocator>>),
    /// The KMS driver's dumb buffers; lavapipe draws straight into them
    /// where they are fast to read (`direct`), else into its own image,
    /// copied over.
    Dumb { direct: bool },
}

/// What a new look at the connectors found (`Gpu::scan`).
#[derive(Debug)]
pub enum Change {
    /// The screen shown is as it was.
    None,
    /// It went, and no other is connected.
    Gone,
    /// Its link was trained anew; it shows what it showed.
    Retrained,
    /// A screen to show: the one before in a new mode, or another.
    New(Info),
}

pub struct Gpu {
    /// First, so that it goes first: its images are the renderer's and the
    /// device's.
    screen: Option<Screen>,
    renderer: VkRenderer,
    images: Images,
    drm: DrmDevice,
    node: DrmNode,
    /// What the renderer held when last logged (`pacing_idle`).
    held: Option<(usize, usize, u32)>,
    /// The screen is off (`idle`), and one that comes stays off until
    /// woken: a monitor in standby may leave and come back by itself.
    asleep: bool,
    /// Wakes the event loop for `show_drawn` (`wake_with`).
    wake: Option<Ping>,
}

/// Whether the DRM card at `path` (`/dev/dri/cardN`) is the firmware's
/// picture.
fn firmware_picture(path: &Path) -> bool {
    path.file_name().is_some_and(|card| {
        beize_systemd::device::firmware_picture(&Path::new("/sys/class/drm").join(card))
    })
}

/// The GPU to take: udev's primary one (the firmware's boot GPU), else the
/// first other – a GPU before the firmware's picture, which only stands in
/// while no GPU's driver is there (beize-login waits while one starts).
fn choose(
    primary: Option<std::path::PathBuf>,
    all: Vec<std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    primary
        .into_iter()
        .chain(all)
        .min_by_key(|path| firmware_picture(path))
}

/// Opens the seat's GPU and takes its screen, if one is connected; also
/// returns what the screen is and the GPU's events. Without `take` – the
/// session is not in front, the GPU is another's to show on (ADR 0036
/// §1.4, "erst vorbereiten") – it only reads what the screen is: taking it
/// needs the master, which comes with the switch (`Gpu::resume`, `scan`).
/// None: nothing of the GPU can be prepared then (`preparable`).
pub fn open(
    session: &mut LibSeatSession,
    take: bool,
) -> Result<Option<(Gpu, Option<Info>, DrmDeviceNotifier)>> {
    let seat = session.seat();
    let path = choose(
        udev::primary_gpu(&seat).context("udev")?,
        udev::all_gpus(&seat).context("udev")?,
    )
    .context("no GPU")?;
    if firmware_picture(&path) {
        info!(
            "only the firmware's picture: {} (no GPU's driver came)",
            path.display()
        );
    }
    let card = rustix::fs::stat(&path)
        .map_err(|e| error(format!("{}: {e}", path.display())))?
        .st_rdev;
    // Listed once: it starts every Vulkan driver.
    let devices = devices(|d| draws_on(d, card))?;
    if !take && !preparable(card, &devices) {
        return Ok(None);
    }
    let (drm, events) = device(session, &path)?;
    if !drm.is_atomic() {
        return Err(error("the GPU has no atomic KMS (ADR 0027 §6)"));
    }
    let node = DrmNode::from_dev_id(drm.device_id()).context("DRM node")?;
    let (renderer, images) = vulkan(&drm, node, &devices)?;
    let mut gpu = Gpu {
        screen: None,
        renderer,
        images,
        drm,
        node,
        held: None,
        asleep: false,
        wake: None,
    };
    // The console probed the connectors already.
    let info = if take {
        match gpu.scan(false)? {
            Change::New(info) => Some(info),
            _ => None,
        }
    } else {
        beize_screen::to_show(&gpu.connectors(false)?)
            .map(output::info)
            .transpose()?
    };
    Ok(Some((gpu, info, events)))
}

/// The devices Vulkan can draw with; each keeps their instance. lavapipe is
/// among them, and loaded, only if none of the GPUs is `wanted`.
fn devices(wanted: impl Fn(&PhysicalDevice) -> bool) -> Result<Vec<PhysicalDevice>> {
    // Without a GPU's driver that is an error, not an empty list.
    let gpus = || list().ok().filter(|all| all.iter().any(&wanted));
    match beize_vulkan::loader::without_lavapipe(gpus) {
        Some(gpus) => Ok(gpus),
        None => {
            info!("no GPU's driver draws here: lavapipe is loaded, too");
            list()
        }
    }
}

fn list() -> Result<Vec<PhysicalDevice>> {
    let instance = Instance::new(
        Version::VERSION_1_3,
        Some(AppInfo {
            name: "beize-compositor".into(),
            version: Version::from_raw(vk::make_api_version(0, 0, 1, 0)),
        }),
    )
    .context("Vulkan")?;
    Ok(PhysicalDevice::enumerate(&instance)
        .context("Vulkan devices")?
        .collect())
}

/// Whether `device` is the GPU of the DRM card with the number `card`.
fn draws_on(device: &PhysicalDevice, card: rustix::fs::Dev) -> bool {
    device.primary_node().ok().flatten().map(|n| n.dev_id()) == Some(card)
}

/// Whether the GPU `card` can be drawn with while the session is not in
/// front. Its own Vulkan driver can: the render node is everyone's (udev,
/// MODE 0666). lavapipe needs /dev/udmabuf to share its images, and logind
/// lets only the session in front open that (uaccess): created behind, it
/// would offer clients no dmabufs at all, for good. Then the GPU is taken
/// once in front, as without preparing.
fn preparable(card: rustix::fs::Dev, devices: &[PhysicalDevice]) -> bool {
    devices.iter().any(|d| draws_on(d, card))
        || rustix::fs::access(
            "/dev/udmabuf",
            rustix::fs::Access::READ_OK | rustix::fs::Access::WRITE_OK,
        )
        .is_ok()
}

fn device(session: &mut LibSeatSession, path: &Path) -> Result<(DrmDevice, DrmDeviceNotifier)> {
    let fd = session
        .open(
            path,
            OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
        )
        .context(format!("opening {}", path.display()))?;
    let fd = DrmDeviceFd::new(DeviceFd::from(fd));
    let driver = fd.get_driver().context("DRM driver")?;
    info!(
        "GPU {} ({})",
        path.display(),
        driver.name().to_string_lossy()
    );
    // The console's mode stays until the first frame replaces it: no black
    // in between, as from the boot to the desktop on a Mac.
    DrmDevice::new(fd, false).context("DRM device")
}

/// Whether this version can draw at all, with no session and no screen: Vulkan
/// comes up and the renderer's shaders build, on the first GPU or else on
/// lavapipe. What gnome-session-check-accelerated asks before a session. Only
/// without a screen, which is a good start too: on one the greeter shows it,
/// and beize-login.service, before this, is up only once it does.
pub fn check() -> Result<()> {
    if screen_connected() {
        info!("a screen is connected: the greeter shows that the compositor can draw");
        return Ok(());
    }
    let gpu = |d: &PhysicalDevice| d.ty() != vk::PhysicalDeviceType::CPU;
    let devices = devices(gpu)?;
    let device = devices
        .iter()
        .find(|d| gpu(d))
        .or_else(|| devices.first())
        .context("no Vulkan driver, and no lavapipe")?;
    VkRenderer::new(device)?;
    info!("the compositor can draw, on {}", device.name());
    Ok(())
}

fn screen_connected() -> bool {
    let connectors = std::fs::read_dir("/sys/class/drm").into_iter().flatten();
    connectors.flatten().any(|connector| {
        std::fs::read_to_string(connector.path().join("status"))
            .is_ok_and(|status| status.trim() == "connected")
    })
}

/// The Vulkan device for the GPU: its own driver, or lavapipe.
fn vulkan(
    drm: &DrmDevice,
    node: DrmNode,
    devices: &[PhysicalDevice],
) -> Result<(VkRenderer, Images)> {
    if let Some(phd) = devices
        .iter()
        .find(|d| d.primary_node().ok().flatten() == Some(node))
    {
        let images = Images::Vulkan(Box::new(phd.clone()), Some(Box::new(allocator(phd)?)));
        return Ok((VkRenderer::new(phd)?, images));
    }

    let lavapipe = devices
        .iter()
        .find(|d| d.ty() == vk::PhysicalDeviceType::CPU)
        .context("no Vulkan driver for the GPU, and no lavapipe")?;
    // Where the KMS driver's dumb buffers are fast to read (virtio-gpu),
    // lavapipe draws into them; otherwise (i915, nouveau) into its own
    // image, copied over – the rule Mutter keeps for its shadow buffer.
    let shadow = drm
        .device_fd()
        .get_driver_capability(DriverCapability::DumbPreferShadow)
        .unwrap_or(1);
    let direct = shadow == 0;
    info!(
        "no Vulkan driver for this GPU: lavapipe, {}",
        if direct {
            "drawing into the screen buffers"
        } else {
            "the driver prefers a shadow buffer"
        }
    );
    Ok((VkRenderer::new(lavapipe)?, Images::Dumb { direct }))
}

/// Drawn into, and read from by live glass (`blur_behind`), as the renderer
/// imports it: only modifiers that allow all of it.
fn allocator(phd: &PhysicalDevice) -> Result<VulkanAllocator> {
    VulkanAllocator::new(
        phd,
        ImageUsageFlags::COLOR_ATTACHMENT
            | ImageUsageFlags::TRANSFER_SRC
            | ImageUsageFlags::SAMPLED,
    )
    .context("Vulkan allocator")
}

/// The modifiers the screen's buffers may have: what its plane takes for
/// XRGB8888 and the renderer imports (`VkRenderer::query_dmabuf_formats`).
/// Left to itself the Vulkan driver picks the best the plane takes: Intel's
/// one with compression and the clear colour in memory planes of their own,
/// which the renderer does not import – no frame ever came (0.5.172).
fn screen_modifiers(plane: &FormatSet, imported: &FormatSet) -> Vec<Modifier> {
    plane
        .iter()
        .filter(|f| f.code == Fourcc::Xrgb8888 && f.modifier != Modifier::Invalid)
        .filter(|f| imported.contains(f))
        .map(|f| f.modifier)
        .collect()
}

/// The connector's `link-status` property, if it is BAD: the driver could
/// not keep the link (DisplayPort after the monitor slept, a KVM switch)
/// and waits for a modeset that sets it GOOD (kernel, *Standard Connector
/// Properties*).
fn link_bad(fd: &DrmDeviceFd, connector: connector::Handle) -> Option<property::Handle> {
    // DRM_MODE_LINK_STATUS_BAD in the uapi's drm_mode.h.
    const BAD: u64 = 1;
    let props = fd.get_properties(connector).ok()?;
    let (handles, values) = props.as_props_and_values();
    handles.iter().zip(values).find_map(|(&handle, &value)| {
        let info = fd.get_property(handle).ok()?;
        (info.name().to_bytes() == b"link-status" && value == BAD).then_some(handle)
    })
}

/// Trains the link anew: a modeset with `link-status` GOOD, the screen's
/// state otherwise as it is – as Mutter and KWin add GOOD to their modeset.
fn retrain(
    fd: &DrmDeviceFd,
    connector: connector::Handle,
    property: property::Handle,
) -> Result<()> {
    // DRM_MODE_LINK_STATUS_GOOD.
    const GOOD: u64 = 0;
    let mut request = AtomicModeReq::new();
    request.add_raw_property(connector.into(), property, GOOD);
    fd.atomic_commit(AtomicCommitFlags::ALLOW_MODESET, request)
        .context("training the link anew")
}

impl Gpu {
    /// A new Vulkan device for the one the GPU dropped; the screen stays on
    /// (`Output::new_renderer`), the caller draws.
    pub fn recover(&mut self) -> Result<()> {
        let card = self.node.dev_id();
        let devices = devices(|d| draws_on(d, card))?;
        let (renderer, images) = vulkan(&self.drm, self.node, &devices)?;
        if let Some(screen) = &mut self.screen {
            each!(screen, o => o.new_renderer());
        }
        self.renderer = renderer;
        if let Some(wake) = &self.wake {
            self.renderer.wait_aside(wake.clone());
        }
        self.images = images;
        self.held = None;
        Ok(())
    }

    /// Frames of a driver without fences are waited for aside
    /// (`VkRenderer::wait_aside`); `wake` then asks for `show_drawn`.
    pub fn wake_with(&mut self, wake: Ping) {
        self.renderer.wait_aside(wake.clone());
        self.wake = Some(wake);
    }

    /// Shows the frame that was still being drawn (`Output::show_drawn`).
    pub fn show_drawn(&mut self) -> Option<Result<bool>> {
        let renderer = &mut self.renderer;
        each!(self.screen.as_mut()?, o => o.show_drawn(renderer))
    }

    /// The main device for clients' dmabufs.
    pub fn node(&self) -> DrmNode {
        self.node
    }

    pub fn device_id(&self) -> smithay::reexports::rustix::fs::Dev {
        self.drm.device_id()
    }

    pub fn renderer(&mut self) -> &mut VkRenderer {
        &mut self.renderer
    }

    /// The renderer, to look at (`renderer` to draw).
    pub fn renderer_ref(&self) -> &VkRenderer {
        &self.renderer
    }

    /// The GPU's DRM device, which imports the clients' syncobj timelines.
    pub fn device_fd(&self) -> &DrmDeviceFd {
        self.drm.device_fd()
    }

    /// A screen is shown: there and on.
    pub fn shows(&self) -> bool {
        self.screen.is_some() && !self.asleep
    }

    /// Turns the screen off (`Output::sleep`; false: not now, a frame
    /// waits for its vblank). Without one, a screen that comes stays off;
    /// one that could not be turned off is not drawn on either, until
    /// woken.
    pub fn sleep(&mut self) -> Result<bool> {
        let slept = match &mut self.screen {
            Some(screen) if !self.asleep => each!(screen, o => o.sleep()),
            _ => Ok(true),
        };
        if !matches!(slept, Ok(false)) {
            self.asleep = true;
        }
        slept
    }

    /// The screen may be on again; the caller draws, which sets its mode.
    pub fn wake(&mut self) {
        self.asleep = false;
    }

    /// The screen, while on: off, it has no vblanks or refresh – for
    /// clients as gone (ADR 0029 §3), "frame done" in the hidden ones'
    /// pace, not the screen's.
    fn on(&self) -> Option<&Screen> {
        self.screen.as_ref().filter(|_| !self.asleep)
    }

    /// The GPU's connectors (`probe`: asking the screens).
    fn connectors(&self, probe: bool) -> Result<Vec<connector::Info>> {
        let fd = self.drm.device_fd();
        Ok(fd
            .resource_handles()
            .context("DRM resources")?
            .connectors()
            .iter()
            .filter_map(|&handle| {
                fd.get_connector(handle, probe)
                    .inspect_err(|e| warn!("a DRM connector: {e}"))
                    .ok()
            })
            .collect())
    }

    /// Looks at the connectors anew (`probe`: asks the screens, as at a
    /// hotplug; else what the kernel knows): keeps the screen shown while
    /// it is connected in its mode, trains its link anew if it broke, and
    /// otherwise takes the one to show.
    pub fn scan(&mut self, probe: bool) -> Result<Change> {
        let fd = self.drm.device_fd().clone();
        let connectors = self.connectors(probe)?;
        let mut gone = false;
        if let Some(screen) = &mut self.screen {
            let (handle, mode, name) =
                each!(screen, o => (o.connector(), o.mode(), o.name().to_string()));
            match connectors
                .iter()
                .find(|c| c.handle() == handle)
                .filter(|c| beize_screen::connected(c))
            {
                Some(c) if c.modes().contains(&mode) => {
                    let Some(property) = link_bad(&fd, handle) else {
                        return Ok(Change::None);
                    };
                    info!("screen {name}: its link broke, training it anew");
                    retrain(&fd, handle, property)?;
                    each!(screen, o => o.retrained());
                    return Ok(Change::Retrained);
                }
                Some(_) => info!("screen {name}: its mode is gone"),
                None => {
                    info!("screen {name} is gone");
                    gone = true;
                }
            }
            self.screen = None;
        }
        let Some(connector) = beize_screen::to_show(&connectors) else {
            return Ok(if gone { Change::Gone } else { Change::None });
        };
        // A link that broke while no one showed it.
        if let Some(property) = link_bad(&fd, connector.handle()) {
            retrain(&fd, connector.handle(), property)?;
        }
        self.show(connector).map(Change::New)
    }

    /// Takes `connector`'s screen.
    fn show(&mut self, connector: &connector::Info) -> Result<Info> {
        let (surface, info) = output::surface(&mut self.drm, connector)?;
        let id = (connector.handle(), info.name.clone());
        self.screen = Some(match &mut self.images {
            Images::Vulkan(phd, ahead) => {
                let allocator = match ahead.take() {
                    Some(allocator) => *allocator,
                    None => allocator(phd)?,
                };
                let modifiers = screen_modifiers(
                    &surface.plane_info().formats,
                    &self.renderer.dmabuf_formats(),
                );
                if modifiers.is_empty() {
                    warn!(
                        "no modifier for XRGB8888 that the screen's plane and the renderer share"
                    );
                }
                // The GPU draws into the screen's buffers: they are its own
                // images, often tiled, which no row copy could fill.
                Screen::Gpu(Box::new(Output::new(
                    &self.drm,
                    surface,
                    id,
                    allocator,
                    modifiers,
                    DmabufExporter,
                    true,
                )))
            }
            Images::Dumb { direct } => Screen::Cpu(Box::new(Output::new(
                &self.drm,
                surface,
                id,
                DumbAllocator::new(self.drm.device_fd().clone()),
                vec![Modifier::Linear],
                DumbExporter,
                *direct,
            ))),
        });
        Ok(info)
    }

    /// Draws on the screen (`Output::render`); without one, or off,
    /// nothing.
    pub fn render<E: RenderElement<VkRenderer>>(
        &mut self,
        elements: &[E],
        cursor: Option<(&cursor::Image, Point<i32, Physical>)>,
        requested: Duration,
        began: Duration,
        parts: Parts,
    ) -> Result<Frame> {
        let renderer = &mut self.renderer;
        match &mut self.screen {
            Some(screen) if !self.asleep => {
                each!(screen, o => o.render(renderer, elements, cursor, requested, began, parts))
            }
            _ => Ok(Frame::Unchanged(RenderElementStates::default())),
        }
    }

    /// Moves the pointer alone (`Output::move_cursor`); None: a frame is due.
    pub fn move_cursor(
        &mut self,
        cursor: Option<(&cursor::Image, Point<i32, Physical>)>,
    ) -> Result<Option<Moved>> {
        match &mut self.screen {
            Some(screen) if !self.asleep => each!(screen, o => o.move_cursor(cursor)),
            _ => Ok(None),
        }
    }

    pub fn draw_at(&mut self) -> Option<Duration> {
        if self.asleep {
            return None;
        }
        each!(self.screen.as_mut()?, o => o.draw_at())
    }

    /// The commit waiting for its vblank: since when it could show, or
    /// Some(None) while the GPU draws it (`Output::flip_since`).
    pub fn flip_since(&self) -> Option<Option<Duration>> {
        each!(self.screen.as_ref()?, o => o.flip_since())
    }

    /// The screen is driven by `crtc`.
    pub fn is_on(&self, crtc: crtc::Handle) -> bool {
        self.screen
            .as_ref()
            .is_some_and(|screen| each!(screen, o => o.crtc() == crtc))
    }

    /// The commit waiting for its vblank is on `crtc` (`Output::flipping_on`).
    pub fn flipping_on(&self, crtc: crtc::Handle) -> bool {
        self.screen
            .as_ref()
            .is_some_and(|screen| each!(screen, o => o.flipping_on(crtc)))
    }

    /// An event of the GPU waits to be read: its vblank came and the
    /// compositor has not got to it yet.
    pub fn events_waiting(&self) -> bool {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
        let fd = self.drm.device_fd();
        let mut fds = [PollFd::new(fd, PollFlags::IN)];
        let now = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        poll(&mut fds, Some(&now)).is_ok_and(|n| n > 0)
    }

    /// The vblank the frame about to be drawn shows at (`Output::aim`).
    pub fn aim(&self) -> Option<Duration> {
        each!(self.on()?, o => Some(o.aim()))
    }

    /// Up to when content may be let go for it (`Output::releases_until`).
    pub fn releases_until(&self) -> Option<Duration> {
        each!(self.on()?, o => Some(o.releases_until()))
    }

    /// The screen's first vblank at or after `time`.
    pub fn vblank_from(&self, time: Duration) -> Option<Duration> {
        each!(self.on()?, o => Some(o.vblank_from(time)))
    }

    /// An animation ended in the run being measured (`Pacing::notable`).
    pub fn pacing_notable(&mut self) {
        if let Some(screen) = self.screen.as_mut() {
            each!(screen, o => o.pacing_notable());
        }
    }

    /// A run of frames is being measured (`Output::pacing_idle`); once
    /// things are still, what the renderer holds, if it changed.
    pub fn pacing_idle(&mut self) -> bool {
        let running = self
            .screen
            .as_mut()
            .is_some_and(|screen| each!(screen, o => o.pacing_idle()));
        let held = self.renderer.held();
        if !running && self.held != Some(held) {
            self.held = Some(held);
            info!(
                "held: {} dmabufs of clients ({} synchronised explicitly), {} textures",
                held.0, held.1, held.2
            );
        }
        running
    }

    pub fn screenshot(&mut self) -> Result<crate::screenshot::Pixels> {
        let renderer = &mut self.renderer;
        let screen = self.screen.as_mut().context("no screen")?;
        each!(screen, o => o.screenshot(renderer))
    }

    /// A commit on `crtc` is on the screen; the time of its vblank. One
    /// for a screen that went since is dropped.
    pub fn vblank(
        &mut self,
        crtc: crtc::Handle,
        metadata: Option<DrmEventMetadata>,
    ) -> Option<Duration> {
        let renderer = &self.renderer;
        let screen = self.screen.as_mut()?;
        each!(screen, o => if o.crtc() == crtc { o.vblank(renderer, metadata) } else { None })
    }

    /// The time between two vblanks of the screen.
    pub fn refresh(&self) -> Option<Duration> {
        self.on().map(|screen| each!(screen, o => o.refresh()))
    }

    /// The screen's scale (ADR 0034), which its frames are drawn at.
    pub fn set_scale(&mut self, scale: f64) {
        if let Some(screen) = &mut self.screen {
            each!(screen, o => o.set_scale(scale));
        }
    }

    /// The screen goes on after its picture was left (`leave_picture`).
    pub fn new_buffers(&mut self) {
        if let Some(screen) = &mut self.screen {
            each!(screen, o => o.new_buffers());
        }
    }

    /// What the screen shows stays there when this program ends. Nothing may
    /// be drawn after it but on `new_buffers`: the kernel forgets the
    /// framebuffer as soon as the screen shows another.
    pub fn leave_picture(&self) -> std::io::Result<()> {
        match &self.screen {
            Some(screen) => {
                let crtc = each!(screen, o => o.crtc());
                beize_screen::leave_all(self.drm.device_fd(), crtc)
            }
            None => Ok(()),
        }
    }

    pub fn cursor_fits(&self, image: &cursor::Image) -> bool {
        self.screen
            .as_ref()
            .is_some_and(|screen| each!(screen, o => o.cursor_fits(image)))
    }

    /// Another session took the GPU (logind).
    pub fn pause(&mut self) {
        if let Some(screen) = &mut self.screen {
            each!(screen, o => o.pause());
        }
        self.drm.pause();
    }

    /// The picture on the screen that another session drew, before this one
    /// draws its first: the master may read it (`GETFB2`), and it stays as
    /// it is, the other session being paused. Held by its dmabuf, however
    /// soon that session ends.
    pub fn standing(&mut self) -> Result<TextureBuffer<VkTexture>> {
        let screen = self.screen.as_ref().context("no screen")?;
        let crtc = each!(screen, o => o.crtc());
        let device = self.drm.device_fd().clone();
        let framebuffer = device
            .get_crtc(crtc)
            .context("reading the screen")?
            .framebuffer()
            .context("nothing stands on the screen")?;
        let info = device
            .get_planar_framebuffer(framebuffer)
            .map_err(|e| error(format!("reading the framebuffer: {e}")))?;
        let handles = info.buffers();
        let (w, h) = info.size();
        let format = info.pixel_format();
        // Read as opaque, as the screen shows it.
        let mut buffer = Dmabuf::builder(
            (w as i32, h as i32),
            get_opaque(format).unwrap_or(format),
            info.modifier().unwrap_or(Modifier::Linear),
            DmabufFlags::empty(),
        );
        let mut exported = Ok(());
        for (i, handle) in (0u32..).zip(handles).filter_map(|(i, h)| Some((i, h?))) {
            match device.buffer_to_prime_fd(handle, CLOEXEC) {
                Ok(fd) => {
                    let plane = i as usize;
                    buffer.add_plane(fd, i, info.offsets()[plane], info.pitches()[plane]);
                }
                Err(e) => exported = Err(e),
            }
        }
        // GETFB2's handles are ours to close, each once.
        let mut closed: Vec<_> = handles.into_iter().flatten().collect();
        closed.sort_by_key(|h| u32::from(*h));
        closed.dedup();
        for handle in closed {
            if let Err(e) = device.close_buffer(handle) {
                warn!("closing the standing picture's handle: {e}");
            }
        }
        exported.context("exporting the framebuffer")?;
        let buffer = buffer.build().context("a framebuffer without a buffer")?;
        let texture = self.renderer.import_dmabuf(&buffer, None)?;
        Ok(TextureBuffer::from_texture(
            &self.renderer,
            texture,
            1,
            Transform::Normal,
            None,
        ))
    }

    /// Where the pointer of the session before stands (`Output::cursor_stands`).
    pub fn cursor_stands(&self) -> Option<Point<i32, Physical>> {
        each!(self.screen.as_ref()?, o => o.cursor_stands())
    }

    /// The GPU is ours again: the screen is set anew; the caller draws and
    /// looks whether it is still there (`scan`).
    pub fn resume(&mut self) -> Result<()> {
        self.drm.activate(false).context("taking the screen back")?;
        match &mut self.screen {
            Some(screen) => each!(screen, o => o.resume()),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::allocator::Format;

    use super::*;

    /// On Intel's UHD 770 the plane also takes compressed buffers of three
    /// memory planes, and the driver liked them best.
    #[test]
    fn the_screens_buffers_are_what_the_renderer_imports() {
        let xrgb = |modifier| Format {
            code: Fourcc::Xrgb8888,
            modifier,
        };
        let compressed = Modifier::from(0x0100_0000_0000_0008_u64);
        let plane: FormatSet = [
            xrgb(compressed),
            xrgb(Modifier::I915_y_tiled),
            xrgb(Modifier::Linear),
            xrgb(Modifier::Invalid),
            Format {
                code: Fourcc::Xbgr8888,
                modifier: Modifier::I915_x_tiled,
            },
        ]
        .into_iter()
        .collect();
        let imported: FormatSet = [
            xrgb(Modifier::I915_x_tiled),
            xrgb(Modifier::I915_y_tiled),
            xrgb(Modifier::Linear),
            xrgb(Modifier::Invalid),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            screen_modifiers(&plane, &imported),
            [Modifier::I915_y_tiled, Modifier::Linear]
        );
    }
}

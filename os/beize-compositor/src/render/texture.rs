//! Textures: images of the renderer's own (shm and memory buffers, filled
//! through staging) or a client's dmabuf, imported. Each is a
//! `beize_vulkan::image::Sampled`: a place in the bindless array for as
//! long as it lives, destroyed only after the last frame that drew it.

use std::fmt;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use smithay::backend::allocator::Buffer as _;
use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::dmabuf::{Dmabuf, WeakDmabuf};
use smithay::backend::renderer::Texture;
use smithay::reexports::ash::vk;
use smithay::utils::{Buffer, Size};

use beize_vulkan::image::{Sampled, image_info};
use beize_vulkan::memory::Memory;

use super::device::{Ext, Garbage, Shared};
use crate::error::{Context, Result, error};

/// Vulkan's format for a DRM format, and whether it has alpha: the
/// XRGB/XBGR ones read their alpha as 1 (a swizzle in the view), so a
/// texture without alpha is drawn opaque.
pub fn vk_format(fourcc: Fourcc) -> Option<(vk::Format, bool)> {
    match fourcc {
        Fourcc::Argb8888 => Some((vk::Format::B8G8R8A8_UNORM, true)),
        Fourcc::Xrgb8888 => Some((vk::Format::B8G8R8A8_UNORM, false)),
        Fourcc::Abgr8888 => Some((vk::Format::R8G8B8A8_UNORM, true)),
        Fourcc::Xbgr8888 => Some((vk::Format::R8G8B8A8_UNORM, false)),
        // Coverage: the glyph atlas (`VkRenderer::coverage_texture`).
        Fourcc::R8 => Some((vk::Format::R8_UNORM, true)),
        _ => None,
    }
}

/// Bytes a texel of `fourcc` takes.
pub fn texel_bytes(fourcc: Fourcc) -> usize {
    if fourcc == Fourcc::R8 { 1 } else { 4 }
}

/// The formats memory and dmabufs are taken in.
pub const FORMATS: [Fourcc; 4] = [
    Fourcc::Argb8888,
    Fourcc::Xrgb8888,
    Fourcc::Abgr8888,
    Fourcc::Xbgr8888,
];

/// Pictures of one app the GPU holds at most: a browser with every tab's
/// tiles takes some hundred. An app that hands over more without end would
/// take the places of all others, the desktop's own too.
const SHARE: usize = 1024;

/// How many pictures of one client the GPU holds.
#[derive(Clone, Default)]
pub struct Share(Arc<AtomicUsize>);

impl Share {
    /// Room for one more, until it is dropped; none if the share is used up.
    pub fn take(&self) -> Option<Held> {
        let one_more = |held| (held < SHARE).then_some(held + 1);
        self.0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, one_more)
            .ok()?;
        Some(Held(self.0.clone()))
    }
}

/// One picture counted in its client's [`Share`].
pub struct Held(Arc<AtomicUsize>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

#[derive(Clone)]
pub struct VkTexture(pub(super) Arc<Inner>);

pub(super) struct Inner {
    pub gpu: Sampled,
    pub size: Size<i32, Buffer>,
    pub fourcc: Fourcc,
    pub has_alpha: bool,
    /// A client's dmabuf: owned by the foreign queue between frames, its
    /// writes waited for, our reads added to it.
    pub dmabuf: Option<WeakDmabuf>,
    /// The dmabuf's last applied commit came with an acquire point, which
    /// was waited for (linux-drm-syncobj, `syncobj`): no implicit sync
    /// for it.
    pub explicit: AtomicBool,
    /// It came with a release point, which tells the client when we are
    /// done: frames that read it keep it (`syncobj::Holds`).
    pub released: AtomicBool,
    /// Holds content (an own image after its first upload).
    pub filled: AtomicBool,
    /// A picture's sRGB view, which the compositor draws into
    /// (`VkRenderer::draw_picture`).
    pub attachment: Option<vk::ImageView>,
    /// Its place in its client's share, if it is a client's.
    held: OnceLock<Held>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(view) = self.attachment {
            // Before the image, which `gpu` defers after this.
            self.gpu
                .shared()
                .defer(self.gpu.last_used(), Garbage::View(view));
        }
    }
}

impl VkTexture {
    pub(super) fn used(&self, submission: u64) {
        self.0.gpu.used(submission);
    }

    /// Counted as a client's, as long as it lives.
    pub fn count(&self, held: Held) {
        let _ = self.0.held.set(held);
    }

    pub fn has_alpha(&self) -> bool {
        self.0.has_alpha
    }

    /// A client's dmabuf synchronised explicitly (`Inner::explicit`).
    pub(super) fn explicit(&self) -> bool {
        self.0.explicit.load(Ordering::Relaxed)
    }

    /// One whose release point we signal (`Inner::released`).
    pub(super) fn released(&self) -> bool {
        self.0.released.load(Ordering::Relaxed)
    }

    /// Its place in the texture array, for quads of its own (beize-draw).
    pub fn slot(&self) -> u32 {
        self.0.gpu.slot
    }
}

impl fmt::Debug for VkTexture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VkTexture")
            .field("slot", &self.0.gpu.slot)
            .field("size", &self.0.size)
            .field("format", &self.0.fourcc)
            .field("dmabuf", &self.0.dmabuf.is_some())
            .finish()
    }
}

impl Texture for VkTexture {
    fn width(&self) -> u32 {
        self.0.size.w as u32
    }
    fn height(&self) -> u32 {
        self.0.size.h as u32
    }
    fn format(&self) -> Option<Fourcc> {
        Some(self.0.fourcc)
    }
}

/// A dmabuf as a Vulkan image: with its modifier where the device has
/// format modifiers, otherwise only linear with Vulkan's own row pitch.
pub fn import_image(
    shared: &Shared,
    ext: &Ext,
    modifiers: bool,
    dmabuf: &Dmabuf,
    format: vk::Format,
    usage: vk::ImageUsageFlags,
) -> Result<(vk::Image, Memory)> {
    let d = &shared.device;
    if dmabuf.num_planes() != 1 {
        return Err(error("only dmabufs with one plane"));
    }
    let modifier: u64 = dmabuf.format().modifier.into();
    let stride = dmabuf.strides().next().context("dmabuf without a plane")?;
    let offset = dmabuf.offsets().next().context("dmabuf without a plane")?;
    let layouts = [vk::SubresourceLayout {
        offset: offset.into(),
        row_pitch: stride.into(),
        ..Default::default()
    }];
    let mut external = vk::ExternalMemoryImageCreateInfo::default()
        .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let mut explicit = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
        .drm_format_modifier(modifier)
        .plane_layouts(&layouts);
    let size = (dmabuf.width(), dmabuf.height());
    let mut info = image_info(format, size, usage).push_next(&mut external);
    if modifiers {
        info = info
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .push_next(&mut explicit);
    } else {
        let linear: u64 = smithay::backend::allocator::Modifier::Linear.into();
        let invalid: u64 = smithay::backend::allocator::Modifier::Invalid.into();
        if modifier != linear && modifier != invalid {
            return Err(error("without format modifiers only linear dmabufs"));
        }
        info = info.tiling(vk::ImageTiling::LINEAR);
    }
    // SAFETY: the create info and its chain live until the call returns.
    let image = unsafe { d.create_image(&info, None) }.context("importing a dmabuf")?;
    let result = bind_dmabuf(shared, ext, modifiers, dmabuf, image, stride, offset);
    match result {
        // Imported memory is the dmabuf's own, never in a block.
        Ok(memory) => Ok((image, Memory::Own(memory))),
        Err(e) => {
            // SAFETY: never used.
            unsafe { d.destroy_image(image, None) };
            Err(e)
        }
    }
}

fn bind_dmabuf(
    shared: &Shared,
    ext: &Ext,
    modifiers: bool,
    dmabuf: &Dmabuf,
    image: vk::Image,
    stride: u32,
    offset: u32,
) -> Result<vk::DeviceMemory> {
    let d = &shared.device;
    if !modifiers {
        let subresource = vk::ImageSubresource {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            array_layer: 0,
        };
        // SAFETY: a linear image of this device.
        let layout = unsafe { d.get_image_subresource_layout(image, subresource) };
        if layout.row_pitch != u64::from(stride) || offset != 0 {
            return Err(error(format!(
                "row pitch {stride} of the dmabuf is not Vulkan's {}",
                layout.row_pitch
            )));
        }
    }
    let fd = dmabuf
        .handles()
        .next()
        .context("dmabuf without a plane")?
        .try_clone_to_owned()
        .context("duplicating the dmabuf")?;
    let mut properties = vk::MemoryFdPropertiesKHR::default();
    // SAFETY: fd is an open dmabuf; the call only reads it.
    unsafe {
        ext.memory_fd.get_memory_fd_properties(
            vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT,
            fd.as_raw_fd(),
            &mut properties,
        )
    }
    .context("the dmabuf's memory types")?;
    // SAFETY: the image belongs to this device.
    let requirements = unsafe { d.get_image_memory_requirements(image) };
    let kind = shared.memory_type(
        requirements.memory_type_bits & properties.memory_type_bits,
        vk::MemoryPropertyFlags::empty(),
    )?;
    let mut import = vk::ImportMemoryFdInfoKHR::default()
        .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT)
        .fd(fd.as_raw_fd());
    let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
    let allocate = vk::MemoryAllocateInfo::default()
        .allocation_size(requirements.size)
        .memory_type_index(kind)
        .push_next(&mut import)
        .push_next(&mut dedicated);
    // SAFETY: the image and the fd live until the call returns.
    let memory =
        unsafe { d.allocate_memory(&allocate, None) }.context("importing the dmabuf's memory")?;
    // Vulkan's from here on, and only then (VK_KHR_external_memory_fd).
    std::mem::forget(fd);
    // SAFETY: memory was allocated for this image.
    if let Err(e) = unsafe { d.bind_image_memory(image, memory, 0) } {
        // SAFETY: never used.
        unsafe { d.free_memory(memory, None) };
        return Err(error(format!("binding the dmabuf: {e}")));
    }
    Ok(memory)
}

/// A new texture around an image the caller made; its place in the array
/// is written by the caller.
pub(super) fn wrap(
    shared: &Arc<Shared>,
    image: vk::Image,
    memory: Memory,
    fourcc: Fourcc,
    size: Size<i32, Buffer>,
    dmabuf: Option<WeakDmabuf>,
    attachment: Option<vk::ImageView>,
) -> Result<VkTexture> {
    let destroy_attachment = || {
        if let Some(view) = attachment {
            // SAFETY: never used.
            unsafe { shared.device.destroy_image_view(view, None) };
        }
    };
    let Some((format, has_alpha)) = vk_format(fourcc) else {
        destroy_attachment();
        // SAFETY: never used.
        unsafe { shared.device.destroy_image(image, None) };
        shared.free(memory);
        return Err(error(format!("format {fourcc} is not taken")));
    };
    let gpu = match Sampled::new(shared, image, memory, format, has_alpha) {
        Ok(gpu) => gpu,
        Err(e) => {
            destroy_attachment();
            return Err(e);
        }
    };
    let filled = dmabuf.is_some();
    Ok(VkTexture(Arc::new(Inner {
        gpu,
        size,
        fourcc,
        has_alpha,
        dmabuf,
        explicit: AtomicBool::new(false),
        released: AtomicBool::new(false),
        filled: AtomicBool::new(filled),
        attachment,
        held: OnceLock::new(),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_ends_and_comes_back() {
        let share = Share::default();
        let mut held: Vec<Held> = std::iter::from_fn(|| share.take()).collect();
        assert_eq!(held.len(), SHARE);
        held.pop();
        assert!(share.take().is_some());
        assert!(share.take().is_some(), "the one dropped came back");
    }
}

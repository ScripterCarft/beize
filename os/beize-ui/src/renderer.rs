//! Drawing a scene into an image – a window's swapchain image or one of
//! its own offscreen: the frames in flight with their quad and staging
//! buffers, and the atlases on the GPU – glyphs and symbols, images in
//! colour – filled as the scenes need them (`glyphs`).
//!
//! Two frames are in flight per window, as in the compositor: a frame's
//! objects are reused once the timeline says its last submission is done.
//! Each window has its own, as GTK's renderer keeps its frames per surface:
//! with two for all, drawing a window waited for the GPU to finish the one
//! drawn two before it – an app's windows in a row, CPU and GPU in turn,
//! and the last of the load test's 12 lost a frame in 30 (0.5.111).

use std::collections::HashMap;

use ash::vk;
use beize_vulkan::barrier::{
    Access, COLOR_WRITE, NONE, SAME, SHADER_READ, TRANSFER_READ, TRANSFER_WRITE, barrier, barriers,
};
use beize_vulkan::buffer::HostBuffer;
use beize_vulkan::device::Garbage;
use beize_vulkan::error::{Context, Result};
use beize_vulkan::image::{Sampled, own_image};
use beize_vulkan::pipeline::{Attachment, Cut, ENCODE, EXACT, MASK, Quad};
use tracing::{debug, warn};

use crate::WindowId;
use crate::damage::{self, Area, Frame, History};
use crate::gpu::Gpu;
use beize_draw::glyphs::{ATLAS_SIZE, COLOUR_ATLAS_SIZE, Glyphs};
use beize_draw::{Atlases, Scene};

const IN_FLIGHT: usize = 2;
/// 8 bits of coverage per texel.
const ATLAS_FORMAT: vk::Format = vk::Format::R8_UNORM;
/// Colour in sRGB, decoded to linear light when sampled, and alpha
/// (`beize_draw::glyphs`, `take_colour_uploads`).
const COLOUR_FORMAT: vk::Format = vk::Format::R8G8B8A8_SRGB;
/// The target before drawing: a swapchain image is waited for at this
/// stage (its acquisition), nothing of it is read.
const UNTOUCHED: Access = (
    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
    vk::AccessFlags2::NONE,
);

/// The image a frame draws into, whole.
pub(crate) struct Target<'a> {
    pub image: vk::Image,
    pub view: vk::ImageView,
    pub format: vk::Format,
    pub size: (u32, u32),
    /// Pixels per point: the scene is in points (ADR 0034 §5).
    pub scale: f32,
    pub after: After,
    /// A translucent window's: the scene is drawn into this image in linear
    /// light first, then written into the target as Wayland's buffers hold
    /// it (`ENCODE`), the target's view UNORM.
    pub via: Option<&'a Sampled>,
}

/// Which of a window's images a frame goes into, and what they hold: only
/// what differs is drawn (`damage`). The image lies in the layout it was
/// left in (`After`).
pub(crate) struct Kept<'a> {
    pub history: &'a mut History,
    pub image: usize,
}

/// A scene's quads, their glyphs and images placed in the atlases
/// (`Renderer::place`).
pub(crate) struct Placed<'a> {
    pub quads: Vec<Quad>,
    pub blend: &'a [bool],
    /// The atlases'.
    pub generation: u64,
    took: std::time::Duration,
}

/// Where a translucent window's scene is drawn first: premultiplied linear
/// light at 16 bits, so a faint edge keeps its steps.
pub(crate) const VIA_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;

impl After {
    /// The layout it leaves the image in.
    fn layout(&self) -> vk::ImageLayout {
        match self {
            After::Present => vk::ImageLayout::PRESENT_SRC_KHR,
            After::Read(_) => vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
        }
    }
}

/// What becomes of the drawn image.
pub(crate) enum After {
    /// Shown by the swapchain.
    Present,
    /// Copied into this buffer, rows tightly packed.
    Read(vk::Buffer),
}

struct InFlight {
    commands: vk::CommandBuffer,
    /// Signalled when a swapchain hands out the frame's image.
    acquired: vk::Semaphore,
    quads: Option<HostBuffer>,
    /// New glyphs and images on their way to the atlases.
    staging: Option<HostBuffer>,
    /// The submission that last used it.
    submission: u64,
    /// When the GPU began and ended it (`Gpu::tick`).
    times: Option<vk::QueryPool>,
}

/// A window's frames (`in_flight`), taken in turn.
struct Ring {
    frames: [usize; IN_FLIGHT],
    next: usize,
}

pub struct Renderer {
    pub(crate) gpu: Gpu,
    pool: vk::CommandPool,
    in_flight: Vec<InFlight>,
    /// Each window's frames; None for an offscreen image's. A window closed
    /// leaves its frames to the next (`forget`): an app's menus come and go.
    rings: HashMap<Option<WindowId>, Ring>,
    /// Frames of closed windows.
    spare: Vec<[usize; IN_FLIGHT]>,
    submitted: u64,
    /// How an image drawn whole begins: DONT_CARE, for tests CLEAR
    /// (`Attachment::load`).
    pub(crate) anew: vk::AttachmentLoadOp,
    glyphs: Glyphs,
    atlas: GpuAtlas,
    colour: GpuAtlas,
}

/// An atlas on the GPU, made on first use.
struct GpuAtlas {
    format: vk::Format,
    size: u32,
    sampled: Option<Sampled>,
    /// It has been written: it waits between frames in
    /// SHADER_READ_ONLY_OPTIMAL.
    filled: bool,
}

impl Renderer {
    pub fn new(gpu: Gpu) -> Result<Renderer> {
        let mut renderer = Renderer {
            gpu,
            pool: vk::CommandPool::null(),
            in_flight: Vec::new(),
            rings: HashMap::new(),
            spare: Vec::new(),
            submitted: 0,
            anew: vk::AttachmentLoadOp::DONT_CARE,
            glyphs: Glyphs::new(),
            atlas: GpuAtlas::new(ATLAS_FORMAT, ATLAS_SIZE),
            colour: GpuAtlas::new(COLOUR_FORMAT, COLOUR_ATLAS_SIZE),
        };
        // From here on, Drop cleans up whatever was made.
        let d = &renderer.gpu.shared.device;
        // SAFETY: plain creation; destroyed in Drop.
        renderer.pool = unsafe {
            d.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(renderer.gpu.family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
        }
        .context("command pool")?;
        Ok(renderer)
    }

    /// Where `window`'s next frame is in `in_flight`; its frames are made
    /// when it first draws.
    fn frame(&mut self, window: Option<WindowId>) -> Result<usize> {
        if let Some(ring) = self.rings.get(&window) {
            return Ok(ring.frames[ring.next]);
        }
        let frames = match self.spare.pop() {
            Some(frames) => frames,
            None => {
                let mut frames = [0; IN_FLIGHT];
                for slot in &mut frames {
                    *slot = self.in_flight.len();
                    let frame = self.in_flight_new()?;
                    self.in_flight.push(frame);
                }
                frames
            }
        };
        self.rings.insert(window, Ring { frames, next: 0 });
        Ok(frames[0])
    }

    /// `window` closed, the GPU idle since: its frames are for the next
    /// window. They stay made, as many as windows were open at once.
    pub fn forget(&mut self, window: WindowId) {
        if let Some(ring) = self.rings.remove(&Some(window)) {
            self.spare.push(ring.frames);
        }
    }

    fn in_flight_new(&self) -> Result<InFlight> {
        let d = &self.gpu.shared.device;
        // SAFETY: plain creation; destroyed in Drop (the command buffer
        // with its pool).
        unsafe {
            let commands = d
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(self.pool)
                        .command_buffer_count(1),
                )
                .context("command buffer")?[0];
            let acquired = d
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                .context("semaphore")?;
            let mut frame = InFlight {
                commands,
                acquired,
                quads: None,
                staging: None,
                submission: 0,
                times: None,
            };
            if self.gpu.tick.is_some() {
                let info = vk::QueryPoolCreateInfo::default()
                    .query_type(vk::QueryType::TIMESTAMP)
                    .query_count(2);
                frame.times = d.create_query_pool(&info, None).ok();
            }
            Ok(frame)
        }
    }

    /// Waits until `window`'s next frame's objects are free; returns the
    /// semaphore a swapchain image for it is acquired with.
    pub(crate) fn next(&mut self, window: Option<WindowId>) -> Result<vk::Semaphore> {
        let i = self.frame(window)?;
        let frame = &self.in_flight[i];
        self.gpu.shared.wait(frame.submission)?;
        self.gpu.shared.collect();
        self.say_time(frame);
        Ok(frame.acquired)
    }

    /// How long the GPU drew `frame`, which is done.
    fn say_time(&self, frame: &InFlight) {
        let (Some(pool), Some(tick)) = (frame.times, self.gpu.tick) else {
            return;
        };
        let mut times = [0_u64; 2];
        // SAFETY: the pool is this device's; without WAIT the call only
        // says NOT_READY where nothing was written yet.
        let read = unsafe {
            self.gpu.shared.device.get_query_pool_results(
                pool,
                0,
                &mut times,
                vk::QueryResultFlags::TYPE_64,
            )
        };
        if read.is_ok() && times[1] > times[0] {
            let ms = (times[1] - times[0]) as f64 * f64::from(tick) / 1e6;
            debug!("submission {}: {ms:.3} ms on the GPU", frame.submission);
        }
    }

    /// `scene` as quads for a target of `scale`, to `draw` or, when the
    /// window shows these already (`History::shows`), not.
    pub(crate) fn place<'a>(&mut self, scene: &'a Scene, scale: f32) -> Result<Placed<'a>> {
        let began = std::time::Instant::now();
        let atlases = Atlases {
            coverage: if scene.has_glyphs() {
                self.atlas.slot(&self.gpu)?
            } else {
                0
            },
            colour: if scene.has_images() {
                Some(self.colour.slot(&self.gpu)?)
            } else {
                None
            },
        };
        const FULL: &str = "the scene's glyphs and images do not fit into the atlases";
        let mut quads = scene
            .quads(&mut self.glyphs, atlases, scale)
            .context(FULL)?;
        // The colour atlas grew for this scene: a larger one on the GPU,
        // elsewhere in the texture array. The old one goes to the garbage,
        // which waits for the frames that read it.
        if self.colour.size != self.glyphs.colour_size() {
            self.colour = GpuAtlas::new(COLOUR_FORMAT, self.glyphs.colour_size());
            let atlases = Atlases {
                colour: Some(self.colour.slot(&self.gpu)?),
                ..atlases
            };
            quads = scene
                .quads(&mut self.glyphs, atlases, scale)
                .context(FULL)?;
        }
        Ok(Placed {
            quads,
            blend: scene.blend(),
            generation: self.glyphs.generation(),
            took: began.elapsed(),
        })
    }

    /// Draws `scene` into `target` (`window`'s frame after `next`), after
    /// `wait` at the colour output, signalling `signal` when done: whole,
    /// or with `kept` what its image lacks. Returns the submission and what
    /// changed against the last frame (none: all). After an error the
    /// history is no longer true: the window starts over with new images.
    pub(crate) fn draw(
        &mut self,
        window: Option<WindowId>,
        scene: &Placed<'_>,
        target: &Target,
        kept: Option<Kept<'_>>,
        wait: Option<vk::Semaphore>,
        signal: Option<vk::Semaphore>,
    ) -> Result<(u64, Option<Vec<Area>>)> {
        let i = self.frame(window)?;
        self.next(window)?;
        let began = std::time::Instant::now();
        let scene_quads = &scene.quads;
        let frame = match kept {
            Some(kept) => kept
                .history
                .next(scene_quads, scene.generation, kept.image, target.size),
            None => Frame::WHOLE,
        };
        // The scene goes into `via`, which every frame draws: it lacks only
        // what this one changed. Then the last pass, `via` texel for pixel
        // into what the target lacks. Without `via`, the scene goes there.
        let into = match target.via {
            Some(_) => &frame.changed,
            None => &frame.stale,
        };
        let (drawn, cuts) = damage::cuts(scene_quads, into.as_deref(), target.size);
        let mut quads: Vec<Quad> = drawn.iter().map(|&i| scene_quads[i]).collect();
        let mut blend: Vec<bool> = drawn.iter().map(|&i| scene.blend[i]).collect();
        let (mut via_cuts, mut target_cuts) = (Vec::new(), cuts);
        if let Some(via) = target.via {
            let (w, h) = (target.size.0 as f32, target.size.1 as f32);
            let last = Quad {
                size: [w, h],
                uv_x: [w, 0.0],
                uv_y: [0.0, h],
                texel: [1.0 / w, 1.0 / h],
                color: [1.0; 4],
                texture: via.slot,
                flags: EXACT | ENCODE,
                ..Quad::default()
            };
            let (_, mut cuts) = damage::cuts(&[last], frame.stale.as_deref(), target.size);
            for cut in &mut cuts {
                cut.quads = quads.len()..quads.len() + 1;
            }
            quads.push(last);
            blend.push(false);
            via_cuts = std::mem::replace(&mut target_cuts, cuts);
        }
        let [coverage, colour] = self.stage(i)?;
        let address = self.upload_quads(i, &quads)?;
        let shared = self.gpu.shared.clone();
        let d = &shared.device;
        let pipelines = self.gpu.pipelines.get(d, target.format)?;
        let via_pipelines = match target.via {
            Some(_) => Some(self.gpu.pipelines.get(d, VIA_FORMAT)?),
            None => None,
        };
        let commands = self.in_flight[i].commands;
        let submission = self.submitted + 1;
        // SAFETY: the command buffer is this frame's and free (`next`);
        // every object it records lives until the submission completes.
        unsafe {
            d.reset_command_buffer(commands, vk::CommandBufferResetFlags::empty())
                .context("resetting commands")?;
            d.begin_command_buffer(
                commands,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
            .context("recording")?;
            if let Some(pool) = self.in_flight[i].times {
                d.cmd_reset_query_pool(commands, pool, 0, 2);
                let top = vk::PipelineStageFlags2::TOP_OF_PIPE;
                d.cmd_write_timestamp2(commands, top, pool, 0);
            }
        }
        if let Some(staging) = &self.in_flight[i].staging {
            self.atlas.copy(d, commands, staging.buffer, &coverage);
            self.colour.copy(d, commands, staging.buffer, &colour);
        }
        let mut draws = 0;
        if let (Some(via), Some(via_pipelines)) = (target.via, via_pipelines) {
            // Once the last frame's last pass has read it; drawn whole, what
            // it held goes.
            let load = frame.changed.is_some();
            barriers(
                d,
                commands,
                &[barrier(
                    via.image,
                    if load {
                        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
                    } else {
                        vk::ImageLayout::UNDEFINED
                    },
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    SHADER_READ,
                    COLOR_WRITE,
                    SAME,
                )],
            );
            let attachment = Attachment {
                view: via.view,
                size: target.size,
                load: self.load(load),
            };
            // SAFETY: `via` is in COLOR_ATTACHMENT_OPTIMAL (above), the
            // pipelines are its format's; the quad buffer and the atlas
            // live until the submission completes.
            draws += unsafe {
                self.gpu.pipelines.record_cuts(
                    d,
                    commands,
                    via_pipelines,
                    &attachment,
                    address,
                    &blend,
                    &via_cuts,
                )
            };
            barriers(
                d,
                commands,
                &[barrier(
                    via.image,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    COLOR_WRITE,
                    SHADER_READ,
                    SAME,
                )],
            );
            via.used(submission);
        }
        let load = frame.stale.is_some();
        barriers(
            d,
            commands,
            &[barrier(
                target.image,
                if load {
                    target.after.layout()
                } else {
                    vk::ImageLayout::UNDEFINED
                },
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                UNTOUCHED,
                COLOR_WRITE,
                SAME,
            )],
        );
        let attachment = Attachment {
            view: target.view,
            size: target.size,
            load: self.load(load),
        };
        // SAFETY: the target is in COLOR_ATTACHMENT_OPTIMAL (above), the
        // pipelines are its format's; the quad buffer and the atlas live
        // until the submission completes.
        draws += unsafe {
            self.gpu.pipelines.record_cuts(
                d,
                commands,
                pipelines,
                &attachment,
                address,
                &blend,
                &target_cuts,
            )
        };
        let pixels = |cuts: &[Cut]| -> i64 {
            cuts.iter()
                .map(|c| i64::from(c.area[2]) * i64::from(c.area[3]))
                .sum()
        };
        debug!(
            "submission {submission}: {} quads of {} ({} glyphs and symbols, {} new) in {draws} \
             draws, {:.6} MP of {:.3}, {:.2} ms on the CPU",
            quads.len(),
            scene_quads.len(),
            quads.iter().filter(|q| q.flags & MASK != 0).count(),
            coverage.len() + colour.len(),
            pixels(&target_cuts) as f64 / 1e6,
            f64::from(target.size.0) * f64::from(target.size.1) / 1e6,
            (scene.took + began.elapsed()).as_secs_f64() * 1000.0,
        );
        match target.after {
            After::Present => barriers(
                d,
                commands,
                &[barrier(
                    target.image,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::PRESENT_SRC_KHR,
                    COLOR_WRITE,
                    NONE,
                    SAME,
                )],
            ),
            After::Read(buffer) => {
                barriers(
                    d,
                    commands,
                    &[barrier(
                        target.image,
                        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        COLOR_WRITE,
                        TRANSFER_READ,
                        SAME,
                    )],
                );
                let region = vk::BufferImageCopy::default()
                    .image_subresource(vk::ImageSubresourceLayers {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        mip_level: 0,
                        base_array_layer: 0,
                        layer_count: 1,
                    })
                    .image_extent(vk::Extent3D {
                        width: target.size.0,
                        height: target.size.1,
                        depth: 1,
                    });
                // SAFETY: the buffer holds the whole image (the caller's).
                unsafe {
                    d.cmd_copy_image_to_buffer(
                        commands,
                        target.image,
                        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        buffer,
                        &[region],
                    )
                };
            }
        }
        // SAFETY: as above.
        unsafe {
            if let Some(pool) = self.in_flight[i].times {
                let end = vk::PipelineStageFlags2::ALL_COMMANDS;
                d.cmd_write_timestamp2(commands, end, pool, 1);
            }
            d.end_command_buffer(commands)
        }
        .context("recording")?;

        let waits: Vec<_> = wait
            .iter()
            .map(|&s| {
                vk::SemaphoreSubmitInfo::default()
                    .semaphore(s)
                    .stage_mask(UNTOUCHED.0)
            })
            .collect();
        let mut signals = vec![
            vk::SemaphoreSubmitInfo::default()
                .semaphore(shared.timeline)
                .value(submission)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS),
        ];
        signals.extend(signal.map(|s| {
            vk::SemaphoreSubmitInfo::default()
                .semaphore(s)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
        }));
        let buffers = [vk::CommandBufferSubmitInfo::default().command_buffer(commands)];
        let info = vk::SubmitInfo2::default()
            .wait_semaphore_infos(&waits)
            .command_buffer_infos(&buffers)
            .signal_semaphore_infos(&signals);
        // SAFETY: everything the commands use lives until the submission
        // completes (the buffers are this frame's, the atlas is kept).
        unsafe { d.queue_submit2(self.gpu.queue, &[info], vk::Fence::null()) }
            .context("submitting")?;
        for atlas in [&self.atlas, &self.colour] {
            if let Some(sampled) = &atlas.sampled {
                sampled.used(submission);
            }
        }
        self.submitted = submission;
        self.in_flight[i].submission = submission;
        if let Some(ring) = self.rings.get_mut(&window) {
            ring.next = (ring.next + 1) % IN_FLIGHT;
        }
        Ok((submission, frame.changed))
    }

    fn load(&self, kept: bool) -> vk::AttachmentLoadOp {
        if kept {
            vk::AttachmentLoadOp::LOAD
        } else {
            self.anew
        }
    }

    /// The new glyphs' and images' texels in frame `i`'s staging buffer;
    /// the copies into each atlas.
    fn stage(&mut self, i: usize) -> Result<[Vec<vk::BufferImageCopy>; 2]> {
        let uploads = [
            self.glyphs.take_uploads(),
            self.glyphs.take_colour_uploads(),
        ];
        // Each region starts on a whole texel of the colour atlas (Vulkan:
        // a multiple of the format's texel size).
        let bytes: usize = uploads
            .iter()
            .flatten()
            .map(|(_, texels)| texels.len().next_multiple_of(4))
            .sum();
        if bytes == 0 {
            return Ok([Vec::new(), Vec::new()]);
        }
        let staging = grow(
            &self.gpu.shared,
            &mut self.in_flight[i].staging,
            bytes as u64,
            vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        let mut regions = [Vec::new(), Vec::new()];
        let mut offset = 0;
        for (uploads, regions) in uploads.iter().zip(&mut regions) {
            for (placed, texels) in uploads {
                // SAFETY: the buffer holds `bytes` (grown above), no
                // submission reads it (`next` waited for this frame's last).
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        texels.as_ptr(),
                        staging.pointer.add(offset),
                        texels.len(),
                    )
                };
                regions.push(
                    vk::BufferImageCopy::default()
                        .buffer_offset(offset as u64)
                        .image_subresource(vk::ImageSubresourceLayers {
                            aspect_mask: vk::ImageAspectFlags::COLOR,
                            mip_level: 0,
                            base_array_layer: 0,
                            layer_count: 1,
                        })
                        .image_offset(vk::Offset3D {
                            x: placed.x as i32,
                            y: placed.y as i32,
                            z: 0,
                        })
                        .image_extent(vk::Extent3D {
                            width: placed.w,
                            height: placed.h,
                            depth: 1,
                        }),
                );
                offset += texels.len().next_multiple_of(4);
            }
        }
        Ok(regions)
    }

    /// `quads` in frame `i`'s buffer; its device address.
    fn upload_quads(&mut self, i: usize, quads: &[Quad]) -> Result<u64> {
        let bytes = std::mem::size_of_val(quads);
        if bytes == 0 {
            return Ok(0);
        }
        let buffer = grow(
            &self.gpu.shared,
            &mut self.in_flight[i].quads,
            bytes as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        // SAFETY: the buffer holds `bytes` (grown above); no submission
        // reads it (`next` waited for this frame's last).
        unsafe {
            std::ptr::copy_nonoverlapping(quads.as_ptr().cast::<u8>(), buffer.pointer, bytes)
        };
        Ok(buffer.address)
    }
}

impl GpuAtlas {
    const fn new(format: vk::Format, size: u32) -> GpuAtlas {
        GpuAtlas {
            format,
            size,
            sampled: None,
            filled: false,
        }
    }

    /// Its place in the texture array, made on first use.
    fn slot(&mut self, gpu: &Gpu) -> Result<u32> {
        if let Some(sampled) = &self.sampled {
            return Ok(sampled.slot);
        }
        let shared = &gpu.shared;
        let (image, memory) = own_image(
            shared,
            self.format,
            (self.size, self.size),
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
        )?;
        let sampled = Sampled::new(shared, image, memory, self.format, true)?;
        gpu.pipelines
            .write(&shared.device, sampled.slot, sampled.view);
        let slot = sampled.slot;
        self.sampled = Some(sampled);
        Ok(slot)
    }

    /// Records the copies `regions` from `staging` into it.
    fn copy(
        &mut self,
        d: &ash::Device,
        commands: vk::CommandBuffer,
        staging: vk::Buffer,
        regions: &[vk::BufferImageCopy],
    ) {
        let Some(sampled) = &self.sampled else {
            return;
        };
        if regions.is_empty() {
            return;
        }
        // Earlier frames may still read places a cleared atlas gives out
        // again: the barrier waits for their reads too.
        let (old, src) = if self.filled {
            (vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, SHADER_READ)
        } else {
            (vk::ImageLayout::UNDEFINED, NONE)
        };
        barriers(
            d,
            commands,
            &[barrier(
                sampled.image,
                old,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                src,
                TRANSFER_WRITE,
                SAME,
            )],
        );
        // SAFETY: the regions lie in the staging buffer and the atlas.
        unsafe {
            d.cmd_copy_buffer_to_image(
                commands,
                staging,
                sampled.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                regions,
            )
        };
        barriers(
            d,
            commands,
            &[barrier(
                sampled.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                TRANSFER_WRITE,
                SHADER_READ,
                SAME,
            )],
        );
        self.filled = true;
    }
}

/// `slot`'s buffer, replaced by a bigger one if it holds less than
/// `bytes`. Its frame's last use is done (`next`).
fn grow<'a>(
    shared: &beize_vulkan::device::Shared,
    slot: &'a mut Option<HostBuffer>,
    bytes: u64,
    usage: vk::BufferUsageFlags,
) -> Result<&'a HostBuffer> {
    if slot.as_ref().is_none_or(|b| b.size < bytes) {
        let new = HostBuffer::new(
            shared,
            bytes.next_power_of_two().max(16 << 10),
            usage,
            false,
        )?;
        if let Some(old) = slot.replace(new) {
            shared.defer(
                0,
                Garbage::Buffer {
                    buffer: old.buffer,
                    memory: old.memory,
                },
            );
        }
    }
    slot.as_ref().context("buffer")
}

impl Drop for Renderer {
    fn drop(&mut self) {
        let d = &self.gpu.shared.device;
        // SAFETY: nothing records any more; after the wait the GPU uses
        // nothing of the renderer. The atlas goes to the device's garbage.
        unsafe {
            if let Err(e) = d.device_wait_idle() {
                warn!("waiting for the GPU: {e}");
            }
            for frame in self.in_flight.drain(..) {
                d.destroy_semaphore(frame.acquired, None);
                if let Some(pool) = frame.times {
                    d.destroy_query_pool(pool, None);
                }
                for buffer in [frame.quads, frame.staging].into_iter().flatten() {
                    d.destroy_buffer(buffer.buffer, None);
                    self.gpu.shared.free(buffer.memory);
                }
            }
            d.destroy_command_pool(self.pool, None);
        }
    }
}

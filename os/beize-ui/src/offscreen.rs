//! Drawing without a window: into images of its own, read back to the CPU.
//! What the tests compare – the same renderer, glyphs and blending a window
//! has, without a compositor.

use ash::vk;
use beize_vulkan::buffer::HostBuffer;
use beize_vulkan::device::Garbage;
use beize_vulkan::error::Result;
use beize_vulkan::image::{self, Sampled, own_image};
use beize_vulkan::memory::Memory;

use crate::damage::History;
use crate::gpu::Gpu;
use crate::renderer::{After, Kept, Renderer, Target, VIA_FORMAT};
use crate::window::{FORMAT, TRANSLUCENT_FORMAT};
use beize_draw::Scene;

/// How it draws.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Way {
    /// As a translucent window: by way of linear light, premultiplied.
    pub translucent: bool,
    /// Pixels per point; 0: one.
    pub scale: f32,
    /// As a window with so many images, taken in turn: only what each
    /// lacks is drawn (`damage`). 0: one image, always whole.
    pub images: usize,
}

pub struct Offscreen {
    renderer: Renderer,
    size: (u32, u32),
    way: Way,
    images: Vec<Image>,
    /// The next frame's image.
    next: usize,
    history: Option<History>,
    via: Option<Sampled>,
    readback: HostBuffer,
}

struct Image {
    image: vk::Image,
    view: vk::ImageView,
    memory: Memory,
}

impl Offscreen {
    /// An image of `size` pixels to draw into.
    pub fn new(size: (u32, u32)) -> Result<Offscreen> {
        Offscreen::with(size, Way::default())
    }

    /// As `new`, drawn in this `way`.
    pub fn with(size: (u32, u32), way: Way) -> Result<Offscreen> {
        let mut renderer = Renderer::new(Gpu::new(None)?)?;
        renderer.anew = vk::AttachmentLoadOp::CLEAR;
        let bytes = u64::from(size.0) * u64::from(size.1) * 4;
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        let readback = HostBuffer::new(&renderer.gpu.shared, bytes, usage, true)?;
        // From here on, Drop cleans up whatever was made.
        let mut offscreen = Offscreen {
            renderer,
            size,
            way,
            images: Vec::new(),
            next: 0,
            history: (way.images > 0).then(|| History::new(way.images)),
            via: None,
            readback,
        };
        for _ in 0..way.images.max(1) {
            let image = offscreen.image()?;
            offscreen.images.push(image);
        }
        if way.translucent {
            let gpu = &offscreen.renderer.gpu;
            let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED;
            let (image, memory) = own_image(&gpu.shared, VIA_FORMAT, size, usage)?;
            let via = Sampled::new(&gpu.shared, image, memory, VIA_FORMAT, true)?;
            gpu.pipelines.write(&gpu.shared.device, via.slot, via.view);
            offscreen.via = Some(via);
        }
        Ok(offscreen)
    }

    fn format(&self) -> vk::Format {
        if self.way.translucent {
            TRANSLUCENT_FORMAT
        } else {
            FORMAT
        }
    }

    fn image(&self) -> Result<Image> {
        let shared = &self.renderer.gpu.shared;
        let format = self.format();
        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC;
        let (image, memory) = own_image(shared, format, self.size, usage)?;
        match image::view(&shared.device, image, format, true) {
            Ok(view) => Ok(Image {
                image,
                view,
                memory,
            }),
            Err(e) => {
                // SAFETY: never used.
                unsafe { shared.device.destroy_image(image, None) };
                shared.free(memory);
                Err(e)
            }
        }
    }

    /// The GPU it draws on.
    pub fn gpu_name(&self) -> &str {
        &self.renderer.gpu.name
    }

    /// `scene` drawn: its pixels, row by row, as B, G, R, A in sRGB.
    pub fn draw(&mut self, scene: &Scene) -> Result<Vec<u8>> {
        self.show(scene)?;
        self.pixels()
    }

    /// Draws `scene`, and waits until it is.
    pub fn show(&mut self, scene: &Scene) -> Result<()> {
        let at = self.next;
        self.next = (at + 1) % self.images.len();
        let target = Target {
            image: self.images[at].image,
            view: self.images[at].view,
            format: self.format(),
            size: self.size,
            scale: if self.way.scale > 0.0 {
                self.way.scale
            } else {
                1.0
            },
            after: After::Read(self.readback.buffer),
            via: self.via.as_ref(),
        };
        let kept = self
            .history
            .as_mut()
            .map(|history| Kept { history, image: at });
        let placed = self.renderer.place(scene, target.scale)?;
        let (submission, _) = self
            .renderer
            .draw(None, &placed, &target, kept, None, None)?;
        self.renderer.gpu.shared.wait(submission)?;
        Ok(())
    }

    /// The pixels of the last `show`.
    pub fn pixels(&self) -> Result<Vec<u8>> {
        let bytes = (self.size.0 * self.size.1 * 4) as usize;
        let mut pixels = vec![0; bytes];
        // SAFETY: the copy is done (`show` waited); the mapping holds the
        // whole image.
        unsafe { std::ptr::copy_nonoverlapping(self.readback.pointer, pixels.as_mut_ptr(), bytes) };
        Ok(pixels)
    }
}

impl Drop for Offscreen {
    fn drop(&mut self) {
        let shared = &self.renderer.gpu.shared;
        // Destroyed once the device is idle (the renderer waits when it
        // goes, and the device's last owner).
        for image in self.images.drain(..) {
            shared.defer(
                u64::MAX,
                Garbage::Image {
                    image: image.image,
                    view: image.view,
                    memory: image.memory,
                },
            );
        }
        shared.defer(
            u64::MAX,
            Garbage::Buffer {
                buffer: self.readback.buffer,
                memory: self.readback.memory,
            },
        );
    }
}

//! A window of an app (`app`): an xdg-shell toplevel, a panel of Beize's
//! shell along an edge of the screen (wlr-layer-shell, ADR 0028 §1), or a
//! popup of either (a menu, the control center), shown
//! through a Vulkan swapchain on the app's libwayland display (Mesa's WSI:
//! dmabufs on a GPU, shm on lavapipe). Opaque – a translucent panel
//! premultiplied –, in the size the compositor asks for. The app's renderer
//! draws into the swapchain's images.
//!
//! The app paces its frames itself, one on its way at a time (`App::ready`,
//! the wl_surface.frame callback), as GTK does; the swapchain presents in
//! MAILBOX, as GTK's, so the WSI adds no pacing of its own. With FIFO, Mesa
//! paces through the frame callback only where the compositor lacks wp_fifo;
//! with it, presents do not wait, and every frame drawn ahead waits in line
//! one refresh behind the last (Mesa's wsi_common_wayland.c: "4 images …
//! deeply problematic due to excessive latency"). Beize UI drew whenever
//! something changed and counted on FIFO's waiting: once Beize's compositor
//! had wp_fifo (0.5.105), resizing trailed the pointer and keys came late.
//!
//! An app's window has Beize UI's title bar along its top (`titlebar`):
//! the app draws and hears its content only, below the bar, in its own
//! coordinates, as with AppKit's content view. The bar redraws itself
//! (pointer over a button, the window active or not) with the content the
//! app drew last. In fullscreen the window has no bar, as on macOS: all of
//! it is content.

use std::time::Instant;

use ash::vk;
use beize_protocols::shell::client::beize_shell_v1::BeizeShellV1;
use beize_vulkan::error::{Context, Result, error};
use beize_vulkan::image::{self, Sampled, own_image};
use beize_vulkan::pipeline::Quad;
use tracing::{debug, warn};
use wayland_client::protocol::{wl_compositor::WlCompositor, wl_region::WlRegion, wl_seat::WlSeat};
use wayland_client::{Proxy, QueueHandle};
use wayland_protocols::xdg::foreign::zv2::client::zxdg_imported_v2::ZxdgImportedV2;
use wayland_protocols::xdg::shell::client::{
    xdg_popup::XdgPopup, xdg_surface::XdgSurface, xdg_toplevel::XdgToplevel, xdg_wm_base::XdgWmBase,
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::ZwlrLayerShellV1,
    zwlr_layer_surface_v1::{KeyboardInteractivity, ZwlrLayerSurfaceV1},
};

use crate::app::{Events, SCALE_ONE, State, Surface, WindowId};
use crate::damage::History;
use crate::gpu::Gpu;
use crate::input::{Button, Input, Pointer};
use crate::renderer::{After, Kept, Renderer, Target, VIA_FORMAT};
use beize_draw::Scene;
use beize_draw::Text;
use beize_draw::titlebar::{self, Appearance, Press, TitleBar};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;

/// sRGB: the GPU blends in linear light and stores sRGB (`draw`).
pub(crate) const FORMAT: vk::Format = vk::Format::B8G8R8A8_SRGB;
/// A translucent window's: its scene is drawn in linear light into an image
/// of its own and written here premultiplied as encoded, as Wayland's
/// buffers hold it and the compositor blends them (`renderer::Target::via`).
/// Through an sRGB view the GPU would store encode(colour × alpha): the
/// edges of white text on nothing came out far too bright – fat, jagged
/// (the menu bar, hardware test 24.10.).
pub(crate) const TRANSLUCENT_FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;
/// Until the app prefers another (`prefer_size`), the size it opens in when
/// the compositor leaves the choice to it.
const DEFAULT_SIZE: (u32, u32) = (800, 600);

struct Swapchain {
    handle: vk::SwapchainKHR,
    size: (u32, u32),
    images: Vec<vk::Image>,
    views: Vec<vk::ImageView>,
    /// Per image: signalled when its frame is drawn, for presenting.
    drawn: Vec<vk::Semaphore>,
    /// A translucent window's image in linear light (`TRANSLUCENT_FORMAT`).
    via: Option<Sampled>,
    /// What its images hold: a frame draws what changed, and says so.
    history: History,
}

/// What the window is to the compositor.
pub(crate) enum Role {
    /// An app's window.
    Toplevel {
        _wm_base: XdgWmBase,
        _xdg_surface: XdgSurface,
        toplevel: XdgToplevel,
        /// A dialog's: the window of another program it belongs to, as long
        /// as this lives.
        over: Option<ZxdgImportedV2>,
    },
    /// A panel of the shell: the compositor keeps windows out of its strip.
    Panel {
        _layer_shell: ZwlrLayerShellV1,
        layer: ZwlrLayerSurfaceV1,
        /// The size last asked of the compositor (`set_panel_size`).
        size: (u32, u32),
    },
    /// A popup of another window: a menu, the control center.
    Popup {
        _wm_base: XdgWmBase,
        xdg_surface: XdgSurface,
        popup: XdgPopup,
    },
}

/// What a popup opens from (`Window::popup_parent`).
pub(crate) enum PopupParent {
    Xdg(XdgSurface),
    Panel(ZwlrLayerSurfaceV1),
}

pub(crate) struct Window {
    pub(crate) id: WindowId,
    role: Role,
    /// An app's window: its title bar, the content the app drew last (below
    /// the bar), and whether the bar changed since it was drawn.
    bar: Option<TitleBar>,
    content: Option<Scene>,
    bar_changed: bool,
    /// Where the pointer is on the surface; whether the app has it (it is
    /// below the bar), and the buttons held on the content, which keep it
    /// there until released, as Wayland's own implicit grab.
    pointer_at: Option<(f64, f64)>,
    in_content: bool,
    /// The pointer's image over the content (`App::set_cursor`).
    pub(crate) content_cursor: Shape,
    /// None shows (`App::hide_cursor`).
    pub(crate) cursor_hidden: bool,
    held_in_content: usize,
    vk_surface: vk::SurfaceKHR,
    swapchain: Option<Swapchain>,
    /// A present said the swapchain no longer fits the surface.
    stale: bool,
    /// Shows what is below where it is transparent.
    translucent: bool,
    /// Transparent for the most part: each frame tells the compositor where
    /// it is not (`content_of`).
    pub(crate) sparse: Option<BeizeShellV1>,
    /// The content's size where the compositor leaves the choice to the
    /// app.
    pub(crate) preferred: (u32, u32),
    /// The surface's size in points its swapchain was made for.
    points: (u32, u32),
}

/// A surface of `size` points in pixels at `scale` (120ths), as
/// wp_fractional_scale_v1 asks: rounded, at least one.
fn pixels((w, h): (u32, u32), scale: u32) -> (u32, u32) {
    let at = |v: u32| ((u64::from(v) * u64::from(scale) + 60) / 120).max(1) as u32;
    (at(w), at(h))
}

/// How close to each other what a sparse window draws counts as one: the
/// letters of a line, the lines of a text.
const TOGETHER: f32 = 24.0;
/// The most rectangles told of.
const MOST: usize = 8;

/// The rectangles, apart from each other, that hold all of `quads` that is
/// seen: (x, y, width, height) in whole pixels.
fn content_of(quads: &[Quad], blend: &[bool]) -> Vec<[i32; 4]> {
    // Left, top, right, bottom.
    type Edges = [f32; 4];
    let near = |a: &Edges, b: &Edges| {
        a[0] - TOGETHER < b[2]
            && b[0] - TOGETHER < a[2]
            && a[1] - TOGETHER < b[3]
            && b[1] - TOGETHER < a[3]
    };
    let both = |a: &Edges, b: &Edges| -> Edges {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    };
    let mut parts: Vec<Edges> = Vec::new();
    let mut add = |mut part: Edges| {
        // What it joins may reach others.
        while let Some(i) = parts.iter().position(|p| near(p, &part)) {
            part = both(&parts.swap_remove(i), &part);
        }
        parts.push(part);
    };
    for (quad, blend) in quads.iter().zip(blend) {
        let ([x, y], [w, h]) = (quad.pos, quad.size);
        // The transparent ground, as `Scene::clear` draws it, is not seen.
        let clear = quad.color[3] == 0.0 && !blend;
        if !clear && w > 0.0 && h > 0.0 {
            add([x, y, x + w, y + h]);
        }
    }
    while parts.len() > MOST {
        // The two that take the least more as one; they may reach others.
        let area = |e: &Edges| (e[2] - e[0]) * (e[3] - e[1]);
        let mut least = (f32::INFINITY, 0, 1);
        for i in 0..parts.len() {
            for j in i + 1..parts.len() {
                let more = area(&both(&parts[i], &parts[j])) - area(&parts[i]) - area(&parts[j]);
                if more < least.0 {
                    least = (more, i, j);
                }
            }
        }
        let b = parts.swap_remove(least.2);
        let mut part = both(&parts.swap_remove(least.1), &b);
        while let Some(i) = parts.iter().position(|p| near(p, &part)) {
            part = both(&parts.swap_remove(i), &part);
        }
        parts.push(part);
    }
    parts
        .iter()
        .map(|e| {
            let (x, y) = (e[0].floor() as i32, e[1].floor() as i32);
            [x, y, e[2].ceil() as i32 - x, e[3].ceil() as i32 - y]
        })
        .collect()
}

impl Window {
    pub(crate) fn new(
        id: WindowId,
        role: Role,
        vk_surface: vk::SurfaceKHR,
        bar: Option<TitleBar>,
        translucent: bool,
    ) -> Window {
        Window {
            id,
            role,
            bar,
            content: None,
            bar_changed: false,
            pointer_at: None,
            in_content: false,
            content_cursor: Shape::Default,
            cursor_hidden: false,
            held_in_content: 0,
            vk_surface,
            swapchain: None,
            stale: false,
            translucent,
            sparse: None,
            preferred: DEFAULT_SIZE,
            points: (0, 0),
        }
    }

    /// The window's title, in its title bar and the shell (a panel has
    /// none).
    pub(crate) fn set_title(&mut self, title: &str) {
        let title = beize_draw::text::title_line(title);
        let title = title.as_str();
        if let Role::Toplevel { toplevel, .. } = &self.role {
            toplevel.set_title(title_sent(title).into());
        }
        if let Some(bar) = &mut self.bar
            && bar.title != title
        {
            bar.title = title.to_owned();
            self.bar_changed = true;
        }
    }

    /// What a popup of this window is made with.
    pub(crate) fn popup_parent(&self) -> PopupParent {
        match &self.role {
            Role::Toplevel { _xdg_surface, .. } => PopupParent::Xdg(_xdg_surface.clone()),
            Role::Popup { xdg_surface, .. } => PopupParent::Xdg(xdg_surface.clone()),
            Role::Panel { layer, .. } => PopupParent::Panel(layer.clone()),
        }
    }

    pub(crate) fn toplevel(&self) -> Option<XdgToplevel> {
        match &self.role {
            Role::Toplevel { toplevel, .. } => Some(toplevel.clone()),
            _ => None,
        }
    }

    /// The pointer, which just pressed on it, takes the window along: a
    /// dialog's head, which has no title bar.
    pub(crate) fn start_move(&self, seat: &WlSeat, serial: u32) {
        if let Role::Toplevel { toplevel, .. } = &self.role {
            toplevel._move(seat, serial);
        }
    }

    /// A popup's handles, to move it (`App::move_popup`); none for other
    /// windows.
    pub(crate) fn popup_role(&self) -> Option<(&XdgWmBase, &XdgPopup)> {
        match &self.role {
            Role::Popup {
                _wm_base, popup, ..
            } => Some((_wm_base, popup)),
            _ => None,
        }
    }

    /// A panel's size, with the surface's next commit.
    /// Asks the compositor for the panel's new size; false if it has it
    /// already (no configure follows) or is no panel.
    pub(crate) fn set_panel_size(&mut self, (w, h): (u32, u32)) -> bool {
        match &mut self.role {
            Role::Panel { layer, size, .. } if *size != (w, h) => {
                layer.set_size(w, h);
                *size = (w, h);
                true
            }
            _ => false,
        }
    }

    /// Whether a panel takes the keyboard; false if it is none.
    pub(crate) fn take_keyboard(&mut self, takes: bool) -> bool {
        let Role::Panel { layer, .. } = &self.role else {
            return false;
        };
        layer.set_keyboard_interactivity(if takes {
            KeyboardInteractivity::OnDemand
        } else {
            KeyboardInteractivity::None
        });
        true
    }

    pub(crate) fn set_appearance(&mut self, appearance: Appearance) {
        if let Some(bar) = &mut self.bar
            && bar.appearance != appearance
        {
            bar.appearance = appearance;
            self.bar_changed = true;
        }
    }

    /// The size the app's next frame is drawn in: the content's, below the
    /// title bar.
    pub(crate) fn size(&self, surface: &Surface) -> (u32, u32) {
        let (w, h) = self.surface_size(surface);
        (w, h.saturating_sub(self.bar_height(surface)).max(1))
    }

    /// The whole surface's size, title bar and content.
    fn surface_size(&self, surface: &Surface) -> (u32, u32) {
        match surface.asked {
            (w, h) if w > 0 && h > 0 => (w as u32, h as u32),
            _ => (
                self.preferred.0,
                self.preferred.1 + self.bar_height(surface),
            ),
        }
    }

    pub(crate) fn bar_height(&self, surface: &Surface) -> u32 {
        if self.bar.is_some() && !surface.fullscreen {
            titlebar::HEIGHT
        } else {
            0
        }
    }

    /// The title bar's part of what happened: the window's state, and the
    /// pointer over the bar; the rest of the pointer's events go to the app
    /// in its content's coordinates. Whether the bar is to be shown anew
    /// over the content drawn last. With `alt` held, the green button
    /// switches fullscreen instead of maximizing (ADR 0028 §2).
    pub(crate) fn title_bar(
        &mut self,
        events: &mut Events,
        surface: &Surface,
        seat: Option<&WlSeat>,
        serial: u32,
        alt: bool,
    ) -> bool {
        let width = self.surface_size(surface).0 as f32;
        let (activated, maximized) = (surface.activated, surface.maximized);
        let Some(bar) = &mut self.bar else {
            return false;
        };
        if bar.active != activated || bar.maximized != maximized {
            bar.active = activated;
            bar.maximized = maximized;
            self.bar_changed = true;
        }
        if surface.fullscreen {
            // No bar: the events are the content's as they are.
            self.in_content = true;
            return false;
        }
        let height = f64::from(titlebar::HEIGHT);
        let mut routed = Vec::with_capacity(events.input.len());
        for input in events.input.drain(..) {
            let Input::Pointer(pointer) = input else {
                routed.push(input);
                continue;
            };
            match pointer {
                Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                    self.pointer_at = Some((x, y));
                    let to_content = self.held_in_content > 0 || (y >= height && !bar.holding());
                    if to_content {
                        self.bar_changed |= bar.hover(width, None);
                        let event = if self.in_content {
                            Pointer::Motion(x, y - height)
                        } else {
                            Pointer::Enter(x, y - height)
                        };
                        self.in_content = true;
                        routed.push(Input::Pointer(event));
                    } else {
                        self.bar_changed |= bar.hover(width, Some((x, y)));
                        if std::mem::take(&mut self.in_content) {
                            routed.push(Input::Pointer(Pointer::Leave));
                        }
                    }
                }
                Pointer::Leave => {
                    self.pointer_at = None;
                    self.held_in_content = 0;
                    self.bar_changed |= bar.hover(width, None);
                    if std::mem::take(&mut self.in_content) {
                        routed.push(Input::Pointer(Pointer::Leave));
                    }
                }
                Pointer::Button { button, pressed } if self.in_content => {
                    if pressed {
                        self.held_in_content += 1;
                    } else {
                        self.held_in_content = self.held_in_content.saturating_sub(1);
                    }
                    routed.push(Input::Pointer(Pointer::Button { button, pressed }));
                }
                Pointer::Button {
                    button: Button::Left,
                    pressed: true,
                } => {
                    let Some((x, y)) = self.pointer_at else {
                        continue;
                    };
                    let Role::Toplevel { toplevel, .. } = &self.role else {
                        continue;
                    };
                    match bar.press(width, x, y, Instant::now()) {
                        Press::Button => self.bar_changed = true,
                        Press::Move => {
                            if let Some(seat) = seat {
                                toplevel._move(seat, serial);
                            }
                        }
                        Press::ToggleMaximized => toggle_maximized(toplevel, maximized),
                    }
                }
                Pointer::Button {
                    button: Button::Left,
                    pressed: false,
                } => {
                    let Role::Toplevel { toplevel, .. } = &self.role else {
                        continue;
                    };
                    match bar.release() {
                        Some(titlebar::Button::Close) => events.closed = true,
                        Some(titlebar::Button::Maximize) if alt => toplevel.set_fullscreen(None),
                        Some(titlebar::Button::Maximize) => {
                            toggle_maximized(toplevel, maximized);
                        }
                        Some(titlebar::Button::Minimize) => toplevel.set_minimized(),
                        None => {}
                    }
                    self.bar_changed = true;
                }
                // Other buttons and scrolling on the bar do nothing.
                Pointer::Button { .. } => {}
                Pointer::Scroll { .. } if self.in_content => {
                    routed.push(Input::Pointer(pointer));
                }
                Pointer::Scroll { .. } => {}
            }
        }
        events.input = routed;
        self.bar_changed && self.content.is_some()
    }

    /// The pointer's image where it is: the arrow on the title bar, the
    /// content's elsewhere (a panel is all content).
    pub(crate) fn cursor(&self) -> Shape {
        if self.bar.is_some() && !self.in_content {
            Shape::Default
        } else {
            self.content_cursor
        }
    }

    /// Draws `scene` (the content, or the whole of a panel) and shows it
    /// with the compositor's next frame.
    pub(crate) fn draw(
        &mut self,
        scene: &Scene,
        renderer: &mut Renderer,
        text: &mut Text,
        surface: &Surface,
        compositor: &WlCompositor,
        qh: &QueueHandle<State>,
    ) -> Result<()> {
        if self.bar_height(surface) == 0 {
            return self.show(scene, renderer, surface, compositor, qh);
        }
        let mut content = Scene::new();
        content.append(scene, titlebar::HEIGHT as f32);
        self.content = Some(content);
        self.present(renderer, text, surface, compositor, qh)
    }

    /// The title bar over the content the app drew last.
    pub(crate) fn present(
        &mut self,
        renderer: &mut Renderer,
        text: &mut Text,
        surface: &Surface,
        compositor: &WlCompositor,
        qh: &QueueHandle<State>,
    ) -> Result<()> {
        let width = self.surface_size(surface).0 as f32;
        let (Some(bar), Some(content)) = (&self.bar, &self.content) else {
            return Ok(());
        };
        if surface.fullscreen {
            return Ok(());
        }
        let mut frame = bar.draw(text, width);
        frame.append(content, 0.0);
        self.bar_changed = false;
        self.show(&frame, renderer, surface, compositor, qh)
    }

    /// Shows `scene` on the whole surface: in points, drawn in pixels at
    /// the surface's scale, the viewport saying its size in points.
    fn show(
        &mut self,
        scene: &Scene,
        renderer: &mut Renderer,
        surface: &Surface,
        compositor: &WlCompositor,
        qh: &QueueHandle<State>,
    ) -> Result<()> {
        let size = self.surface_size(surface);
        // What was in the image would show through the glass.
        if self.translucent && !scene.covers((size.0 as f32, size.1 as f32)) {
            warn!("a translucent window of {size:?} is drawn without its ground (`Scene::clear`)");
        }
        let pixels = pixels(size, surface.scale);
        for _ in 0..2 {
            if self.stale
                || self.points != size
                || self.swapchain.as_ref().is_none_or(|s| s.size != pixels)
            {
                self.recreate(pixels, &renderer.gpu)?;
                self.points = size;
                // With the present's commit, as the buffer.
                if let Some(viewport) = &surface.viewport {
                    let (w, h) = size;
                    viewport.set_destination(
                        i32::try_from(w).unwrap_or(i32::MAX),
                        i32::try_from(h).unwrap_or(i32::MAX),
                    );
                }
                self.set_opaque(surface, compositor, qh);
            }
            if self.draw_once(scene, renderer, surface, qh)? {
                return Ok(());
            }
            // Out of date before drawing: once more with a new one.
            self.stale = true;
        }
        Err(error("the swapchain stays out of date"))
    }

    /// One frame; false if the swapchain was out of date to begin with.
    fn draw_once(
        &mut self,
        scene: &Scene,
        renderer: &mut Renderer,
        surface: &Surface,
        qh: &QueueHandle<State>,
    ) -> Result<bool> {
        let scale = surface.scale as f32 / SCALE_ONE as f32;
        let placed = renderer.place(scene, scale)?;
        let shows = |s: &Swapchain| s.history.shows(&placed.quads, placed.generation);
        if self.swapchain.as_ref().is_some_and(shows) {
            // Nothing for the GPU to draw or the compositor to put together;
            // the app still hears when the next frame is due.
            debug!("the frame looks as the last: not drawn");
            ask_for_next(surface, qh);
            surface.wl.commit();
            return Ok(true);
        }
        // With the present's commit.
        if let Some(shell) = &self.sparse {
            shell.clear_content(&surface.wl);
            for [x, y, w, h] in content_of(&placed.quads, placed.blend) {
                shell.content(&surface.wl, x, y, w, h);
            }
        }
        let acquired = renderer.next(Some(self.id))?;
        let format = self.format();
        let swapchain = self.swapchain.as_mut().context("no swapchain")?;
        let gpu = &renderer.gpu;
        // SAFETY: the swapchain is this device's; the semaphore is
        // unsignalled (its frame's last submission waited on it and is done).
        let acquire = unsafe {
            gpu.swapchain.acquire_next_image(
                swapchain.handle,
                u64::MAX,
                acquired,
                vk::Fence::null(),
            )
        };
        let index = match acquire {
            Ok((index, _suboptimal)) => index as usize,
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => return Ok(false),
            Err(e) => return Err(error(format!("acquiring a swapchain image: {e}"))),
        };
        let target = Target {
            image: swapchain.images[index],
            view: swapchain.views[index],
            format,
            size: swapchain.size,
            scale,
            after: After::Present,
            via: swapchain.via.as_ref(),
        };
        let (handle, drawn) = (swapchain.handle, swapchain.drawn[index]);
        let kept = Kept {
            history: &mut swapchain.history,
            image: index,
        };
        let drawing = renderer.draw(
            Some(self.id),
            &placed,
            &target,
            Some(kept),
            Some(acquired),
            Some(drawn),
        );
        // Not drawn: what the images hold is not what the history says.
        self.stale |= drawing.is_err();
        let (_, changed) = drawing?;
        // Nothing changed (a quad off the window did) is one pixel: no
        // rectangles would say all.
        let rectangles: Vec<vk::RectLayerKHR> = match &changed {
            Some(areas) if areas.is_empty() => vec![vk::RectLayerKHR {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: vk::Extent2D {
                    width: 1,
                    height: 1,
                },
                layer: 0,
            }],
            Some(areas) => areas
                .iter()
                .map(|&[x, y, w, h]| vk::RectLayerKHR {
                    offset: vk::Offset2D { x, y },
                    extent: vk::Extent2D {
                        width: w.unsigned_abs(),
                        height: h.unsigned_abs(),
                    },
                    layer: 0,
                })
                .collect(),
            None => Vec::new(),
        };
        let regions = [vk::PresentRegionKHR::default().rectangles(&rectangles)];
        let mut said = vk::PresentRegionsKHR::default().regions(&regions);

        let swapchains = [handle];
        let indices = [index as u32];
        let wait = [drawn];
        let mut present = vk::PresentInfoKHR::default()
            .wait_semaphores(&wait)
            .swapchains(&swapchains)
            .image_indices(&indices);
        if renderer.gpu.incremental && changed.is_some() {
            present = present.push_next(&mut said);
        }
        ask_for_next(surface, qh);
        let gpu = &renderer.gpu;
        // SAFETY: the image was acquired above and is drawn when `drawn`
        // is signalled.
        let presented = unsafe { gpu.swapchain.queue_present(gpu.queue, &present) };
        if presented.is_err() {
            // Not committed: its callback comes with a later frame, which
            // must not wait for it.
            surface.on_its_way.set(None);
        }
        match presented {
            Ok(false) => {}
            // Suboptimal: shown, but the next frame gets a new swapchain.
            Ok(true) | Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => self.stale = true,
            Err(e) => return Err(error(format!("presenting: {e}"))),
        }
        Ok(true)
    }

    /// The swapchain's format: sRGB, or UNORM for a translucent window.
    fn format(&self) -> vk::Format {
        if self.translucent {
            TRANSLUCENT_FORMAT
        } else {
            FORMAT
        }
    }

    /// A swapchain of `size` (the surface's own size where it has one),
    /// replacing the old one.
    fn recreate(&mut self, size: (u32, u32), gpu: &Gpu) -> Result<()> {
        // A new swapchain is rare (configure): the old one goes once nothing
        // uses it any more, presents included.
        let d = &gpu.shared.device;
        // SAFETY: nothing records at the moment.
        unsafe { d.device_wait_idle() }.context("waiting for the GPU")?;
        let surface = &gpu.instance.surface;
        // SAFETY: the surface and physical device belong to this instance.
        let (caps, formats) = unsafe {
            (
                surface.get_physical_device_surface_capabilities(gpu.physical, self.vk_surface),
                surface.get_physical_device_surface_formats(gpu.physical, self.vk_surface),
            )
        };
        let caps = caps.context("the surface's capabilities")?;
        let formats = formats.context("the surface's formats")?;
        // SAFETY: as above.
        let modes = unsafe {
            surface.get_physical_device_surface_present_modes(gpu.physical, self.vk_surface)
        }
        .context("the surface's present modes")?;
        // MAILBOX where offered (Mesa's Wayland WSI always does), as GTK
        // chooses; FIFO, which every driver has, otherwise.
        let mode = if modes.contains(&vk::PresentModeKHR::MAILBOX) {
            vk::PresentModeKHR::MAILBOX
        } else {
            vk::PresentModeKHR::FIFO
        };
        let format = self.format();
        if !formats
            .iter()
            .any(|f| f.format == format && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR)
        {
            return Err(error(format!("the surface does not offer {format:?}")));
        }
        let alpha = if self.translucent {
            vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED
        } else {
            vk::CompositeAlphaFlagsKHR::OPAQUE
        };
        if !caps.supported_composite_alpha.contains(alpha) {
            return Err(error(format!("the surface does not offer {alpha:?}")));
        }
        // Wayland leaves the size to the window (u32::MAX).
        let extent = if caps.current_extent.width != u32::MAX {
            caps.current_extent
        } else {
            vk::Extent2D {
                width: size
                    .0
                    .clamp(caps.min_image_extent.width, caps.max_image_extent.width),
                height: size
                    .1
                    .clamp(caps.min_image_extent.height, caps.max_image_extent.height),
            }
        };
        // The driver's least: one frame on its way at a time needs no more
        // (Mesa gives MAILBOX its four by itself).
        let count = caps.min_image_count;
        let old = self.swapchain.take();
        let info = vk::SwapchainCreateInfoKHR::default()
            .surface(self.vk_surface)
            .min_image_count(count)
            .image_format(format)
            .image_color_space(vk::ColorSpaceKHR::SRGB_NONLINEAR)
            .image_extent(extent)
            .image_array_layers(1)
            .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(caps.current_transform)
            .composite_alpha(alpha)
            .present_mode(mode)
            .clipped(true)
            .old_swapchain(old.as_ref().map_or(vk::SwapchainKHR::null(), |s| s.handle));
        // SAFETY: the info lives until the call returns; the old swapchain
        // is retired by it and destroyed below.
        let created = unsafe { gpu.swapchain.create_swapchain(&info, None) };
        if let Some(old) = old {
            destroy_swapchain(gpu, old);
        }
        let handle = created.context("creating the swapchain")?;
        let mut swapchain = Swapchain {
            handle,
            size: (extent.width, extent.height),
            images: Vec::new(),
            views: Vec::new(),
            drawn: Vec::new(),
            via: None,
            history: History::new(0),
        };
        // On failure the half-made swapchain is destroyed like a whole one.
        let filled = (|| -> Result<()> {
            // SAFETY: the swapchain was just made by this device.
            swapchain.images = unsafe { gpu.swapchain.get_swapchain_images(handle) }
                .context("the swapchain's images")?;
            swapchain.history = History::new(swapchain.images.len());
            if self.translucent {
                let (image, memory) = own_image(
                    &gpu.shared,
                    VIA_FORMAT,
                    swapchain.size,
                    vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                )?;
                let via = Sampled::new(&gpu.shared, image, memory, VIA_FORMAT, true)?;
                gpu.pipelines.write(d, via.slot, via.view);
                swapchain.via = Some(via);
            }
            for &image in &swapchain.images {
                swapchain.views.push(image::view(d, image, format, true)?);
                // SAFETY: plain creation; destroyed with the swapchain.
                swapchain.drawn.push(
                    unsafe { d.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }
                        .context("semaphore")?,
                );
            }
            Ok(())
        })();
        if let Err(e) = filled {
            destroy_swapchain(gpu, swapchain);
            return Err(e);
        }
        debug!(
            "swapchain {}x{} with {} images, {mode:?}",
            extent.width,
            extent.height,
            swapchain.images.len()
        );
        self.swapchain = Some(swapchain);
        self.stale = false;
        Ok(())
    }

    /// The window is opaque: the compositor need not draw what is under it.
    /// A translucent panel says nothing (all of it may show through). In
    /// points, as every region of the surface.
    fn set_opaque(&self, surface: &Surface, compositor: &WlCompositor, qh: &QueueHandle<State>) {
        if self.swapchain.is_none() || self.translucent {
            return;
        }
        let (w, h) = self.points;
        let region: WlRegion = compositor.create_region(qh, ());
        region.add(0, 0, w as i32, h as i32);
        surface.wl.set_opaque_region(Some(&region));
        region.destroy();
    }

    /// Its swapchain and Vulkan surface, once the GPU is idle (the app
    /// waits); the Wayland surface goes with the connection – or after
    /// this, closing the window (`App::close`), with its role (`unmap`).
    pub(crate) fn destroy(mut self, gpu: &Gpu) {
        if let Some(swapchain) = self.swapchain.take() {
            destroy_swapchain(gpu, swapchain);
        }
        // SAFETY: the GPU is idle; the Wayland surface outlives the Vulkan
        // one (the connection goes after the app's windows).
        unsafe { gpu.instance.surface.destroy_surface(self.vk_surface, None) };
    }

    /// Ends the window's role, as the protocols want before the surface
    /// goes: a popup before its xdg_surface.
    pub(crate) fn unmap(&self) {
        match &self.role {
            Role::Toplevel {
                _wm_base,
                _xdg_surface,
                toplevel,
                over,
            } => {
                if let Some(over) = over {
                    over.destroy();
                }
                toplevel.destroy();
                _xdg_surface.destroy();
                _wm_base.destroy();
            }
            Role::Panel {
                layer,
                _layer_shell,
                ..
            } => {
                layer.destroy();
                // A handle per panel; its request came with version 3.
                if _layer_shell.version() >= 3 {
                    _layer_shell.destroy();
                }
            }
            Role::Popup {
                _wm_base,
                xdg_surface,
                popup,
            } => {
                popup.destroy();
                xdg_surface.destroy();
                _wm_base.destroy();
            }
        }
    }
}

fn destroy_swapchain(gpu: &Gpu, swapchain: Swapchain) {
    let d = &gpu.shared.device;
    // SAFETY: the device is idle (callers wait); the images belong to the
    // swapchain and go with it.
    unsafe {
        for view in swapchain.views {
            d.destroy_image_view(view, None);
        }
        for semaphore in swapchain.drawn {
            d.destroy_semaphore(semaphore, None);
        }
        gpu.swapchain.destroy_swapchain(swapchain.handle, None);
    }
}

/// Maximizes the window, or back.
fn toggle_maximized(toplevel: &XdgToplevel, maximized: bool) {
    if maximized {
        toplevel.unset_maximized();
    } else {
        toplevel.set_maximized();
    }
}

/// With the commit that follows: the compositor's answer that it showed the
/// frame makes the window ready for the next (`App::ready`).
fn ask_for_next(surface: &Surface, qh: &QueueHandle<State>) {
    let frame = surface.frames.get();
    surface.frames.set(frame.wrapping_add(1));
    surface.wl.frame(qh, (surface.id, frame));
    surface.on_its_way.set(Some(frame));
}
/// As much of a window's `title` as is sent: a request longer than 4096 bytes
/// ends the connection, and with it the app. A program in the terminal sets
/// any title.
pub(crate) fn title_sent(title: &str) -> &str {
    &title[..title.floor_char_boundary(1024)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_is_told_apart_and_holds_all_that_is_seen() {
        let quad = |x: f32, y: f32, w: f32, h: f32, alpha: f32| Quad {
            pos: [x, y],
            size: [w, h],
            color: [alpha; 4],
            ..Quad::default()
        };
        // The ground, two letters of a clock, a field far below.
        let quads = [
            quad(0.0, 0.0, 2560.0, 1440.0, 0.0),
            quad(1000.5, 200.0, 90.0, 120.0, 1.0),
            quad(1100.0, 200.0, 90.0, 120.0, 1.0),
            quad(1130.0, 1100.0, 300.0, 35.0, 0.1),
        ];
        let blend = [false, true, true, true];
        assert_eq!(
            content_of(&quads, &blend),
            [[1000, 200, 190, 120], [1130, 1100, 300, 35]]
        );
        // A crowd becomes a few, none over another, all of it inside.
        let crowd: Vec<Quad> = (0..60)
            .map(|i| {
                quad(
                    (i * 397 % 2500) as f32,
                    (i * 811 % 1400) as f32,
                    9.0,
                    9.0,
                    1.0,
                )
            })
            .collect();
        let told = content_of(&crowd, &[true; 60]);
        assert!(!told.is_empty() && told.len() <= MOST);
        for q in &crowd {
            let (x, y) = (q.pos[0] as i32, q.pos[1] as i32);
            let holds = |r: &&[i32; 4]| {
                r[0] <= x && r[1] <= y && x + 9 <= r[0] + r[2] && y + 9 <= r[1] + r[3]
            };
            assert_eq!(told.iter().filter(holds).count(), 1);
        }
    }

    #[test]
    fn a_long_title_is_cut_between_characters() {
        assert_eq!(title_sent("Terminal"), "Terminal");
        // 1024 lies within a character of three bytes.
        assert_eq!(title_sent(&"…".repeat(2000)), "…".repeat(341));
    }
}

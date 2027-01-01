//! Round corners and shadows for windows (ADR 0028 §2), as macOS draws
//! every window: the compositor rounds each window's frame – its title bar
//! and content together – with a mask in the shader, and draws a soft
//! shadow below it, computed per pixel (`render`, `SHADOW`), so no window
//! size needs a texture of its own. The active window's shadow is larger
//! and darker, as on macOS.
//!
//! Windows that draw their own frame – GTK's, whose surface reaches past
//! its window geometry for its own shadow – keep theirs, as on GNOME; a
//! maximized window has neither, its edges are the screen's.

use crate::render::geometry::Mesh;
use crate::render::{Dim, Material, SmokeLook, VkFrame, VkRenderer, VkTexture};
use beize_draw::tokens::{self, Elevation};
use beize_vulkan::pipeline::CORNER_EXTENT;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::backend::renderer::{Renderer, RendererSuper};
use smithay::desktop::Window;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State as XdgState;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Transform};
use std::cell::RefCell;

/// The corners' radius: an element's (ADR 0033 §3), with the continuous
/// corner of `beize_vulkan`'s shader – macOS 27's windows, measured 15.7 pt
/// on a screenshot (2 px per pt).
pub const RADIUS: i32 = tokens::RADIUS_ELEMENT as i32;

/// The squares the corners' curves lie in, along each edge, in points.
pub fn corner() -> i32 {
    curve(RADIUS as f32)
}

/// The square the curve of a corner of `radius` lies in (either space).
pub fn curve(radius: f32) -> i32 {
    (radius * CORNER_EXTENT).ceil() as i32
}

/// A window's corners' radius in pixels at `scale`.
pub fn radius(scale: Scale<f64>) -> f32 {
    crate::scale::length(RADIUS as f32, scale)
}

/// The shadow of the active window and of the others, and of everything
/// floating (ADR 0033 §7): how far it falls down, its blur and darkness.
const ACTIVE: Elevation = tokens::WINDOW_ACTIVE;
const INACTIVE: Elevation = tokens::WINDOW_INACTIVE;
/// Below Beize glass, by its height: menus, dialogs and Alt+Tab float,
/// the dock and the control center's tiles rest.
const FLOATING: Elevation = tokens::FLOATING;
const RESTING: Elevation = tokens::RESTING;
/// The renderer's part: round corners, shadows and glass (`backdrop`) in
/// a frame. A trait, as the frame's elements are generic over the renderer
/// (`state::scene`).
pub trait Effects: Renderer<TextureId = VkTexture> {
    fn set_rounding(
        frame: &mut Self::Frame<'_, '_>,
        rounding: Option<(Rectangle<i32, Physical>, f32)>,
    );
    #[allow(clippy::too_many_arguments)]
    fn draw_shadow(
        frame: &mut Self::Frame<'_, '_>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        caster: Rectangle<i32, Physical>,
        cover: Rectangle<i32, Physical>,
        radius: i32,
        sigma: f32,
        color: [f32; 4],
    );
    #[allow(clippy::too_many_arguments)]
    fn draw_glass(
        frame: &mut Self::Frame<'_, '_>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        shape: Rectangle<i32, Physical>,
        radius: f32,
        glass: &VkTexture,
        covers: Rectangle<i32, Physical>,
        grain: f32,
        rim: [f32; 4],
        edge: f32,
        flat_rim: bool,
        opacity: f32,
    );
    /// Blurs what the frame drew so far in `region` (live glass,
    /// `VkFrame::blur_behind`); the glass, ready for what is drawn after.
    fn blur_behind(
        frame: &mut Self::Frame<'_, '_>,
        region: Rectangle<i32, Physical>,
        material: &Material,
        chain: &[VkTexture],
    ) -> Result<VkTexture, Self::Error>;
    /// What lies behind, blurred around a place (`VkFrame::draw_smoke`).
    fn draw_smoke(
        frame: &mut Self::Frame<'_, '_>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        halvings: &[VkTexture],
        look: &SmokeLook,
    );
    /// The background, darkened (`VkFrame::draw_background`).
    fn draw_background(
        frame: &mut Self::Frame<'_, '_>,
        texture: &VkTexture,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        dim: &Dim,
    );
    /// `texture` bent along `mesh` (the genie, `VkFrame::draw_mesh`).
    fn draw_mesh(frame: &mut Self::Frame<'_, '_>, texture: &VkTexture, mesh: &Mesh, alpha: f32);
}

impl Effects for VkRenderer {
    fn draw_smoke(
        frame: &mut VkFrame<'_, '_>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        halvings: &[VkTexture],
        look: &SmokeLook,
    ) {
        frame.draw_smoke(dst, damage, halvings, look);
    }

    fn draw_background(
        frame: &mut VkFrame<'_, '_>,
        texture: &VkTexture,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        dim: &Dim,
    ) {
        frame.draw_background(texture, src, dst, damage, dim);
    }

    fn draw_mesh(frame: &mut VkFrame<'_, '_>, texture: &VkTexture, mesh: &Mesh, alpha: f32) {
        frame.draw_mesh(texture, mesh, alpha);
    }

    fn blur_behind(
        frame: &mut VkFrame<'_, '_>,
        region: Rectangle<i32, Physical>,
        material: &Material,
        chain: &[VkTexture],
    ) -> Result<VkTexture, Self::Error> {
        frame.blur_behind(region, material, chain)
    }

    fn set_rounding(
        frame: &mut VkFrame<'_, '_>,
        rounding: Option<(Rectangle<i32, Physical>, f32)>,
    ) {
        frame.set_rounding(rounding);
    }

    fn draw_shadow(
        frame: &mut VkFrame<'_, '_>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        caster: Rectangle<i32, Physical>,
        cover: Rectangle<i32, Physical>,
        radius: i32,
        sigma: f32,
        color: [f32; 4],
    ) {
        frame.draw_shadow(dst, damage, caster, cover, radius, sigma, color);
    }

    fn draw_glass(
        frame: &mut VkFrame<'_, '_>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        shape: Rectangle<i32, Physical>,
        radius: f32,
        glass: &VkTexture,
        covers: Rectangle<i32, Physical>,
        grain: f32,
        rim: [f32; 4],
        edge: f32,
        flat_rim: bool,
        opacity: f32,
    ) {
        frame.draw_glass(
            dst, damage, shape, radius, glass, covers, grain, rim, edge, flat_rim, opacity,
        );
    }
}

/// Whether the compositor rounds `window` and gives it a shadow: not
/// maximized or fullscreen, nor on glass of its own, which has both. `frame` is its title bar and content, by the
/// geometry the app names: an app that draws its own frame gets Beize's
/// corners and shadow too, and what it draws around itself is cut off
/// (ADR 0039 §6).
pub fn rounded(window: &Window, frame: Rectangle<i32, Logical>) -> bool {
    let maximized = window.toplevel().is_some_and(|t| {
        let states = t.current_state().states;
        states.contains(XdgState::Maximized) || states.contains(XdgState::Fullscreen)
    });
    let glass = window
        .toplevel()
        .is_some_and(|t| crate::glass::window_has(t.wl_surface()));
    !maximized && !glass && frame.size.w > 2 * corner() && frame.size.h > 2 * corner()
}

/// An element of a window, drawn inside its rounded frame (`frame`,
/// physical) if it has one, for a screen of `scale`.
pub struct Rounded<E> {
    inner: E,
    frame: Option<Rectangle<i32, Physical>>,
    radius: f32,
    scale: Scale<f64>,
    /// Hides nothing behind it in this frame (`hides_nothing`).
    see_through: bool,
}

impl<E> Rounded<E> {
    /// `frame` in pixels (`decorations::frame_on`), on a screen of `scale`.
    pub fn new(inner: E, frame: Option<Rectangle<i32, Physical>>, scale: Scale<f64>) -> Rounded<E> {
        Rounded {
            inner,
            frame,
            radius: radius(scale),
            scale,
            see_through: false,
        }
    }

    /// Live glass behind it is blurred in this frame: what lies behind it must
    /// be drawn for that, or the blur reads last frame's pixels, this very
    /// window among them.
    pub fn hides_nothing(&mut self) {
        self.see_through = true;
    }

    /// With corners of `radius` points, not a window's (a window's
    /// picture).
    pub fn with_radius(mut self, radius: f32) -> Rounded<E> {
        self.radius = crate::scale::length(radius, self.scale);
        self
    }
}

impl<E: Element> Element for Rounded<E> {
    fn id(&self) -> &Id {
        self.inner.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }

    fn location(&self, scale: Scale<f64>) -> Point<i32, Physical> {
        self.inner.location(scale)
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }

    fn transform(&self) -> Transform {
        self.inner.transform()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.inner.damage_since(scale, commit)
    }

    /// The inner element's inside the frame, but its corners.
    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        if self.see_through {
            return OpaqueRegions::default();
        }
        let opaque = self.inner.opaque_regions(scale);
        let Some(f) = self.frame else {
            return opaque;
        };
        let origin = self.inner.geometry(scale).loc;
        let r = curve(self.radius);
        let corners = [
            (f.loc.x, f.loc.y),
            (f.loc.x + f.size.w - r, f.loc.y),
            (f.loc.x, f.loc.y + f.size.h - r),
            (f.loc.x + f.size.w - r, f.loc.y + f.size.h - r),
        ]
        .map(|(x, y)| Rectangle::new(Point::from((x, y)) - origin, (r, r).into()));
        // Outside it nothing is drawn: an app's own shadow, cut off.
        let inside = Rectangle::new(f.loc - origin, f.size);
        let shown = opaque.iter().filter_map(|o| o.intersection(inside));
        let regions = Rectangle::subtract_rects_many(shown, corners);
        OpaqueRegions::from_slice(&regions)
    }

    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }

    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl<R: Effects, E: RenderElement<R>> RenderElement<R> for Rounded<E> {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), <R as RendererSuper>::Error> {
        let Some(mut rect) = self.frame else {
            return self.inner.draw(frame, src, dst, damage, opaque_regions);
        };
        // Where it is drawn: elsewhere when relocated (behind live glass).
        rect.loc += dst.loc - self.inner.geometry(self.scale).loc;
        R::set_rounding(frame, Some((rect, self.radius)));
        let drawn = self.inner.draw(frame, src, dst, damage, opaque_regions);
        R::set_rounding(frame, None);
        drawn
    }

    /// Never on a plane of its own: the corners are drawn.
    fn underlying_storage(&self, _renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        None
    }
}

/// A window's shadow: below its frame, drawn again when it moves, changes
/// size or becomes active or not. Or the shadow of glass that asked for one
/// (`backdrop`): a menu's, a tile's of the control center.
#[derive(Clone)]
pub struct Shadow {
    id: Id,
    commit: CommitCounter,
    caster: Rectangle<i32, Physical>,
    radius: i32,
    look: Elevation,
    /// Fades with what casts it (a dialog coming and going).
    opacity: f32,
}

/// What a window's shadow was last drawn for, in its user data.
#[derive(Default)]
struct Drawn {
    id: Option<Id>,
    commit: CommitCounter,
    last: Option<(Rectangle<i32, Physical>, bool)>,
}

impl Shadow {
    /// The shadow of `window` with its frame `frame` (in pixels), on a
    /// screen of `scale`.
    pub fn new(window: &Window, frame: Rectangle<i32, Physical>, scale: Scale<f64>) -> Shadow {
        let active = window
            .toplevel()
            .is_some_and(|t| t.current_state().states.contains(XdgState::Activated));
        let data = window.user_data();
        data.insert_if_missing(|| RefCell::new(Drawn::default()));
        let (id, commit) = match data.get::<RefCell<Drawn>>() {
            Some(drawn) => {
                let mut drawn = drawn.borrow_mut();
                let id = drawn.id.get_or_insert_with(Id::new).clone();
                if drawn.last != Some((frame, active)) {
                    drawn.last = Some((frame, active));
                    drawn.commit.increment();
                }
                (id, drawn.commit)
            }
            None => (Id::new(), CommitCounter::default()),
        };
        Shadow {
            id,
            commit,
            caster: frame,
            radius: crate::scale::pixels(RADIUS, scale),
            look: crate::scale::elevation(if active { ACTIVE } else { INACTIVE }, scale),
            opacity: 1.0,
        }
    }

    /// The shadow below a glass's piece `rect` with corners of `radius`
    /// (both in pixels), by the glass's `height`, on a screen of `scale`.
    /// The glass's `id` and `commit` tell when it changes.
    pub fn below_glass(
        id: Id,
        commit: CommitCounter,
        rect: Rectangle<i32, Physical>,
        radius: f32,
        height: crate::glass::Height,
        scale: Scale<f64>,
    ) -> Shadow {
        let look = match height {
            crate::glass::Height::Resting => RESTING,
            _ => FLOATING,
        };
        Shadow {
            id,
            commit,
            caster: rect,
            radius: radius.round() as i32,
            look: crate::scale::elevation(look, scale),
            opacity: 1.0,
        }
    }

    /// Cast by `caster`, the frame as an animation shows it (a reshape):
    /// drawn for that rectangle, never stretched.
    pub fn cast_by(mut self, caster: Rectangle<i32, Physical>) -> Shadow {
        if caster != self.caster {
            self.caster = caster;
            self.commit.increment();
        }
        self
    }

    /// As faded as what casts it.
    pub fn faded(mut self, opacity: f32) -> Shadow {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Where the shadow falls: the frame, moved down, three sigmas around.
    fn area(&self) -> Rectangle<i32, Physical> {
        let reach = (3.0 * self.look.sigma).ceil() as i32;
        let caster = self.cast();
        Rectangle::new(
            (caster.loc.x - reach, caster.loc.y - reach).into(),
            (caster.size.w + 2 * reach, caster.size.h + 2 * reach).into(),
        )
    }

    /// The rectangle that casts it: the frame, moved down by the offset
    /// and narrowed by the inset.
    fn cast(&self) -> Rectangle<i32, Physical> {
        let inset = self.look.inset;
        Rectangle::new(
            (
                self.caster.loc.x + inset,
                self.caster.loc.y + self.look.offset,
            )
                .into(),
            (self.caster.size.w - 2 * inset, self.caster.size.h).into(),
        )
    }
}

impl Element for Shadow {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        let size = self.area().size;
        Rectangle::from_size((f64::from(size.w), f64::from(size.h)).into())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.area()
    }

    /// As faded: a shadow fading is damaged each frame it changes, though
    /// its caster stays (the genie's, ADR 0032).
    fn alpha(&self) -> f32 {
        self.opacity
    }
}

impl<R: Effects> RenderElement<R> for Shadow {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), <R as RendererSuper>::Error> {
        // The caster where `dst` puts the area (they are the same, but for
        // a move between geometry and drawing).
        let offset = dst.loc - self.area().loc;
        let mut caster = self.cast();
        caster.loc += offset;
        // The window itself hides the shadow below it, not the caster,
        // which lies lower by the offset.
        let mut cover = self.caster;
        cover.loc += offset;
        let a = self.look.alpha * self.opacity;
        R::draw_shadow(
            frame,
            dst,
            damage,
            caster,
            cover,
            self.radius,
            self.look.sigma,
            [0.0, 0.0, 0.0, a],
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_as_round_at_every_scale() {
        for (scale, pixels) in [(1.0, 16.0), (1.5, 24.0), (2.0, 32.0)] {
            assert_eq!(radius(Scale::from(scale)), pixels, "at {scale}");
        }
    }
}

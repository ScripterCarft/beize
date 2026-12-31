//! The windows' live pictures in Alt+Tab (ADR 0028 §7): each drawn small
//! into a picture of its own, kept, and drawn again only where its window
//! changed. Drawn into every frame instead (until 0.5.169), all of them came
//! anew with whatever moved behind them, up to 36 texels read for each pixel:
//! with 20 windows and a video a frame took 4.1 to 4.6 ms of the GPU, at 4.2 ms
//! a refresh, and the damage tracker 1.3 ms for their hundreds of parts.

use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::utils::RescaleRenderElement;
use smithay::backend::renderer::element::{Kind, RenderElementStates};
use smithay::desktop::Window;
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale, Size};
use tracing::{info, warn};

use crate::animation::{Picture, PictureElement};
use crate::corners::Rounded;
use crate::decorations::Decorations;
use crate::render::VkRenderer;
use crate::scene::Element;

struct Miniature {
    window: Window,
    picture: Picture,
    /// The frame at hand shows it.
    shows: bool,
}

/// Those a frame shows; one it does not is let go of (`begin`, `end`).
#[derive(Default)]
pub struct Miniatures {
    list: Vec<Miniature>,
    /// The states of the surfaces drawn into them: they count as shown, which
    /// keeps a buffer read here held (`hold_read`) and its app's frames going.
    states: RenderElementStates,
    /// How many there were, and how often one was drawn: said once they go.
    count: usize,
    drawn: usize,
}

impl Miniatures {
    pub fn begin(&mut self) {
        for miniature in &mut self.list {
            miniature.shows = false;
        }
    }

    /// The states of what they show.
    pub fn end(&mut self) -> RenderElementStates {
        self.list.retain(|m| m.shows);
        if self.list.is_empty() && self.count > 0 {
            info!("miniatures: {} drawn {} times", self.count, self.drawn);
            (self.count, self.drawn) = (0, 0);
        }
        std::mem::take(&mut self.states)
    }

    /// `window`, its title bar with it, scaled down to fit `place` and
    /// centred. Its corners shrink with it: rounder ones would cut off more than
    /// the window's own do. By its geometry, so the shadow a GTK surface
    /// reaches past it for stays out.
    pub fn show(
        &mut self,
        renderer: &mut VkRenderer,
        decorations: &mut Decorations,
        window: &Window,
        place: Rectangle<i32, Logical>,
        scale: Scale<f64>,
        opacity: f32,
    ) -> Option<PictureElement> {
        let (frame, elements) = drawn(renderer, decorations, window, place, scale)?;
        let i = match self.list.iter().position(|m| m.window == *window) {
            Some(i) => i,
            None => {
                self.list.push(Miniature {
                    window: window.clone(),
                    picture: Picture::new(),
                    shows: false,
                });
                self.count += 1;
                self.list.len() - 1
            }
        };
        let miniature = &mut self.list[i];
        let origin = Point::from((0.0, 0.0));
        let before = miniature.picture.commit();
        match miniature.picture.draw(renderer, elements, origin, scale) {
            Ok(drawn) => {
                for (id, state) in drawn.states {
                    self.states.states.entry(id).or_insert(state);
                }
            }
            Err(e) => {
                warn!("a window's small picture: {e}");
                return None;
            }
        }
        miniature.shows = true;
        self.drawn += usize::from(miniature.picture.commit() != before);
        let mut at = miniature.picture.place();
        at.loc += frame;
        miniature.picture.element_at(at, opacity)
    }
}

/// `window`'s elements small, its frame's corner at 0, and where that goes on
/// the screen.
fn drawn(
    renderer: &mut VkRenderer,
    decorations: &mut Decorations,
    window: &Window,
    place: Rectangle<i32, Logical>,
    scale: Scale<f64>,
) -> Option<(Point<i32, Physical>, Vec<Element>)> {
    let toplevel = window.toplevel()?;
    let geometry = window.geometry();
    let bar = crate::decorations::bar_height(window);
    let (w, h) = (geometry.size.w, geometry.size.h + bar);
    if w <= 0 || h <= 0 {
        return None;
    }
    let shrink = (f64::from(place.size.w) / f64::from(w))
        .min(f64::from(place.size.h) / f64::from(h))
        .min(1.0);
    let shown = Size::<i32, Logical>::from((
        (f64::from(w) * shrink).round() as i32,
        (f64::from(h) * shrink).round() as i32,
    ));
    let frame = Rectangle::new(
        Point::from((
            place.loc.x + (place.size.w - shown.w) / 2,
            place.loc.y + (place.size.h - shown.h) / 2,
        )),
        shown,
    );
    let on_screen = crate::scale::rect(frame, scale);
    // Where its content's corner goes: everything scales about it.
    let content = Point::<i32, Logical>::from((0, (f64::from(bar) * shrink).round() as i32));
    let origin = crate::scale::point(content, scale);
    let rounded = Some(Rectangle::from_size(on_screen.size));
    let radius = crate::corners::RADIUS as f32 * shrink as f32;
    let surfaces: Vec<WaylandSurfaceRenderElement<VkRenderer>> = render_elements_from_surface_tree(
        renderer,
        toplevel.wl_surface(),
        origin - crate::scale::point(geometry.loc, scale),
        scale,
        1.0,
        Kind::Unspecified,
    );
    let mut elements: Vec<Element> = surfaces
        .into_iter()
        .map(|surface| {
            Element::Thumbnail(
                Rounded::new(
                    RescaleRenderElement::from_element(surface, origin, shrink),
                    rounded,
                    scale,
                )
                .with_radius(radius),
            )
        })
        .collect();
    let at = Rectangle::new(content, geometry.size);
    for (_, title) in decorations.elements(renderer, &[(window.clone(), at)], scale, 1.0) {
        elements.push(Element::ThumbnailBar(
            Rounded::new(
                RescaleRenderElement::from_element(title, origin, shrink),
                rounded,
                scale,
            )
            .with_radius(radius),
        ));
    }
    // One without content yet has no picture.
    (!elements.is_empty()).then_some((on_screen.loc, elements))
}

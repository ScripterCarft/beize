//! What a frame shows, front to back (`State::render`): the black the
//! desktop fades in from, the pointer where no cursor plane shows it, the
//! shell's panels – above the windows and below them, each with its glass –,
//! the windows with their popups, title bars, round corners and shadows,
//! and the background behind all; and the live glass drawn of what lies
//! behind it.

use std::ops::Range;
use std::time::Duration;

use smithay::backend::renderer::RendererSuper;
use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::texture::{TextureBuffer, TextureRenderElement};
use smithay::backend::renderer::element::utils::RescaleRenderElement;
use smithay::backend::renderer::element::{Element as _, Id, Kind, RenderElementStates};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::desktop::{PopupManager, Space, Window, layer_map_for_output};
use smithay::output::Output as WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale, Size};
use smithay::wayland::shell::wlr_layer::Layer;
use tracing::warn;

use crate::animation::{Animations, Pose};
use crate::backdrop::{Appearance, Backdrop, LiveGlass, Pace};
use crate::corners::{Rounded, Shadow};
use crate::decorations::Decorations;
use crate::render::{VkRenderer, VkTexture};

/// In a module of its own: the macro's code names `Result`, which here is
/// the compositor's. Generic over the renderer, as Smithay's concrete form
/// cannot express a frame with two lifetimes (`VkFrame`).
mod element {
    use smithay::backend::renderer::ImportAll;
    use smithay::backend::renderer::ImportMem;
    use smithay::backend::renderer::RendererSuper;
    use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
    use smithay::backend::renderer::element::solid::SolidColorRenderElement;
    use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
    use smithay::backend::renderer::element::texture::TextureRenderElement;
    use smithay::backend::renderer::element::utils::RescaleRenderElement;
    use smithay::render_elements;

    use crate::animation::{MeshElement, PictureElement};
    use crate::backdrop::{Background, Glass};
    use crate::corners::{Effects, Rounded, Shadow};

    render_elements! {
        /// What a frame draws, front to back: the black the desktop fades
        /// in from (`opening`), the pointer where no cursor plane shows
        /// it, then the surfaces – panels above the windows,
        /// each with its glass, windows each with its popups, title bar,
        /// round corners and shadow, panels below them – and the background
        /// behind all.
        pub Element<R> where R: ImportAll + ImportMem + Effects;
        Veil=SolidColorRenderElement,
        Cursor=MemoryRenderBufferRenderElement<R>,
        Surface=WaylandSurfaceRenderElement<R>,
        Moved=crate::animation::Posed<WaylandSurfaceRenderElement<R>>,
        Window=Rounded<WaylandSurfaceRenderElement<R>>,
        Bar=Rounded<TextureRenderElement<<R as RendererSuper>::TextureId>>,
        Picture=PictureElement,
        Mesh=MeshElement,
        Thumbnail=Rounded<RescaleRenderElement<WaylandSurfaceRenderElement<R>>>,
        ThumbnailBar=Rounded<RescaleRenderElement<TextureRenderElement<<R as RendererSuper>::TextureId>>>,
        Shadow=Shadow,
        Glass=Glass,
        Background=Background,
        Standing=TextureRenderElement<<R as RendererSuper>::TextureId>,
    }
}
pub type Element = element::Element<VkRenderer>;

/// The most popups of windows with glass in a frame: more than menus open at
/// once, so a client's popups cannot make a frame's blur as long as it likes.
const MAX_POPUP_GLASS: usize = 8;

/// The windows on `area`, front to back, each with its popups in front, its
/// content, its title bar, and its shadow, added to `elements`. `preview`
/// lies behind the first of them, the one being dragged. A window opening
/// shows as its picture, one coming out of its symbol as its picture bent,
/// and the pictures of those closed or going into their symbols lie where
/// they were (`animations`), as at `at`; the states of what pictures drew
/// join `offscreen`. In pixels of a screen of `scale`.
#[allow(clippy::too_many_arguments)]
pub fn windows(
    renderer: &mut VkRenderer,
    space: &Space<Window>,
    decorations: &mut Decorations,
    area: Rectangle<i32, Logical>,
    scale: Scale<f64>,
    mut preview: Option<Element>,
    mut backdrop: Option<&mut Backdrop>,
    animations: &mut Animations,
    at: Duration,
    offscreen: &mut RenderElementStates,
    elements: &mut Vec<Element>,
) {
    let windows: Vec<_> = space
        .elements()
        .rev()
        .filter_map(|w| Some((w.clone(), space.element_geometry(w)?)))
        .filter(|(_, geometry)| geometry.overlaps(area))
        .collect();
    let mut bars = decorations.elements(renderer, &windows, scale, 1.0);
    let mut popup_glass = 0;
    for (window, geometry) in &windows {
        let Some(toplevel) = window.toplevel() else {
            continue;
        };
        elements.extend(animations.closing_before(Some(window), at));
        let origin = geometry.loc - window.geometry().loc;
        // Popups in front, never cut by the corners (as Smithay's
        // `Window` places them).
        // One that comes out of its symbol has them once it is there: they
        // would stand alone where it is not yet.
        let popups = (!animations.comes_back(window))
            .then(|| PopupManager::popups_for_surface(toplevel.wl_surface()));
        for (popup, offset) in popups.into_iter().flatten() {
            let at = origin + window.geometry().loc + offset - popup.geometry().loc;
            popup_glass += 1;
            surface_with_glass(
                renderer,
                popup.wl_surface(),
                at,
                backdrop
                    .as_deref_mut()
                    .filter(|_| popup_glass <= MAX_POPUP_GLASS),
                Pose::still(),
                scale,
                elements,
            );
        }
        if crate::glass::window_has(toplevel.wl_surface()) {
            // A dialog on glass: drawn as the shell's, live, moving with it.
            let pose = animations.pose(toplevel.wl_surface(), *geometry, at);
            surface_with_glass(
                renderer,
                toplevel.wl_surface(),
                origin,
                backdrop.as_deref_mut(),
                pose,
                scale,
                elements,
            );
            elements.extend(preview.take());
            continue;
        }
        let bar = bars
            .iter()
            .position(|(w, _)| w == window)
            .map(|i| bars.swap_remove(i).1);
        let (own, shadow) = own(renderer, window, *geometry, bar, scale);
        let frame = crate::decorations::frame_on(window, *geometry, scale);
        elements.extend(animations.shown(renderer, window, own, shadow, frame, at, offscreen));
        elements.extend(preview.take());
    }
    // Behind all windows left.
    elements.extend(animations.closing_before(None, at));
}

/// A window's own elements at `geometry`, front to back – its content and
/// its title bar (`bar`), not its popups –, and its shadow: what its
/// picture holds while it opens or closes, the genie's without the shadow
/// (`animation`). In pixels of a screen of `scale`.
pub fn own(
    renderer: &mut VkRenderer,
    window: &Window,
    geometry: Rectangle<i32, Logical>,
    bar: Option<TextureRenderElement<VkTexture>>,
    scale: Scale<f64>,
) -> (Vec<Element>, Option<Shadow>) {
    let Some(toplevel) = window.toplevel() else {
        return (Vec::new(), None);
    };
    let frame = crate::decorations::frame(window, geometry);
    let rounded = crate::corners::rounded(window, frame)
        .then(|| crate::decorations::frame_on(window, geometry, scale));
    // The content's corner on a whole pixel, as `frame_on` has it.
    let origin = crate::scale::point(geometry.loc, scale)
        - crate::scale::point(window.geometry().loc, scale);
    let surfaces: Vec<WaylandSurfaceRenderElement<_>> = render_elements_from_surface_tree(
        renderer,
        toplevel.wl_surface(),
        origin,
        scale,
        1.0,
        Kind::Unspecified,
    );
    let mut own: Vec<Element> = surfaces
        .into_iter()
        .map(|s| Element::Window(Rounded::new(s, rounded, scale)))
        .collect();
    own.extend(bar.map(|bar| Element::Bar(Rounded::new(bar, rounded, scale))));
    let shadow = rounded.map(|frame| Shadow::new(window, frame, scale));
    (own, shadow)
}

/// The centre of a window's frame at `geometry`, in pixels of a screen of
/// `scale`: it grows from it and shrinks to it.
pub fn anchor(
    window: &Window,
    geometry: Rectangle<i32, Logical>,
    scale: Scale<f64>,
) -> Point<f64, Physical> {
    let frame = crate::decorations::frame_on(window, geometry, scale);
    Point::from((
        f64::from(frame.loc.x) + f64::from(frame.size.w) / 2.0,
        f64::from(frame.loc.y) + f64::from(frame.size.h) / 2.0,
    ))
}

/// Live glass shows what lies behind it, blurred by the frame where it
/// lies; readied back to front, so glass in front sees that the glass
/// behind it is blurred again. Each panel's keeps its blur (`live`), for a
/// screen of `screen_size` pixels at `scale`, whose background `settles`
/// (`Backdrop::settles`). In a frame of `pace`: glass takes turns.
/// Whether some waits for another frame: only what this one shows, for a panel
/// hidden meanwhile would ask for frames without end.
#[allow(clippy::too_many_arguments)]
pub fn live_glass(
    renderer: &mut VkRenderer,
    live: &mut Vec<LiveGlass>,
    elements: &mut [Element],
    screen: (Size<i32, Physical>, Scale<f64>),
    appearance: Appearance,
    settles: Option<&Id>,
    mut pace: Pace,
) -> bool {
    let shown: Vec<_> = elements
        .iter()
        .filter_map(|e| match e {
            Element::Glass(glass) => glass.live(),
            _ => None,
        })
        .collect();
    pace.first = live
        .iter()
        .filter(|l| shown.iter().any(|behind| l.is_for(behind)))
        .filter_map(LiveGlass::waits)
        .min();
    let mut waits = false;
    let mut smokes = Vec::new();
    for i in (0..elements.len()).rev() {
        let (front, behind) = elements.split_at_mut(i + 1);
        let (in_front, glass) = front.split_at_mut(i);
        let Element::Glass(glass) = &mut glass[0] else {
            continue;
        };
        let Some(below) = glass.live().cloned() else {
            continue;
        };
        let glass_of = match live.iter().position(|l| l.is_for(&below)) {
            Some(j) => &mut live[j],
            None => {
                live.push(LiveGlass::new(below));
                let last = live.len() - 1;
                &mut live[last]
            }
        };
        if let Err(e) = glass_of.update(
            renderer, behind, glass, screen, appearance, &smokes, settles, &pace,
        ) {
            warn!("live glass: {e}");
        }
        waits |= glass_of.waits().is_some();
        if glass.is_smoke() {
            smokes.push(glass.id().clone());
        }
        if glass.blurring() {
            pace.taken = true;
            for element in in_front {
                match element {
                    Element::Window(window) => window.hides_nothing(),
                    Element::Bar(bar) => bar.hides_nothing(),
                    // Of a smoke it takes no notice (`LiveGlass::update`).
                    Element::Glass(glass) => glass.hides_nothing(),
                    _ => {}
                }
            }
        }
    }
    waits
}

/// The black over all of a screen of `size` pixels the desktop fades in
/// from (`opening`), of opacity `alpha`.
pub fn veil_over(id: &Id, commit: CommitCounter, size: Size<i32, Physical>, alpha: f32) -> Element {
    Element::Veil(SolidColorRenderElement::new(
        id.clone(),
        Rectangle::from_size(size),
        commit,
        [0.0, 0.0, 0.0, alpha],
        Kind::Unspecified,
    ))
}

/// The light of the start (`light`) in the middle of a screen of `size`
/// pixels.
pub fn light(
    renderer: &mut VkRenderer,
    light: &crate::light::Shown,
    size: Size<i32, Physical>,
    scale: Scale<f64>,
) -> Result<Element, <VkRenderer as RendererSuper>::Error> {
    let at = |whole: i32| (f64::from(whole) - light.size) / 2.0;
    MemoryRenderBufferRenderElement::from_buffer(
        renderer,
        Point::from((at(size.w), at(size.h))),
        &light.buffer,
        Some(light.alpha),
        None,
        Some(
            Size::<f64, Physical>::from((light.size, light.size))
                .to_logical(scale)
                .to_i32_round(),
        ),
        Kind::Unspecified,
    )
    .map(Element::Cursor)
}

/// The `picture` another session left on a screen of `size` pixels, over
/// all of it at `alpha`: what the desktop fades in from once there is one
/// (`Gpu::standing`); `near` of its size, about the centre.
pub fn standing(
    picture: &TextureBuffer<VkTexture>,
    alpha: f32,
    near: f64,
    size: Size<i32, Physical>,
    scale: Scale<f64>,
) -> TextureRenderElement<VkTexture> {
    let whole = (f64::from(size.w), f64::from(size.h));
    let cut = (1.0 - near) / 2.0;
    TextureRenderElement::from_texture_buffer(
        Point::from((whole.0 * cut, whole.1 * cut)),
        picture,
        Some(alpha),
        Some(Rectangle::from_size(whole.into())),
        Some(size.to_f64().upscale(near).to_logical(scale).to_i32_round()),
        Kind::Unspecified,
    )
}

/// A panel as a frame draws it: its place, whether it lies above the
/// windows, its surfaces front to back and the glass below them.
pub struct PanelFrame {
    pub place: Rectangle<i32, Logical>,
    pub upper: bool,
    /// An overlay: shows over a fullscreen window too, and is not kept when
    /// the shell fails.
    pub overlay: bool,
    pub elements: Vec<Element>,
}

/// The corners of a window's picture (`thumbnail`): a detail's, in Alt+Tab
/// concentric in its tile (ADR 0033 §3).
const THUMBNAIL_RADIUS: f32 = beize_draw::tokens::RADIUS_DETAIL;

/// `window`'s live picture, its title bar with it, scaled down to fit `place`
/// and centred, added to `elements`. By its geometry, so the shadow a GTK
/// surface reaches past it for stays out. Its surfaces keep their ids: the
/// damage tracker takes several instances of one, and they count as shown,
/// which keeps a buffer read here held (`hold_read`) and its app's frames
/// going while it shows.
#[allow(clippy::too_many_arguments)]
fn thumbnail(
    renderer: &mut VkRenderer,
    decorations: &mut Decorations,
    window: &Window,
    place: Rectangle<i32, Logical>,
    scale: Scale<f64>,
    opacity: f32,
    elements: &mut Vec<Element>,
) {
    let Some(toplevel) = window.toplevel() else {
        return;
    };
    let geometry = window.geometry();
    let bar = crate::decorations::bar_height(window);
    let (w, h) = (geometry.size.w, geometry.size.h + bar);
    if w <= 0 || h <= 0 {
        return;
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
    // Where its content's corner goes: everything scales about it.
    let content_at = frame.loc + Point::from((0, (f64::from(bar) * shrink).round() as i32));
    let origin = crate::scale::point(content_at, scale);
    let rounded = Some(crate::scale::rect(frame, scale));
    let surfaces: Vec<WaylandSurfaceRenderElement<VkRenderer>> = render_elements_from_surface_tree(
        renderer,
        toplevel.wl_surface(),
        origin - crate::scale::point(geometry.loc, scale),
        scale,
        opacity,
        Kind::Unspecified,
    );
    elements.extend(surfaces.into_iter().map(|surface| {
        Element::Thumbnail(
            Rounded::new(
                RescaleRenderElement::from_element(surface, origin, shrink),
                rounded,
                scale,
            )
            .with_radius(THUMBNAIL_RADIUS),
        )
    }));
    let at = Rectangle::new(content_at, geometry.size);
    for (_, title) in decorations.elements(renderer, &[(window.clone(), at)], scale, opacity) {
        elements.push(Element::ThumbnailBar(
            Rounded::new(
                RescaleRenderElement::from_element(title, origin, shrink),
                rounded,
                scale,
            )
            .with_radius(THUMBNAIL_RADIUS),
        ));
    }
}

/// Whose panels a frame shows.
#[derive(Clone, Copy, PartialEq)]
pub enum Whose {
    /// Also those of a lock screen that leaves.
    All,
    LockScreen,
    /// Those there before the lock screen, which comes unseen (`Rest`).
    Desktop,
}

/// The panels, front to back, each with the glass it asked for below it
/// (with a `backdrop`; the menu bar's gives way to the `plate`), and on an
/// overlay the windows' pictures it asked for (of `numbered`). Dialogs as
/// they move at `at`, and in front of all those closed (`animations`). In
/// pixels of a screen of `scale`.
#[allow(clippy::too_many_arguments)]
pub fn panels(
    renderer: &mut VkRenderer,
    output: &WlOutput,
    scale: Scale<f64>,
    mut backdrop: Option<&mut Backdrop>,
    plate: Option<Rectangle<i32, Logical>>,
    numbered: &[(u64, Window)],
    decorations: &mut Decorations,
    animations: &mut Animations,
    at: Duration,
    whose: Whose,
) -> Vec<PanelFrame> {
    // Behind every panel above the windows: the bar's text stays sharp, and
    // stays so while the control center closes.
    let mut smokes = Vec::new();
    let mut drawn: Vec<PanelFrame> = animations
        .dialogs_closing(backdrop.as_deref_mut(), at)
        .into_iter()
        .filter(|_| whose != Whose::LockScreen)
        .map(|going| {
            smokes.extend(going.smoke.map(|smoke| (going.place, smoke)));
            PanelFrame {
                place: going.place,
                upper: true,
                overlay: true,
                elements: going.elements,
            }
        })
        .collect();
    let map = layer_map_for_output(output);
    // The map lists them back to front.
    for panel in map.layers().rev() {
        let locks = crate::lock::is_locks(panel.wl_surface());
        if locks && whose == Whose::Desktop || !locks && whose == Whose::LockScreen {
            continue;
        }
        if locks && animations.cover_gone(panel.wl_surface(), at) {
            continue;
        }
        let Some(place) = map.layer_geometry(panel) else {
            continue;
        };
        let mut elements = Vec::new();
        // Its popups in front – the shell's menus, the control center –,
        // each with its glass and shadows, placed as Smithay's
        // `LayerSurface` places them.
        // The control center grows out of its button (`animations`).
        for (popup, offset) in PopupManager::popups_for_surface(panel.wl_surface()) {
            let popup_at = place.loc + offset - popup.geometry().loc;
            let popup_place = Rectangle::new(popup_at, popup.geometry().size);
            let pose = animations.pose(popup.wl_surface(), popup_place, at);
            smokes.extend(
                backdrop
                    .as_deref()
                    .and_then(|b| b.smoke(popup.wl_surface(), popup_place, pose))
                    .map(|smoke| (popup_place, smoke)),
            );
            surface_with_glass(
                renderer,
                popup.wl_surface(),
                popup_at,
                backdrop.as_deref_mut(),
                pose,
                scale,
                &mut elements,
            );
        }
        let pose = animations.pose(panel.wl_surface(), place, at);
        // As far there as what they lie on: whole from the first frame on,
        // they stood alone while Alt+Tab faded in around them (0.5.168).
        if panel.layer() == Layer::Overlay && !numbered.is_empty() {
            for (number, at) in crate::switcher::current(panel.wl_surface()) {
                if let Some((_, window)) = numbered.iter().find(|(n, _)| *n == number) {
                    let place = Rectangle::new(place.loc + at.loc, at.size);
                    let opacity = pose.opacity;
                    thumbnail(
                        renderer,
                        decorations,
                        window,
                        place,
                        scale,
                        opacity,
                        &mut elements,
                    );
                }
            }
        }
        // The menu bar's own glass gives way to the plate over a fullscreen
        // window.
        let own = backdrop
            .as_deref_mut()
            .filter(|_| !plate.is_some_and(|band| band.contains_rect(place)));
        surface_with_glass(
            renderer,
            panel.wl_surface(),
            place.loc,
            own,
            pose,
            scale,
            &mut elements,
        );
        drawn.push(PanelFrame {
            place,
            upper: matches!(panel.layer(), Layer::Overlay | Layer::Top),
            overlay: panel.layer() == Layer::Overlay,
            elements,
        });
    }
    let last = drawn.iter().rposition(|panel| panel.upper);
    let after = last.map_or(0, |i| i + 1);
    drawn.splice(
        after..after,
        smokes.into_iter().map(|(place, smoke)| PanelFrame {
            place,
            upper: true,
            overlay: true,
            elements: vec![Element::Glass(smoke)],
        }),
    );
    drawn
}

/// The surface tree of `surface` at `at`, in pixels of a screen of
/// `scale`: a dialog's content for its picture as it closes (`animation`).
pub fn surface(
    renderer: &mut VkRenderer,
    surface: &WlSurface,
    at: Point<i32, Logical>,
    scale: Scale<f64>,
) -> Vec<Element> {
    let surfaces: Vec<WaylandSurfaceRenderElement<VkRenderer>> = render_elements_from_surface_tree(
        renderer,
        surface,
        crate::scale::point(at, scale),
        scale,
        1.0,
        Kind::Unspecified,
    );
    surfaces.into_iter().map(Element::Surface).collect()
}

/// The surface tree of `surface` at `at`, then the glass's shadows and the
/// glass it asked for below it (with a `backdrop`), added to `elements`; all
/// as `pose` shows them (a dialog moving), in pixels of a screen of `scale`.
#[allow(clippy::too_many_arguments)]
fn surface_with_glass(
    renderer: &mut VkRenderer,
    surface: &WlSurface,
    at: Point<i32, Logical>,
    backdrop: Option<&mut Backdrop>,
    pose: Pose,
    scale: Scale<f64>,
    elements: &mut Vec<Element>,
) {
    let mut place = crate::scale::point(at, scale);
    place.x += pose.shift;
    let surfaces: Vec<WaylandSurfaceRenderElement<VkRenderer>> = render_elements_from_surface_tree(
        renderer,
        surface,
        place,
        scale,
        pose.opacity,
        Kind::Unspecified,
    );
    // Of the surface itself: what tells of its content has no subsurfaces.
    let content = if surfaces.len() == 1 {
        crate::content::of(surface)
    } else {
        crate::content::Content::default()
    };
    if pose.is_still() && content.0.is_empty() {
        elements.extend(surfaces.into_iter().map(Element::Surface));
    } else {
        elements.extend(
            surfaces
                .into_iter()
                .map(|s| Element::Moved(crate::animation::Posed::new(s, &pose, content.clone()))),
        );
    }
    if let Some((parts, shadows)) = backdrop.and_then(|b| b.glass(surface, at, pose)) {
        // Its shadows in front of it, so they are not part of what it shows
        // (live glass blurs what was drawn behind it): they fall only outside
        // it (`draw_shadow`).
        elements.extend(shadows.into_iter().map(Element::Shadow));
        elements.extend(parts.into_iter().map(Element::Glass));
    }
}

/// Moves the elements of the panels above the windows (`upper`) or below
/// them that are `shown` to the end of `list`; where each went, for
/// `take_back`.
pub fn lend(
    panels: &mut [PanelFrame],
    upper: bool,
    shown: impl Fn(&PanelFrame) -> bool,
    list: &mut Vec<Element>,
) -> Vec<(usize, Range<usize>)> {
    let mut lent = Vec::new();
    for (i, panel) in panels.iter_mut().enumerate() {
        if panel.upper != upper || !shown(panel) {
            continue;
        }
        let start = list.len();
        list.append(&mut panel.elements);
        lent.push((i, start..list.len()));
    }
    lent
}

/// Gives the panels back what `lend` moved to `list`, the last lent first
/// (so the places of the others stay); what lies after is left.
pub fn take_back(
    panels: &mut [PanelFrame],
    list: &mut Vec<Element>,
    lent: Vec<(usize, Range<usize>)>,
) {
    for (i, range) in lent.into_iter().rev() {
        panels[i].elements = list.drain(range).collect();
    }
}

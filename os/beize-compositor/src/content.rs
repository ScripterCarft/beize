//! Where a mostly transparent surface has content (`beize_shell_v1.content`):
//! the covers of the greeter and the lock screen lie over the whole screen and
//! show a clock, a name and a field. Only there they are blended.

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use smithay::utils::{Buffer, Physical, Rectangle, Size};
use smithay::wayland::compositor::{Cacheable, with_states};

/// The most rectangles taken; a surface that tells more is blended whole.
const MOST: usize = 16;

/// The rectangles with content, in the buffer's pixels; none: anywhere.
/// Double-buffered, applied with the buffer they are of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content(pub Vec<Rectangle<i32, Buffer>>);

impl Cacheable for Content {
    fn commit(&mut self, _dh: &DisplayHandle) -> Content {
        self.clone()
    }

    fn merge_into(self, into: &mut Content, _dh: &DisplayHandle) {
        *into = self;
    }
}

/// Changes what `surface` tells of with its next commit.
pub fn set_pending(surface: &WlSurface, change: impl FnOnce(&mut Content)) {
    if surface.is_alive() {
        with_states(surface, |states| {
            change(states.cached_state.get::<Content>().pending());
        });
    }
}

/// Another one, told by a client: one too many ends the list for good.
pub fn add(content: &mut Content, rect: Rectangle<i32, Buffer>) {
    if content.0.len() <= MOST {
        content.0.push(rect);
    }
}

/// Where `surface` has content now.
pub fn of(surface: &WlSurface) -> Content {
    with_states(surface, |states| {
        states.cached_state.get::<Content>().current().clone()
    })
}

/// The parts of `damage` with content, of a buffer of size `from` shown in
/// `to` pixels; both in the surface's own coordinates. Everything if the
/// rectangles are not apart: what lies in two would be blended twice.
pub fn within(
    content: &Content,
    from: Size<f64, Buffer>,
    to: Size<i32, Physical>,
    damage: &[Rectangle<i32, Physical>],
) -> Vec<Rectangle<i32, Physical>> {
    let whole = || damage.to_vec();
    if content.0.is_empty() || content.0.len() > MOST || from.w < 1.0 || from.h < 1.0 {
        return whole();
    }
    let (x, y) = (f64::from(to.w) / from.w, f64::from(to.h) / from.h);
    // Scaled, a pixel spreads into its neighbours.
    let spread = if x == 1.0 && y == 1.0 { 0.0 } else { 1.0 };
    let shown: Vec<Rectangle<i32, Physical>> = content
        .0
        .iter()
        .map(|r| {
            let r = r.to_f64();
            let low = (
                (r.loc.x * x - spread).floor() as i32,
                (r.loc.y * y - spread).floor() as i32,
            );
            let high = (
                ((r.loc.x + r.size.w) * x + spread).ceil() as i32,
                ((r.loc.y + r.size.h) * y + spread).ceil() as i32,
            );
            Rectangle::from_extremities(low, high)
        })
        .collect();
    let apart = shown
        .iter()
        .enumerate()
        .all(|(i, a)| shown[i + 1..].iter().all(|b| !a.overlaps(*b)));
    if !apart {
        return whole();
    }
    damage
        .iter()
        .flat_map(|d| shown.iter().filter_map(|r| d.intersection(*r)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(rects: &[(i32, i32, i32, i32)]) -> Content {
        let mut content = Content::default();
        for &(x, y, w, h) in rects {
            add(&mut content, Rectangle::new((x, y).into(), (w, h).into()));
        }
        content
    }

    fn physical(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    fn blended(content: &Content, to: (i32, i32)) -> Vec<Rectangle<i32, Physical>> {
        let damage = [physical(0, 0, to.0, to.1)];
        within(content, (100.0, 100.0).into(), to.into(), &damage)
    }

    #[test]
    fn only_the_content_is_blended_and_nothing_twice() {
        let two = told(&[(10, 10, 20, 10), (50, 60, 10, 10)]);
        let there = [physical(10, 10, 20, 10), physical(50, 60, 10, 10)];
        assert_eq!(blended(&two, (100, 100)), there);
        // Smaller, as a cover that lands: all of it, a pixel more around.
        let small = [physical(8, 8, 20, 11), physical(44, 53, 11, 11)];
        assert_eq!(blended(&two, (90, 90)), small);
        // Nothing told, too much, or one over another: all.
        let all = [physical(0, 0, 100, 100)];
        assert_eq!(blended(&told(&[]), (100, 100)), all);
        let many: Vec<_> = (0..40).map(|i| (i * 2, 0, 1, 1)).collect();
        assert_eq!(blended(&told(&many), (100, 100)), all);
        let over = told(&[(10, 10, 20, 10), (25, 15, 20, 10)]);
        assert_eq!(blended(&over, (100, 100)), all);
    }
}

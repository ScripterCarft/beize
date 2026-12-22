//! What a window's frame changed against its last (audit of 21.12., F1):
//! said with the present (VK_KHR_incremental_present), which Mesa's WSI
//! turns into wl_surface.damage_buffer, as GTK 4 says its frame's damage.
//! Without it, Mesa says the whole surface changed: the compositor drew
//! all of it again, and blurred the glass behind it again, for one more
//! dot in a password field.
//!
//! Each quad draws only inside its rectangle (`pos`, `size`), back to
//! front. Pair quads of the two frames that are equal, in the same order
//! in both: outside the rectangles of those left over, the same quads draw
//! in the same order, and the same pixels come out. Any such pairing is
//! right, a better one only says less.
//!
//! It runs for each frame of each window, a terminal full of text has some
//! 4000 quads: the work per quad is bounded (`LOOK`, `MOST`). The first try
//! merged all rectangles at the end, each hit from the start again: 300 ms
//! for a frame of the terminal (22.12.).

use beize_vulkan::pipeline::{Cut, Quad, STRIP};

/// At most as many rectangles: each is a request to the compositor, and
/// one more to cut every element by.
const MOST: usize = 8;

/// Two rectangles become the one around them if that adds at most as many
/// pixels: a rectangle costs more than drawing those.
const WORTH: i64 = 32 * 32;

/// How far ahead a quad is looked for in the other frame: a cursor, a
/// selection, a few letters more or less.
const LOOK: usize = 32;

/// A rectangle of pixels: x, y, width, height.
pub(crate) type Area = [i32; 4];

/// What a window's images hold, so a frame draws only what differs: the
/// quads of the last frame, and for each of the swapchain's images what
/// changed since it was drawn. Vulkan does not say an image's age, so each
/// has its own list, as in GTK 4 (`gdkvulkancontext.c`, `regions`); a
/// presented image keeps its pixels.
pub(crate) struct History {
    last: Option<Last>,
    /// None: all of it, its content undefined.
    images: Vec<Option<Vec<Area>>>,
}

struct Last {
    quads: Vec<Quad>,
    /// The atlases' the quads' glyphs were placed in: started over, the
    /// same quad may show another glyph.
    generation: u64,
}

/// What a frame draws.
#[derive(Debug, PartialEq)]
pub(crate) struct Frame {
    /// What it changed against the last one; none: all.
    pub changed: Option<Vec<Area>>,
    /// What its image lacks, this frame's change included; none: all.
    pub stale: Option<Vec<Area>>,
}

impl Frame {
    /// Drawn whole, on an image of which nothing is known.
    pub const WHOLE: Frame = Frame {
        changed: None,
        stale: None,
    };
}

impl History {
    pub fn new(images: usize) -> History {
        History {
            last: None,
            images: vec![None; images],
        }
    }

    /// The last frame drew these very `quads`, placed in the atlases of the
    /// same `generation`: the next one would look the same.
    pub fn shows(&self, quads: &[Quad], generation: u64) -> bool {
        self.last
            .as_ref()
            .is_some_and(|last| last.generation == generation && last.quads == quads)
    }

    /// The next frame, of `quads` placed in the atlases of `generation`,
    /// goes into `image` of `size` pixels. It must be drawn then: the
    /// history counts it.
    pub fn next(
        &mut self,
        quads: &[Quad],
        generation: u64,
        image: usize,
        size: (u32, u32),
    ) -> Frame {
        let changed = self
            .last
            .as_ref()
            .filter(|last| last.generation == generation)
            .and_then(|last| changed(&last.quads, quads, size));
        self.last = Some(Last {
            quads: quads.to_vec(),
            generation,
        });
        for stale in &mut self.images {
            match (&changed, stale.as_mut()) {
                (Some(changed), Some(stale)) => {
                    changed.iter().for_each(|&area| add(stale, area));
                }
                _ => *stale = None,
            }
        }
        let stale = self
            .images
            .get_mut(image)
            .and_then(|stale| stale.replace(Vec::new()));
        Frame { changed, stale }
    }
}

/// `quads` drawn only in `areas` – all of the target of `size` pixels
/// without –: for each its cut, and which quads the cuts name, by their
/// places in `quads`. A quad that touches no area is not drawn.
pub(crate) fn cuts(
    quads: &[Quad],
    areas: Option<&[Area]>,
    size: (u32, u32),
) -> (Vec<usize>, Vec<Cut>) {
    let Some(areas) = areas else {
        let whole = Cut {
            area: [0, 0, clamp(size.0), clamp(size.1)],
            quads: 0..quads.len(),
        };
        return ((0..quads.len()).collect(), vec![whole]);
    };
    let mut drawn = Vec::new();
    let mut cuts = Vec::with_capacity(areas.len());
    for &cut in areas {
        let start = drawn.len();
        let touching = quads
            .iter()
            .enumerate()
            .filter(|(_, q)| within(area(q), cut).is_some());
        drawn.extend(touching.map(|(i, _)| i));
        cuts.push(Cut {
            area: cut,
            quads: start..drawn.len(),
        });
    }
    (drawn, cuts)
}

/// What changed from the quads `before` to `now` on a target of `size`
/// pixels; none: all of it (a quad that draws outside its rectangle).
fn changed(before: &[Quad], now: &[Quad], size: (u32, u32)) -> Option<Vec<Area>> {
    if before.iter().chain(now).any(|q| q.flags & STRIP != 0) {
        return None;
    }
    // From the end first: what follows a longer change than `LOOK` pairs.
    let last = before
        .iter()
        .rev()
        .zip(now.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut before = &before[..before.len() - last];
    let mut now = &now[..now.len() - last];
    let bounds = [0, 0, clamp(size.0), clamp(size.1)];
    let mut areas = Vec::with_capacity(MOST + 1);
    let mut left_over = |quads: &[Quad]| {
        for area in quads.iter().filter_map(|q| within(area(q), bounds)) {
            add(&mut areas, area);
        }
    };
    while let ([a, ..], [b, ..]) = (before, now) {
        // How many of each go before the two pair again.
        let (gone, new) = if a == b {
            before = &before[1..];
            now = &now[1..];
            continue;
        } else if let Some(n) = now.iter().take(LOOK).position(|q| q == a) {
            (0, n)
        } else if let Some(n) = before.iter().take(LOOK).position(|q| q == b) {
            (n, 0)
        } else {
            (1, 1)
        };
        left_over(&before[..gone]);
        left_over(&now[..new]);
        before = &before[gone..];
        now = &now[new..];
    }
    left_over(before);
    left_over(now);
    Some(areas)
}

fn clamp(n: u32) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// The whole pixels a quad touches.
fn area(q: &Quad) -> Area {
    let x0 = q.pos[0].floor();
    let y0 = q.pos[1].floor();
    let x1 = (q.pos[0] + q.size[0]).ceil();
    let y1 = (q.pos[1] + q.size[1]).ceil();
    // Saturating: a quad far off the target stays off it.
    [x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32]
}

/// `a` cut to `b`; none if nothing is left.
fn within(a: Area, b: Area) -> Option<Area> {
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = a[0].saturating_add(a[2]).min(b[0] + b[2]);
    let y1 = a[1].saturating_add(a[3]).min(b[1] + b[3]);
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
}

fn around(a: Area, b: Area) -> Area {
    let x0 = a[0].min(b[0]);
    let y0 = a[1].min(b[1]);
    let x1 = (a[0] + a[2]).max(b[0] + b[2]);
    let y1 = (a[1] + a[3]).max(b[1] + b[3]);
    [x0, y0, x1 - x0, y1 - y0]
}

fn pixels(a: Area) -> i64 {
    i64::from(a[2]) * i64::from(a[3])
}

/// The pixels the one around `a` and `b` has more than the two.
fn more(a: Area, b: Area) -> i64 {
    pixels(around(a, b)) - pixels(a) - pixels(b)
}

/// Adds `area` to `areas`, never more than `MOST`: into one of them if that
/// is `WORTH` it, else, one too many, the two that add the least become
/// one.
fn add(areas: &mut Vec<Area>, mut area: Area) {
    // Each round takes one away: at most `MOST`.
    while let Some(i) = areas.iter().position(|&a| more(a, area) <= WORTH) {
        if around(areas[i], area) == areas[i] {
            return;
        }
        area = around(areas.swap_remove(i), area);
    }
    areas.push(area);
    if areas.len() <= MOST {
        return;
    }
    let pairs = (0..areas.len()).flat_map(|i| (i + 1..areas.len()).map(move |j| (i, j)));
    if let Some((i, j)) = pairs.min_by_key(|&(i, j)| more(areas[i], areas[j])) {
        // `j` first: it is the later one.
        let b = areas.swap_remove(j);
        let a = areas.swap_remove(i);
        add(areas, around(a, b));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(x: f32, y: f32, w: f32, h: f32, alpha: f32) -> Quad {
        Quad {
            pos: [x, y],
            size: [w, h],
            color: [alpha; 4],
            ..Quad::default()
        }
    }

    const SIZE: (u32, u32) = (2560, 1440);

    /// The lock screen's field gets one more dot: only it changed, not the
    /// screen.
    #[test]
    fn one_more_dot_is_all_that_changed() {
        let background = quad(0.0, 0.0, 2560.0, 1440.0, 0.1);
        let field = quad(1140.0, 1250.0, 280.0, 40.0, 0.5);
        let dot = |i: f32| quad(1150.0 + 12.0 * i, 1266.5, 8.0, 8.0, 1.0);
        let clock = quad(1100.0, 200.0, 360.0, 120.0, 1.0);
        let before = [background, field, dot(0.0), dot(1.0), clock];
        let now = [background, field, dot(0.0), dot(1.0), dot(2.0), clock];
        assert_eq!(changed(&before, &now, SIZE), Some(vec![[1174, 1266, 8, 9]]));
        assert_eq!(changed(&now, &before, SIZE), Some(vec![[1174, 1266, 8, 9]]));
    }

    /// The same scene: nothing changed.
    #[test]
    fn the_same_quads_change_nothing() {
        let scene = [
            quad(0.0, 0.0, 100.0, 100.0, 1.0),
            quad(10.0, 10.0, 5.0, 5.0, 0.5),
        ];
        assert_eq!(changed(&scene, &scene, SIZE), Some(Vec::new()));
    }

    /// A quad that moved: where it was and where it is.
    #[test]
    fn a_moved_quad_changed_both_places() {
        let a = quad(0.0, 0.0, 10.0, 10.0, 1.0);
        let b = quad(900.0, 0.0, 10.0, 10.0, 1.0);
        let c = quad(500.0, 500.0, 10.0, 10.0, 1.0);
        let mut got = changed(&[a, c], &[b, c], SIZE).expect("rectangles");
        got.sort();
        assert_eq!(got, vec![[0, 0, 10, 10], [900, 0, 10, 10]]);
    }

    /// Two changes with the same quads between them: only the two, the
    /// title bar's buttons and the cursor of a terminal losing the keyboard.
    #[test]
    fn what_lies_between_two_changes_did_not() {
        let text = (0..3000).map(|i| {
            let (column, line) = ((i % 150) as f32, (i / 150) as f32);
            quad(8.0 * column, 100.0 + 20.0 * line, 8.0, 16.0, 1.0)
        });
        let button = quad(10.0, 10.0, 12.0, 12.0, 1.0);
        let grey = quad(10.0, 10.0, 12.0, 12.0, 0.5);
        let cursor = quad(600.0, 900.0, 8.0, 20.0, 1.0);
        let edge = |x| quad(x, 900.0, 1.0, 20.0, 1.0);
        let before: Vec<Quad> = [button]
            .into_iter()
            .chain(text.clone())
            .chain([cursor])
            .collect();
        // One more: what follows is no longer at its place in the list.
        let dot = quad(14.0, 14.0, 4.0, 4.0, 1.0);
        let now: Vec<Quad> = [grey, dot]
            .into_iter()
            .chain(text)
            .chain([edge(600.0), edge(607.0)])
            .collect();
        let mut got = changed(&before, &now, SIZE).expect("rectangles");
        got.sort();
        assert_eq!(got, vec![[10, 10, 12, 12], [600, 900, 8, 20]]);
    }

    /// Cut to the target; two quads that swap their order both changed.
    #[test]
    fn rectangles_are_cut_and_the_order_counts() {
        let off = quad(2550.0, 1430.0, 100.0, 100.0, 1.0);
        let on = quad(2550.0, 1430.0, 100.0, 100.0, 0.5);
        assert_eq!(
            changed(&[off], &[on], SIZE),
            Some(vec![[2550, 1430, 10, 10]])
        );
        let below = quad(0.0, 0.0, 200.0, 200.0, 1.0);
        let above = quad(100.0, 100.0, 200.0, 200.0, 0.5);
        let got = changed(&[below, above], &[above, below], SIZE).expect("rectangles");
        assert!(covers(&got, [100, 100, 100, 100]), "{got:?}");
    }

    /// Each of the swapchain's images lacks what changed since it was drawn
    /// last, not only what the last frame did.
    #[test]
    fn an_image_lacks_all_since_its_last_frame() {
        let at = |x: f32| {
            [
                quad(0.0, 0.0, 2560.0, 1440.0, 1.0),
                quad(x, 0.0, 10.0, 10.0, 0.5),
            ]
        };
        let mut history = History::new(3);
        // The first round: nothing is known of the images.
        for (image, x) in [(0, 0.0), (1, 500.0), (2, 1000.0)] {
            assert_eq!(history.next(&at(x), 0, image, SIZE).stale, None);
        }
        let frame = history.next(&at(1500.0), 0, 0, SIZE);
        let sorted = |areas: Option<Vec<Area>>| {
            let mut areas = areas.expect("rectangles");
            areas.sort();
            areas
        };
        assert_eq!(
            sorted(frame.changed),
            [[1000, 0, 10, 10], [1500, 0, 10, 10]]
        );
        assert_eq!(
            sorted(frame.stale),
            [0, 500, 1000, 1500].map(|x| [x, 0, 10, 10])
        );
        // The same scene again: nothing changed, an older image lacks some.
        let frame = history.next(&at(1500.0), 0, 0, SIZE);
        assert_eq!((frame.changed, frame.stale), (Some(vec![]), Some(vec![])));
        assert!(!sorted(history.next(&at(1500.0), 0, 1, SIZE).stale).is_empty());
        // The atlases started over: all of it, on every image.
        assert_eq!(history.next(&at(1500.0), 1, 0, SIZE), Frame::WHOLE);
        assert_eq!(history.next(&at(1500.0), 1, 2, SIZE).stale, None);
    }

    /// Each cut draws the quads that touch it, in their order.
    #[test]
    fn a_cut_draws_only_what_touches_it() {
        let quads = [
            quad(0.0, 0.0, 2560.0, 1440.0, 1.0),
            quad(100.0, 100.0, 10.0, 10.0, 1.0),
            quad(900.0, 900.0, 10.0, 10.0, 1.0),
        ];
        let areas = [[905, 905, 50, 50], [109, 109, 1, 1], [110, 110, 5, 5]];
        let (drawn, cuts) = cuts(&quads, Some(&areas), SIZE);
        assert_eq!(drawn, [0, 2, 0, 1, 0]);
        let named: Vec<_> = cuts.into_iter().map(|c| (c.area, c.quads)).collect();
        assert_eq!(
            named,
            [(areas[0], 0..2), (areas[1], 2..4), (areas[2], 4..5)]
        );
    }

    /// Whether one of `areas` has all of `area`.
    fn covers(areas: &[Area], area: Area) -> bool {
        areas.iter().any(|&a| around(a, area) == a)
    }

    /// Everything on the screen changed, in no order: few rectangles that
    /// have it all, at once (the first try did not end here in time).
    #[test]
    fn many_changes_are_few_rectangles_soon() {
        let scene = |alpha: f32| -> Vec<Quad> {
            (0..20_000_u32)
                .map(|i| {
                    let x = i.wrapping_mul(7919) % 2500;
                    let y = i.wrapping_mul(104_729) % 1400;
                    quad(x as f32, y as f32, 9.0, 17.0, alpha)
                })
                .collect()
        };
        let (before, now) = (scene(1.0), scene(0.5));
        let start = std::time::Instant::now();
        let got = changed(&before, &now, SIZE).expect("rectangles");
        let took = start.elapsed();
        assert!(got.len() <= MOST, "{got:?}");
        for q in &now {
            assert!(covers(&got, area(q)), "{q:?} in {got:?}");
        }
        assert!(took.as_secs() < 2, "{took:?}");
    }

    /// A genie's strip draws beyond its rectangle: all of it changed.
    #[test]
    fn a_strip_changes_all() {
        let strip = Quad {
            flags: STRIP,
            ..quad(0.0, 0.0, 10.0, 10.0, 1.0)
        };
        assert_eq!(changed(&[], &[strip], SIZE), None);
    }
}

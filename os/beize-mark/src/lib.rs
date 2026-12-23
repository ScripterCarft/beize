//! Beize's mark (the owner, 28.10.: two bars with round ends, slanting up,
//! one above the other like a B) and its light while Beize starts (the
//! owner, 23.12.: `docs/entwuerfe/startbild.html`). One place for all who
//! draw it: the picture in the boot image (`bz`), the light in the initrd
//! (`beize-splash`), its end in the greeter's compositor, the menu bar.
//!
//! While Beize loads, a light writes the B from the lower bar's left to the
//! upper one's right, and the colour behind it goes again. Loaded, the
//! colour shoots through both bars and stays, while the greeter comes.
//!
//! Drawn by the CPU, without a font, a file or a GPU: what a pixel is of
//! the mark is worked out once ([`Mark::new`]), a frame only looks up the
//! colours along the bars.

/// A bar's middle line on a grid of 16 units, from its left end to its right.
pub type Bar = [[f32; 2]; 2];
pub const LOWER: Bar = [[4.0, 12.4], [12.6, 9.0]];
pub const UPPER: Bar = [[4.0, 6.6], [11.0, 3.8]];
/// The bars' width on that grid.
pub const WIDTH: f32 = 3.8;
/// The mark's middle on that grid.
const MIDDLE: [f32; 2] = [8.15, 8.1];

/// Unlit.
const DIM: [f32; 3] = [38.0, 41.0, 54.0];
/// The colours the light leaves, from the lower bar's left to the upper
/// one's right: those of Beize's background (`backdrop.frag`).
const COLOURS: [[f32; 3]; 5] = [
    [29.0, 79.0, 176.0],
    [74.0, 120.0, 255.0],
    [142.0, 108.0, 255.0],
    [226.0, 110.0, 190.0],
    [255.0, 176.0, 150.0],
];

/// A round of the light, in seconds; the first begins unlit.
pub const ROUND: f32 = 2.1;
/// From loaded to nothing left of the mark, in seconds.
pub const END: f32 = 0.8;

/// How far the glow reaches around the bars, in units of the grid.
const GLOW: f32 = 7.0;
/// The two parts of the glow: how wide (sigma, units) and how strong.
const GLOWS: [(f32, f32); 2] = [(2.6, 0.55), (0.9, 0.33)];
/// Steps along a bar, with its round ends.
const STEPS: usize = 256;
const ALONG: (f32, f32) = (-0.3, 1.3);

/// Where the start is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// The picture in the boot image.
    Unlit,
    /// Loading for so many seconds.
    Loading(f32),
    /// Loaded for so many seconds, after loading for so many.
    Loaded { since: f32, after: f32 },
}

/// The mark at one size, ready to be drawn.
pub struct Mark {
    /// Pixels along each side.
    pub side: usize,
    unit: f32,
    /// Those the mark or its glow reaches, with their place in the picture.
    pixels: Vec<(usize, [Touch; 2])>,
}

/// What a bar is at a pixel.
#[derive(Clone, Copy, Default)]
struct Touch {
    /// Where along the bar, in `STEPS`.
    step: u8,
    cover: f32,
    glow: [f32; 2],
}

impl Touch {
    /// Whether it changes the pixel by a step of a colour at all.
    fn shows(&self) -> bool {
        self.cover > 0.0 || self.glow.iter().sum::<f32>() > 0.5 / 255.0
    }
}

/// A colour, 0 to 255 (sRGB, as the drafts mixed them), and its strength,
/// 0 to 1, or how much it covers, 0 to 255.
type Light = [f32; 4];

impl Mark {
    /// As the boot image shows it. The boot stub does not scale its picture,
    /// so this is one size for every screen: that for 1440 lines.
    pub fn boot() -> Mark {
        Mark::new(1440)
    }

    /// For a screen `height` pixels high: the mark's grid is 15 % of it.
    pub fn new(height: usize) -> Mark {
        Mark::scaled(height as f32 * 0.15 / 16.0)
    }

    /// With `unit` pixels to a unit of the grid.
    pub fn scaled(unit: f32) -> Mark {
        let half = ((8.0 + GLOW) * unit).ceil();
        let side = 2 * half as usize;
        let at = |p: usize| (p as f32 + 0.5 - half) / unit;
        let pixels = (0..side * side)
            .map(|i| {
                let p = [at(i % side) + MIDDLE[0], at(i / side) + MIDDLE[1]];
                (i, [LOWER, UPPER].map(|bar| touch(bar, p, unit)))
            })
            .filter(|(_, touches)| touches.iter().any(Touch::shows))
            .collect();
        Mark { side, unit, pixels }
    }

    /// The pixel a place on the grid is at.
    pub fn place(&self, on_the_grid: [f32; 2]) -> (usize, usize) {
        let pixel = |axis: usize| {
            ((on_the_grid[axis] - MIDDLE[axis]) * self.unit + self.side as f32 / 2.0) as usize
        };
        (pixel(0), pixel(1))
    }

    /// Draws the mark: `0xAARRGGBB` for each pixel, row by row, premultiplied.
    /// On black it is right without its alpha; over a picture the bars cover
    /// it, and the glow, whose alpha is 0, adds to it.
    pub fn draw(&self, phase: Phase, into: &mut [u32]) {
        let bars = [0.0, 1.0].map(|bar| Lights::new(bar, phase));
        into.fill(0);
        for (at, pixel) in &self.pixels {
            let mut c = [0.0; 4];
            for (touch, lights) in pixel.iter().zip(&bars) {
                let step = usize::from(touch.step);
                for (light, amount) in lights.glow.iter().zip(touch.glow) {
                    c = add(c, light[step], amount);
                }
                if touch.cover > 0.0 {
                    let bar = lights.bar[step];
                    c = std::array::from_fn(|i| {
                        c[i].min(255.0) * (1.0 - touch.cover) + bar[i] * touch.cover
                    });
                }
            }
            let [r, g, b, a] = c.map(|c| (c + 0.5).min(255.0) as u32);
            into[*at] = a << 24 | r << 16 | g << 8 | b;
        }
    }
}

fn touch(bar: Bar, p: [f32; 2], unit: f32) -> Touch {
    let along = [bar[1][0] - bar[0][0], bar[1][1] - bar[0][1]];
    let to = [p[0] - bar[0][0], p[1] - bar[0][1]];
    let k = (to[0] * along[0] + to[1] * along[1]) / (along[0] * along[0] + along[1] * along[1]);
    let near = k.clamp(0.0, 1.0);
    let away = (to[0] - along[0] * near).hypot(to[1] - along[1] * near);
    let step = (k - ALONG.0) / (ALONG.1 - ALONG.0) * (STEPS - 1) as f32;
    Touch {
        step: step.round().clamp(0.0, 255.0) as u8,
        cover: ((WIDTH / 2.0 - away) * unit + 0.5).clamp(0.0, 1.0),
        glow: GLOWS.map(|(sigma, amount)| {
            // A bar as wide as it is, blurred across; nothing at the edge.
            let across = |edge: f32| 1.0 / (1.0 + (-1.7 * edge / sigma).exp());
            let blurred = across(WIDTH / 2.0 - away) - across(-WIDTH / 2.0 - away);
            let out = 1.0 - smooth((away - WIDTH / 2.0) / (GLOW - 1.0));
            blurred * amount * out
        }),
    }
}

/// The colours along one bar at a moment.
struct Lights {
    bar: Vec<Light>,
    glow: [Vec<Light>; 2],
}

impl Lights {
    fn new(bar: f32, phase: Phase) -> Lights {
        let steps = || (0..STEPS).map(|i| i as f32 / (STEPS - 1) as f32);
        let place = |s: f32| bar + (ALONG.0 + s * (ALONG.1 - ALONG.0)).clamp(0.0, 1.0);
        let light: Vec<Light> = steps()
            .map(|s| {
                let (lit, hot) = at(place(s), phase);
                let [r, g, b] = mix(colour(place(s)), [255.0; 3], hot * 0.4);
                [r, g, b, (lit * 0.8 + hot * 0.6).min(1.0)]
            })
            .collect();
        Lights {
            bar: steps()
                .map(|s| {
                    let (lit, hot) = at(place(s), phase);
                    let c = mix(mix(DIM, colour(place(s)), lit), [255.0; 3], hot * 0.62);
                    [c[0], c[1], c[2], 255.0]
                })
                .collect(),
            glow: GLOWS.map(|(sigma, _)| blur(&light, sigma)),
        }
    }
}

/// `light` blurred along the bar by `sigma` units, three boxes for a Gauss.
fn blur(light: &[Light], sigma: f32) -> Vec<Light> {
    // A bar is about 9 units long.
    let steps = STEPS as f32 / (9.0 * (ALONG.1 - ALONG.0));
    let half = (sigma * steps * 0.87).round() as usize;
    // Mixed by strength: dark places have no colour to add.
    let mut v: Vec<Light> = light
        .iter()
        .map(|&[r, g, b, a]| [r * a, g * a, b * a, a])
        .collect();
    for _ in 0..3 {
        let from = v.clone();
        let get = |i: isize| from[i.clamp(0, from.len() as isize - 1) as usize];
        let half = half as isize;
        let mut sum = [0.0; 4];
        for i in -half..=half {
            sum = add(sum, get(i), 1.0);
        }
        for (i, out) in v.iter_mut().enumerate() {
            let i = i as isize;
            *out = sum.map(|s| s / (2 * half + 1) as f32);
            sum = add(add(sum, get(i + half + 1), 1.0), get(i - half), -1.0);
        }
    }
    // The colours carry their strength now; light covers nothing.
    v.into_iter().map(|[r, g, b, _]| [r, g, b, 0.0]).collect()
}

fn add(a: Light, b: Light, times: f32) -> Light {
    std::array::from_fn(|i| a[i] + b[i] * times)
}

/// How lit and how white the place `x` is, 0 to 2 along both bars.
fn at(x: f32, phase: Phase) -> (f32, f32) {
    // How much of the place the light passed: 1 behind `edge`, 0 before.
    let passed = |edge: f32, wide: f32| 1.0 - smooth((x - edge) / wide + 0.5);
    let spot = |p: f32| (-(x - p) * (x - p) * 60.0).exp();
    let round = |t: f32| {
        let u = (t % ROUND) * 2.7 / ROUND;
        let light = -0.2 + 2.5 * smooth(u / 1.65);
        let wipe = -0.45 + 2.95 * smooth((u - 0.75) / 1.75);
        let lit = passed(light, 0.14) * (1.0 - passed(wipe, 0.75));
        (lit, spot(light - 0.03) * (1.0 - smooth((u - 1.45) / 0.25)))
    };
    match phase {
        Phase::Unlit => (0.0, 0.0),
        Phase::Loading(t) => round(t),
        Phase::Loaded { since, after } => {
            // What the last round left goes on going; no new one begins.
            let left = round((after % ROUND + since).min(ROUND * 0.999)).0;
            let light = -0.2 + 2.6 * smooth(since / 0.28);
            let hot = spot(light - 0.03) * (1.0 - smooth((since - 0.2) / 0.12));
            (left.max(passed(light, 0.14)), hot)
        }
    }
}

/// The colour of the place `x`, 0 to 2 along both bars.
fn colour(x: f32) -> [f32; 3] {
    let at = (0.08 + 0.42 * x).clamp(0.0, 0.9999) * (COLOURS.len() - 1) as f32;
    let i = at as usize;
    mix(COLOURS[i], COLOURS[i + 1], at - i as f32)
}

/// The boot image's picture (`.splash`), which the boot stub puts in the
/// middle of the firmware's: the unlit mark as a BMP, on black, without the
/// empty edge the glow needs.
pub fn boot_picture() -> Vec<u8> {
    let mark = Mark::boot();
    let mut pixels = vec![0; mark.side * mark.side];
    mark.draw(Phase::Unlit, &mut pixels);
    // The grid's 16 units, even as the whole, so its middle is the same.
    let side = mark.side * 8 / (8 + GLOW as usize) / 4 * 4;
    let edge = (mark.side - side) / 2;
    let size = side * side * 3;
    let mut bmp = b"BM".to_vec();
    let header = [
        54 + size as u32,
        0,
        54,
        40,
        side as u32,
        side as u32,
        1 | 24 << 16,
        0,
    ];
    for word in header.into_iter().chain([size as u32, 0, 0, 0, 0]) {
        bmp.extend(word.to_le_bytes());
    }
    // Rows from the bottom up, blue first; a multiple of 4 wide: no padding.
    for row in pixels.chunks_exact(mark.side).skip(edge).take(side).rev() {
        for pixel in &row[edge..edge + side] {
            bmp.extend(&pixel.to_le_bytes()[..3]);
        }
    }
    bmp
}

/// How much of the mark is left `since` seconds after Beize loaded, and how
/// large it is: it comes a little nearer as it goes.
pub fn leaving(since: f32) -> (f32, f32) {
    (
        1.0 - smooth((since - 0.35) / 0.45),
        1.0 + 0.1 * smooth(since / 0.7),
    )
}

fn mix(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}

/// 0 up to 0, 1 from 1 on, smooth between.
fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(phase: Phase) -> Vec<u32> {
        let mark = Mark::new(1440);
        let mut out = vec![0; mark.side * mark.side];
        mark.draw(phase, &mut out);
        out
    }

    /// The boot image's picture and the light's first frame are the same:
    /// nothing jumps when the one takes over from the other.
    #[test]
    fn the_light_begins_on_the_boot_images_picture() {
        let (still, first) = (drawn(Phase::Unlit), drawn(Phase::Loading(0.0)));
        let far = |(a, b): (&u32, &u32)| {
            (0..3).any(|c| (a >> (8 * c) & 255).abs_diff(b >> (8 * c) & 255) > 6)
        };
        assert!(!still.iter().zip(&first).any(far));
        let grey = 0xff26_2936;
        assert!(still.iter().filter(|&&p| p == grey).count() > 8000);
    }

    /// The boot image's picture is the middle of the unlit mark, whole.
    #[test]
    fn the_boot_images_picture_is_the_whole_mark() {
        let bmp = boot_picture();
        let word = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| bmp[at + i])) as usize;
        let (start, side) = (word(10), word(18));
        assert_eq!((word(2), word(22)), (bmp.len(), side));
        assert_eq!(bmp.len(), start + side * side * 3);
        let lit = |p: &&u32| **p & 0xff_ffff != 0;
        let of_the_picture = bmp[start..]
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|p| **p != [0; 3]);
        let whole = drawn(Phase::Unlit);
        assert_eq!(of_the_picture.count(), whole.iter().filter(lit).count());
    }

    /// The glow ends inside the picture: no edge of it shows on black.
    #[test]
    fn nothing_reaches_the_pictures_edge() {
        let side = Mark::new(1440).side;
        let end = Phase::Loaded {
            since: 0.3,
            after: 1.0,
        };
        for phase in [Phase::Loading(0.8), end] {
            for (i, p) in drawn(phase).iter().enumerate() {
                if i / side == 0 || i % side == 0 || i / side == side - 1 || i % side == side - 1 {
                    assert_eq!(p & 0xff_ffff, 0, "pixel {i}");
                }
            }
        }
    }

    /// Loading, the colour goes again; loaded, it stays.
    #[test]
    fn only_loaded_the_colour_stays() {
        let lit = |phase| (0..=20).map(|i| at(i as f32 / 10.0, phase).0).sum::<f32>() / 21.0;
        assert!(lit(Phase::Loading(0.85)) > 0.7);
        assert!(lit(Phase::Loading(ROUND - 0.01)) < 0.02);
        for after in [0.0, 0.5, 1.0, 2.0, 9.3] {
            let loaded = |since| lit(Phase::Loaded { since, after });
            assert!(loaded(0.3) > 0.99 && loaded(END) > 0.99, "after {after}");
        }
        assert_eq!(leaving(0.0), (1.0, 1.0));
        assert_eq!(leaving(END).0, 0.0);
    }
}

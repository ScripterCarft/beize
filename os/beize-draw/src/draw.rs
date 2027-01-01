//! What a window shows, as quads for beize-vulkan's pipelines. Windows
//! draw into sRGB images, so the GPU blends in linear light (ADR 0027 §9,
//! gamma-correct): colours are given in sRGB, as designers name them, and
//! turned linear and premultiplied here.
//!
//! A scene is data only: text adds its glyph runs, and `quads` turns each
//! glyph into a quad when it is drawn (`glyphs`, the atlas).
//!
//! A scene is described in points (ADR 0034 §5); `quads` draws it at the
//! screen's scale: edges of rectangles land on whole pixels, circles and
//! strokes keep their exact shape, glyphs are rasterized at their size
//! times the factor (hinted for that size), symbols and images likewise.
//! At scale 1 a point is a pixel and nothing is moved.
//!
//! Who describes a scene lays it out in whole points – centring rounds to
//! the point, as GTK 4 allocates widgets in whole logical pixels – and
//! never thinks of pixels: at scale 1 those points are the pixels, at any
//! other `quads` puts every edge on one. An image is drawn from the file
//! for its size in pixels (`IconFiles`).

use std::sync::LazyLock;

use beize_vulkan::pipeline::{
    EXACT, GRADIENT, MASK, Quad, RING, ROUND, SHADOW, SOLID, STROKE, TRIANGLE,
};
use parley::{FontData, Layout, PositionedLayoutItem, Run};
use tracing::debug;

#[cfg(feature = "icons")]
use crate::glyphs::Photo;
use crate::glyphs::{ATLAS_SIZE, Face, FaceId, Full, Glyphs};
#[cfg(feature = "icons")]
use crate::icon_files::IconFiles;
use crate::text::Cells;

/// The face a run of Parley's is set in.
pub(crate) fn face(run: &Run<'_, Color>) -> Face {
    Face {
        blob: run.font().data.id(),
        index: run.font().index,
        size: run.font_size().to_bits(),
        coords: run
            .normalized_coords()
            .iter()
            .map(|c| c.to_bits())
            .collect(),
    }
}

/// A colour in sRGB, 8 bits a channel, alpha straight (not premultiplied).
/// The default is transparent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    /// An opaque colour from its hex code, `0xRRGGBB`.
    pub const fn rgb(hex: u32) -> Color {
        Color {
            r: (hex >> 16) as u8,
            g: (hex >> 8) as u8,
            b: hex as u8,
            a: 0xff,
        }
    }

    /// On the way from this colour (0) to `other` (1).
    pub fn mixed(self, other: Color, by: f32) -> Color {
        let between =
            |from: u8, to: u8| (f32::from(from) + (f32::from(to) - f32::from(from)) * by) as u8;
        Color {
            r: between(self.r, other.r),
            g: between(self.g, other.g),
            b: between(self.b, other.b),
            a: between(self.a, other.a),
        }
    }

    /// Linear and premultiplied, as the shaders blend.
    pub fn linear(self) -> [f32; 4] {
        let a = f32::from(self.a) / 255.0;
        [
            decode(self.r) * a,
            decode(self.g) * a,
            decode(self.b) * a,
            a,
        ]
    }
}

/// sRGB's transfer function, inverted (IEC 61966-2-1). Looked up: each quad's
/// colour goes through it, a terminal has tens of thousands a frame.
pub(crate) fn decode(channel: u8) -> f32 {
    static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
        std::array::from_fn(|channel| {
            let c = channel as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    LINEAR[usize::from(channel)]
}

/// sRGB's transfer function (IEC 61966-2-1).
fn encoded(linear: f32) -> f32 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

/// How a stroke ends (`Scene::stroke`), as SVG's line caps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    /// At its end.
    Butt,
    /// Half its width past its end, square.
    Square,
    /// In a half circle.
    Round,
}

/// A rectangle in the window's points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// What a quad of a scene is, for drawing it at a scale (`Scene::quads`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A rectangle, filled, rounded, a ring or a gradient: its edges on
    /// whole pixels.
    Rect,
    /// A disc (`circle`): exact, its quad on whole pixels around it.
    Circle,
    /// A stroke or a triangle: exact, likewise.
    Shape,
    /// A glyph, symbol or image, placed from the atlas (`place`).
    Placed,
}

/// The quads of one frame, back to front.
#[derive(Default)]
pub struct Scene {
    quads: Vec<Quad>,
    /// Per quad: drawn with blending.
    blend: Vec<bool>,
    /// Per quad: what it is.
    kinds: Vec<Kind>,
    /// The fonts of the glyph runs.
    runs: Vec<(FontData, Face)>,
    /// Glyphs whose quads `quads` fills in.
    glyphs: Vec<Glyph>,
    /// Symbols, likewise.
    #[cfg(feature = "icons")]
    symbols: Vec<Symbol>,
    /// Images in colour, likewise.
    #[cfg(feature = "icons")]
    images: Vec<Image>,
    /// Photos, likewise.
    #[cfg(feature = "icons")]
    photos: Vec<PlacedPhoto>,
    /// Quads that show only inside a rectangle (`cut_since`).
    cuts: Vec<(std::ops::Range<usize>, Rect)>,
}

/// Where the atlases lie in the texture array.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Atlases {
    pub coverage: u32,
    /// None where nothing draws images (the compositor's title bars, a
    /// scene without them): an image then draws nothing. There without
    /// `icons` too, so the feature only adds.
    pub colour: Option<u32>,
}

/// An icon (`Scene::image`) in a square of `size` points, its top left at
/// `x`, `y` (whole points); its file chosen for the pixels at rasterizing.
#[cfg(feature = "icons")]
struct Image {
    pub quad: usize,
    pub files: IconFiles,
    pub size: u32,
    pub x: f32,
    pub y: f32,
    /// Not pixel for pixel at `x`, `y`, but scaled into this for a moment.
    pub within: Option<Rect>,
}

/// A photo (`Scene::photo`) that fills `rect`.
#[cfg(feature = "icons")]
struct PlacedPhoto {
    quad: usize,
    photo: std::sync::Arc<Photo>,
    rect: Rect,
    radius: f32,
}

/// A symbol (ADR 0028 §8) in a square of `size` pixels, its top left at
/// `x`, `y` (whole pixels).
#[cfg(feature = "icons")]
struct Symbol {
    pub quad: usize,
    pub name: String,
    pub size: u32,
    pub x: f32,
    pub y: f32,
    /// Not pixel for pixel at `x`, `y`, but scaled into this for a moment.
    pub within: Option<Rect>,
}

/// A glyph of a run, at its pen position: `x` in pixels with fraction,
/// `y` the baseline on a whole pixel.
struct Glyph {
    pub quad: usize,
    pub run: usize,
    pub id: u32,
    pub x: f32,
    pub y: f32,
    /// Cut at these left and right edges, in points (`text_within`).
    pub within: Option<(f32, f32)>,
    /// Of a grid: what its cell is filled with (`cell_glyph`).
    on: Option<Color>,
}

/// A strip text is drawn within (`Scene::text_within`), as a line that
/// scrolls: its glyphs cut at `left` and `right`, each faded by where it
/// is – out over `fade_left` points at the left edge and `fade_right` at
/// the right one, as macOS fades a scrolling title.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub left: f32,
    pub right: f32,
    pub fade_left: f32,
    pub fade_right: f32,
}

impl Strip {
    /// How much of a glyph whose middle is at `x` shows, 0 to 1.
    fn shows(&self, x: f32) -> f32 {
        let ramp = |inside: f32, fade: f32| {
            if fade <= 0.0 {
                if inside >= 0.0 { 1.0 } else { 0.0 }
            } else {
                (inside / fade).clamp(0.0, 1.0)
            }
        };
        ramp(x - self.left, self.fade_left).min(ramp(self.right - x, self.fade_right))
    }
}

/// `quad` cut to what lies inside `to`, both in pixels: its texels with it,
/// a rounded rectangle's shape as it is.
fn cut_to(quad: &mut Quad, to: [f32; 4]) {
    for (i, uv) in [0, 1].into_iter().zip([&mut quad.uv_x, &mut quad.uv_y]) {
        let (from, length) = (quad.pos[i], quad.size[i]);
        let start = from.max(to[i]);
        let left = ((from + length).min(to[i] + to[i + 2]) - start).max(0.0);
        if length <= 0.0 || left == length {
            continue;
        }
        let (skipped, kept) = ((start - from) / length, left / length);
        for (at, along) in quad.uv.iter_mut().zip(uv.iter_mut()) {
            *at += *along * skipped;
            *along *= kept;
        }
        quad.pos[i] = start;
        quad.size[i] = left;
    }
}

/// Of a glyph's `width` pixels from `x`, what lies between the edges
/// `left` and `right`: how many are cut at its start, and how many
/// remain – none if it lies outside.
fn cut(x: f32, width: f32, left: f32, right: f32) -> (f32, f32) {
    let start = (left - x).clamp(0.0, width);
    let end = (x + width - right).clamp(0.0, width);
    (start, (width - start - end).max(0.0))
}

impl Scene {
    pub fn new() -> Scene {
        Scene::default()
    }

    /// `rect` in `color`; blended only where the colour is translucent.
    pub fn fill(&mut self, rect: Rect, color: Color) {
        self.quads.push(Quad {
            pos: [rect.x, rect.y],
            size: [rect.w, rect.h],
            color: color.linear(),
            flags: SOLID,
            ..Quad::default()
        });
        self.blend.push(color.a < 0xff);
        self.kinds.push(Kind::Rect);
    }

    /// `rect` transparent, whatever was there: where a translucent panel
    /// shows what is below. Not blended – blending nothing over an image's
    /// undefined start would leave it undefined.
    pub fn clear(&mut self, rect: Rect) {
        self.quads.push(Quad {
            pos: [rect.x, rect.y],
            size: [rect.w, rect.h],
            flags: SOLID,
            ..Quad::default()
        });
        self.blend.push(false);
        self.kinds.push(Kind::Rect);
    }

    /// Whether something covers all of `(w, h)` as it is, not blended
    /// (`clear`, `rect`): without, what an image held shows through what is
    /// drawn on it.
    pub fn covers(&self, (w, h): (f32, f32)) -> bool {
        self.quads.iter().zip(&self.blend).any(|(quad, blend)| {
            let ([x, y], [qw, qh]) = (quad.pos, quad.size);
            !blend && x <= 0.0 && y <= 0.0 && x + qw >= w && y + qh >= h
        })
    }

    /// `rect` with corners of `radius` in `color`, its edge antialiased –
    /// so always blended.
    pub fn rounded(&mut self, rect: Rect, radius: f32, color: Color) {
        self.quads.push(Quad {
            pos: [rect.x, rect.y],
            size: [rect.w, rect.h],
            color: color.linear(),
            flags: SOLID,
            clip: [rect.x, rect.y, rect.w, rect.h],
            radius,
            ..Quad::default()
        });
        self.blend.push(true);
        self.kinds.push(Kind::Rect);
    }

    /// Only a line `width` wide along the inside of what `rounded` would fill.
    pub fn ring(&mut self, rect: Rect, radius: f32, width: f32, color: Color) {
        self.quads.push(Quad {
            pos: [rect.x, rect.y],
            size: [rect.w, rect.h],
            color: color.linear(),
            flags: SOLID | RING,
            clip: [rect.x, rect.y, rect.w, rect.h],
            radius,
            bottom: [width, 0.0, 0.0, 0.0],
            ..Quad::default()
        });
        self.blend.push(true);
        self.kinds.push(Kind::Rect);
    }

    /// `rect` with corners of `radius`, from `top` at its top to `bottom`
    /// at its bottom; always blended, as `rounded`.
    pub fn gradient(&mut self, rect: Rect, radius: f32, top: Color, bottom: Color) {
        self.quads.push(Quad {
            pos: [rect.x, rect.y],
            size: [rect.w, rect.h],
            color: top.linear(),
            bottom: bottom.linear(),
            flags: SOLID | GRADIENT,
            clip: [rect.x, rect.y, rect.w, rect.h],
            radius,
            ..Quad::default()
        });
        self.blend.push(true);
        self.kinds.push(Kind::Rect);
    }

    /// The shadow `rect` with corners of `radius` casts, `offset` down
    /// and blurred by `sigma` (a Gaussian's, as the compositor's windows
    /// and menus, ADR 0028 §2), in `color`; none falls inside `rect`
    /// itself, so it shows below a translucent caster too.
    pub fn shadow(&mut self, rect: Rect, radius: f32, offset: f32, sigma: f32, color: Color) {
        let caster = Rect {
            y: rect.y + offset,
            ..rect
        };
        // The Gaussian is gone 3 sigma out.
        let reach = (3.0 * sigma).ceil();
        let x = (rect.x - reach).floor();
        let y = (rect.y.min(caster.y) - reach).floor();
        self.quads.push(Quad {
            pos: [x, y],
            size: [
                (rect.x + rect.w + reach).ceil() - x,
                (caster.y + caster.h + reach).ceil() - y,
            ],
            color: color.linear(),
            flags: SHADOW,
            clip: [caster.x, caster.y, caster.w, caster.h],
            bottom: [rect.x, rect.y, rect.w, rect.h],
            radius,
            sigma,
            ..Quad::default()
        });
        self.blend.push(true);
        self.kinds.push(Kind::Rect);
    }

    /// The text of `layout` with its top left at `x`, `y`.
    pub fn text(&mut self, layout: &Layout<Color>, x: f32, y: f32) {
        for line in layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyphs) = item else {
                    continue;
                };
                let run = glyphs.run();
                let index = self.run(run.font(), &face(run));
                let color = glyphs.style().brush;
                for glyph in glyphs.positioned_glyphs() {
                    self.glyph(index, glyph.id, x + glyph.x, y + glyph.y, color);
                }
            }
        }
    }

    /// As `text`, within `strip`: what lies beyond its edges is cut, and
    /// fades out before them.
    pub fn text_within(&mut self, layout: &Layout<Color>, x: f32, y: f32, strip: Strip) {
        for line in layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyphs) = item else {
                    continue;
                };
                let run = glyphs.run();
                let index = self.run(run.font(), &face(run));
                let color = glyphs.style().brush;
                for glyph in glyphs.positioned_glyphs() {
                    let at = x + glyph.x;
                    let shows = strip.shows(at + glyph.advance / 2.0);
                    if shows <= 0.0 || at >= strip.right || at + glyph.advance <= strip.left {
                        continue;
                    }
                    let color = Color {
                        a: (f32::from(color.a) * shows).round() as u8,
                        ..color
                    };
                    self.glyph(index, glyph.id, at, y + glyph.y, color);
                    if let Some(last) = self.glyphs.last_mut() {
                        last.within = Some((strip.left, strip.right));
                    }
                }
            }
        }
    }

    /// The symbol `name` (Phosphor's, ADR 0028 §8) in `color`, a square of
    /// `size` points with its top left at `x`, `y`, on whole pixels.
    #[cfg(feature = "icons")]
    pub fn symbol(&mut self, name: &str, x: f32, y: f32, size: u32, color: Color) {
        self.symbols.push(Symbol {
            quad: self.quads.len(),
            name: name.to_owned(),
            size,
            x: x.round(),
            y: y.round(),
            within: None,
        });
        self.quads.push(Quad {
            color: color.linear(),
            flags: MASK | EXACT,
            ..Quad::default()
        });
        self.blend.push(true);
        self.kinds.push(Kind::Placed);
    }

    /// The same symbol as `symbol` draws it in `size`, scaled into `rect`: for one that
    /// moves, wherever that is between whole pixels.
    #[cfg(feature = "icons")]
    pub fn symbol_within(&mut self, name: &str, rect: Rect, size: u32, color: Color) {
        self.symbol(name, rect.x, rect.y, size, color);
        if let (Some(symbol), Some(quad)) = (self.symbols.last_mut(), self.quads.last_mut()) {
            symbol.within = Some(rect);
            quad.flags = MASK;
        }
    }

    /// A stroke from `a` to `b`, `width` wide, its ends `cap`, in `color`:
    /// the window buttons' marks, drawn for their size as AppKit and
    /// Windows draw theirs – computed per pixel, sharp at any size, no atlas.
    pub fn stroke(&mut self, a: [f32; 2], b: [f32; 2], width: f32, cap: Cap, color: Color) {
        let half = width / 2.0;
        let (flags, past) = match cap {
            Cap::Butt => (STROKE, 0.0),
            Cap::Square => (STROKE, half),
            Cap::Round => (STROKE | ROUND, 0.0),
        };
        let mut quad = self.shape_quad(&[a, b], half + past, color);
        let [x, y] = quad.pos;
        quad.flags = flags;
        quad.bottom = [a[0] - x, a[1] - y, b[0] - x, b[1] - y];
        quad.radius = half;
        quad.sigma = past;
        self.quads.push(quad);
        self.blend.push(true);
        self.kinds.push(Kind::Shape);
    }

    /// A disc of `radius` around `centre`, in `color`: a rounded rectangle
    /// as round as it can be, its quad on whole pixels around it, so the
    /// antialiased edge is drawn where the disc does not start on one.
    pub fn circle(&mut self, centre: [f32; 2], radius: f32, color: Color) {
        let mut quad = self.shape_quad(&[centre], radius, color);
        quad.flags = SOLID;
        quad.clip = [
            centre[0] - radius,
            centre[1] - radius,
            2.0 * radius,
            2.0 * radius,
        ];
        quad.radius = radius;
        self.quads.push(quad);
        self.blend.push(true);
        self.kinds.push(Kind::Circle);
    }

    /// `rect` round at its ends in `color`, wherever it lies, as `circle`: for what
    /// moves and grows between whole pixels.
    pub fn pill(&mut self, rect: Rect, color: Color) {
        let (right, below) = (rect.x + rect.w, rect.y + rect.h);
        let mut quad = self.shape_quad(&[[rect.x, rect.y], [right, below]], 0.0, color);
        quad.flags = SOLID;
        quad.clip = [rect.x, rect.y, rect.w, rect.h];
        quad.radius = rect.w.min(rect.h) / 2.0;
        self.quads.push(quad);
        self.blend.push(true);
        self.kinds.push(Kind::Circle);
    }

    /// The triangle with `corners`, in `color`, as `stroke` draws.
    pub fn triangle(&mut self, corners: [[f32; 2]; 3], color: Color) {
        let mut quad = self.shape_quad(&corners, 0.0, color);
        let [x, y] = quad.pos;
        let [a, b, c] = corners;
        quad.flags = TRIANGLE;
        quad.bottom = [a[0] - x, a[1] - y, b[0] - x, b[1] - y];
        quad.texel = [c[0] - x, c[1] - y];
        self.quads.push(quad);
        self.blend.push(true);
        self.kinds.push(Kind::Shape);
    }

    /// The quad around `points`, `reach` beyond them and a pixel more for
    /// the antialiased edge, on whole pixels; `uv` runs over its pixels.
    fn shape_quad(&self, points: &[[f32; 2]], reach: f32, color: Color) -> Quad {
        let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in points {
            for i in 0..2 {
                low[i] = low[i].min(p[i]);
                high[i] = high[i].max(p[i]);
            }
        }
        let x = (low[0] - reach - 1.0).floor();
        let y = (low[1] - reach - 1.0).floor();
        let w = (high[0] + reach + 1.0).ceil() - x;
        let h = (high[1] + reach + 1.0).ceil() - y;
        Quad {
            pos: [x, y],
            size: [w, h],
            uv_x: [w, 0.0],
            uv_y: [0.0, h],
            color: color.linear(),
            ..Quad::default()
        }
    }

    /// The icon `files` – PNG or SVG, the file for its size in pixels
    /// (`IconFiles::file`) – scaled into a square of `size` points with
    /// its top left at `x`, `y`, on whole pixels, texel for pixel.
    #[cfg(feature = "icons")]
    pub fn image(&mut self, files: &IconFiles, x: f32, y: f32, size: u32) {
        self.images.push(Image {
            quad: self.quads.len(),
            files: files.clone(),
            size,
            x: x.round(),
            y: y.round(),
            within: None,
        });
        self.quads.push(Quad {
            color: [1.0; 4],
            flags: EXACT,
            ..Quad::default()
        });
        self.blend.push(true);
        self.kinds.push(Kind::Placed);
    }

    /// The same icon as `image` draws it in `size`, scaled into `rect`: for one that
    /// moves, which is not drawn anew at every size on its way.
    #[cfg(feature = "icons")]
    pub fn image_within(&mut self, files: &IconFiles, rect: Rect, size: u32) {
        self.image(files, rect.x, rect.y, size);
        if let (Some(image), Some(quad)) = (self.images.last_mut(), self.quads.last_mut()) {
            image.within = Some(rect);
            quad.flags = 0;
        }
    }

    /// `photo` filling `rect` with corners of `radius`: scaled to cover it,
    /// what is too much cut off at both sides alike.
    #[cfg(feature = "icons")]
    pub fn photo(&mut self, photo: &std::sync::Arc<Photo>, rect: Rect, radius: f32) {
        self.photos.push(PlacedPhoto {
            quad: self.quads.len(),
            photo: photo.clone(),
            rect,
            radius,
        });
        self.quads.push(Quad {
            color: [1.0; 4],
            flags: EXACT,
            ..Quad::default()
        });
        self.blend.push(true);
        self.kinds.push(Kind::Placed);
    }

    /// What was drawn since the scene had `start` quads (`len`) shows only
    /// inside `rect`: rows that scroll under the edge of their list.
    pub fn cut_since(&mut self, start: usize, rect: Rect) {
        if start < self.quads.len() {
            self.cuts.push((start..self.quads.len(), rect));
        }
    }

    /// The glyph `id` of a grid's font (a terminal's cell) with its pen at
    /// `x` and its baseline at `y`, in a cell filled with `on`: the grid knows
    /// it, where elsewhere the fills below are searched (`ground`). Light on
    /// dark it stays as strong as the GPU blends it, a quarter more than
    /// elsewhere (ADR 0027 §9).
    pub fn cell_glyph(&mut self, cells: &Cells, id: u32, at: [f32; 2], color: Color, on: Color) {
        let index = self.run(&cells.font, &cells.face);
        self.glyph(index, id, at[0], at[1], color);
        if let Some(glyph) = self.glyphs.last_mut() {
            glyph.on = Some(on);
        }
    }

    /// The index of the run of `font` in `face`, new if it is.
    fn run(&mut self, font: &FontData, face: &Face) -> usize {
        match self.runs.iter().position(|(_, f)| f == face) {
            Some(i) => i,
            None => {
                self.runs.push((font.clone(), face.clone()));
                self.runs.len() - 1
            }
        }
    }

    fn glyph(&mut self, run: usize, id: u32, x: f32, y: f32, color: Color) {
        self.glyphs.push(Glyph {
            quad: self.quads.len(),
            run,
            id,
            x,
            // Baselines on whole pixels, where hinting put the stems.
            y: y.round(),
            within: None,
            on: None,
        });
        self.quads.push(Quad {
            color: color.linear(),
            flags: MASK | EXACT,
            ..Quad::default()
        });
        self.blend.push(true);
        self.kinds.push(Kind::Placed);
    }

    /// `other`'s quads after (above) this scene's, moved down by `dy`, a
    /// whole number of points: baselines stay on whole points.
    pub fn append(&mut self, other: &Scene, dy: f32) {
        let (quads, runs) = (self.quads.len(), self.runs.len());
        // A rounded quad's rectangle moves with it.
        self.quads.extend(other.quads.iter().map(|q| Quad {
            pos: [q.pos[0], q.pos[1] + dy],
            clip: [q.clip[0], q.clip[1] + dy, q.clip[2], q.clip[3]],
            ..*q
        }));
        self.blend.extend_from_slice(&other.blend);
        self.kinds.extend_from_slice(&other.kinds);
        self.runs.extend(other.runs.iter().cloned());
        self.glyphs.extend(other.glyphs.iter().map(|g| Glyph {
            quad: g.quad + quads,
            run: g.run + runs,
            id: g.id,
            x: g.x,
            y: g.y + dy,
            within: g.within,
            on: g.on,
        }));
        #[cfg(feature = "icons")]
        self.symbols.extend(other.symbols.iter().map(|s| Symbol {
            quad: s.quad + quads,
            name: s.name.clone(),
            size: s.size,
            x: s.x,
            y: s.y + dy,
            within: s.within.map(|r| Rect { y: r.y + dy, ..r }),
        }));
        #[cfg(feature = "icons")]
        self.images.extend(other.images.iter().map(|i| Image {
            quad: i.quad + quads,
            files: i.files.clone(),
            size: i.size,
            x: i.x,
            y: i.y + dy,
            within: i.within.map(|r| Rect { y: r.y + dy, ..r }),
        }));
        #[cfg(feature = "icons")]
        self.photos.extend(other.photos.iter().map(|p| PlacedPhoto {
            quad: p.quad + quads,
            photo: p.photo.clone(),
            rect: Rect {
                y: p.rect.y + dy,
                ..p.rect
            },
            radius: p.radius,
        }));
        self.cuts.extend(other.cuts.iter().map(|(range, rect)| {
            (
                range.start + quads..range.end + quads,
                Rect {
                    y: rect.y + dy,
                    ..*rect
                },
            )
        }));
    }

    pub fn len(&self) -> usize {
        self.quads.len()
    }

    /// What was drawn since the scene had `start` quads (`len`), faded to
    /// `alpha`: each quad's colour – premultiplied, all four channels – and
    /// a gradient's second, a multiplication each, as the module's content
    /// fades by its palette. Overlapping quads fade each on its own, not as
    /// one layer: no further pass.
    pub fn fade_since(&mut self, start: usize, alpha: f32) {
        let alpha = alpha.clamp(0.0, 1.0);
        if alpha >= 1.0 {
            return;
        }
        let start = start.min(self.quads.len());
        for (quad, blend) in self.quads[start..].iter_mut().zip(&mut self.blend[start..]) {
            // A clearing quad (`clear`) shows nothing and stays as it is.
            if quad.color[3] == 0.0 && !*blend {
                continue;
            }
            quad.color = quad.color.map(|c| c * alpha);
            if quad.flags & GRADIENT != 0 {
                quad.bottom = quad.bottom.map(|c| c * alpha);
            }
            *blend = true;
        }
    }

    /// Per quad: drawn with blending.
    pub fn blend(&self) -> &[bool] {
        &self.blend
    }

    /// Glyphs and symbols to place: the scene needs the atlas.
    pub fn has_glyphs(&self) -> bool {
        #[cfg(feature = "icons")]
        if !self.symbols.is_empty() {
            return true;
        }
        !self.glyphs.is_empty()
    }

    /// Images to place: the scene needs the colour atlas.
    #[cfg(feature = "icons")]
    pub fn has_images(&self) -> bool {
        !self.images.is_empty() || !self.photos.is_empty()
    }

    /// The scene's quads in pixels at `scale` (pixels per point), with
    /// its glyphs, symbols and images placed in `glyphs`' atlases –
    /// rasterized where new, at their size there – which lie at `atlases`
    /// in the texture array. A full atlas starts over once; None if the
    /// scene's do not fit even then.
    pub fn quads(&self, glyphs: &mut Glyphs, atlases: Atlases, scale: f32) -> Option<Vec<Quad>> {
        let mut quads = self.quads.clone();
        self.ground(&mut quads);
        // At 1 the quads are pixels as they are: nothing is snapped anew.
        if scale != 1.0 {
            for (quad, kind) in quads.iter_mut().zip(&self.kinds) {
                *quad = scaled(*quad, *kind, scale);
            }
        }
        #[cfg(feature = "icons")]
        let pictures = self.has_images();
        #[cfg(not(feature = "icons"))]
        let pictures = false;
        if !self.has_glyphs() && !pictures {
            self.cut(&mut quads, scale);
            return Some(quads);
        }
        let mut emptied = false;
        loop {
            match self.place(glyphs, &mut quads, atlases, scale) {
                Ok(()) => {
                    self.cut(&mut quads, scale);
                    return Some(quads);
                }
                Err(Full) if !emptied => {
                    debug!("the glyph atlas is full: starting over");
                    glyphs.clear();
                    emptied = true;
                }
                // The scene alone is more than it holds.
                Err(Full) if glyphs.grow() => {}
                Err(Full) => return None,
            }
        }
    }

    /// Tells each glyph and symbol what it lies on (`MASK`): the fills below
    /// its pen or its middle. Shadows, rings and images count for nothing.
    fn ground(&self, quads: &mut [Quad]) {
        let luminance = |[r, g, b, _]: [f32; 4]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let mut placed: Vec<(usize, [f32; 2])> = Vec::new();
        for g in &self.glyphs {
            if let Some(on) = g.on {
                let (on, quad) = (on.linear(), &mut quads[g.quad]);
                let below = luminance(on) / on[3].max(1e-6);
                if luminance(quad.color) <= below {
                    quad.bottom = [encoded(below), on[3], 0.0, 0.0];
                }
                continue;
            }
            // A little up and right from its pen, where its ink is.
            let size = f32::from_bits(self.runs[g.run].1.size);
            placed.push((g.quad, [g.x + size * 0.25, g.y - size * 0.25]));
        }
        #[cfg(feature = "icons")]
        placed.extend(self.symbols.iter().map(|s| {
            let half = s.size as f32 / 2.0;
            (s.quad, [s.x + half, s.y + half])
        }));
        placed.sort_unstable_by_key(|(quad, ..)| *quad);
        // The fills so far, back to front, by the bands of the height they
        // reach: a terminal has thousands, and few of them at a glyph's.
        const BAND: f32 = 32.0;
        let band = |y: f32| (y.max(0.0) / BAND) as usize;
        let ends = placed.iter().map(|(_, at)| band(at[1]) + 1).max();
        let mut fills: Vec<Vec<usize>> = vec![Vec::new(); ends.unwrap_or(0)];
        let mut next = 0;
        for (i, at) in placed {
            for q in (next..i).filter(|&q| quads[q].flags & (SOLID | RING) == SOLID) {
                let (top, high) = (quads[q].pos[1], quads[q].size[1]);
                for fills in fills.iter_mut().take(band(top + high) + 1).skip(band(top)) {
                    fills.push(q);
                }
            }
            next = i;
            let mut light = [0.0; 4];
            for &f in fills[band(at[1])].iter().rev() {
                let fill = &quads[f];
                let inside = |axis: usize| {
                    let from = fill.pos[axis];
                    (from..from + fill.size[axis]).contains(&at[axis])
                };
                if !inside(0) || !inside(1) {
                    continue;
                }
                let mut color = fill.color;
                if fill.flags & GRADIENT != 0 {
                    let down = ((at[1] - fill.clip[1]) / fill.clip[3].max(1.0)).clamp(0.0, 1.0);
                    for (c, bottom) in color.iter_mut().zip(fill.bottom) {
                        *c += (bottom - *c) * down;
                    }
                }
                let left = 1.0 - light[3];
                for (l, c) in light.iter_mut().zip(color) {
                    *l += left * c;
                }
                // Nothing shows through it, or nothing is left below.
                if !self.blend[f] || light[3] > 0.999 {
                    break;
                }
            }
            let a = light[3];
            quads[i].bottom = [encoded(luminance(light) / a.max(1e-6)), a, 0.0, 0.0];
        }
    }

    /// The cuts (`cut_since`), on whole pixels.
    fn cut(&self, quads: &mut [Quad], scale: f32) {
        for (range, rect) in &self.cuts {
            let at = |v: f32| (v * scale).round();
            let (x, y) = (at(rect.x), at(rect.y));
            let to = [x, y, at(rect.x + rect.w) - x, at(rect.y + rect.h) - y];
            for quad in &mut quads[range.clone()] {
                cut_to(quad, to);
            }
        }
    }

    fn place(
        &self,
        glyphs: &mut Glyphs,
        quads: &mut [Quad],
        atlases: Atlases,
        scale: f32,
    ) -> Result<(), Full> {
        let texel = 1.0 / ATLAS_SIZE as f32;
        // Each face at its size in pixels.
        let faces: Vec<FaceId> = self
            .runs
            .iter()
            .map(|(font, face)| {
                let size = (f32::from_bits(face.size) * scale).to_bits();
                glyphs.face(
                    font,
                    &Face {
                        size,
                        ..face.clone()
                    },
                )
            })
            .collect();
        for glyph in &self.glyphs {
            let (placed, whole) = glyphs.get(faces[glyph.run], glyph.id, glyph.x * scale)?;
            let quad = &mut quads[glyph.quad];
            let (w, h) = (placed.w as f32, placed.h as f32);
            // The baseline on a whole pixel, where hinting put the stems.
            let baseline = if scale == 1.0 {
                glyph.y
            } else {
                (glyph.y * scale).round()
            };
            quad.pos = [(whole + placed.left) as f32, baseline + placed.top as f32];
            // Without ink: nothing covered.
            quad.size = [w, h];
            quad.uv = [placed.x as f32, placed.y as f32];
            quad.uv_x = [w, 0.0];
            quad.uv_y = [0.0, h];
            quad.texel = [texel, texel];
            quad.texture = atlases.coverage;
            // Cut at a strip's edges, on whole pixels: the atlas holds the
            // glyph pixel for pixel, so its texture is cut alike.
            if let Some((left, right)) = glyph.within {
                let (left, right) = ((left * scale).round(), (right * scale).round());
                let (start, width) = cut(quad.pos[0], w, left, right);
                quad.pos[0] += start;
                quad.uv[0] += start;
                quad.size[0] = width;
                quad.uv_x = [width, 0.0];
            }
        }
        #[cfg(feature = "icons")]
        self.place_icons(glyphs, quads, atlases, scale)?;
        Ok(())
    }

    /// `place` for the symbols and images.
    #[cfg(feature = "icons")]
    fn place_icons(
        &self,
        glyphs: &mut Glyphs,
        quads: &mut [Quad],
        atlases: Atlases,
        scale: f32,
    ) -> Result<(), Full> {
        let slot = atlases.coverage;
        let texel = 1.0 / ATLAS_SIZE as f32;
        // A square of `size` points at `x`, `y` in whole pixels.
        let pixels = |size: u32, x: f32, y: f32| -> (u32, [f32; 2]) {
            if scale == 1.0 {
                (size, [x, y])
            } else {
                (
                    (size as f32 * scale).round() as u32,
                    [(x * scale).round(), (y * scale).round()],
                )
            }
        };
        for symbol in &self.symbols {
            let (size, at) = pixels(symbol.size, symbol.x, symbol.y);
            let placed = glyphs.symbol(&symbol.name, size)?;
            let quad = &mut quads[symbol.quad];
            let (w, h) = (placed.w as f32, placed.h as f32);
            quad.pos = at;
            quad.size = [w, h];
            quad.uv = [placed.x as f32, placed.y as f32];
            quad.uv_x = [w, 0.0];
            quad.uv_y = [0.0, h];
            if let Some(r) = symbol.within {
                scaled_into(quad, r, scale);
            }
            quad.texel = [texel, texel];
            quad.texture = slot;
        }
        let texel = 1.0 / glyphs.colour_size() as f32;
        for image in &self.images {
            // Without a colour atlas: empty, nothing drawn.
            let Some(slot) = atlases.colour else {
                continue;
            };
            let (size, at) = pixels(image.size, image.x, image.y);
            let Some(path) = image.files.file(size) else {
                continue;
            };
            let placed = glyphs.image(path, size)?;
            let quad = &mut quads[image.quad];
            let (w, h) = (placed.w as f32, placed.h as f32);
            quad.pos = at;
            quad.size = [w, h];
            quad.uv = [placed.x as f32, placed.y as f32];
            quad.uv_x = [w, 0.0];
            quad.uv_y = [0.0, h];
            if let Some(r) = image.within {
                scaled_into(quad, r, scale);
            }
            quad.texel = [texel, texel];
            quad.texture = slot;
        }
        for placed in &self.photos {
            let Some(slot) = atlases.colour else {
                continue;
            };
            let at = |v: f32| (v * scale).round();
            let r = placed.rect;
            let (x, y) = (at(r.x), at(r.y));
            let (w, h) = (at(r.x + r.w) - x, at(r.y + r.h) - y);
            let texels = glyphs.photo(&placed.photo, w as u32, h as u32)?;
            let quad = &mut quads[placed.quad];
            quad.pos = [x, y];
            quad.size = [texels.w as f32, texels.h as f32];
            quad.uv = [texels.x as f32, texels.y as f32];
            quad.uv_x = [quad.size[0], 0.0];
            quad.uv_y = [0.0, quad.size[1]];
            quad.texel = [texel, texel];
            quad.texture = slot;
            quad.clip = [x, y, w, h];
            quad.radius = placed.radius * scale;
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.quads.is_empty()
    }
}

/// `quad`, placed pixel for pixel, shows its texture in `rect` instead: from the middle of
/// its first texel to that of its last, none of what lies beside it in the atlas.
#[cfg(feature = "icons")]
fn scaled_into(quad: &mut Quad, rect: Rect, scale: f32) {
    quad.pos = [rect.x * scale, rect.y * scale];
    quad.size = [rect.w * scale, rect.h * scale];
    quad.uv = quad.uv.map(|at| at + 0.5);
    quad.uv_x[0] -= 1.0;
    quad.uv_y[1] -= 1.0;
}

/// `quad`, a `kind` of the scene's in points, in pixels at `scale`.
fn scaled(quad: Quad, kind: Kind, scale: f32) -> Quad {
    // From `from` to `from + length`, each end on a whole pixel.
    let snap = |from: f32, length: f32| {
        let start = (from * scale).round();
        (start, (((from + length) * scale).round() - start))
    };
    match kind {
        Kind::Rect => {
            let (x, w) = snap(quad.pos[0], quad.size[0]);
            let (y, h) = snap(quad.pos[1], quad.size[1]);
            let (cx, cw) = snap(quad.clip[0], quad.clip[2]);
            let (cy, ch) = snap(quad.clip[1], quad.clip[3]);
            let mut bottom = quad.bottom;
            if quad.flags & RING != 0 {
                bottom[0] *= scale;
            }
            // A shadow's caster above is a rectangle too, as is `clip`.
            if quad.flags & SHADOW != 0 {
                let (bx, bw) = snap(bottom[0], bottom[2]);
                let (by, bh) = snap(bottom[1], bottom[3]);
                bottom = [bx, by, bw, bh];
            }
            Quad {
                pos: [x, y],
                size: [w, h],
                clip: [cx, cy, cw, ch],
                radius: quad.radius * scale,
                sigma: quad.sigma * scale,
                bottom,
                ..quad
            }
        }
        Kind::Circle => {
            let clip = quad.clip.map(|v| v * scale);
            let at = |low: f32, length: f32| {
                let start = (low - 1.0).floor();
                (start, (low + length + 1.0).ceil() - start)
            };
            let (x, w) = at(clip[0], clip[2]);
            let (y, h) = at(clip[1], clip[3]);
            Quad {
                pos: [x, y],
                size: [w, h],
                uv_x: [w, 0.0],
                uv_y: [0.0, h],
                clip,
                radius: quad.radius * scale,
                ..quad
            }
        }
        Kind::Shape => {
            // Its points on the screen, scaled; the quad around them anew,
            // as `shape_quad` makes it.
            let [px, py] = quad.pos;
            let triangle = quad.flags & TRIANGLE != 0;
            let mut points = vec![
                [quad.bottom[0] + px, quad.bottom[1] + py],
                [quad.bottom[2] + px, quad.bottom[3] + py],
            ];
            if triangle {
                points.push([quad.texel[0] + px, quad.texel[1] + py]);
            }
            for p in &mut points {
                *p = [p[0] * scale, p[1] * scale];
            }
            let reach = if triangle {
                0.0
            } else {
                (quad.radius + quad.sigma) * scale
            };
            let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
            for p in &points {
                for i in 0..2 {
                    low[i] = low[i].min(p[i]);
                    high[i] = high[i].max(p[i]);
                }
            }
            let x = (low[0] - reach - 1.0).floor();
            let y = (low[1] - reach - 1.0).floor();
            let w = (high[0] + reach + 1.0).ceil() - x;
            let h = (high[1] + reach + 1.0).ceil() - y;
            let rel = |p: [f32; 2]| [p[0] - x, p[1] - y];
            let (a, b) = (rel(points[0]), rel(points[1]));
            Quad {
                pos: [x, y],
                size: [w, h],
                uv_x: [w, 0.0],
                uv_y: [0.0, h],
                bottom: [a[0], a[1], b[0], b[1]],
                texel: if triangle { rel(points[2]) } else { quad.texel },
                radius: quad.radius * scale,
                sigma: quad.sigma * scale,
                ..quad
            }
        }
        // Placed in pixels by `place`.
        Kind::Placed => quad,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strip_cuts_its_glyphs_and_fades_them_at_its_edges() {
        // Inside, cut at either edge, beyond either.
        assert_eq!(cut(10.0, 8.0, 0.0, 100.0), (0.0, 8.0));
        assert_eq!(cut(10.0, 8.0, 14.0, 100.0), (4.0, 4.0));
        assert_eq!(cut(10.0, 8.0, 0.0, 15.0), (0.0, 5.0));
        assert_eq!(cut(10.0, 8.0, 12.0, 15.0), (2.0, 3.0));
        assert_eq!(cut(10.0, 8.0, 20.0, 100.0).1, 0.0);
        assert_eq!(cut(10.0, 8.0, 0.0, 9.0).1, 0.0);
        let strip = Strip {
            left: 0.0,
            right: 100.0,
            fade_left: 0.0,
            fade_right: 10.0,
        };
        assert_eq!(strip.shows(50.0), 1.0);
        assert_eq!(strip.shows(95.0), 0.5);
        assert_eq!(strip.shows(100.0), 0.0);
        // Without a fade, whole up to the edge.
        assert_eq!(strip.shows(0.0), 1.0);
        assert_eq!(strip.shows(-1.0), 0.0);
    }

    #[cfg(feature = "icons")]
    #[test]
    fn a_glyph_knows_what_it_lies_on() {
        let at = |x, y, w, h| Rect { x, y, w, h };
        let mut scene = Scene::new();
        scene.clear(at(0.0, 0.0, 400.0, 100.0));
        let mut ground = |draw: &dyn Fn(&mut Scene)| {
            draw(&mut scene);
            // As a glyph, but without the fonts.
            scene.symbol("wifi-high", 210.0, 40.0, 20, Color::rgb(0));
            let mut quads = scene.quads.clone();
            scene.ground(&mut quads);
            let last = quads.last().expect("the symbol");
            (last.bottom[0], last.bottom[1])
        };
        // On glass there is none: the compositor blends it.
        assert_eq!(ground(&|_| ()).1, 0.0);
        // A fill beside it changes nothing, nor does one above or a ring.
        assert_eq!(
            ground(&|s| s.fill(at(0.0, 0.0, 200.0, 100.0), Color::rgb(0))).1,
            0.0
        );
        let white = Color::rgb(0xffffff);
        let ring = ground(&|s| s.ring(at(200.0, 0.0, 200.0, 100.0), 8.0, 1.0, white));
        assert_eq!(ring.1, 0.0);
        let (light, opacity) = ground(&|s| s.rounded(at(200.0, 0.0, 200.0, 100.0), 8.0, white));
        assert!(
            (light - 1.0).abs() < 1e-3 && opacity == 1.0,
            "{light} {opacity}"
        );
        // Half black over it: half the light, still nothing shows through.
        let half = Color {
            a: 0x80,
            ..Color::rgb(0)
        };
        let (light, opacity) = ground(&|s| s.fill(at(200.0, 0.0, 200.0, 100.0), half));
        assert!(
            (light - 0.735).abs() < 5e-3 && opacity > 0.999,
            "{light} {opacity}"
        );
        // Cleared again.
        assert_eq!(ground(&|s| s.clear(at(200.0, 0.0, 200.0, 100.0))).1, 0.0);
    }

    /// A grid names what its cells are filled with: the same as the search
    /// finds, but for light on dark, which stays as strong as it is.
    #[test]
    fn a_cells_glyph_lies_on_what_the_grid_says() {
        let face = |size: f32| Face {
            blob: 0,
            index: 0,
            size: size.to_bits(),
            coords: Vec::new(),
        };
        let font = FontData::new(Vec::new().into(), 0);
        let cells = Cells {
            font: font.clone(),
            face: face(14.0),
            glyphs: Default::default(),
            width: 8.0,
            height: 18.0,
            baseline: 14.0,
        };
        let cell = Rect {
            x: 0.0,
            y: 0.0,
            w: 8.0,
            h: 18.0,
        };
        for (ink, on, stays) in [
            (0x000000, 0xffffff, false),
            (0x1e1e1e, 0xc0bfbc, false),
            (0x808080, 0x808080, false),
            (0xffffff, 0x1e1e1e, true),
        ] {
            let (ink, on) = (Color::rgb(ink), Color::rgb(on));
            let mut scene = Scene::new();
            scene.fill(cell, on);
            let run = scene.run(&font, &cells.face);
            scene.glyph(run, 1, 0.0, 14.0, ink);
            scene.cell_glyph(&cells, 1, [0.0, 14.0], ink, on);
            let mut quads = scene.quads.clone();
            scene.ground(&mut quads);
            let searched = quads[1].bottom;
            assert_eq!(searched[1], 1.0);
            let wanted = if stays { [0.0; 4] } else { searched };
            assert_eq!(quads[2].bottom, wanted, "{ink:?} on {on:?}");
        }
    }

    #[test]
    fn a_cut_quad_keeps_its_texels_and_its_corners() {
        let whole = Quad {
            pos: [10.0, 20.0],
            size: [40.0, 30.0],
            uv: [100.0, 200.0],
            uv_x: [40.0, 0.0],
            uv_y: [0.0, 30.0],
            clip: [10.0, 20.0, 40.0, 30.0],
            ..Quad::default()
        };
        let mut cut = whole;
        cut_to(&mut cut, [0.0, 25.0, 35.0, 100.0]);
        assert_eq!((cut.pos, cut.size), ([10.0, 25.0], [25.0, 25.0]));
        assert_eq!((cut.uv, cut.uv_x[0]), ([100.0, 205.0], 25.0));
        assert_eq!((cut.uv_y[1], cut.clip), (25.0, whole.clip));
        // Inside it stays as it is; beside, nothing is left.
        let mut inside = whole;
        cut_to(&mut inside, [0.0, 0.0, 100.0, 100.0]);
        assert_eq!(inside, whole);
        let mut beside = whole;
        cut_to(&mut beside, [0.0, 60.0, 100.0, 10.0]);
        assert_eq!(beside.size[1], 0.0);
    }

    #[test]
    fn a_cut_goes_with_the_scene_it_is_in() {
        let mut rows = Scene::new();
        let start = rows.len();
        let at = |y, h| Rect {
            x: 0.0,
            y,
            w: 10.0,
            h,
        };
        rows.fill(at(0.0, 20.0), Color::rgb(0));
        rows.cut_since(start, at(5.0, 10.0));
        let mut window = Scene::new();
        window.fill(at(0.0, 50.0), Color::rgb(0xffffff));
        window.append(&rows, 30.0);
        let quads = window
            .quads(&mut Glyphs::new(), Atlases::default(), 2.0)
            .expect("fits");
        assert_eq!((quads[0].pos[1], quads[0].size[1]), (0.0, 100.0));
        assert_eq!((quads[1].pos[1], quads[1].size[1]), (70.0, 20.0));
    }

    #[test]
    fn srgb_decodes_as_the_standard_says() {
        assert_eq!(decode(0), 0.0);
        assert_eq!(decode(255), 1.0);
        // The linear part ends at 10/255; 0.5 in sRGB is 21.4 % of the light.
        assert!((decode(10) - 10.0 / 255.0 / 12.92).abs() < 1e-7);
        assert!((decode(128) - 0.2158605).abs() < 1e-6);
    }

    #[test]
    fn colours_are_premultiplied_in_linear_light() {
        assert_eq!(Color::rgb(0xffffff).linear(), [1.0, 1.0, 1.0, 1.0]);
        let half = Color {
            a: 0x80,
            ..Color::rgb(0xff0000)
        };
        let [r, g, b, a] = half.linear();
        assert!((a - 128.0 / 255.0).abs() < 1e-7);
        assert_eq!((r, g, b), (a, 0.0, 0.0));
    }

    #[test]
    fn an_appended_scene_moves_down_with_its_glyphs() {
        let rect = Rect {
            x: 1.0,
            y: 2.0,
            w: 3.0,
            h: 4.0,
        };
        let mut below = Scene::new();
        below.fill(rect, Color::rgb(0x202020));
        below.glyph(0, 1, 5.0, 6.0, Color::rgb(0xffffff));
        let mut scene = Scene::new();
        scene.fill(rect, Color::rgb(0x101010));
        scene.append(&below, 32.0);
        assert_eq!(scene.len(), 3);
        assert_eq!(scene.quads[1].pos, [1.0, 34.0]);
        assert_eq!(scene.blend, [false, false, true]);
        let glyph = &scene.glyphs[0];
        assert_eq!((glyph.quad, glyph.x, glyph.y), (2, 5.0, 38.0));
    }

    #[test]
    fn a_shape_lies_in_its_quads_pixels_and_moves_with_it() {
        let mut marks = Scene::new();
        marks.stroke([10.5, 20.0], [16.5, 20.0], 1.0, Cap::Square, Color::rgb(0));
        marks.triangle([[3.0, 3.0], [8.0, 3.0], [3.0, 8.0]], Color::rgb(0));
        let stroke = marks.quads[0];
        // Half a pixel past each end and a pixel for the edge, on whole
        // pixels; its ends counted from the quad's top left.
        assert_eq!((stroke.pos, stroke.size), ([8.0, 18.0], [11.0, 4.0]));
        assert_eq!(
            (stroke.uv, stroke.uv_x, stroke.uv_y),
            ([0.0; 2], [11.0, 0.0], [0.0, 4.0])
        );
        assert_eq!(stroke.bottom, [2.5, 2.0, 8.5, 2.0]);
        assert_eq!(
            (stroke.flags, stroke.radius, stroke.sigma),
            (STROKE, 0.5, 0.5)
        );
        let triangle = marks.quads[1];
        assert_eq!((triangle.pos, triangle.size), ([2.0, 2.0], [7.0, 7.0]));
        assert_eq!(
            (triangle.bottom, triangle.texel),
            ([1.0, 1.0, 6.0, 1.0], [1.0, 6.0])
        );
        assert_eq!(marks.blend, [true, true]);
        let mut scene = Scene::new();
        scene.append(&marks, 32.0);
        assert_eq!(scene.quads[0].pos, [8.0, 50.0]);
        assert_eq!(scene.quads[0].bottom, stroke.bottom);
    }

    #[test]
    fn a_circle_off_the_pixel_grid_keeps_its_edge_in_its_quad() {
        let mut scene = Scene::new();
        scene.circle([16.0, 16.0], 6.25, Color::rgb(0));
        let quad = scene.quads[0];
        // The pixel from 9 to 10 is partly covered: in the quad.
        assert_eq!((quad.pos, quad.size), ([8.0, 8.0], [16.0, 16.0]));
        assert_eq!(quad.clip, [9.75, 9.75, 12.5, 12.5]);
        assert_eq!((quad.flags, quad.radius), (SOLID, 6.25));
    }

    #[test]
    fn at_a_scale_edges_land_on_pixels_and_shapes_stay_exact() {
        let mut scene = Scene::new();
        let rect = Rect {
            x: 1.0,
            y: 3.0,
            w: 3.0,
            h: 5.0,
        };
        scene.rounded(rect, 8.0, Color::rgb(0));
        scene.ring(rect, 8.0, 1.0, Color::rgb(0));
        scene.circle([16.0, 16.0], 6.0, Color::rgb(0));
        scene.stroke([10.0, 20.0], [16.0, 20.0], 1.0, Cap::Butt, Color::rgb(0));
        let quads = scene
            .quads(&mut Glyphs::new(), Atlases::default(), 1.5)
            .unwrap();
        // 1.5..6 and 4.5..12 rounded at each edge: 2..6, 5..12.
        assert_eq!((quads[0].pos, quads[0].size), ([2.0, 5.0], [4.0, 7.0]));
        assert_eq!(quads[0].clip, [2.0, 5.0, 4.0, 7.0]);
        assert_eq!(quads[0].radius, 12.0);
        assert_eq!(quads[1].bottom[0], 1.5);
        // The disc exact, around 24, 24 with 9; its quad a pixel beyond.
        assert_eq!(quads[2].clip, [15.0, 15.0, 18.0, 18.0]);
        assert_eq!((quads[2].pos, quads[2].size), ([14.0, 14.0], [20.0, 20.0]));
        // The stroke from 15, 30 to 24, 30, 0.75 to each side, and a
        // pixel beyond for its edge: 13.25 to 25.75 across.
        let s = quads[3];
        assert_eq!((s.pos, s.size), ([13.0, 28.0], [13.0, 4.0]));
        assert_eq!(s.bottom, [2.0, 2.0, 11.0, 2.0]);
        assert_eq!((s.radius, s.uv_x, s.uv_y), (0.75, [13.0, 0.0], [0.0, 4.0]));
    }

    #[test]
    fn at_one_nothing_moves() {
        let mut scene = Scene::new();
        scene.fill(
            Rect {
                x: 0.5,
                y: 0.25,
                w: 3.0,
                h: 2.0,
            },
            Color::rgb(0),
        );
        scene.circle([3.3, 4.4], 2.2, Color::rgb(0));
        let quads = scene
            .quads(&mut Glyphs::new(), Atlases::default(), 1.0)
            .unwrap();
        assert_eq!(quads, scene.quads);
    }

    #[test]
    fn only_translucent_fills_blend() {
        let mut scene = Scene::new();
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
        };
        scene.fill(rect, Color::rgb(0x202020));
        scene.fill(
            rect,
            Color {
                a: 0x40,
                ..Color::rgb(0x202020)
            },
        );
        assert_eq!(scene.blend, [false, true]);
        assert_eq!(scene.quads[0].flags, SOLID);
    }

    #[test]
    fn clearing_overwrites_and_rounded_rects_keep_their_corners_when_moved() {
        let rect = Rect {
            x: 2.0,
            y: 3.0,
            w: 40.0,
            h: 20.0,
        };
        let mut panel = Scene::new();
        panel.clear(rect);
        panel.rounded(rect, 8.0, Color::rgb(0xf5f5f5));
        assert!(!panel.covers((42.0, 23.0)));
        let all = Rect {
            x: 0.0,
            y: 0.0,
            w: 42.0,
            h: 23.0,
        };
        let mut ground = Scene::new();
        ground.rounded(all, 8.0, Color::rgb(0xf5f5f5));
        assert!(!ground.covers((42.0, 23.0)));
        ground.clear(all);
        assert!(ground.covers((42.0, 23.0)) && !ground.covers((42.0, 24.0)));
        // Transparent, written as it is; the rounded one blends its edge.
        assert_eq!(panel.blend, [false, true]);
        assert_eq!(panel.quads[0].color, [0.0; 4]);
        let mut scene = Scene::new();
        scene.append(&panel, 28.0);
        let moved = &scene.quads[1];
        assert_eq!(moved.pos, [2.0, 31.0]);
        assert_eq!(moved.clip, [2.0, 31.0, 40.0, 20.0]);
        assert_eq!(moved.radius, 8.0);
    }
}

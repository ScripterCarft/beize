//! Symbols and images (feature `icons`): Phosphor's SVGs, rasterized by
//! resvg once per size into the glyph atlas, and apps' icons, PNG or SVG,
//! in a colour atlas of their own (ADR 0028 §8). Beize UI and its apps draw
//! them; the compositor does not – its title bars are text and shapes – so
//! it is built without them, and without resvg.

use std::collections::HashMap;
use std::path::{Path as FilePath, PathBuf};

use resvg::{tiny_skia, usvg};
use tracing::warn;

use super::{Atlas, Full, Glyphs, Placed};
use crate::draw::decode;

/// Beize's symbols, one SVG each by name (recipes/phosphor-icons.toml).
const SYMBOLS: &str = "/usr/share/beize/symbols";

/// The colour atlas' side in texels: 1 MiB at 4 bytes a texel, room for a
/// hundred icons of the dock's size. A scene that needs more – photos –
/// doubles it (`Glyphs::grow`), to 16 MiB at most.
pub const COLOUR_ATLAS_SIZE: u32 = 512;
const LARGEST: u32 = 2048;
/// The largest image file read: an icon's PNG at hicolor's largest size,
/// 512 px, has well under 1 MiB.
const IMAGE_BYTES: u64 = 4 << 20;

/// The symbols in the glyph atlas, and the images in the colour atlas.
pub(super) struct Icons {
    /// Symbols by name and size in pixels.
    symbols: HashMap<(String, u32), Placed>,
    /// Images in colour by file and size, their atlas and what it lacks.
    images: HashMap<(PathBuf, u32), Placed>,
    /// Photos by their number and size in pixels.
    photos: HashMap<(u64, u32, u32), Placed>,
    pub(super) colour: Atlas,
    colour_uploads: Vec<(Placed, Vec<u8>)>,
}

impl Icons {
    pub(super) fn new(size: u32) -> Icons {
        Icons {
            symbols: HashMap::new(),
            images: HashMap::new(),
            photos: HashMap::new(),
            colour: Atlas::new(size),
            colour_uploads: Vec::new(),
        }
    }
}

/// A picture in memory, to be drawn at any size (`Scene::photo`): a
/// thumbnail, made by whoever read the file.
pub struct Photo {
    /// Its own among all photos of the program: what the atlas knows it by.
    number: u64,
    pixels: tiny_skia::Pixmap,
}

impl Photo {
    /// Of `w` × `h` pixels as files hold them: red, green, blue, alpha, not
    /// premultiplied. None if there are not that many.
    pub fn new(w: u32, h: u32, mut rgba: Vec<u8>) -> Option<Photo> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        for pixel in rgba.as_chunks_mut::<4>().0 {
            let [r, g, b, a] = *pixel;
            let p = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
            *pixel = [p.red(), p.green(), p.blue(), p.alpha()];
        }
        let size = tiny_skia::IntSize::from_wh(w, h)?;
        Some(Photo {
            number: NUMBER.fetch_add(1, Ordering::Relaxed),
            pixels: tiny_skia::Pixmap::from_vec(rgba, size)?,
        })
    }

    /// Of a PNG or an SVG (`svg`) as the file holds it, an SVG drawn to
    /// `side` pixels at its longer one.
    pub fn read(data: &[u8], svg: bool, side: u32) -> Result<Photo, String> {
        let pixels = if svg {
            let tree = usvg::Tree::from_data(data, &usvg::Options::default())
                .map_err(|e| e.to_string())?;
            let (w, h) = (tree.size().width(), tree.size().height());
            let scale = side as f32 / w.max(h);
            let whole = |v: f32| ((v * scale).round() as u32).max(1);
            let mut pixels = tiny_skia::Pixmap::new(whole(w), whole(h)).ok_or("an empty size")?;
            let at = tiny_skia::Transform::from_scale(scale, scale);
            resvg::render(&tree, at, &mut pixels.as_mut());
            pixels
        } else {
            tiny_skia::Pixmap::decode_png(data).map_err(|e| e.to_string())?
        };
        let (w, h) = (pixels.width(), pixels.height());
        let rgba = pixels
            .pixels()
            .iter()
            .flat_map(|p| {
                let c = p.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect();
        Photo::new(w, h, rgba).ok_or_else(|| "an empty size".to_owned())
    }

    /// No larger than a thumbnail needs, `side` pixels at its shorter side:
    /// what is kept while its folder shows. Of a strip its middle, twice as
    /// long as wide: a tile shows no more, and whole one of 65535 pixels
    /// would take 150 MB.
    pub fn smaller(mut self, side: u32) -> Photo {
        let (w, h) = self.size();
        let (to_w, to_h) = (w.min(h.saturating_mul(2)), h.min(w.saturating_mul(2)));
        if (to_w, to_h) != (w, h)
            && let (Ok(x), Ok(y)) = (((w - to_w) / 2).try_into(), ((h - to_h) / 2).try_into())
            && let Some(middle) = tiny_skia::IntRect::from_xywh(x, y, to_w, to_h)
            && let Some(cut) = self.pixels.as_ref().clone_rect(middle)
        {
            self.pixels = cut;
        }
        self.pixels = halved_to(self.pixels, side);
        self
    }

    pub fn size(&self) -> (u32, u32) {
        (self.pixels.width(), self.pixels.height())
    }

    /// Its texels covering `w` × `h` pixels.
    fn covering(&self, w: u32, h: u32) -> Option<Vec<u8>> {
        let scale = |image: &tiny_skia::Pixmap| {
            (w as f32 / image.width() as f32).max(h as f32 / image.height() as f32)
        };
        let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
        let image = halved_to(self.pixels.clone(), w.max(h));
        let by = scale(&image);
        let at = tiny_skia::Transform::from_scale(by, by).post_translate(
            (w as f32 - image.width() as f32 * by) / 2.0,
            (h as f32 - image.height() as f32 * by) / 2.0,
        );
        let paint = tiny_skia::PixmapPaint {
            quality: tiny_skia::FilterQuality::Bicubic,
            ..tiny_skia::PixmapPaint::default()
        };
        pixmap.draw_pixmap(0, 0, image.as_ref(), &paint, at, None);
        let texels = pixmap.pixels().iter();
        Some(
            texels
                .flat_map(|&p| premultiplied_in_linear_light(p))
                .collect(),
        )
    }
}

impl Glyphs {
    /// The colour atlas' side now.
    pub fn colour_size(&self) -> u32 {
        self.icons.colour.size
    }

    /// Twice the room for colour, everything drawn into it anew; false if it
    /// has the most already.
    pub(super) fn grow_colour(&mut self) -> bool {
        let size = self.colour_size() * 2;
        if size > LARGEST {
            return false;
        }
        self.icons.colour = Atlas::new(size);
        self.clear();
        true
    }

    /// `photo` covering `w` × `h` pixels, in the colour atlas: rasterized if
    /// new.
    pub fn photo(&mut self, photo: &Photo, w: u32, h: u32) -> Result<Placed, Full> {
        let key = (photo.number, w, h);
        if let Some(placed) = self.icons.photos.get(&key) {
            return Ok(*placed);
        }
        let mut placed = Placed::default();
        if let Some(texels) = photo.covering(w, h) {
            let (x, y) = self.icons.colour.place(w, h).ok_or(Full)?;
            placed = Placed {
                x,
                y,
                w,
                h,
                ..placed
            };
            self.icons.colour_uploads.push((placed, texels));
        }
        self.icons.photos.insert(key, placed);
        Ok(placed)
    }

    /// The symbol `name` in a square of `size` pixels: rasterized if new.
    /// One that cannot be read draws nothing, and says so once.
    pub fn symbol(&mut self, name: &str, size: u32) -> Result<Placed, Full> {
        let key = (name.to_owned(), size);
        if let Some(placed) = self.icons.symbols.get(&key) {
            return Ok(*placed);
        }
        let placed = match read_symbol(name).and_then(|svg| rasterize_svg(&svg, size)) {
            Ok(coverage) if size > 0 => {
                let (x, y) = self.atlas.place(size, size).ok_or(Full)?;
                let placed = Placed {
                    x,
                    y,
                    w: size,
                    h: size,
                    left: 0,
                    top: 0,
                };
                self.uploads.push((placed, coverage));
                placed
            }
            Ok(_) => Placed::default(),
            Err(e) => {
                warn!("the symbol {name}: {e}");
                Placed::default()
            }
        };
        self.icons.symbols.insert(key, placed);
        Ok(placed)
    }

    /// The image file `path` – an app's icon, PNG or SVG – scaled into a
    /// square of `size` pixels in the colour atlas: rasterized if new. One
    /// that cannot be read draws nothing, and says so once.
    pub fn image(&mut self, path: &FilePath, size: u32) -> Result<Placed, Full> {
        let key = (path.to_owned(), size);
        if let Some(placed) = self.icons.images.get(&key) {
            return Ok(*placed);
        }
        let placed = match read_image(path, size) {
            Ok(texels) if size > 0 => {
                let (x, y) = self.icons.colour.place(size, size).ok_or(Full)?;
                let placed = Placed {
                    x,
                    y,
                    w: size,
                    h: size,
                    left: 0,
                    top: 0,
                };
                self.icons.colour_uploads.push((placed, texels));
                placed
            }
            Ok(_) => Placed::default(),
            Err(e) => {
                warn!("the image {}: {e}", path.display());
                Placed::default()
            }
        };
        self.icons.images.insert(key, placed);
        Ok(placed)
    }

    /// The images the GPU's colour atlas has yet to receive, 4 bytes a
    /// texel: red, green, blue, alpha, sRGB (`premultiplied_in_linear_light`).
    pub fn take_colour_uploads(&mut self) -> Vec<(Placed, Vec<u8>)> {
        std::mem::take(&mut self.icons.colour_uploads)
    }
}

/// The SVG of the symbol `name` (lower case and dashes, as Phosphor names
/// them).
fn read_symbol(name: &str) -> Result<Vec<u8>, String> {
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') {
        return Err("not a symbol's name".into());
    }
    let file = FilePath::new(SYMBOLS).join(format!("{name}.svg"));
    std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))
}

/// The coverage of `svg` scaled into a square of `size` pixels, one byte a
/// pixel.
fn rasterize_svg(svg: &[u8], size: u32) -> Result<Vec<u8>, String> {
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).map_err(|e| e.to_string())?;
    let mut pixmap = tiny_skia::Pixmap::new(size, size).ok_or("an empty size")?;
    let scale = size as f32 / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Ok(pixmap.pixels().iter().map(|p| p.alpha()).collect())
}

/// The texels of the image file `path` scaled into a square of `size`
/// pixels, centred, as the colour atlas holds them. PNG, or SVG by its
/// extension, as the Icon Theme Specification names them.
fn read_image(path: &FilePath, size: u32) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if len > IMAGE_BYTES {
        return Err(format!("{len} bytes, more than an icon has"));
    }
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut pixmap = tiny_skia::Pixmap::new(size, size).ok_or("an empty size")?;
    // Scaled to fit, centred.
    let fit = |w: f32, h: f32| {
        let scale = size as f32 / w.max(h);
        tiny_skia::Transform::from_scale(scale, scale).post_translate(
            (size as f32 - w * scale) / 2.0,
            (size as f32 - h * scale) / 2.0,
        )
    };
    if path.extension().is_some_and(|e| e == "svg") {
        let tree =
            usvg::Tree::from_data(&data, &usvg::Options::default()).map_err(|e| e.to_string())?;
        let at = fit(tree.size().width(), tree.size().height());
        resvg::render(&tree, at, &mut pixmap.as_mut());
    } else {
        let image = halved_to(
            tiny_skia::Pixmap::decode_png(&data).map_err(|e| e.to_string())?,
            size,
        );
        let paint = tiny_skia::PixmapPaint {
            quality: tiny_skia::FilterQuality::Bicubic,
            ..tiny_skia::PixmapPaint::default()
        };
        let at = fit(image.width() as f32, image.height() as f32);
        pixmap.draw_pixmap(0, 0, image.as_ref(), &paint, at, None);
    }
    Ok(pixmap
        .pixels()
        .iter()
        .flat_map(|&p| premultiplied_in_linear_light(p))
        .collect())
}

/// `image` halved while it is at least twice `size`, as mipmaps are: each
/// half's pixel is the mean of four (bilinear, sampled between them), so the
/// last step – bicubic, which reads only the texels around a point – scales by
/// less than two and drops none. In one step a lock of 224 px drawn at 56
/// would read a quarter of its texels and lose its fine edges.
fn halved_to(mut image: tiny_skia::Pixmap, size: u32) -> tiny_skia::Pixmap {
    let paint = tiny_skia::PixmapPaint {
        quality: tiny_skia::FilterQuality::Bilinear,
        ..tiny_skia::PixmapPaint::default()
    };
    while image.width().min(image.height()) >= 2 * size.max(1) {
        let (w, h) = (image.width() / 2, image.height() / 2);
        let Some(mut half) = tiny_skia::Pixmap::new(w, h) else {
            break;
        };
        let scale = tiny_skia::Transform::from_scale(
            w as f32 / image.width() as f32,
            h as f32 / image.height() as f32,
        );
        half.draw_pixmap(0, 0, image.as_ref(), &paint, scale, None);
        image = half;
    }
    image
}

/// A pixel of tiny-skia's – premultiplied as encoded – as the colour atlas
/// holds it: the GPU decodes its sRGB to linear light, where the shaders
/// blend premultiplied, so each channel is the encoding of its linear value
/// times alpha. Taken as it is, a half covered edge would come out darker.
fn premultiplied_in_linear_light(p: tiny_skia::PremultipliedColorU8) -> [u8; 4] {
    let c = p.demultiply();
    let alpha = f32::from(c.alpha()) / 255.0;
    let channel = |v: u8| encode(decode(v) * alpha);
    [
        channel(c.red()),
        channel(c.green()),
        channel(c.blue()),
        c.alpha(),
    ]
}

/// A linear value, 0 to 1, in sRGB, as the standard encodes it.
fn encode(linear: f32) -> u8 {
    let c = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_symbol_covers_its_shape_and_nothing_else() {
        // Phosphor's "square", regular: a frame 16/256 of its size wide.
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" fill="currentColor"><path d="M208,32H48A16,16,0,0,0,32,48V208a16,16,0,0,0,16,16H208a16,16,0,0,0,16-16V48A16,16,0,0,0,208,32Zm0,176H48V48H208V208Z"/></svg>"#;
        let coverage = rasterize_svg(svg, 32).unwrap();
        assert_eq!(coverage.len(), 32 * 32);
        let at = |x: usize, y: usize| coverage[y * 32 + x];
        // The frame from 4 to 6 px, its inside and outside empty.
        assert_eq!(at(16, 4), 255);
        assert_eq!(at(5, 16), 255);
        assert_eq!(at(16, 16), 0);
        assert_eq!(at(1, 16), 0);
        assert!(rasterize_svg(b"<svg", 32).is_err());
        assert!(read_symbol("../../etc/passwd").is_err());
    }

    #[test]
    fn colour_is_premultiplied_in_linear_light() {
        // White half covered: half the light, encoded 188 – not 128.
        let half = tiny_skia::PremultipliedColorU8::from_rgba(128, 128, 128, 128).unwrap();
        assert_eq!(premultiplied_in_linear_light(half), [188, 188, 188, 128]);
        let red = tiny_skia::PremultipliedColorU8::from_rgba(255, 0, 0, 255).unwrap();
        assert_eq!(premultiplied_in_linear_light(red), [255, 0, 0, 255]);
    }

    #[test]
    fn an_icon_is_scaled_into_its_square_and_centred() {
        let dir = std::env::temp_dir().join(format!("beize-draw-icons-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A red PNG twice as wide as high: fitted, with room above and below.
        let mut wide = tiny_skia::Pixmap::new(64, 32).unwrap();
        wide.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
        let png = dir.join("wide.png");
        wide.save_png(&png).unwrap();
        let texels = read_image(&png, 16).unwrap();
        assert_eq!(texels.len(), 16 * 16 * 4);
        let at = |x: usize, y: usize| &texels[(y * 16 + x) * 4..][..4];
        assert_eq!(at(8, 8), [255, 0, 0, 255]);
        assert_eq!(at(8, 1), [0, 0, 0, 0]);
        // An SVG by its extension.
        let svg = dir.join("square.svg");
        std::fs::write(
            &svg,
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4"><rect width="4" height="4" fill="#0000ff"/></svg>"##,
        )
        .unwrap();
        assert_eq!(&read_image(&svg, 8).unwrap()[..4], [0, 0, 255, 255]);
        // Not an image: an error, no panic.
        std::fs::write(dir.join("bad.png"), b"not a png").unwrap();
        assert!(read_image(&dir.join("bad.png"), 16).is_err());
        assert!(read_image(&dir.join("missing.png"), 16).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

//! Pictures as thumbnails: read whole, turned as the camera was held, and
//! kept only as large as they show. The files come from anywhere, so each has
//! limits before a decoder sees it; one that is not what it says stays a
//! symbol.

use std::fs::File;
use std::io::{Cursor, Read as _};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use beize_ui::Photo;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// The largest file, and the most pixels: a camera's 100 megapixels.
const MOST_BYTES: u64 = 64 << 20;
const MOST_PIXELS: u64 = 110_000_000;
/// A thumbnail's shorter side at least: the grid's pictures are 146 × 104
/// points, twice that on the finest screens, a photo's width and height
/// swapped at worst.
const SIDE: u32 = 292;

/// From so many pixels on one at a time: read, turned and made smaller it
/// takes up to 1 GB for a moment.
const LARGE: u64 = 24_000_000;
static ONE_LARGE: Mutex<()> = Mutex::new(());

/// Whether files of this type get a thumbnail.
pub fn shows(mime: Option<&str>) -> bool {
    matches!(mime, Some("image/jpeg" | "image/png" | "image/webp"))
}

/// The thumbnail of the picture at `path`.
pub fn thumbnail(path: &Path) -> Result<Photo, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    file.take(MOST_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > MOST_BYTES {
        return Err("too large".to_owned());
    }
    read(&data)
}

fn read(data: &[u8]) -> Result<Photo, String> {
    match data {
        [0xff, 0xd8, ..] => jpeg(data),
        [0x89, b'P', b'N', b'G', ..] => {
            // The size stands first in the file (IHDR).
            let side = |at: usize| {
                let bytes = data.get(at..at + 4).ok_or("cut off")?;
                Ok::<_, String>(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            };
            let _turn = fits(side(16)?, side(20)?)?;
            Photo::read(data, false, SIDE).map(|photo| photo.smaller(SIDE))
        }
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => webp(data),
        _ => Err("no picture it knows".to_owned()),
    }
}

/// Whether so many pixels are read, and the turn of a large picture.
fn fits(w: u32, h: u32) -> Result<Option<MutexGuard<'static, ()>>, String> {
    let pixels = u64::from(w) * u64::from(h);
    if pixels == 0 || pixels > MOST_PIXELS {
        return Err(format!("{w} x {h} pixels"));
    }
    let turn = || ONE_LARGE.lock().unwrap_or_else(PoisonError::into_inner);
    Ok((pixels > LARGE).then(turn))
}

fn jpeg(data: &[u8]) -> Result<Photo, String> {
    let options = DecoderOptions::default()
        .set_max_width(usize::from(u16::MAX))
        .set_max_height(usize::from(u16::MAX))
        .jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    decoder.decode_headers().map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions().ok_or("no size")?;
    let (w, h) = (w as u32, h as u32);
    let _turn = fits(w, h)?;
    let turned = decoder.exif().map_or(1, |exif| orientation(exif));
    let pixels = decoder.decode().map_err(|e| e.to_string())?;
    let (w, h, pixels) = turn(w, h, pixels, turned);
    let photo = Photo::new(w, h, pixels).ok_or("not as many pixels as it says")?;
    Ok(photo.smaller(SIDE))
}

fn webp(data: &[u8]) -> Result<Photo, String> {
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(data)).map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    let _turn = fits(w, h)?;
    let size = decoder.output_buffer_size().ok_or("too large")?;
    let mut pixels = vec![0; size];
    decoder.read_image(&mut pixels).map_err(|e| e.to_string())?;
    if !decoder.has_alpha() {
        pixels = pixels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect();
    }
    let photo = Photo::new(w, h, pixels).ok_or("not as many pixels as it says")?;
    Ok(photo.smaller(SIDE))
}

/// How the camera was held, 1 to 8, from a JPEG's Exif: the first directory's
/// tag 0x0112 (Exif 2.32 §4.6.4). 1, upright, for whatever does not say.
fn orientation(exif: &[u8]) -> u8 {
    let find = || {
        let exif = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
        let little = match exif.get(..2)? {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        let short = |at: usize| {
            let b = exif.get(at..at.checked_add(2)?)?;
            let b = [b[0], b[1]];
            Some(if little {
                u16::from_le_bytes(b)
            } else {
                u16::from_be_bytes(b)
            })
        };
        let long = |at: usize| {
            let (a, b) = (u32::from(short(at)?), u32::from(short(at + 2)?));
            Some(if little { b << 16 | a } else { a << 16 | b })
        };
        let first = long(4)? as usize;
        let count = usize::from(short(first)?);
        (0..count)
            .map(|i| first + 2 + 12 * i)
            .find(|&at| short(at) == Some(0x0112))
            .and_then(|at| short(at + 8))
    };
    match find() {
        Some(turned @ 1..=8) => turned as u8,
        _ => 1,
    }
}

/// The picture upright, by its orientation.
fn turn(w: u32, h: u32, pixels: Vec<u8>, turned: u8) -> (u32, u32, Vec<u8>) {
    if turned == 1 || pixels.len() != w as usize * h as usize * 4 {
        return (w, h, pixels);
    }
    let (w, h) = (w as usize, h as usize);
    let (new_w, new_h) = if turned >= 5 { (h, w) } else { (w, h) };
    let mut out = Vec::with_capacity(pixels.len());
    for y in 0..new_h {
        for x in 0..new_w {
            // Where the pixel to show at (x, y) lies in the file.
            let (from_x, from_y) = match turned {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            let at = 4 * (from_y * w + from_x);
            out.extend_from_slice(&pixels[at..at + 4]);
        }
    }
    (new_w as u32, new_h as u32, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_as_the_camera_was_held() {
        // a b c
        // d e f
        let pixels: Vec<u8> = b"abcdef".iter().flat_map(|p| [*p; 4]).collect();
        let shown = |turned| {
            let (w, h, out) = turn(3, 2, pixels.clone(), turned);
            let rows: Vec<String> = out
                .chunks(4 * w as usize)
                .map(|row| row.chunks(4).map(|p| p[0] as char).collect())
                .collect();
            assert_eq!(rows.len(), h as usize);
            rows.join("/")
        };
        // The Exif standard's eight, read off its figure.
        for (turned, rows) in [
            (1, "abc/def"),
            (2, "cba/fed"),
            (3, "fed/cba"),
            (4, "def/abc"),
            (5, "ad/be/cf"),
            (6, "da/eb/fc"),
            (7, "fc/eb/da"),
            (8, "cf/be/ad"),
        ] {
            assert_eq!(shown(turned), rows, "{turned}");
        }
    }

    #[test]
    fn finds_the_orientation_and_survives_nonsense() {
        let little = b"Exif\0\0II*\0\x08\0\0\0\x02\0\
            \x0f\x01\x02\0\x01\0\0\0\0\0\0\0\
            \x12\x01\x03\0\x01\0\0\0\x06\0\0\0";
        assert_eq!(orientation(little), 6);
        let big = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x03\0\0";
        assert_eq!(orientation(big), 3);
        for end in 0..little.len() {
            orientation(&little[..end]);
        }
        assert_eq!(orientation(b"II*\0\xff\xff\xff\xff"), 1);
        assert_eq!(orientation(b""), 1);
    }

    #[test]
    fn a_file_is_what_it_begins_with_and_no_larger_than_allowed() {
        assert!(read(b"GIF89a").is_err());
        assert!(read(b"").is_err());
        assert!(read(&[0xff, 0xd8, 0xff]).is_err());
        assert!(read(b"RIFF\0\0\0\0WEBPVP8 ").is_err());
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        assert!(read(&png).is_err());
        png.extend_from_slice(&[0, 1, 0, 0, 0, 1, 0, 0]);
        assert_eq!(read(&png).err().as_deref(), Some("65536 x 65536 pixels"));
    }
}

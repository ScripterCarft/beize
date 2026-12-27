//! The title bar's circles for apps that take their window buttons from GTK
//! (ADR 0039 §6): a GTK 3 theme with the values of this module, in
//! `os/beize-draw/gtk`. The files lie in the repository; this test makes them
//! anew and compares, so a circle that changes here changes there or the
//! check fails. To write them:
//!
//!   BEIZE_WRITE_GTK_THEME=1 cargo test -p beize-draw gtk
//!
//! GTK takes pictures, not shapes, at one and two pixels to the point.

use std::fmt::Write as _;
use std::path::Path;

use super::*;
use crate::tokens;

/// Samples along each side of a pixel.
const FINE: u32 = 8;

/// A browser's strip of tabs, and its toolbar with the active tab: the strip
/// is darker in light, so that the active tab stands out as in Safari. And
/// what its menus lie on.
struct Strip {
    strip: u32,
    strip_idle: u32,
    toolbar: u32,
    menu: u32,
}

const fn strip(appearance: Appearance) -> Strip {
    match appearance {
        Appearance::Light => Strip {
            strip: 0xe2e2e2,
            strip_idle: 0xebebeb,
            toolbar: 0xf3f3f3,
            menu: 0xfafafa,
        },
        Appearance::Dark => Strip {
            strip: 0x2b2b2b,
            strip_idle: 0x303030,
            toolbar: 0x3d3d3d,
            menu: 0x333333,
        },
    }
}

/// `color` as it shows on the opaque `below`: an app takes a line's colour
/// without what lies under it.
fn on(color: Color, below: u32) -> Color {
    let mix = |top: u8, shift: u32| {
        let (top, below) = (u32::from(top), (below >> shift) & 0xff);
        let a = u32::from(color.a);
        ((top * a + below * (255 - a) + 127) / 255) as u8
    };
    Color {
        r: mix(color.r, 16),
        g: mix(color.g, 8),
        b: mix(color.b, 0),
        a: 255,
    }
}

fn hex(color: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
}

/// Whether `p`, on the circle's grid, lies on `button`'s mark.
fn on_mark(button: Button, p: [f32; 2]) -> bool {
    let near = |[a, b]: [[f32; 2]; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let (px, py) = (p[0] - a[0], p[1] - a[1]);
        let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (px - t * dx).hypot(py - t * dy) <= MAC_STROKE / 2.0
    };
    let inside = |t: [[f32; 2]; 3]| {
        let side = |i: usize| {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
        };
        let sides = [side(0), side(1), side(2)];
        sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0)
    };
    match button {
        Button::Close => MAC_CLOSE.into_iter().any(near),
        Button::Minimize => near(MAC_MINIMIZE),
        Button::Maximize => MAC_ZOOM.into_iter().any(inside),
    }
}

/// A circle as RGBA, `CIRCLE` points at `scale` pixels each.
fn picture(fill: Color, rim: Color, mark: Option<(Button, Color)>, scale: u32) -> Vec<u8> {
    let side = CIRCLE * scale;
    let radius = GRID / 2.0;
    let mut pixels = Vec::new();
    for y in 0..side {
        for x in 0..side {
            let (mut sum, mut hits) = ([0u32; 3], 0u32);
            for i in 0..FINE * FINE {
                let at = |pixel: u32, n: u32| {
                    (pixel as f32 + (n as f32 + 0.5) / FINE as f32) * GRID / side as f32
                };
                let p = [at(x, i % FINE), at(y, i / FINE)];
                let from_centre = (p[0] - radius).hypot(p[1] - radius);
                if from_centre > radius {
                    continue;
                }
                let color = match mark {
                    Some((button, ink)) if on_mark(button, p) => ink,
                    _ if from_centre > radius - RIM => rim,
                    _ => fill,
                };
                hits += 1;
                for (sum, c) in sum.iter_mut().zip([color.r, color.g, color.b]) {
                    *sum += u32::from(c);
                }
            }
            let all = FINE * FINE;
            pixels.extend(sum.map(|s| ((s + hits / 2) / hits.max(1)) as u8));
            pixels.push(((hits * 255 + all / 2) / all) as u8);
        }
    }
    pixels
}

fn png(pixels: &[u8], side: u32) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, side, side);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(pixels).unwrap();
    writer.finish().unwrap();
    file
}

fn pixels(file: &[u8]) -> Vec<u8> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(file))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut pixels).unwrap();
    pixels
}

/// Each circle's name and look: as it is, under the pointer, held down; and
/// the grey one of a window that is not active.
type Drawn = (String, Color, Color, Option<(Button, Color)>);

fn circles() -> Vec<Drawn> {
    let mut all = Vec::new();
    for (name, button, circle) in [
        ("close", Button::Close, &RED),
        ("minimize", Button::Minimize, &YELLOW),
        ("maximize", Button::Maximize, &GREEN),
    ] {
        let mark = Some((button, Color::rgb(circle.mark)));
        for (state, held, mark) in [
            ("", false, None),
            ("-hover", false, mark),
            ("-held", true, mark),
        ] {
            let (fill, rim) = circle.colours(held);
            let name = format!("{name}{state}");
            all.push((name, Color::rgb(fill), Color::rgb(rim), mark));
        }
    }
    for (name, appearance) in [("idle", Appearance::Light), ("idle-dark", Appearance::Dark)] {
        let chrome = tokens::chrome(appearance);
        all.push((name.into(), chrome.idle, chrome.idle_rim, None));
    }
    all
}

fn css(appearance: Appearance) -> String {
    let chrome = tokens::chrome(appearance);
    let palette = tokens::palette(appearance);
    let Strip {
        strip,
        strip_idle,
        toolbar,
        menu,
    } = strip(appearance);
    let (base, idle) = match appearance {
        Appearance::Light => ("gtk-contained.css", "idle"),
        Appearance::Dark => ("gtk-contained-dark.css", "idle-dark"),
    };
    let ink = hex(palette.ink);
    let ink_idle = hex(chrome.ink_inactive);
    let accent = hex(palette.accent);
    // Chromium draws the line below its toolbar as the border of this box
    // (`kColorNativeBoxFrameBorder`, ui/gtk/gtk_color_mixers.cc).
    let line = hex(on(palette.line, toolbar));
    // Chromium's menus, 1Password's too: their symbols have one colour on every
    // row (`kColorMenuIcon`), dark on Adwaita's blue below the pointer. So the
    // row stays quiet and its text as it is.
    let row = hex(on(palette.fill_chosen, menu));
    let radius = tokens::RADIUS_ELEMENT;
    // GTK keeps 16 points for a button's icon, whatever the button's size:
    // the circle is a picture in the middle of it, and what is missing to the
    // step from one to the next is margin. A browser adds 6 of its own. The
    // selectors are Adwaita's: a shorter one loses to its padding and margin,
    // and the circles lie 38 points apart instead of 23.
    const ICON: f32 = 16.0;
    const BETWEEN: f32 = 6.0;
    let beside = CIRCLE_STEP - ICON - BETWEEN;
    let left = CIRCLE_LEFT - (ICON - CIRCLE as f32) / 2.0 - 2.0;
    let picture = |name: &str| format!("-gtk-scaled(url(\"{name}.png\"), url(\"{name}@2.png\"))");
    let mut css = format!(
        "/* Beize's window buttons and colours for apps that take theirs from\n \
         * GTK 3 (ADR 0039 §6). Made from os/beize-draw/src/titlebar.rs by its\n \
         * test (titlebar/gtk.rs), not by hand. */\n\
         @import url(\"resource:///org/gtk/libgtk/theme/Adwaita/{base}\");\n\n\
         window.csd, window.csd > decoration, decoration {{ border-radius: {radius}px; }}\n\
         headerbar, .titlebar {{\n  background: #{strip:06x}; color: {ink};\n  \
         border: none; box-shadow: none;\n  border-radius: {radius}px {radius}px 0 0; \
         min-height: {HEIGHT}px;\n}}\n\
         headerbar:backdrop, .titlebar:backdrop {{ background: #{strip_idle:06x}; color: {ink_idle}; }}\n\
         headerbar label, headerbar .title {{ color: {ink}; }}\n\
         headerbar:backdrop label, headerbar:backdrop .title {{ color: {ink_idle}; }}\n\
         window.background, .background {{ background-color: #{toolbar:06x}; color: {ink}; }}\n\
         box.frame {{ border-color: {line}; }}\n\
         *:selected, treeview.view:selected, treeview.view:selected:focus, selection,\n\
         *:selected selection, textview text selection, entry selection {{\n  \
         background-color: {accent}; color: #ffffff;\n}}\n\
         menu, .menu, .context-menu {{ background-color: #{menu:06x}; }}\n\
         menu menuitem, .menu menuitem {{ color: {ink}; }}\n\
         menu menuitem:hover, .menu menuitem:hover {{ background-color: {row}; color: {ink}; }}\n\n\
         button.titlebutton:not(.appmenu),\n\
         headerbar.default-decoration button.titlebutton,\n\
         .default-decoration.titlebar:not(headerbar) button.titlebutton {{\n  \
         min-width: {ICON}px; min-height: {ICON}px; padding: 0; margin: 0 {beside}px 0 0;\n  \
         border: none; border-radius: 0; box-shadow: none;\n  \
         color: transparent; -gtk-icon-shadow: none;\n  \
         background-color: transparent; background-size: {CIRCLE}px {CIRCLE}px;\n  \
         background-position: center; background-repeat: no-repeat;\n  \
         background-origin: content-box;\n}}\n\
         button.titlebutton.close {{ margin-left: {left}px; }}\n\
         /* The space before what follows. */\n\
         button.titlebutton.maximize {{ padding-right: {CIRCLE_LEFT}px; }}\n"
    );
    for button in ["close", "minimize", "maximize"] {
        for (state, name) in [
            ("", button.to_owned()),
            (":backdrop", idle.to_owned()),
            (":hover", format!("{button}-hover")),
            (":backdrop:hover", format!("{button}-hover")),
            (":active", format!("{button}-held")),
        ] {
            writeln!(
                css,
                "button.titlebutton.{button}{state} {{ background-image: {}; }}",
                picture(&name)
            )
            .unwrap();
        }
    }
    css
}

#[test]
fn the_gtk_theme_is_this_title_bars() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("gtk/gtk-3.0");
    let write = std::env::var_os("BEIZE_WRITE_GTK_THEME").is_some();
    if write {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
    }
    let mut files = Vec::new();
    for (name, fill, rim, mark) in circles() {
        for (scale, suffix) in [(1, ""), (2, "@2")] {
            let made = picture(fill, rim, mark, scale);
            files.push((format!("{name}{suffix}.png"), png(&made, CIRCLE * scale)));
        }
    }
    // 9 pt are 12 px, the size Chromium's own measures are made for, and what
    // it takes on Windows; at 11 its menus and 1Password's were larger than
    // there (the owner, 27.12.).
    let settings =
        "[Settings]\ngtk-decoration-layout=close,minimize,maximize:\ngtk-font-name=Inter 9\n";
    files.push(("settings.ini".into(), settings.into()));
    for (name, appearance) in [
        ("gtk.css", Appearance::Light),
        ("gtk-dark.css", Appearance::Dark),
    ] {
        files.push((name.into(), css(appearance).into_bytes()));
    }
    for (name, made) in &files {
        let path = dir.join(name);
        if write {
            std::fs::write(&path, made).unwrap();
        }
        let there = std::fs::read(&path).unwrap_or_default();
        // A new version of the encoder may pack the same picture otherwise.
        let same = if name.ends_with(".png") && !there.is_empty() {
            pixels(&there) == pixels(made)
        } else {
            there == *made
        };
        assert!(
            same,
            "{name} is not what titlebar.rs says; see titlebar/gtk.rs"
        );
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), files.len());
}

//! `beize-ui-test` – checks Beize UI in the VM (bz's test medium; never in
//! the image). It draws a fixed sample: a dark half and a light one, each
//! with text in Inter and JetBrains Mono, and the colour squares with a
//! translucent bar across them, whose pixels are known exactly (storing in
//! sRGB, blending in linear light); below the light half's text a list of
//! files, one of them chosen.
//!
//! Without arguments it opens a window with the sample and redraws it on
//! every configure, printing one line each: the GPU, the window's size,
//! and every input (keys with what they type, the pointer), until
//! it is closed or the program stopped. `--offscreen FILE
//! [WxH]` draws the sample without a compositor into FILE (PPM, 640x400 by
//! default): at the screen's size, exactly what the window shows – the
//! smoke test's reference (os/beize-ui/tests/sample.png). `--partial`
//! compares frames drawn in parts with the same drawn whole (`partial`).

use std::process::ExitCode;
use std::time::Instant;

mod partial;

use beize_ui::browse::{Item, Mode, Picture, View};
use beize_ui::{App, Appearance, Color, Family, Offscreen, Rect, Scene, Style, Text};

const DARK: Color = Color::rgb(0x1e1e1e);
const LIGHT: Color = Color::rgb(0xf4f4f4);
const SQUARES: [Color; 4] = [
    Color::rgb(0xd03030),
    Color::rgb(0x30b040),
    Color::rgb(0x3050d0),
    Color::rgb(0xffffff),
];
/// Half-covering white: in linear light 50 % of the light, not of the
/// sRGB value.
const BAR: Color = Color {
    r: 0xff,
    g: 0xff,
    b: 0xff,
    a: 0x80,
};
/// How high the list is: its head and two rows.
const LIST: f32 = 107.0;
const OFFSCREEN: (u32, u32) = (640, 400);

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("beize-ui-test: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag, file] if flag == "--offscreen" => offscreen(file, OFFSCREEN),
        [flag, file, size] if flag == "--offscreen" => {
            let size = size
                .split_once('x')
                .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                .ok_or("the size is WIDTHxHEIGHT")?;
            offscreen(file, size)
        }
        [flag] if flag == "--partial" => partial::compare(),
        [] => window(),
        _ => Err("usage: beize-ui-test [--offscreen FILE [WxH] | --partial]".into()),
    }
}

fn window() -> Result<(), String> {
    let mut app = App::connect().map_err(|e| e.to_string())?;
    let window = app
        .open("beize-ui-test", "beize-ui-test")
        .map_err(|e| e.to_string())?;
    println!("gpu {}", app.gpu_name());
    loop {
        let events = app
            .dispatch(None, &[])
            .map_err(|e| e.to_string())?
            .take(window);
        if events.closed {
            break;
        }
        for input in &events.input {
            println!("{input:?}");
        }
        if events.configured && app.ready(window) {
            let (w, h) = app.size(window);
            println!("configure {w}x{h}");
            let scene = sample(app.text(), w, h);
            app.draw(window, &scene).map_err(|e| e.to_string())?;
        }
    }
    println!("done");
    Ok(())
}

fn offscreen(file: &str, (w, h): (u32, u32)) -> Result<(), String> {
    let mut text = Text::new().map_err(|e| e.to_string())?;
    let mut offscreen = Offscreen::new((w, h)).map_err(|e| e.to_string())?;
    println!("gpu {}", offscreen.gpu_name());
    let start = Instant::now();
    let pixels = offscreen
        .draw(&sample(&mut text, w, h))
        .map_err(|e| e.to_string())?;
    println!("drawn in {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
    // PPM: RGB, from the image's BGRA.
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for [b, g, r, _] in pixels.as_chunks::<4>().0 {
        ppm.extend_from_slice(&[*r, *g, *b]);
    }
    std::fs::write(file, ppm).map_err(|e| format!("writing {file}: {e}"))?;
    println!("written {file}");
    Ok(())
}

/// The sample: the upper half dark, the lower light, text on both; the
/// squares and the bar along the bottom of the dark half, the list at that
/// of the light one.
fn sample(text: &mut Text, w: u32, h: u32) -> Scene {
    let (w, h) = (w as f32, h as f32);
    let half = (h / 2.0).floor();
    let mut scene = Scene::new();
    scene.fill(rect(0.0, 0.0, w, half), DARK);
    scene.fill(rect(0.0, half, w, h - half), LIGHT);
    let lines = [
        (
            Family::Sans,
            15.0,
            400.0,
            "Beize – sauber, schnell, bequem. Größe 15 px",
        ),
        (Family::Sans, 22.0, 600.0, "Überschrift in Inter, halbfett"),
        (
            Family::Mono,
            14.0,
            400.0,
            "$ ls -la ~/beize  # JetBrains Mono 14 px {}[]()",
        ),
    ];
    for (top, color) in [(16.0, LIGHT), (half + 16.0, DARK)] {
        let mut y = top;
        for (family, size, weight, line) in lines {
            let style = Style {
                family,
                size,
                weight,
                color,
            };
            let layout = text.layout(line, &style, Some(w - 32.0));
            scene.text(&layout, 16.0, y);
            y += layout.height().ceil() + 6.0;
        }
    }
    // The squares: each 48 px, in a row at the bottom of the dark half,
    // the bar over their upper half.
    let side = 48.0;
    let top = half - side - 16.0;
    for (i, color) in SQUARES.into_iter().enumerate() {
        scene.fill(rect(16.0 + i as f32 * side, top, side, side), color);
    }
    scene.fill(rect(0.0, top, w, side / 2.0), BAR);
    let area = rect(0.0, h - LIST, w, LIST);
    let mut list = View::new(Mode::List, false);
    let items = [("Budget.xlsx", "41 KB"), ("Invoice 2026-118.pdf", "1.2 MB")];
    let items = items.map(|(name, size)| Item {
        name: name.to_owned(),
        picture: Picture::Symbol("file"),
        modified: "1 January 2027".to_owned(),
        size: size.to_owned(),
        enabled: true,
    });
    list.set_items(items.into(), "");
    list.choose(1, area);
    list.draw(&mut scene, text, area, Appearance::Light);
    scene
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

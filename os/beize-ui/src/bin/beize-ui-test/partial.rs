//! `--partial`: a window draws only what changed (Beize UI's `damage`), and
//! no pixel may tell. The same sequence of scenes – shapes, shadows and text
//! that come, go, move, fade and change places – is drawn whole and in
//! parts, as a window with three images does, and compared pixel for pixel.
//! The sequence is by chance, but the same each time.

use std::time::Instant;

use beize_ui::{Cap, Color, Family, Offscreen, Rect, Scene, Style, Text, Way};

const SIZE: (u32, u32) = (1280, 800);
const FRAMES: usize = 60;
/// How a swapchain in MAILBOX has them: more than two, so an image is
/// several frames behind.
const IMAGES: usize = 3;

pub fn compare() -> Result<(), String> {
    let mut text = Text::new().map_err(|e| e.to_string())?;
    let ways = [(false, 1.0), (true, 1.0), (true, 1.5)];
    for (seed, (translucent, scale)) in ways.into_iter().enumerate() {
        let way = Way {
            translucent,
            scale,
            images: 0,
        };
        let parts = Way {
            images: IMAGES,
            ..way
        };
        let mut whole = Offscreen::with(SIZE, way).map_err(|e| e.to_string())?;
        let mut parted = Offscreen::with(SIZE, parts).map_err(|e| e.to_string())?;
        let mut stage = Stage::new(seed as u32 + 1, translucent, scale);
        let mut took = [Vec::new(), Vec::new()];
        for frame in 0..FRAMES {
            let change = stage.change(frame);
            let scene = stage.scene(&mut text);
            let mut pixels = [Vec::new(), Vec::new()];
            for (i, offscreen) in [&mut whole, &mut parted].into_iter().enumerate() {
                let start = Instant::now();
                offscreen.show(&scene).map_err(|e| e.to_string())?;
                took[i].push(start.elapsed().as_secs_f64() * 1000.0);
                pixels[i] = offscreen.pixels().map_err(|e| e.to_string())?;
            }
            let [a, b] = &pixels;
            let differ = |(a, b): (&[u8; 4], &[u8; 4])| a != b;
            let (a, b) = (a.as_chunks::<4>().0, b.as_chunks::<4>().0);
            let wrong = a.iter().zip(b).filter(|&pair| differ(pair)).count();
            if let Some(at) = a.iter().zip(b).position(differ) {
                let (x, y) = (at % SIZE.0 as usize, at / SIZE.0 as usize);
                return Err(format!(
                    "drawn in parts, {wrong} pixels differ from the whole, the first at {x},{y} \
                     ({:?} instead of {:?}): {way:?}, frame {frame}, {change}",
                    b[at], a[at]
                ));
            }
        }
        for took in &mut took {
            took.sort_by(f64::total_cmp);
        }
        println!(
            "drawn in parts as whole: {FRAMES} frames, translucent {translucent}, scale {scale}; \
             median {:.2} ms whole, {:.2} ms in parts",
            took[0][FRAMES / 2],
            took[1][FRAMES / 2]
        );
    }
    letters(&mut text)?;
    println!("in parts: the same pixels");
    Ok(())
}

/// What a letter in the lock screen's password field costs: a translucent
/// window over the whole of a 1440p screen, one more dot in each frame.
fn letters(text: &mut Text) -> Result<(), String> {
    const SCREEN: (u32, u32) = (2560, 1440);
    let mut medians = [0.0; 2];
    for (median, images) in medians.iter_mut().zip([0, IMAGES]) {
        let way = Way {
            translucent: true,
            scale: 1.0,
            images,
        };
        let mut offscreen = Offscreen::with(SCREEN, way).map_err(|e| e.to_string())?;
        let mut took = Vec::new();
        for dots in 0..20 + IMAGES {
            let mut scene = Scene::new();
            scene.clear(rect((0.0, 0.0), (SCREEN.0 as f32, SCREEN.1 as f32)));
            let style = Style {
                family: Family::Sans,
                size: 168.0,
                weight: 600.0,
                color: Color::rgb(0xffffff),
            };
            let clock = text.layout("12:34", &style, None);
            scene.text(&clock, 1080.0, 200.0);
            let field = rect((1140.0, 1250.0), (280.0, 40.0));
            scene.rounded(field, 20.0, Color::rgb(0x404040));
            for dot in 0..dots {
                scene.circle(
                    [1160.0 + 10.0 * dot as f32, 1270.0],
                    4.0,
                    Color::rgb(0xffffff),
                );
            }
            let start = Instant::now();
            offscreen.show(&scene).map_err(|e| e.to_string())?;
            // The first of each image is drawn whole.
            if dots >= IMAGES {
                took.push(start.elapsed().as_secs_f64() * 1000.0);
            }
        }
        took.sort_by(f64::total_cmp);
        *median = took[took.len() / 2];
    }
    // With the copy that reads the pixels back, the same for both.
    println!(
        "a letter at the lock screen, {}x{}: median {:.2} ms whole, {:.2} ms in parts",
        SCREEN.0, SCREEN.1, medians[0], medians[1]
    );
    Ok(())
}

/// The things of a scene, as they are now.
struct Stage {
    random: u32,
    translucent: bool,
    size: (f32, f32),
    things: Vec<Thing>,
}

#[derive(Clone)]
struct Thing {
    kind: u32,
    at: (f32, f32),
    size: (f32, f32),
    color: Color,
}

impl Stage {
    fn new(random: u32, translucent: bool, scale: f32) -> Stage {
        let size = (SIZE.0 as f32 / scale, SIZE.1 as f32 / scale);
        let mut stage = Stage {
            random,
            translucent,
            size,
            things: Vec::new(),
        };
        for _ in 0..24 {
            let thing = stage.thing();
            stage.things.push(thing);
        }
        stage
    }

    /// Below `n` (xorshift).
    fn below(&mut self, n: u32) -> u32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random % n
    }

    /// A place: mostly between pixels.
    fn place(&mut self) -> (f32, f32) {
        let (w, h) = (self.size.0 as u32, self.size.1 as u32);
        let quarters = (self.below(4 * w), self.below(4 * h));
        // Some reach over the edges.
        (
            quarters.0 as f32 / 4.0 - 20.0,
            quarters.1 as f32 / 4.0 - 20.0,
        )
    }

    fn color(&mut self) -> Color {
        let color = Color::rgb(self.below(0x100_0000));
        let a = [0xff, 0xff, 0x80, 0x20][self.below(4) as usize];
        Color { a, ..color }
    }

    fn thing(&mut self) -> Thing {
        Thing {
            kind: self.below(9),
            at: self.place(),
            size: (10.0 + self.below(200) as f32, 10.0 + self.below(120) as f32),
            color: self.color(),
        }
    }

    /// One change, as frame `frame` brings it; says which.
    fn change(&mut self, frame: usize) -> &'static str {
        let i = self.below(self.things.len() as u32) as usize;
        match (frame % 10, self.below(3)) {
            (0, _) => "nothing",
            (1, _) => {
                let thing = self.thing();
                self.things.insert(i, thing);
                "one more"
            }
            (2, _) => {
                self.things.remove(i);
                "one less"
            }
            (3, _) => {
                let j = self.below(self.things.len() as u32) as usize;
                self.things.swap(i, j);
                "two changed places in the order"
            }
            (4, _) => {
                self.things[i].color = self.color();
                "one in another colour"
            }
            (5, 0) => {
                for thing in &mut self.things {
                    thing.at.0 += 1.25;
                }
                "all moved a little"
            }
            (6, _) => {
                self.things.truncate(12);
                for _ in 0..12 {
                    let thing = self.thing();
                    self.things.push(thing);
                }
                "half of them new"
            }
            _ => {
                self.things[i].at = self.place();
                "one moved"
            }
        }
    }

    fn scene(&self, text: &mut Text) -> Scene {
        let mut scene = Scene::new();
        let all = rect((0.0, 0.0), self.size);
        if self.translucent {
            scene.clear(all);
        } else {
            scene.fill(all, Color::rgb(0x1e1e1e));
        }
        for thing in &self.things {
            thing.draw(&mut scene, text);
        }
        scene
    }
}

impl Thing {
    fn draw(&self, scene: &mut Scene, text: &mut Text) {
        let (at, size, color) = (self.at, self.size, self.color);
        let area = rect(at, size);
        let radius = size.0.min(size.1) / 4.0;
        match self.kind {
            0 => scene.fill(area, color),
            1 => scene.rounded(area, radius, color),
            2 => scene.ring(area, radius, 1.5, color),
            3 => scene.gradient(area, radius, color, Color::rgb(0x3050d0)),
            4 => scene.shadow(area, radius, 4.0, 12.0, color),
            5 => scene.circle([at.0, at.1], radius, color),
            6 => {
                let end = [at.0 + size.0, at.1 + size.1];
                scene.stroke([at.0, at.1], end, 3.0, Cap::Round, color);
            }
            7 => scene.triangle(
                [[at.0, at.1], [at.0 + size.0, at.1], [at.0, at.1 + size.1]],
                color,
            ),
            _ => {
                let style = Style {
                    family: Family::Sans,
                    size: 13.0 + (size.0 as i32 % 5) as f32,
                    weight: 400.0,
                    color,
                };
                let line = format!("Größe {:.0} × {:.0}", size.0, size.1);
                let layout = text.layout(&line, &style, None);
                scene.text(&layout, at.0.round(), at.1.round());
            }
        }
    }
}

fn rect((x, y): (f32, f32), (w, h): (f32, f32)) -> Rect {
    Rect { x, y, w, h }
}

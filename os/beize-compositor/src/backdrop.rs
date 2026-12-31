//! Beize's background and Beize glass below the shell's panels and the
//! apps' popups (ADR 0033 §6). The background is drawn once per change –
//! the screen's size or the appearance – by the backdrop's shader
//! (`beize_vulkan`, `backdrop.frag`), then only read: computed, no image
//! file. The glass is one material at three densities: what lies behind
//! it, windows too, blurred by the frame itself (`LiveGlass`), its colours
//! lifted and tinted for the appearance (NSVisualEffectView's materials,
//! Windows' Acrylic and Mica work so); a frame adds grain and a rim of
//! light, per pixel (`GLASS`), where a client asked for it (`glass`).
//! Around the control center's tiles what lies behind is blurred too, less
//! and less away from them (`Backdrop::smoke`).
//!
//! The menu bar has no background, as macOS' since 26: a faint darkening
//! scrim within it, from its top edge to nothing at its bottom – barely
//! seen, but there, as Apple lays a subtle gradient over the wallpaper –
//! helps its white ink; only where the top is very light is the ink dark
//! (`Tone`, measured once per background with the scrim). Over a
//! fullscreen window it lies on live glass instead (`plate`), its ink for
//! the appearance: no desktop is behind it there, and the glass takes on
//! the window's colours, as the dock's does (the owner, 24.10.; macOS
//! shows the bar opaque there).

use crate::error::{Context, Result, error};
use crate::render::{Dim, Material, SmokeLook, VkMapping, VkRenderer, VkTexture};
use beize_draw::{measures, tokens};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::utils::{
    CommitCounter, OpaqueRegions, with_renderer_surface_state,
};
use smithay::backend::renderer::{ExportMem, ImportMem, RendererSuper};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size};
use smithay::wayland::compositor::with_states;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::animation::Pose;
use crate::corners::{Effects, Shadow};
use crate::glass::{self, GlassState, Shape};
use beize_vulkan::pipeline::{SMOKE_HALVINGS, SMOKE_OFFSET, corner_extent, smoke_variance};

/// Light or dark: the background's colours, the glass's tint, and the
/// shell's ink (it hears it over beize-shell-v1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

impl Appearance {
    /// The colour of a window's title bar, encoded (sRGB) as the screen's
    /// picture is: the compositor's quads are not linear, as the apps' are.
    pub fn title_bar(self) -> [f32; 3] {
        let bar = match self {
            Appearance::Light => tokens::CHROME_LIGHT,
            Appearance::Dark => tokens::CHROME_DARK,
        }
        .bar;
        [bar.r, bar.g, bar.b].map(|c| f32::from(c) / 255.0)
    }

    /// The one it is not: the background drawn ahead for it.
    pub fn other(self) -> Appearance {
        match self {
            Appearance::Light => Appearance::Dark,
            Appearance::Dark => Appearance::Light,
        }
    }

    /// As the user chose it last (`keep`), else light, as macOS starts.
    /// `BEIZE_APPEARANCE=dark` or `light` in the desktop's environment wins
    /// (tests and screenshots).
    pub fn chosen() -> Appearance {
        let named = |name: &str| match name.trim() {
            "dark" => Some(Appearance::Dark),
            "light" => Some(Appearance::Light),
            _ => None,
        };
        std::env::var("BEIZE_APPEARANCE")
            .ok()
            .and_then(|v| named(&v))
            .or_else(|| {
                let file = stored()?;
                named(&std::fs::read_to_string(file).ok()?)
            })
            .unwrap_or(Appearance::Light)
    }

    /// Keeps the user's choice (the control center) for the next login: in
    /// the compositor's configuration directory (its unit's
    /// `ConfigurationDirectory`, ~/.config/beize) until Beize's settings
    /// hold it, as GNOME keeps its colour scheme in dconf.
    pub fn keep(self) {
        let Some(file) = stored() else {
            return;
        };
        let name = match self {
            Appearance::Light => "light\n",
            Appearance::Dark => "dark\n",
        };
        // Written beside and renamed over it: a crash leaves the old choice,
        // never an empty file.
        let next = file.with_extension("new");
        if let Err(e) = std::fs::write(&next, name).and_then(|()| std::fs::rename(&next, &file)) {
            tracing::warn!("keeping the appearance in {}: {e}", file.display());
        }
    }

    /// As the backdrop's shader and beize-shell-v1 number it.
    pub fn index(self) -> u32 {
        match self {
            Appearance::Light => 0,
            Appearance::Dark => 1,
        }
    }

    /// Beize glass of the appearance showing `shows` (ADR 0033 §6): what lies
    /// behind blurred by Dual Kawase – four halvings and two doublings back,
    /// the glass a quarter of the screen's size, soft enough for the filter
    /// to scale it up –, its saturation lifted, then the appearance's neutral
    /// tint at the density's alpha (`tokens`): the recipe of the menu glass
    /// the owner approved (31.10., 80 % of #F2F2F2), for every density.
    fn material(self, shows: glass::Material) -> Material {
        let tint = self.tint();
        let alpha = match shows {
            glass::Material::Thin => tint.thin,
            glass::Material::Medium => tint.medium,
            glass::Material::Dense => tint.dense,
            glass::Material::Preview => return self.preview_material(),
        };
        let linear = |c: u8| decoded(f32::from(c) / 255.0) * alpha;
        let c = tint.color;
        Material {
            down: 4,
            up: 2,
            offset: 2.0,
            saturation: 1.8,
            tint: [linear(c.r), linear(c.g), linear(c.b), alpha],
        }
    }

    /// The menu bar's ink the appearance suggests: its background is light
    /// in light, dark in dark (Beize's own background, ADR 0028 §6).
    fn tone(self) -> Tone {
        match self {
            Appearance::Light => Tone::Light,
            Appearance::Dark => Tone::Dark,
        }
    }

    fn tint(self) -> tokens::Tint {
        match self {
            Appearance::Light => tokens::TINT_LIGHT,
            Appearance::Dark => tokens::TINT_DARK,
        }
    }

    /// The snap preview's glass, in either appearance: minimal, only to see
    /// the place (the owner, 31.10.). One halving less than `material`: a
    /// sigma of 20 px instead of 44 (backdrop.frag's kernels computed), the
    /// colours as they are, a breath of white: 18 % as encoded on the mock-up
    /// he chose, about 13 % in linear light.
    fn preview_material(self) -> Material {
        let linear = decoded(f32::from(0xf6_u8) / 255.0) * PREVIEW_WHITE;
        Material {
            down: 3,
            up: 1,
            offset: 2.0,
            saturation: 1.0,
            tint: [linear, linear, linear, PREVIEW_WHITE],
        }
    }

    /// The rim of light along the glass (premultiplied): one for every
    /// density, softer on dark (the menu's, the owner, 28.10.: light, but not
    /// white).
    fn rim(self) -> [f32; 4] {
        let a = self.tint().rim;
        [a, a, a, a]
    }

    /// The hairline outside the rim (black's alpha).
    fn edge(self) -> f32 {
        self.tint().edge
    }
}

/// The white over the snap preview (`preview_material`). Its line is a
/// menu's light one since 0.5.131: the dark one of 31.10. (black 22 %
/// linear) set it apart from its glass (the owner on hardware).
const PREVIEW_WHITE: f32 = 0.13;

/// Where the chosen appearance is kept (`Appearance::keep`).
fn stored() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("CONFIGURATION_DIRECTORY")?;
    Some(std::path::Path::new(&dir).join("appearance"))
}

/// The glass's grain: about one and a half 8-bit steps either way, enough
/// to break banding in the soft gradient and give the glass a surface.
const GRAIN: f32 = 1.5 / 255.0;

/// How light the background behind the menu bar is: light wants dark ink,
/// dark wants light ink. The shell hears it over beize-shell-v1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Light,
    Dark,
}

/// The strip measured for the menu bar's tone: the bar, in points.
const BAR_STRIP: i32 = measures::MENU_BAR as i32;
/// White ink down to a contrast of 2:1: 1.05 / (L + 0.05) >= 2, so a
/// relative luminance L of at most 0.475 behind it. macOS keeps its bar
/// white on all but very light backgrounds (the owner's Mac; Apple names
/// no rule), below WCAG's 3:1 for controls – dark ink only where it is
/// really light.
const WHITE_UP_TO: f64 = 1.05 / 2.0 - 0.05;
/// The scrim: black, only within the bar, from `SCRIM_TOP` at the screen's
/// edge eased out (smoothstep) to nothing at the bar's bottom – no edge
/// below it. Barely seen (the owner: "du siehst ihn kaum, aber er ist
/// da"); Apple publishes no values: estimated, judged on screenshots.
/// In points.
const SCRIM_HEIGHT: i32 = measures::MENU_BAR as i32;
const SCRIM_TOP: f32 = 0.15;

/// The background's zoom goes in steps of this much at the screen's edges,
/// in pixels: less is not seen, and each step draws the whole screen. Its
/// spring creeps the last 4 px for 0.7 s: 170 whole screens at 240 Hz, in
/// steps 32.
const ZOOM_STEP: f64 = 0.125;

/// The part of a picture of `whole` pixels that shows `nearer` than it is,
/// about its centre, in steps of `ZOOM_STEP`.
fn nearer_part(whole: (f64, f64), nearer: f64) -> Rectangle<f64, Buffer> {
    // What is cut off at each end.
    let cut = |length: f64| (length * (1.0 - 1.0 / nearer) / 2.0 / ZOOM_STEP).round() * ZOOM_STEP;
    let (x, y) = (cut(whole.0), cut(whole.1));
    Rectangle::new((x, y).into(), (whole.0 - 2.0 * x, whole.1 - 2.0 * y).into())
}

/// How far, in points, the settling background may move behind glass before
/// that is blurred again. Glass blurs by 44 px at a scale of 1
/// (`Appearance::material`): an edge between black and white behind it,
/// moved by one, changes the blur by 2.3 of 255 steps at most, and its tint
/// takes half of that. Where the background comes to rest, it is blurred
/// once more.
const CREEP: f32 = 1.0;

/// Live glass is blurred again at most this often: each frame of a 60 Hz
/// screen, every fourth of a 240 Hz one, where a frame has a quarter of the
/// time. Blurred by 44 px, what moved in 15 ms is not seen, and blurring it
/// each frame was a third of an unlock's work (0.5.166).
const BLUR_EVERY: Duration = Duration::from_millis(15);

/// The frame live glass is readied for, and what it blurs.
pub struct Pace {
    /// When it shows.
    pub at: Duration,
    /// How long the screen shows a frame.
    pub refresh: Duration,
    /// Glass is blurred in it already: other glass takes one of the next, so
    /// that no frame pays for all of it.
    pub taken: bool,
    /// Since when the glass of this frame waits that waits longest: it goes
    /// before all other, or what lies in front would always come last.
    pub first: Option<Duration>,
}

/// When live glass was blurred, and since when what lies behind it is
/// another.
#[derive(Default)]
struct Turns {
    blurred: Option<Duration>,
    waits: Option<Duration>,
}

impl Turns {
    /// Whether glass whose background changed is blurred in this frame;
    /// otherwise it shows its last blur and waits for one of the next. It
    /// waits no longer than `BLUR_EVERY` for its own sake and twice as long
    /// for other glass: at 144 Hz four take their turns within that.
    fn due(&mut self, pace: &Pace) -> bool {
        let long = |since: Option<Duration>, most: Duration| {
            since.is_none_or(|since| pace.at.saturating_sub(since) >= most)
        };
        let waits = *self.waits.get_or_insert(pace.at);
        let turn = !pace.taken && pace.first.is_none_or(|first| waits <= first);
        pace.refresh >= BLUR_EVERY
            || long(self.blurred, BLUR_EVERY) && (turn || long(Some(waits), BLUR_EVERY * 2))
    }

    /// Blurred in this frame.
    fn taken(&mut self, pace: &Pace) {
        self.blurred = Some(pace.at);
        self.waits = None;
    }
}

/// The scrim's opacity in row `y` of a scrim `height` pixels high.
fn scrim_alpha(y: i32, height: i32) -> f32 {
    let t = ((y as f32 + 0.5) / height.max(1) as f32).min(1.0);
    SCRIM_TOP * (1.0 - t * t * (3.0 - 2.0 * t))
}

/// The shade over the greeter's background, in the scrim's place: how far
/// down, how much black; strongest where its white text lies (the owner,
/// 20.12.: the clock white on the light background too), below its glass,
/// which stays light. Half of it in the dark appearance.
const SHADE: [(f32, f32); 6] = [
    (0.0, 0.42),
    (0.24, 0.36),
    (0.44, 0.08),
    (0.64, 0.08),
    (0.88, 0.40),
    (1.0, 0.42),
];
/// Its column's pixels, stretched over the screen's height.
const SHADE_ROWS: i32 = 256;

/// The shade's opacity in row `y` of `height`.
fn shade_alpha(y: i32, height: i32, appearance: Appearance) -> f32 {
    let t = (y as f32 + 0.5) / height.max(1) as f32;
    let much = match appearance {
        Appearance::Light => 1.0,
        Appearance::Dark => 0.5,
    };
    SHADE
        .windows(2)
        .find(|pair| t <= pair[1].0)
        .map_or(SHADE[5].1, |pair| {
            let ((from, above), (to, below)) = (pair[0], pair[1]);
            above + (below - above) * (t - from) / (to - from)
        })
        * much
}

fn decoded(encoded: f32) -> f32 {
    if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// The background and its scrim for one screen size, scale and appearance.
pub struct Backdrop {
    size: Size<i32, Physical>,
    /// The screen's scale (ADR 0034).
    scale: Scale<f64>,
    appearance: Appearance,
    /// The background itself, which the glass reads too.
    picture: VkTexture,
    id: Id,
    /// How dark `background` last was: drawn again when that changes.
    dimmed: (CommitCounter, (f32, bool)),
    /// Whether it last showed nearer than it rests.
    settling: bool,
    tone: Tone,
    /// The strip's luminance once measured (`measure`), for `chosen`.
    luminance: Option<f64>,
    /// The strip behind the menu bar on its way back from the GPU; until
    /// it is (`measure`), `tone` is what the appearance suggests.
    measuring: Option<VkMapping>,
    scrim: VkTexture,
    /// The scrim's height in pixels.
    scrim_height: i32,
    /// The shade behind a cover: the greeter's, the lock screen's.
    shade: VkTexture,
    /// The glass below the menu bar over a fullscreen window (`plate`)
    /// until `LiveGlass` first gives it what lies behind: drawn again when
    /// its place changes.
    plate: (Id, CommitCounter, Option<Rectangle<i32, Logical>>),
    /// Counts the backdrops drawn: a glass element knows a new one by it.
    generation: u64,
}

impl Backdrop {
    /// Draws the background for a screen of `size` pixels at `scale` with
    /// the next frame and reads back the strip behind the menu bar without
    /// waiting for it (`measure`); `generation` numbers it.
    pub fn new(
        renderer: &mut VkRenderer,
        size: Size<i32, Physical>,
        scale: Scale<f64>,
        appearance: Appearance,
        generation: u64,
    ) -> Result<Backdrop> {
        let buffer: Size<i32, Buffer> = (size.w, size.h).into();
        let picture = renderer.draw_wallpaper(buffer, appearance.index())?;
        let scrim_height = crate::scale::pixels(SCRIM_HEIGHT, scale);
        let strip_height = crate::scale::pixels(BAR_STRIP, scale);
        let strip = Rectangle::from_size((buffer.w, strip_height.min(buffer.h)).into());
        let measuring = Some(renderer.copy_texture(&picture, strip, Fourcc::Abgr8888)?);
        let scrim = column(renderer, scrim_height, scrim_alpha)?;
        let shade = column(renderer, SHADE_ROWS, |y, h| shade_alpha(y, h, appearance))?;
        Ok(Backdrop {
            size,
            scale,
            appearance,
            picture,
            id: Id::new(),
            dimmed: (CommitCounter::default(), (0.0, false)),
            settling: false,
            tone: appearance.tone(),
            luminance: None,
            measuring,
            scrim,
            scrim_height,
            shade,
            plate: (Id::new(), CommitCounter::default(), None),
            generation,
        })
    }

    /// Dense glass over `rect`, square and without a rim: below the menu bar
    /// where a fullscreen window lies behind it. It reads the background
    /// until `LiveGlass` gives it what lies behind it, in the same frame.
    pub fn plate(&mut self, rect: Rectangle<i32, Logical>) -> Glass {
        let (id, commit, last) = &mut self.plate;
        if *last != Some(rect) {
            *last = Some(rect);
            commit.increment();
        }
        let rect = crate::scale::rect(rect, self.scale);
        Glass {
            id: id.clone(),
            commit: *commit,
            pieces: vec![Piece {
                rect,
                rest: rect,
                radius: 0.0,
                rim: [0.0; 4],
                edge: 0.0,
                opacity: 1.0,
            }],
            bounds: rect,
            shows: glass::Material::Dense,
            texture: Some(self.picture.clone()),
            covers: Rectangle::from_size(self.size),
            live: Some(Behind::Plate),
            region: None,
            reads: None,
            blur: None,
            see_through: false,
            smoke: None,
            opacity: 1.0,
        }
    }

    /// The place a dragged window would snap to, as live glass with the
    /// windows' corners and one flat line: what lies behind it, windows too,
    /// stays in view, a little blurred (`preview_material`). `LiveGlass` gives
    /// it what lies behind, in the same frame.
    pub fn snap_preview(
        &self,
        id: &Id,
        commit: CommitCounter,
        place: Rectangle<i32, Logical>,
    ) -> Glass {
        let rect = crate::scale::rect(place, self.scale);
        Glass {
            id: id.clone(),
            commit,
            pieces: vec![Piece {
                rect,
                rest: rect,
                radius: crate::corners::radius(self.scale),
                // The glass's light line (`PREVIEW_WHITE`).
                rim: self.appearance.rim(),
                edge: 0.0,
                opacity: 1.0,
            }],
            bounds: rect,
            shows: glass::Material::Preview,
            texture: Some(self.picture.clone()),
            covers: Rectangle::from_size(self.size),
            live: Some(Behind::SnapPreview),
            region: None,
            reads: None,
            blur: None,
            see_through: false,
            smoke: None,
            opacity: 1.0,
        }
    }

    /// The menu bar's ink: `plain`, on glass over a fullscreen window
    /// (`plate`) or in one colour with a maximized one, as the appearance has
    /// it, else as measured on the background.
    pub fn bar_tone(&self, plain: bool) -> Tone {
        if plain {
            self.appearance.tone()
        } else {
            self.tone
        }
    }

    /// Whether it is the background for a screen of `size` pixels at
    /// `scale` in `appearance`.
    pub fn is_for(
        &self,
        size: Size<i32, Physical>,
        scale: Scale<f64>,
        appearance: Appearance,
    ) -> bool {
        self.size == size && self.scale == scale && self.appearance == appearance
    }

    /// Chosen again, drawn and measured ahead (`State` keeps both
    /// appearances' per size): says its tone as `measure` did.
    pub fn chosen(&self) {
        if let Some(luminance) = self.luminance {
            say_tone(luminance, self.tone);
        }
    }

    /// Takes the tone from the strip read back once the GPU is done with
    /// it: a frame or two after the background is drawn, never waiting.
    /// Whether it is still on its way.
    pub fn measure(&mut self, renderer: &mut VkRenderer) -> bool {
        let Some(mapping) = self.measuring.take_if(|m| m.ready()) else {
            return self.measuring.is_some();
        };
        match renderer.map_texture(&mapping) {
            Ok(pixels) => {
                let luminance = luminance(pixels, self.size.w, self.scrim_height);
                self.tone = tone_of(luminance);
                self.luminance = Some(luminance);
                say_tone(luminance, self.tone);
            }
            Err(e) => tracing::warn!("measuring the background: {e}; ink as the appearance has it"),
        }
        false
    }

    /// The background, behind everything: its every pixel on one of the
    /// screen's, or `nearer` than that, about its centre
    /// (`Animations::background`); `covered` by the greeter or the lock
    /// screen, the shade lies over it so far, and on the desktop the
    /// `scrim` along its top, below the menu bar.
    pub fn background(&mut self, nearer: f64, covered: f32, scrim: bool) -> Background {
        let (commit, last) = &mut self.dimmed;
        if *last != (covered, scrim) {
            *last = (covered, scrim);
            commit.increment();
        }
        let whole = (f64::from(self.size.w), f64::from(self.size.h));
        let src = nearer_part(whole, nearer);
        self.settling = src.loc != Point::default();
        Background {
            id: self.id.clone(),
            commit: *commit,
            picture: self.picture.clone(),
            src,
            size: self.size,
            dim: Dim {
                shade: (covered > 0.0).then(|| (self.shade.clone(), covered)),
                scrim: scrim.then(|| (self.scrim.clone(), self.scrim_height)),
            },
        }
    }

    /// The background, while it is nearer than it rests, for live glass
    /// (`LiveGlass::update`).
    pub fn settles(&self) -> Option<&Id> {
        self.settling.then_some(&self.id)
    }

    /// The glass below `surface`, a panel or a popup of one at `at`, if it
    /// asked for one, and the shadows of its shapes if it wants them: it
    /// gets what lies behind it from `LiveGlass`.
    pub fn glass(
        &mut self,
        surface: &WlSurface,
        at: Point<i32, Logical>,
        pose: Pose,
    ) -> Option<(Vec<Glass>, Vec<Shadow>)> {
        let (state, drawn) = self.drawn(surface, at, pose);
        let drawn = drawn?;
        // An app's glass stays on its surface.
        let own = state.confined.then(|| {
            Rectangle::from_size(
                with_renderer_surface_state(surface, |s| s.surface_size())
                    .flatten()
                    .unwrap_or_default(),
            )
        });
        let ids = (drawn.id, drawn.commit, drawn.shadows);
        let (glass, shadows) = self.glass_of(surface, &state, own, ids, at, pose)?;
        let parts = glass.split(crate::scale::pixels(NEAR, self.scale));
        Some((parts, shadows))
    }

    /// What is left of `surface`'s glass at `at` once its surface goes (a
    /// dialog closing, `animation`): shown as it was, by its own ids.
    pub fn ghost(&self, surface: &WlSurface, at: Point<i32, Logical>) -> Option<Ghost> {
        let (state, _) = self.drawn(surface, at, Pose::still());
        if state.shapes.is_empty() {
            return None;
        }
        Some(Ghost {
            surface: surface.clone(),
            shadows: state.shapes.iter().map(|_| Id::new()).collect(),
            state,
            id: Id::new(),
            commit: CommitCounter::default(),
        })
    }

    /// A ghost's glass at `at`, as `pose` shows it.
    pub fn ghost_glass(
        &mut self,
        ghost: &mut Ghost,
        at: Point<i32, Logical>,
        pose: Pose,
    ) -> Option<(Glass, Vec<Shadow>)> {
        ghost.commit.increment();
        let ids = (ghost.id.clone(), ghost.commit, ghost.shadows.clone());
        let surface = ghost.surface.clone();
        self.glass_of(&surface, &ghost.state, None, ids, at, pose)
    }

    /// The smoke the shell asked for around the glass of `surface` in `place`
    /// (`tokens::SMOKE`): what lies there blurred, sharp again `reach` away;
    /// to lie behind every panel, so the menu bar's text stays sharp. It
    /// stays where it is as its dialog moves, and gets sharper as it fades:
    /// a blur blended over the sharp picture would show both.
    pub fn smoke(
        &self,
        surface: &WlSurface,
        place: Rectangle<i32, Logical>,
        pose: Pose,
    ) -> Option<Glass> {
        let smoke = with_states(surface, |states| {
            states.cached_state.get::<GlassState>().current().smoke
        })?;
        self.smoke_of(surface, smoke, place, pose)
    }

    /// A ghost's smoke in `place`, as `pose` shows it.
    pub fn ghost_smoke(
        &self,
        ghost: &Ghost,
        place: Rectangle<i32, Logical>,
        pose: Pose,
    ) -> Option<Glass> {
        self.smoke_of(&ghost.surface, ghost.state.smoke?, place, pose)
    }

    fn smoke_of(
        &self,
        surface: &WlSurface,
        (rect, shade): (Rectangle<i32, Logical>, f32),
        place: Rectangle<i32, Logical>,
        pose: Pose,
    ) -> Option<Glass> {
        let around = self.on_screen(place.loc, rect);
        let look = SmokeLook {
            around,
            reach: crate::scale::length(tokens::SMOKE.reach, self.scale),
            sigma: crate::scale::length(tokens::SMOKE.sigma, self.scale)
                * pose.opacity.clamp(0.0, 1.0),
            shade: shade * pose.opacity.clamp(0.0, 1.0),
        };
        let reach = look.reach.ceil() as i32;
        let reached = |rect: Rectangle<i32, Physical>| {
            Rectangle::new(
                (rect.loc.x - reach, rect.loc.y - reach).into(),
                (rect.size.w + 2 * reach, rect.size.h + 2 * reach).into(),
            )
            .intersection(Rectangle::from_size(self.size))
        };
        let bounds = reached(around)?;
        Some(Glass {
            id: Id::new(),
            commit: CommitCounter::default(),
            pieces: Vec::new(),
            bounds,
            shows: glass::Material::Thin,
            texture: None,
            covers: bounds,
            live: Some(Behind::Smoke(surface.clone())),
            region: None,
            reads: None,
            blur: None,
            see_through: false,
            smoke: Some(Smoke {
                look,
                pictures: None,
            }),
            opacity: 1.0,
        })
    }

    /// The glass of `state` at `at`, cut to `own` (an app's), by `ids`
    /// (its own, its commit, its shadows'), as `pose` shows it.
    fn glass_of(
        &self,
        surface: &WlSurface,
        state: &GlassState,
        own: Option<Rectangle<i32, Logical>>,
        (id, commit, shadow_ids): (Id, CommitCounter, Vec<Id>),
        at: Point<i32, Logical>,
        pose: Pose,
    ) -> Option<(Glass, Vec<Shadow>)> {
        let pieces: Vec<Piece> = state
            .shapes
            .iter()
            .filter_map(|shape| match own {
                Some(own) => shape.rect.intersection(own).map(|rect| (shape, rect)),
                None => Some((shape, shape.rect)),
            })
            .map(|(shape, rect)| (shape, self.on_screen(at, rect)))
            .map(|(shape, rest)| Piece {
                rect: pose.rect(rest),
                rest,
                radius: crate::scale::length(shape.radius, self.scale) * pose.scale as f32,
                rim: if shape.rim {
                    self.appearance.rim()
                } else {
                    [0.0; 4]
                },
                edge: if shape.rim {
                    self.appearance.edge()
                } else {
                    0.0
                },
                opacity: shape.opacity,
            })
            .filter(|piece| piece.opacity > 0.0)
            .collect();
        let bounds = pieces.iter().map(|p| p.rect).reduce(|a, b| a.merge(b))?;
        let reads = if pose.is_still() {
            None
        } else {
            state
                .shapes
                .iter()
                .filter_map(|shape| match own {
                    Some(own) => shape.rect.intersection(own),
                    None => Some(shape.rect),
                })
                .map(|rect| self.on_screen(at, rect))
                .reduce(|a, b| a.merge(b))
                .map(|whole| whole.merge(bounds))
        };
        let shadows = if state.shadow == glass::Height::None {
            Vec::new()
        } else {
            pieces
                .iter()
                .zip(shadow_ids)
                .map(|(p, id)| {
                    Shadow::below_glass(id, commit, p.rect, p.radius, state.shadow, self.scale)
                        .faded(pose.opacity * p.opacity)
                })
                .collect()
        };
        let glass = Glass {
            id,
            commit,
            pieces,
            bounds,
            shows: state.material,
            texture: Some(self.picture.clone()),
            covers: Rectangle::from_size(self.size),
            live: Some(Behind::Panel(surface.clone(), 0)),
            region: None,
            reads,
            blur: None,
            see_through: false,
            smoke: None,
            opacity: pose.opacity,
        };
        Some((glass, shadows))
    }

    /// A shape's `rect` on a surface at `at`, in pixels: from the surface's
    /// corner on a whole pixel, as its content lies (`scene`).
    fn on_screen(
        &self,
        at: Point<i32, Logical>,
        rect: Rectangle<i32, Logical>,
    ) -> Rectangle<i32, Physical> {
        let mut rect = crate::scale::rect(rect, self.scale);
        rect.loc += crate::scale::point(at, self.scale);
        rect
    }

    /// The glass state of `surface` at `at`, and its ids and commit, which
    /// counts each change of what it is drawn for.
    fn drawn(
        &self,
        surface: &WlSurface,
        at: Point<i32, Logical>,
        pose: Pose,
    ) -> (GlassState, Option<Ids>) {
        with_states(surface, |states| {
            let state = states.cached_state.get::<GlassState>().current().clone();
            states
                .data_map
                .insert_if_missing_threadsafe(|| Mutex::new(Drawn::default()));
            let ids = states.data_map.get::<Mutex<Drawn>>().and_then(|drawn| {
                let mut drawn = drawn.lock().ok()?;
                let key = (!state.shapes.is_empty()).then(|| {
                    let shapes = state.shapes.clone();
                    let look = (state.material, state.shadow);
                    (shapes, look, at, self.generation, pose)
                });
                if drawn.last != key {
                    drawn.last = key;
                    drawn.commit.increment();
                }
                while drawn.shadows.len() < state.shapes.len() {
                    drawn.shadows.push(Id::new());
                }
                Some(Ids {
                    id: drawn.id.clone(),
                    commit: drawn.commit,
                    shadows: drawn.shadows.clone(),
                })
            });
            (state, ids)
        })
    }
}

/// What live glass lies below: a panel that asked for it, the menu bar
/// over a fullscreen window (`plate`), the place a dragged window would
/// snap to, or a panel's smoke.
#[derive(Clone, PartialEq)]
pub enum Behind {
    /// A panel's glass, the part of it (`Glass::split`).
    Panel(WlSurface, usize),
    Plate,
    SnapPreview,
    Smoke(WlSurface),
}

/// A smoke (`Backdrop::smoke`): how it blurs, and what it reads –
/// `LiveGlass`'s copy of what lies behind and its halvings.
struct Smoke {
    look: SmokeLook,
    pictures: Option<Arc<Mutex<LiveBlur>>>,
}

/// How what lies behind a smoke of `sigma` px is halved: as often as it
/// takes to blur that much (`smoke_variance`), its colours as they are.
fn smoke_material(sigma: f32) -> Material {
    let down = (1..SMOKE_HALVINGS)
        .find(|&k| smoke_variance(k) >= sigma * sigma)
        .unwrap_or(SMOKE_HALVINGS);
    Material {
        down,
        up: 0,
        offset: SMOKE_OFFSET,
        saturation: 1.0,
        tint: [0.0; 4],
    }
}

/// How light the background is behind the menu bar, the scrim over it as
/// a frame blends it (on the colours as encoded): the mean relative
/// luminance of its strip `pixels`, `width` wide, against white ink's
/// least contrast.
///
/// Each row's 256 linear values once: a `powf` per value and row, not
/// three per pixel (1.9 ms for 2560 × 32 on the owner's PC, a late frame
/// at each switch on 0.5.134).
fn luminance(pixels: &[u8], width: i32, scrim_height: i32) -> f64 {
    let width = width.max(1) as usize;
    let mut sum = 0.0;
    let mut n = 0.0;
    for (y, row) in pixels.chunks(width * 4).enumerate() {
        let keep = 1.0 - scrim_alpha(y as i32, scrim_height);
        let linear: [f64; 256] =
            std::array::from_fn(|c| f64::from(decoded(c as f32 / 255.0 * keep)));
        for p in row.as_chunks::<4>().0 {
            sum += 0.2126 * linear[usize::from(p[0])]
                + 0.7152 * linear[usize::from(p[1])]
                + 0.0722 * linear[usize::from(p[2])];
            n += 1.0;
        }
    }
    sum / f64::max(n, 1.0)
}

fn tone_of(luminance: f64) -> Tone {
    if luminance > WHITE_UP_TO {
        Tone::Light
    } else {
        Tone::Dark
    }
}

/// The line the smoke waits for (`DARK_MEASURED`).
fn say_tone(luminance: f64, tone: Tone) {
    tracing::info!("background behind the menu bar: luminance {luminance:.3}, {tone:?}");
}

/// One column `height` pixels high, stretched across the screen (the scrim,
/// the shade): black of the opacity `alpha` gives its rows, premultiplied.
fn column(
    renderer: &mut VkRenderer,
    height: i32,
    alpha: impl Fn(i32, i32) -> f32,
) -> Result<VkTexture> {
    let height = height.max(1);
    let mut data = Vec::with_capacity(height as usize * 4);
    for y in 0..height {
        data.extend_from_slice(&[0, 0, 0, (alpha(y, height) * 255.0).round() as u8]);
    }
    renderer.import_memory(&data, Fourcc::Abgr8888, (1, height).into(), false)
}

/// The background as a frame shows it (`Backdrop::background`).
pub struct Background {
    id: Id,
    commit: CommitCounter,
    picture: VkTexture,
    src: Rectangle<f64, Buffer>,
    size: Size<i32, Physical>,
    dim: Dim,
}

impl Element for Background {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.src
    }

    /// In pixels already, at any scale.
    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        Rectangle::from_size(self.size)
    }

    /// Nothing below it is drawn.
    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::from_slice(&[self.geometry(scale)])
    }
}

impl<R: Effects> RenderElement<R> for Background {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
    ) -> std::result::Result<(), <R as RendererSuper>::Error> {
        R::draw_background(frame, &self.picture, src, dst, damage, &self.dim);
        Ok(())
    }
}

/// What a glass is drawn for: its shapes, its material, whether they cast
/// shadows, the surface's place and the backdrop's generation.
type DrawnFor = (
    Vec<Shape>,
    (glass::Material, glass::Height),
    Point<i32, Logical>,
    u64,
    Pose,
);

/// What a surface's glass was last drawn for, in its data, and the ids of
/// its shapes' shadows.
struct Drawn {
    id: Id,
    commit: CommitCounter,
    last: Option<DrawnFor>,
    shadows: Vec<Id>,
}

impl Default for Drawn {
    fn default() -> Drawn {
        Drawn {
            id: Id::new(),
            commit: CommitCounter::default(),
            last: None,
            shadows: Vec::new(),
        }
    }
}

/// A surface's glass's ids and commit (`Drawn`).
struct Ids {
    id: Id,
    commit: CommitCounter,
    shadows: Vec<Id>,
}

/// One place of a glass on the screen: a rectangle with round corners of
/// `radius`, and its rim of light (premultiplied; clear for none).
#[derive(Clone, Copy, Debug)]
struct Piece {
    rect: Rectangle<i32, Physical>,
    /// Where it lies once its dialog no longer moves.
    rest: Rectangle<i32, Physical>,
    radius: f32,
    rim: [f32; 4],
    /// The hairline outside it (black's alpha; 0 for none).
    edge: f32,
    /// How much of it shows, 0 to 1, times the glass's `opacity`.
    opacity: f32,
}

/// The glass below a panel or a popup of one, in one place or more: drawn
/// again when its shapes, its place or what it shows changes.
pub struct Glass {
    id: Id,
    commit: CommitCounter,
    pieces: Vec<Piece>,
    /// All of them.
    bounds: Rectangle<i32, Physical>,
    /// Its material, tinted for the appearance.
    shows: glass::Material,
    /// A blurred copy of what lies in `covers` (the screen's coordinates).
    texture: Option<VkTexture>,
    covers: Rectangle<i32, Physical>,
    /// Live glass: what it lies below (`LiveGlass`).
    live: Option<Behind>,
    /// Live glass: what lies behind it (`LiveGlass::update`),
    /// its place in the frame – what lies there is drawn again when it is
    /// blurred.
    region: Option<Rectangle<i32, Physical>>,
    /// While its dialog grows or shrinks: where it reads, the whole shape and
    /// the shown one, so the pictures it blurs through keep their size –
    /// read where it showed, they were made anew each frame (audit of
    /// 0.5.130), and blurred again.
    reads: Option<Rectangle<i32, Physical>>,
    /// Live glass blurred again in this frame: by the frame itself, of what
    /// it drew behind it (`Effects::blur_behind`).
    blur: Option<Arc<Mutex<LiveBlur>>>,
    /// A smoke instead of glass.
    smoke: Option<Smoke>,
    /// Hides nothing behind it in this frame (`hides_nothing`).
    see_through: bool,
    /// Fades in and out with its dialog (`animation`), 1 whole.
    opacity: f32,
}

/// The glass of a surface gone (`Backdrop::ghost`), shown while its dialog
/// fades out.
pub struct Ghost {
    surface: WlSurface,
    state: GlassState,
    id: Id,
    commit: CommitCounter,
    shadows: Vec<Id>,
}

impl Glass {
    /// Faded to `opacity` (the snap preview coming and going).
    pub fn faded(mut self, opacity: f32) -> Glass {
        self.opacity = opacity;
        self
    }

    /// Split into parts whose live regions – the pieces and `margin` around
    /// – do not overlap, each blurred on its own, as macOS blurs each
    /// NSVisualEffectView and Windows each acrylic brush: the lock screen's
    /// field and its power button in the corner were blurred as the
    /// rectangle around both, 3.7 times what they need (audit of 21.12.).
    /// By where they rest: moving, a panel has the same parts (until 29.12.
    /// it was one then, and each unlock blurred that rectangle again).
    /// Live glass of a panel only; in the order of their first pieces.
    pub fn split(self, margin: i32) -> Vec<Glass> {
        let Some(Behind::Panel(surface, _)) = self.live.clone() else {
            return vec![self];
        };
        let parts = parts(&self.pieces, margin);
        if parts.len() < 2 {
            return vec![self];
        }
        parts
            .into_iter()
            .enumerate()
            .filter_map(|(k, part)| {
                let pieces: Vec<Piece> = part.iter().map(|&i| self.pieces[i]).collect();
                let bounds = pieces.iter().map(|p| p.rect).reduce(|a, b| a.merge(b))?;
                let reads = self
                    .reads
                    .map(|_| pieces.iter().fold(bounds, |all, p| all.merge(p.rest)));
                Some(Glass {
                    id: if k == 0 { self.id.clone() } else { Id::new() },
                    commit: self.commit,
                    pieces,
                    bounds,
                    shows: self.shows,
                    texture: self.texture.clone(),
                    covers: self.covers,
                    live: Some(Behind::Panel(surface.clone(), k)),
                    region: None,
                    reads,
                    blur: None,
                    see_through: false,
                    smoke: None,
                    opacity: self.opacity,
                })
            })
            .collect()
    }

    /// A smoke behind it is blurred again in this frame and reads what lies
    /// below: left out there, the glass itself, still on the screen, would
    /// glow out of its edges.
    pub fn hides_nothing(&mut self) {
        self.see_through = true;
    }

    /// Whether it is a smoke (`Backdrop::smoke`).
    pub fn is_smoke(&self) -> bool {
        self.smoke.is_some()
    }

    /// The frame blurs what lies behind it again.
    pub fn blurring(&self) -> bool {
        self.blur.is_some()
    }

    /// What live glass lies below; it shows what lies behind it.
    pub fn live(&self) -> Option<&Behind> {
        self.live.as_ref()
    }

    /// Stays as it is: no longer live, its panel gone (`keep_panels`) –
    /// showing its last blur, if a frame drew one.
    pub fn freeze(&mut self) {
        if let Some(blur) = &self.blur
            && let Ok(blur) = blur.lock()
            && blur.drawn
            && let Some(last) = blur.chain.last()
        {
            self.texture = Some(last.clone());
            self.covers = self.place();
        }
        self.live = None;
        self.blur = None;
    }

    /// Where it lies on the screen, in pixels: its region when live, else
    /// its pieces.
    fn place(&self) -> Rectangle<i32, Physical> {
        self.region.unwrap_or(self.bounds)
    }
}

impl Element for Glass {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        let size = self.place().size;
        Rectangle::from_size((f64::from(size.w), f64::from(size.h)).into())
    }

    /// In pixels already, at any scale (`place`).
    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.place()
    }

    /// Its opacity, so a change of it alone damages it: the last step of a
    /// fade is drawn too.
    fn alpha(&self) -> f32 {
        self.opacity
    }

    /// All of each piece but its corners: what lies below is not drawn – but
    /// when the frame blurs it again or a smoke behind it (`see_through`),
    /// which reads what lies below, or when it has nothing to show.
    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        // It lies over the frame, blended.
        if self.is_smoke() {
            return OpaqueRegions::default();
        }
        let reads = self.blur.is_some() || self.see_through;
        if reads || self.texture.is_none() || self.opacity < 1.0 {
            return OpaqueRegions::default();
        }
        let origin = self.geometry(scale).loc;
        let mut regions = Vec::new();
        // A piece fading shows what lies below.
        for piece in self.pieces.iter().filter(|p| p.opacity >= 1.0) {
            let (w, h) = (piece.rect.size.w, piece.rect.size.h);
            let c = corner_extent(piece.radius, w as f32, h as f32).ceil() as i32;
            if 2 * c >= w || 2 * c >= h {
                continue;
            }
            let at = piece.rect.loc - origin;
            regions.extend([
                Rectangle::new((at.x + c, at.y).into(), (w - 2 * c, h).into()),
                Rectangle::new((at.x, at.y + c).into(), (c, h - 2 * c).into()),
                Rectangle::new((at.x + w - c, at.y + c).into(), (c, h - 2 * c).into()),
            ]);
        }
        OpaqueRegions::from_slice(&regions)
    }
}

impl<R: Effects> RenderElement<R> for Glass {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
    ) -> std::result::Result<(), <R as RendererSuper>::Error> {
        let origin = dst.loc - self.place().loc;
        let mut texture = self.texture.clone();
        let mut covers = Rectangle::new(self.covers.loc + origin, self.covers.size);
        if let Some(blur) = &self.blur
            && let Ok(mut blur) = blur.lock()
        {
            let blur = &mut *blur;
            match R::blur_behind(frame, dst, &blur.how, &blur.chain) {
                Ok(glass) => {
                    texture = Some(glass);
                    covers = dst;
                    blur.drawn = true;
                }
                Err(e) => tracing::warn!("live glass: {e:?}"),
            }
        }
        if let Some(smoke) = &self.smoke {
            if let Some(pictures) = &smoke.pictures
                && let Ok(pictures) = pictures.lock()
                && pictures.drawn
            {
                let look = SmokeLook {
                    around: Rectangle::new(smoke.look.around.loc + origin, smoke.look.around.size),
                    ..smoke.look
                };
                R::draw_smoke(frame, dst, damage, &pictures.chain, &look);
            }
            return Ok(());
        }
        let Some(texture) = texture else {
            return Ok(());
        };
        let flat = self.shows == glass::Material::Preview;
        let grain = if flat { 0.0 } else { GRAIN };
        for piece in &self.pieces {
            let shape = Rectangle::new(piece.rect.loc + origin, piece.rect.size);
            // The damage, given within `dst`, within the piece.
            let damage: Vec<_> = damage
                .iter()
                .filter_map(|d| Rectangle::new(d.loc + dst.loc, d.size).intersection(shape))
                .map(|d| Rectangle::new(d.loc - shape.loc, d.size))
                .collect();
            if damage.is_empty() {
                continue;
            }
            R::draw_glass(
                frame,
                shape,
                &damage,
                shape,
                piece.radius,
                &texture,
                covers,
                grain,
                piece.rim,
                piece.edge,
                flat,
                self.opacity * piece.opacity,
            );
        }
        Ok(())
    }
}

/// Pieces of glass nearer to each other than twice this (in points) are
/// blurred as one (`parts`).
const NEAR: i32 = 64;

/// Where glass that moves, or a smoke, reads goes in steps of this many
/// points: it grew by a pixel in each frame of an unlock, and each time was
/// blurred again through new pictures.
const READ_STEP: i32 = 32;

/// `rect` grown to whole steps of `step` pixels.
fn stepped(rect: Rectangle<i32, Physical>, step: i32) -> Rectangle<i32, Physical> {
    let step = step.max(1);
    let end = rect.loc + rect.size;
    let low = |v: i32| v.div_euclid(step) * step;
    let (x, y) = (low(rect.loc.x), low(rect.loc.y));
    let size = (low(end.x + step - 1) - x, low(end.y + step - 1) - y);
    Rectangle::new((x, y).into(), size.into())
}

/// What live glass blurs through, kept from one change to the next: its
/// `LiveGlass` prepares it, the frame that blurs draws it (`Glass::draw`).
pub struct LiveBlur {
    how: Material,
    /// The pictures of the blur; the last is the glass.
    chain: Vec<VkTexture>,
    /// A frame blurred into `chain` as it is now: its last picture shows.
    drawn: bool,
}

/// An element behind live glass, as a frame showed it: what is compared
/// with the next to know whether the glass needs blurring again.
#[derive(Clone, PartialEq)]
struct Seen {
    id: Id,
    commit: CommitCounter,
    geometry: Rectangle<i32, Physical>,
    /// What Smithay's damage tracker compares too: an element that only
    /// fades or shows another part of its buffer (a zoom) changes nothing
    /// else.
    alpha: f32,
    src: Rectangle<f64, smithay::utils::Buffer>,
}

/// Live glass (ADR 0028 §6): what lies behind a panel or the menu bar over
/// a fullscreen window – windows, their shadows, the background – blurred
/// by the frame itself, in its submission, as KWin's blur does: drawing
/// back to front, the frame stops at the glass and blurs what it drew in the
/// glass's region (`VkFrame::blur_behind`). That region is
/// drawn whole then, windows in front of the glass hiding nothing of it
/// (`Rounded::hides_nothing`) – the screen held the glass there – and only when
/// something behind changed in it: otherwise the glass shows the last blur
/// and costs nothing. Lifted and tinted as base glass is, so the two look
/// the same over the background alone.
pub struct LiveGlass {
    behind: Behind,
    /// Where it reads, on the screen: what lies behind it, nothing beside.
    region: Option<Rectangle<i32, Physical>>,
    /// The appearance, material and scale it was blurred for last.
    look: Option<(Appearance, glass::Material, u64)>,
    /// What lay behind it in the region at the last frame, back to front.
    seen: Vec<Seen>,
    /// Where its pieces lay, and how much of each showed, at the last
    /// frame: moved within a kept region, they are drawn again though the
    /// blur stays.
    pieces: Vec<(Rectangle<i32, Physical>, u32)>,
    /// How a smoke blurred at the last frame: another look is drawn again,
    /// from the same halvings.
    smoke: Option<SmokeLook>,
    turns: Turns,
    blur: Arc<Mutex<LiveBlur>>,
    id: Id,
    commit: CommitCounter,
}

impl LiveGlass {
    /// What lies behind it changed since it was blurred, at the last frame it
    /// showed in, since then: it needs another, even if nothing else does.
    pub fn waits(&self) -> Option<Duration> {
        self.turns.waits
    }

    /// Live glass below `behind`.
    pub fn new(behind: Behind) -> LiveGlass {
        LiveGlass {
            behind,
            region: None,
            look: None,
            seen: Vec::new(),
            pieces: Vec::new(),
            smoke: None,
            turns: Turns::default(),
            blur: Arc::new(Mutex::new(LiveBlur {
                how: Appearance::Light.material(glass::Material::Thin),
                chain: Vec::new(),
                drawn: false,
            })),
            id: Id::new(),
            commit: CommitCounter::default(),
        }
    }

    pub fn is_for(&self, behind: &Behind) -> bool {
        &self.behind == behind
    }

    /// Whether it is still wanted: its panel alive or shown while it closes
    /// (`Ghost`: dropped each frame, a closing menu was blurred 46 times
    /// instead of once), the menu bar's while a fullscreen window lies below
    /// it (`plated`).
    /// `shown`: what lies behind the glass of this frame. A panel hidden by a
    /// fullscreen window keeps its blur; an app's goes when it stops showing,
    /// so a client cannot pile up blur with surfaces it keeps.
    pub fn wanted(&self, plated: bool, shown: &[Behind]) -> bool {
        match &self.behind {
            Behind::Panel(surface, _) => {
                shown.contains(&self.behind)
                    || surface.is_alive()
                        && !with_states(surface, |states| {
                            states.cached_state.get::<GlassState>().current().confined
                        })
            }
            Behind::Plate => plated,
            // Gone with the drag, or the control center: its blur costs
            // nothing until the next.
            Behind::SnapPreview | Behind::Smoke(_) => shown.contains(&self.behind),
        }
    }

    /// Readies the panel's glass `glass` on a `screen` of `scale` for this
    /// frame, with what lies `behind` it (front to back): blurred again by
    /// the frame if something there changed since the last, else the last
    /// blur. The blur reaches as far in points at any scale: its steps
    /// grow with the factor. `smokes` behind it do not count: what lies
    /// behind them does, and glass blurs far more than they do. Nor does the
    /// background that `settles`, until it moved by `CREEP`. `pace` says
    /// whether it is its turn (`Turns`): until then it shows its last blur, as
    /// long as that reaches it.
    #[allow(clippy::too_many_arguments)]
    pub fn update<E: RenderElement<VkRenderer>>(
        &mut self,
        renderer: &mut VkRenderer,
        behind: &[E],
        glass: &mut Glass,
        (screen, scale): (Size<i32, Physical>, Scale<f64>),
        appearance: Appearance,
        smokes: &[Id],
        settles: Option<&Id>,
        pace: &Pace,
    ) -> Result<()> {
        // Not yet seen, it waits: the frame its panel comes in blurs enough.
        if let Some(smoke) = &glass.smoke
            && self.look.is_none()
            && smoke.look.sigma < 1.0
        {
            return Ok(());
        }
        let s = glass.reads.unwrap_or(glass.bounds);
        let least = s
            .intersection(Rectangle::from_size(screen))
            .context("live glass off the screen")?;
        let mut needed = least;
        let moves = glass.is_smoke() || glass.reads.is_some();
        if moves {
            let step = crate::scale::pixels(READ_STEP, scale);
            needed = stepped(needed, step)
                .intersection(Rectangle::from_size(screen))
                .unwrap_or(needed);
        }
        let seen_in = |region: Rectangle<i32, Physical>| -> Vec<Seen> {
            let mut covering = Covering::over(region);
            let mut seen: Vec<_> = behind
                .iter()
                .filter(|e| !smokes.contains(e.id()))
                .filter(|e| {
                    let place = e.geometry(scale);
                    let opaque = e.opaque_regions(scale);
                    covering.shows(place, opaque.iter().map(|o| (o.loc + place.loc, o.size)))
                })
                .map(|e| Seen {
                    id: e.id().clone(),
                    commit: e.current_commit(),
                    geometry: e.geometry(scale),
                    alpha: e.alpha(),
                    src: e.src(),
                })
                .collect();
            seen.reverse();
            seen
        };
        let blur = self.blur.clone();
        let mut blur = blur
            .lock()
            .map_err(|_| error("live glass's blur poisoned"))?;
        let look = (appearance, glass.shows, scale.x.to_bits());
        let fresh = !blur.drawn || self.look != Some(look);
        // At rest exactly what lies behind it, without the steps it moved in.
        let mut region = blurred_region(self.region, needed, fresh || !moves);
        let mut seen = seen_in(region);
        let reaches = |r: Rectangle<i32, Physical>| r.contains_rect(least);
        let last = self.region.filter(|last| !fresh && reaches(*last));
        let mut again = last.is_none();
        if let Some(last) = last {
            let most = f64::from(crate::scale::length(CREEP, scale));
            let held = held(&self.seen, &seen, settles, most);
            let changed = changed_in(&self.seen, &held, behind, region, scale);
            if !changed && region == last {
                // Still as it was blurred, so what it creeps adds up.
                seen = held;
                self.turns.waits = None;
            } else if !self.turns.due(pace) {
                region = last;
                seen = self.seen.clone();
            } else if !changed {
                again = true;
            } else {
                again = true;
                // Blurred again anyway: only as far as the glass needs.
                if region != needed {
                    region = needed;
                    seen = seen_in(region);
                }
            }
        }
        if again {
            self.turns.taken(pace);
        }
        self.seen = seen;
        self.region = Some(region);
        self.look = Some(look);
        let pieces: Vec<_> = glass
            .pieces
            .iter()
            .map(|p| (p.rect, (p.opacity * glass.opacity).to_bits()))
            .collect();
        let smoke = glass.smoke.as_ref().map(|s| s.look);
        if (pieces != self.pieces || smoke != self.smoke) && !again {
            self.commit.increment();
        }
        self.pieces = pieces;
        self.smoke = smoke;
        if again {
            blur.how = if smoke.is_some() {
                smoke_material(crate::scale::length(tokens::SMOKE.sigma, scale))
            } else {
                let mut how = appearance.material(glass.shows);
                how.offset = crate::scale::length(how.offset, scale);
                how
            };
            let size = (region.size.w, region.size.h).into();
            let blur = &mut *blur;
            renderer.prepare_glass(size, &blur.how, &mut blur.chain)?;
            blur.drawn = false;
            self.commit.increment();
            // The frame gives it the new blur (`Glass::draw`); should that
            // fail, it shows the background it came with.
            glass.blur = Some(self.blur.clone());
        } else if let Some(last) = blur.chain.last() {
            glass.texture = Some(last.clone());
            glass.covers = region;
        }
        if let Some(smoke) = &mut glass.smoke {
            smoke.pictures = Some(self.blur.clone());
        }
        glass.region = Some(region);
        glass.id = self.id.clone();
        glass.commit = self.commit;
        Ok(())
    }
}

/// What still shows in a region, gone through front to back: what lies under
/// an opaque window does not count for glass over it. Until 29.12. the dock's
/// was blurred for a background that settled behind a window over all of it.
struct Covering(Vec<Rectangle<i32, Physical>>);

impl Covering {
    fn over(region: Rectangle<i32, Physical>) -> Covering {
        Covering(vec![region])
    }

    /// Whether some of `place` shows, whose `opaque` parts then cover what
    /// lies behind.
    fn shows(
        &mut self,
        place: Rectangle<i32, Physical>,
        opaque: impl Iterator<Item = (Point<i32, Physical>, Size<i32, Physical>)>,
    ) -> bool {
        let shows = self.0.iter().any(|left| left.overlaps(place));
        if shows {
            let opaque = opaque.map(|(at, size)| Rectangle::new(at, size));
            self.0 = Rectangle::subtract_rects_many(self.0.iter().copied(), opaque);
        }
        shows
    }
}

/// Which of `pieces` go together (their indices): those whose rects at rest,
/// grown by `margin` on each side, overlap – directly or through others.
fn parts(pieces: &[Piece], margin: i32) -> Vec<Vec<usize>> {
    let grown = |r: Rectangle<i32, Physical>| {
        Rectangle::<i32, Physical>::new(
            (r.loc.x - margin, r.loc.y - margin).into(),
            (r.size.w + 2 * margin, r.size.h + 2 * margin).into(),
        )
    };
    let mut part: Vec<usize> = (0..pieces.len()).collect();
    let root = |part: &[usize], mut i: usize| {
        while part[i] != i {
            i = part[i];
        }
        i
    };
    for a in 0..pieces.len() {
        for b in a + 1..pieces.len() {
            if grown(pieces[a].rest).overlaps(grown(pieces[b].rest)) {
                let (ra, rb) = (root(&part, a), root(&part, b));
                part[ra.max(rb)] = ra.min(rb);
            }
        }
    }
    let mut parts: Vec<Vec<usize>> = Vec::new();
    let mut roots: Vec<usize> = Vec::new();
    for i in 0..pieces.len() {
        let r = root(&part, i);
        match roots.iter().position(|&x| x == r) {
            Some(k) => parts[k].push(i),
            None => {
                roots.push(r);
                parts.push(vec![i]);
            }
        }
    }
    parts
}

/// A blurred region may grow to this many times the area the glass needs:
/// a shake (±10 pt) or a short slide stays within, a panel dragged across
/// the screen does not, and is blurred where it is.
const GROWTH: i64 = 2;

/// Where live glass that moves is blurred this frame: `needed`, or the
/// `last` region, which still holds what lies behind if
/// nothing there changed (`LiveGlass::update` checks). Glass that moves
/// within the last region reads the last blur, as Windows' Mica and
/// Hyprland's blur read one blurred picture; leaving it, the region grows
/// to take both in, so a shake is blurred a few times, not once a frame.
/// `fresh` (no blur yet, another look, at rest): only what is needed.
fn blurred_region(
    last: Option<Rectangle<i32, Physical>>,
    needed: Rectangle<i32, Physical>,
    fresh: bool,
) -> Rectangle<i32, Physical> {
    let area = |r: Rectangle<i32, Physical>| i64::from(r.size.w) * i64::from(r.size.h);
    match last {
        Some(last) if !fresh && area(last.merge(needed)) <= GROWTH * area(needed) => {
            last.merge(needed)
        }
        _ => needed,
    }
}

/// What lies behind live glass `now`, but the background that `settles`
/// where it was when it was blurred, `before`, if it moved less than `most`
/// pixels since.
fn held(before: &[Seen], now: &[Seen], settles: Option<&Id>, most: f64) -> Vec<Seen> {
    let ends =
        |r: Rectangle<f64, Buffer>| [r.loc.x, r.loc.y, r.loc.x + r.size.w, r.loc.y + r.size.h];
    let mut held = now.to_vec();
    for seen in held.iter_mut().filter(|s| Some(&s.id) == settles) {
        let was = before.iter().find(|b| b.id == seen.id).map(|b| b.src);
        if let Some(was) = was
            && ends(was)
                .iter()
                .zip(ends(seen.src))
                .all(|(a, b)| (a - b).abs() < most)
        {
            seen.src = was;
        }
    }
    held
}

/// Whether what lies behind live glass in `region` changed from `before`
/// to `now` (back to front, of `behind`, front to back): an element came,
/// went, moved or changed order, or one changed within the region.
fn changed_in<E: Element>(
    before: &[Seen],
    now: &[Seen],
    behind: &[E],
    region: Rectangle<i32, Physical>,
    scale: Scale<f64>,
) -> bool {
    if before.len() != now.len()
        || before.iter().zip(now).any(|(b, n)| {
            b.id != n.id || b.geometry != n.geometry || b.alpha != n.alpha || b.src != n.src
        })
    {
        return true;
    }
    before.iter().zip(now).any(|(b, n)| {
        b.commit != n.commit
            && behind.iter().find(|e| *e.id() == n.id).is_none_or(|e| {
                e.damage_since(scale, Some(b.commit))
                    .iter()
                    .any(|d| Rectangle::new(d.loc + n.geometry.loc, d.size).overlaps(region))
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shake of ±10 px, back and forth three times, blurs as the region
    /// first takes in both ends – twice – and then reads that blur; a fresh
    /// blur and glass moved far away take only what they need.
    #[test]
    fn a_shake_reads_one_blur() {
        let needed = |x: i32| Rectangle::<i32, Physical>::new((x, 500).into(), (496, 416).into());
        let mut last = None;
        let mut blurs = 0;
        for x in [1000, 1010, 990, 1010, 990, 1010, 990, 1000] {
            let region = blurred_region(last, needed(x), last.is_none());
            assert!(region.contains_rect(needed(x)));
            if last != Some(region) {
                blurs += 1;
            }
            last = Some(region);
        }
        assert_eq!(blurs, 3, "the first blur and two growths");
        assert_eq!(last.map(|r| r.size.w), Some(516));
        assert_eq!(blurred_region(last, needed(1000), true), needed(1000));
        assert_eq!(blurred_region(last, needed(400), false), needed(400));
    }

    /// The lock screen's glass: the profile and the field together, the
    /// power button in the corner apart; at 2560×1440, its margin 64 px.
    #[test]
    fn glass_far_apart_is_blurred_apart() {
        let piece = |x, y, w, h| Piece {
            rect: Rectangle::new((x, y).into(), (w, h).into()),
            rest: Rectangle::new((x, y).into(), (w, h).into()),
            radius: 0.0,
            rim: [0.0; 4],
            edge: 0.0,
            opacity: 1.0,
        };
        let profile = piece(1180, 1180, 200, 60);
        let field = piece(1140, 1250, 280, 40);
        let power = piece(2496, 1376, 40, 40);
        assert_eq!(
            parts(&[profile, power, field], 64),
            vec![vec![0, 2], vec![1]]
        );
        // Their margins touching, they are blurred as one.
        let near = piece(1420 + 2 * 64 - 1, 1250, 40, 40);
        assert_eq!(parts(&[field, near], 64), vec![vec![0, 1]]);
    }

    /// Glass over a window with rounded corners: the background behind it shows
    /// at them only, and not where the glass lies further in.
    #[test]
    fn what_a_window_hides_does_not_count() {
        let rect = |x, y, w, h| Rectangle::<i32, Physical>::new((x, y).into(), (w, h).into());
        let (window, screen) = (rect(0, 0, 1000, 800), rect(0, 0, 1000, 800));
        let opaque = [rect(12, 0, 976, 800), rect(0, 12, 1000, 776)].map(|r| (r.loc, r.size));
        let mut inside = Covering::over(rect(300, 700, 400, 88));
        assert!(inside.shows(window, opaque.into_iter()));
        assert!(!inside.shows(screen, std::iter::empty()));
        let mut corner = Covering::over(rect(0, 700, 400, 100));
        assert!(corner.shows(window, opaque.into_iter()));
        assert!(corner.shows(screen, std::iter::empty()));
        let mut beside = Covering::over(rect(300, 700, 400, 100));
        assert!(!beside.shows(rect(0, 0, 200, 200), std::iter::empty()));
        assert!(beside.shows(screen, std::iter::empty()));
    }

    /// Glass growing by a pixel a frame reads the same region for a step, and
    /// never less than it needs.
    #[test]
    fn growing_glass_reads_in_steps() {
        let mut regions = 0;
        let mut last = None;
        for by in 0..64 {
            let needed = Rectangle::<i32, Physical>::new(
                (500 - by, 300 - by).into(),
                (400 + 2 * by, 200 + 2 * by).into(),
            );
            let region = stepped(needed, 32);
            assert!(region.contains_rect(needed));
            regions += usize::from(last != Some(region));
            last = Some(region);
        }
        assert!(regions <= 9, "{regions} regions in 64 frames");
        let whole = Rectangle::new((-32, 0).into(), (64, 96).into());
        assert_eq!(stepped(whole, 32), whole);
    }

    /// The lock screen passing by, its power button nearing the field on the
    /// screen: the same parts as at rest. As one they were blurred at 3.7
    /// times the area in every frame of an unlock (0.5.166).
    #[test]
    fn moving_glass_keeps_its_parts() {
        let piece = |x, y, w, h, by: i32| {
            let rest = Rectangle::<i32, Physical>::new((x, y).into(), (w, h).into());
            Piece {
                rect: Rectangle::new((x - by, y).into(), rest.size),
                rest,
                radius: 0.0,
                rim: [0.0; 4],
                edge: 0.0,
                opacity: 1.0,
            }
        };
        let field = piece(1140, 1250, 280, 40, 0);
        let power = piece(2496, 1376, 40, 40, 1000);
        assert_eq!(parts(&[field, power], 64), vec![vec![0], vec![1]]);
    }

    /// The background's zoom ends at its rest exactly, goes about the centre
    /// and in steps that are not seen.
    #[test]
    fn the_background_settles_in_steps() {
        let whole = (2560.0, 1440.0);
        assert_eq!(nearer_part(whole, 1.0), Rectangle::from_size(whole.into()));
        let mut steps = 0;
        let mut last = nearer_part(whole, 1.06);
        for i in (0..=60_000).rev() {
            let nearer = 1.0 + f64::from(i) / 1e6;
            let part = nearer_part(whole, nearer);
            let exact = whole.0 * (1.0 - 1.0 / nearer) / 2.0;
            assert!((part.loc.x - exact).abs() <= ZOOM_STEP / 2.0, "at {nearer}");
            assert_eq!(part.loc.x * 2.0 + part.size.w, whole.0, "off the centre");
            steps += usize::from(part != last);
            last = part;
        }
        assert_eq!(last, Rectangle::from_size(whole.into()));
        // 72 px to the side, 41 up: no more than their eighths.
        assert!(steps <= 910, "{steps} steps");
    }

    /// The background creeping behind glass is blurred again once it moved by
    /// `CREEP` in all, not each frame and not never; at rest, and anything
    /// else that moves as little, at once.
    #[test]
    fn a_creeping_background_adds_up() {
        let (background, window) = (Id::new(), Id::new());
        let seen = |id: &Id, x: f64| Seen {
            id: id.clone(),
            commit: CommitCounter::default(),
            geometry: Rectangle::from_size((2560, 1440).into()),
            alpha: 1.0,
            src: Rectangle::new((x, 0.0).into(), (2560.0 - 2.0 * x, 1440.0).into()),
        };
        let mut before = vec![seen(&background, 10.0)];
        let mut blurs = 0;
        for eighth in 1..=80 {
            let now = vec![seen(&background, 10.0 - f64::from(eighth) / 8.0)];
            let settles = (eighth < 80).then_some(&background);
            let held = held(&before, &now, settles, 1.0);
            if held[0].src == before[0].src {
                before = held;
            } else {
                blurs += 1;
                assert!(held[0].src == now[0].src);
                before = now;
            }
        }
        assert_eq!(blurs, 10, "each whole pixel, the last at rest");
        assert!(before[0].src.loc.x == 0.0);
        let moved = held(
            &[seen(&window, 1.0)],
            &[seen(&window, 0.875)],
            Some(&background),
            1.0,
        );
        assert!(moved[0].src.loc.x == 0.875, "a window's picture was held");
    }

    /// Four pieces of glass over something that moves for a second: at
    /// 240 Hz one is blurred in a frame, each about 50 times and never more
    /// than 30 ms late; at 60 Hz all are in each, as before.
    #[test]
    fn glass_takes_turns() {
        for (hz, most, least) in [(240, 1, 45), (144, 1, 34), (60, 4, 60)] {
            let refresh = Duration::from_secs(1) / hz;
            let mut glass: [Turns; 4] = Default::default();
            let mut blurs = [0; 4];
            for frame in 0..hz {
                let mut pace = Pace {
                    at: Duration::from_secs(9) + refresh * frame,
                    refresh,
                    taken: false,
                    first: glass.iter().filter_map(|t| t.waits).min(),
                };
                let mut now = 0;
                for (turns, blurs) in glass.iter_mut().zip(&mut blurs) {
                    if turns.due(&pace) {
                        turns.taken(&pace);
                        pace.taken = true;
                        *blurs += 1;
                        now += 1;
                    }
                    let last = turns.blurred.unwrap_or(Duration::from_secs(9));
                    assert!(pace.at - last < Duration::from_millis(31), "{hz} Hz: stale");
                }
                assert!(now <= most, "{hz} Hz: {now} blurs in frame {frame}");
            }
            assert!(blurs.iter().all(|b| *b >= least), "{hz} Hz: {blurs:?}");
        }
    }

    /// A smoke is halved as often as its blur takes, at every scale: its
    /// last halving blurs at least as much, the one before less.
    #[test]
    fn a_smoke_is_halved_as_often_as_it_blurs() {
        for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let sigma = tokens::SMOKE.sigma * scale;
            let how = smoke_material(sigma);
            assert!(smoke_variance(how.down) >= sigma * sigma, "at {scale}");
            assert!(smoke_variance(how.down - 1) < sigma * sigma, "at {scale}");
        }
        assert_eq!(smoke_material(tokens::SMOKE.sigma).down, 3);
    }

    /// The table gives what decoding each pixel's colours gave, scrim and all.
    #[test]
    fn the_luminance_table_matches_decoding_each_pixel() {
        let width = 37;
        let rows = BAR_STRIP as usize;
        let height = SCRIM_HEIGHT;
        let pixels: Vec<u8> = (0..width * rows * 4)
            .map(|i| (i * 131 % 256) as u8)
            .collect();
        let mut sum = 0.0;
        for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let keep = 1.0 - scrim_alpha((i / width) as i32, height);
            let linear = |c: u8| f64::from(decoded(f32::from(c) / 255.0 * keep));
            sum += 0.2126 * linear(p[0]) + 0.7152 * linear(p[1]) + 0.0722 * linear(p[2]);
        }
        let expected = sum / (width * rows) as f64;
        let got = luminance(&pixels, width as i32, height);
        assert!((got - expected).abs() < 1e-9, "{got} against {expected}");
    }
}

//! Text: the system's fonts and Parley's layout (ADR 0027 §9). The fonts
//! are Beize's own, under /usr/share/fonts, registered with Fontique
//! directly – no fontconfig, as CoreText knows macOS's system fonts by
//! itself. Inter is the sans-serif and the interface's face, JetBrains Mono
//! the monospace.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use beize_vulkan::error::{Context, Result, error};
/// Laid out text (`Text::layout`), for those that keep it to draw later.
pub use parley::Layout;
use parley::fontique::{Blob, Collection, CollectionOptions, GenericFamily, SourceCache};
use parley::{
    Alignment, AlignmentOptions, FontContext, FontData, FontFamily, FontFamilyName, FontWeight,
    LayoutContext, PositionedLayoutItem, StyleProperty,
};
use skrifa::{FontRef, MetadataProvider};

use crate::draw::{Color, face};
use crate::glyphs::Face;

/// Where the image keeps the interface's fonts. Those beside them are for
/// apps (ADR 0039 §7): reading every one would slow each start.
pub const FONTS: [&str; 2] = ["/usr/share/fonts/inter", "/usr/share/fonts/jetbrains-mono"];

/// The families the generic names stand for.
const SANS: &str = "Inter Variable";
const MONO: &str = "JetBrains Mono";

/// More letters than any line on a screen has.
const LETTERS: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    /// Inter: the interface's face.
    Sans,
    /// JetBrains Mono: code and the terminal.
    Mono,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub family: Family,
    /// Pixels per em.
    pub size: f32,
    /// 100 to 900, 400 regular.
    pub weight: f32,
    pub color: Color,
}

/// The fonts and the layout machinery; one per app.
pub struct Text {
    fonts: FontContext,
    layouts: LayoutContext<Color>,
    lines: Lines,
}

/// A line as it was asked for (`Text::line`): its text, family, size,
/// weight, colour and room, the numbers as bits.
type Asked = (String, Family, [u32; 3], Color);

/// What a line is kept by: all that it is set with.
fn asked(text: &str, style: &Style, room: f32) -> Asked {
    let numbers = [style.size, style.weight, room].map(f32::to_bits);
    (text.to_owned(), style.family, numbers, style.color)
}

/// The lines set lately, in two halves: once the newer is full, the older
/// goes and the newer takes its place. What is drawn in each frame so stays,
/// without a count of frames.
#[derive(Default)]
struct Lines {
    newer: HashMap<Asked, Arc<Layout<Color>>>,
    older: HashMap<Asked, Arc<Layout<Color>>>,
}

impl Lines {
    /// More than any window shows at once.
    const HALF: usize = 512;

    fn get(&mut self, asked: &Asked) -> Option<Arc<Layout<Color>>> {
        if let Some(line) = self.newer.get(asked) {
            return Some(line.clone());
        }
        let (asked, line) = self.older.remove_entry(asked)?;
        self.keep(asked, line.clone());
        Some(line)
    }

    fn keep(&mut self, asked: Asked, line: Arc<Layout<Color>>) {
        if self.newer.len() >= Self::HALF {
            self.older = std::mem::take(&mut self.newer);
        }
        self.newer.insert(asked, line);
    }
}

impl Text {
    /// The interface's fonts (`FONTS`).
    pub fn new() -> Result<Text> {
        let mut files = Vec::new();
        for fonts in FONTS {
            collect(Path::new(fonts), &mut files)?;
        }
        files.sort();
        let fonts = files
            .iter()
            .map(|f| Ok(Blob::new(Arc::new(Mapped::open(f)?))))
            .collect::<Result<Vec<_>>>()?;
        Text::with_blobs(fonts)
    }

    /// These fonts only (tests).
    pub fn with_fonts(fonts: impl IntoIterator<Item = Vec<u8>>) -> Result<Text> {
        Text::with_blobs(fonts.into_iter().map(|data| Blob::new(Arc::new(data))))
    }

    fn with_blobs(fonts: impl IntoIterator<Item = Blob<u8>>) -> Result<Text> {
        let mut collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        });
        for data in fonts {
            collection.register_fonts(data, None);
        }
        for (name, generics) in [
            (
                SANS,
                &[
                    GenericFamily::SansSerif,
                    GenericFamily::SystemUi,
                    GenericFamily::UiSansSerif,
                ][..],
            ),
            (
                MONO,
                &[GenericFamily::Monospace, GenericFamily::UiMonospace][..],
            ),
        ] {
            let id = collection
                .family_id(name)
                .ok_or_else(|| error(format!("the font {name} is missing")))?;
            for &generic in generics {
                collection.set_generic_families(generic, std::iter::once(id));
            }
        }
        Ok(Text {
            fonts: FontContext {
                collection,
                source_cache: SourceCache::default(),
            },
            layouts: LayoutContext::new(),
            lines: Lines::default(),
        })
    }

    /// `text` set in `style`, broken into lines no wider than `width`.
    pub fn layout(&mut self, text: &str, style: &Style, width: Option<f32>) -> Layout<Color> {
        self.spaced(text, style, width, 0.0)
    }

    /// `text` on one line, cut to fit `room` (`fitted`), and kept: for rows
    /// that are drawn again in each frame while they scroll. Not for what
    /// someone types: it stays in memory for a while.
    pub fn line(&mut self, text: &str, style: &Style, room: f32) -> Arc<Layout<Color>> {
        let asked = asked(text, style, room);
        if let Some(line) = self.lines.get(&asked) {
            return line;
        }
        let shown = self.fitted(text, style, room);
        let line = Arc::new(self.layout(&shown, style, None));
        self.lines.keep(asked, line.clone());
        line
    }

    /// `title`, cut with an ellipsis to fit `room` points.
    pub fn fitted(&mut self, title: &str, style: &Style, room: f32) -> String {
        if self.layout(title, style, None).width() <= room {
            return title.to_owned();
        }
        if title.is_empty() {
            return String::new();
        }
        // Halved, not letter by letter: a program may send a name of any length.
        let ends: Vec<usize> = title
            .char_indices()
            .map(|(at, _)| at)
            .take(LETTERS)
            .collect();
        let cut = |letters: usize| title[..ends[letters]].to_owned() + "…";
        let (mut fits, mut over) = (0, ends.len());
        while over - fits > 1 {
            let middle = usize::midpoint(fits, over);
            if self.layout(&cut(middle), style, None).width() <= room {
                fits = middle;
            } else {
                over = middle;
            }
        }
        cut(fits)
    }

    /// `text` broken at `width`, each of its lines in the middle of it.
    pub fn centred(&mut self, text: &str, style: &Style, width: f32) -> Layout<Color> {
        let mut layout = self.layout(text, style, Some(width));
        layout.set_alignment(Alignment::Center, AlignmentOptions::default());
        layout.break_all_lines(Some(width));
        layout
    }

    /// One line of `text` at a display size, its letters `spacing` em
    /// further apart – below 0 closer, as large figures want it.
    pub fn display(&mut self, text: &str, style: &Style, spacing: f32) -> Layout<Color> {
        self.spaced(text, style, None, spacing)
    }

    fn spaced(
        &mut self,
        text: &str,
        style: &Style,
        width: Option<f32>,
        spacing: f32,
    ) -> Layout<Color> {
        let generic = match style.family {
            Family::Sans => GenericFamily::SansSerif,
            Family::Mono => GenericFamily::Monospace,
        };
        // Fractional positions: the glyphs land on quarter pixels
        // (`glyphs`), the baselines on whole ones (`Scene::text`).
        let mut builder = self
            .layouts
            .ranged_builder(&mut self.fonts, text, 1.0, false);
        builder.push_default(StyleProperty::FontFamily(FontFamily::Single(
            FontFamilyName::Generic(generic),
        )));
        builder.push_default(StyleProperty::FontSize(style.size));
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(style.weight)));
        builder.push_default(StyleProperty::Brush(style.color));
        builder.push_default(StyleProperty::LetterSpacing(spacing * style.size));
        let mut layout = builder.build(text);
        // Aligned to the start as it breaks (parley 0.13's default).
        layout.break_all_lines(width);
        said_unseen(text, &layout);
        layout
    }

    /// The monospace face in `size` and `weight`, measured for a grid.
    pub fn cells(&mut self, size: f32, weight: f32) -> Result<Cells> {
        let style = Style {
            family: Family::Mono,
            size,
            weight,
            color: Color::default(),
        };
        let layout = self.layout("M", &style, None);
        let line = layout.lines().next().context("no line for a cell")?;
        let glyphs = line
            .items()
            .find_map(|item| match item {
                PositionedLayoutItem::GlyphRun(glyphs) => Some(glyphs),
                PositionedLayoutItem::InlineBox(_) => None,
            })
            .context("no glyph for a cell")?;
        let advance = glyphs
            .positioned_glyphs()
            .next()
            .context("no glyph for a cell")?
            .advance;
        let run = glyphs.run();
        let metrics = line.metrics();
        Ok(Cells {
            font: run.font().clone(),
            face: face(run),
            glyphs: characters(run.font()),
            // Whole pixels: backgrounds and the cursor fill cells edge to
            // edge; the glyphs keep their quarter pixels.
            width: advance.round().max(1.0),
            height: metrics.line_height.ceil().max(1.0),
            baseline: metrics.baseline.round(),
        })
    }
}

/// Says in the journal, once per text, what of `text` would not show as
/// itself: a character no font here has – Parley's glyph 0, the font's box
/// (.notdef) – or one that is invisible in a string of the interface (a
/// soft hyphen, a zero-width space, a control character). The smoke looks
/// for it after drawing every state, the hardware test with the warnings
/// (0.5.138: a black box in "Output", 12.12.). Only the text's first four
/// characters: window titles and the names of networks and devices nearby
/// are laid out too and are not the journal's. At most `SAID_MAX` texts.
fn said_unseen(text: &str, layout: &Layout<Color>) {
    const SAID_MAX: usize = 64;
    static SAID: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
    let mut boxes = 0;
    for line in layout.lines() {
        for item in line.items() {
            if let PositionedLayoutItem::GlyphRun(run) = item {
                boxes += run.positioned_glyphs().filter(|g| g.id == 0).count();
            }
        }
    }
    let Some(why) = unseen(text, boxes) else {
        return;
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(text, &mut hasher);
    let key = std::hash::Hasher::finish(&hasher);
    let mut said = SAID
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let said = said.get_or_insert_default();
    if said.len() < SAID_MAX && said.insert(key) {
        let start: String = text.chars().take(4).collect();
        let chars = text.chars().count();
        tracing::warn!("text \"{start}…\" ({chars} characters) {why}");
    }
}

/// Why `text`, laid out as `glyphs`, would not show as itself; none if it
/// does.
fn unseen(text: &str, boxes: usize) -> Option<String> {
    if let Some(c) = text.chars().find(|&c| invisible(c)) {
        return Some(format!("holds the invisible U+{:04X}", u32::from(c)));
    }
    (boxes > 0).then(|| format!("has {boxes} character(s) without a glyph"))
}

/// `text` from outside – a device's or a network's name – without the
/// characters that would show nothing or a box in a line of the interface
/// (`invisible`), as macOS shows such a name. The Corsair ST100's USB
/// firmware names itself "Corsa\u{1C}ir … Outpu\u{1C}t", which ALSA,
/// PipeWire and the sound module passed on: a box in "Output" (0.5.138,
/// 0.5.139). Dropped, not made spaces: the control sits inside a word.
pub fn printable(text: &str) -> String {
    text.chars()
        .filter(|&c| !invisible(c) && c != '\n' && c != '\t')
        .collect()
}

/// A window's title as one line of the interface (the title bar, the
/// taskbar): a line break is a space, what shows nothing or a box goes.
pub fn title_line(title: &str) -> String {
    let spaced: String = title
        .chars()
        .map(|c| {
            if matches!(c, '\n' | '\r' | '\t') {
                ' '
            } else {
                c
            }
        })
        .collect();
    printable(&spaced)
}

/// A character that shows nothing, or something else, inside a line of the
/// interface: controls but the line's breaks, soft hyphens, the zero-width
/// space and non-joiner, the line and embedding marks, the byte order mark.
/// Not the joiner (emoji sequences) nor LRM/RLM (right-to-left text).
fn invisible(c: char) -> bool {
    (c.is_control() && c != '\n' && c != '\t')
        || matches!(
            c,
            '\u{00AD}' | '\u{200B}' | '\u{200C}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}'
        )
}

/// A monospace face for a grid of cells, as terminals draw it: one glyph
/// per character straight from the font's character map, unshaped, so each
/// stays in its cell – no ligatures, as in Alacritty, foot and VTE.
pub struct Cells {
    pub(crate) font: FontData,
    pub(crate) face: Face,
    /// The font's character map, read once: a grid asks for each cell of
    /// each frame.
    pub(crate) glyphs: HashMap<char, u32>,
    /// A cell's size in whole pixels.
    pub width: f32,
    pub height: f32,
    /// From a cell's top to the baseline.
    pub baseline: f32,
}

impl Cells {
    /// The glyph of `c`; the font's box for missing characters (.notdef)
    /// where it has none, until there is a fallback font (ADR 0027 §9).
    pub fn glyph(&self, c: char) -> u32 {
        self.glyphs.get(&c).copied().unwrap_or(0)
    }
}

/// Every character `font` has a glyph for, with it.
fn characters(font: &FontData) -> HashMap<char, u32> {
    let Ok(font) = FontRef::from_index(font.data.as_ref(), font.index) else {
        return HashMap::new();
    };
    font.charmap()
        .mappings()
        .filter_map(|(c, id)| Some((char::from_u32(c)?, id.to_u32())))
        .collect()
}

/// The font files under `dir`, recursively.
/// A font file mapped read-only: its pages are the page cache's, shared by
/// every app that maps it, not a copy in each app's heap (1.5 MB each).
/// The fonts lie on /usr, read-only and verified (dm-verity, ADR 0008): a
/// file there cannot change or shrink under the mapping.
struct Mapped {
    pointer: *mut std::ffi::c_void,
    len: usize,
}

// SAFETY: the mapping is read-only and stays until the value is dropped;
// any thread may read it.
unsafe impl Send for Mapped {}
// SAFETY: as above.
unsafe impl Sync for Mapped {}

impl Mapped {
    fn open(path: &Path) -> Result<Mapped> {
        let what = || format!("mapping {}", path.display());
        let file = std::fs::File::open(path).context(what())?;
        let len = file.metadata().context(what())?.len();
        let len = usize::try_from(len).context(what())?;
        if len == 0 {
            return Err(error(format!("{}: an empty font file", path.display())));
        }
        // SAFETY: a new private, read-only mapping of the whole file where
        // the kernel chooses; why the file stays as it is: `Mapped`.
        let pointer = unsafe {
            rustix::mm::mmap(
                std::ptr::null_mut(),
                len,
                rustix::mm::ProtFlags::READ,
                rustix::mm::MapFlags::PRIVATE,
                &file,
                0,
            )
        }
        .context(what())?;
        Ok(Mapped { pointer, len })
    }
}

impl AsRef<[u8]> for Mapped {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: `len` readable bytes are mapped there until the value is
        // dropped, which the borrow cannot outlive.
        unsafe { std::slice::from_raw_parts(self.pointer.cast(), self.len) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: the mapping is ours and unmapped only here; no slice of
        // it outlives the value.
        let _ = unsafe { rustix::mm::munmap(self.pointer, self.len) };
    }
}

fn collect(dir: &Path, files: &mut Vec<std::path::PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir).context(format!("reading {}", dir.display()))? {
        let path = entry.context("reading the fonts")?.path();
        if path.is_dir() {
            collect(&path, files)?;
        } else if path
            .extension()
            .is_some_and(|e| e == "ttf" || e == "otf" || e == "ttc")
        {
            files.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Glyph 0 is the box of a character no font has; an invisible
    /// character hides in the string itself (0.5.138: "Outpu▮t").
    #[test]
    fn text_that_would_not_show_as_itself_is_found() {
        assert_eq!(unseen("Output", 0), None);
        assert_eq!(
            unseen("Output", 1).as_deref(),
            Some("has 1 character(s) without a glyph")
        );
        assert_eq!(
            unseen("Outpu\u{AD}t", 0).as_deref(),
            Some("holds the invisible U+00AD")
        );
        assert!(unseen("Out\u{200B}put", 0).is_some());
        assert!(unseen("Joe’s iPhone – 100 %\nnext line", 0).is_none());
        // An emoji sequence's joiner, a right-to-left mark: not invisible.
        assert!(unseen("👩\u{200D}💻 \u{200F}שלום", 0).is_none());
    }

    const PLAIN: Style = Style {
        family: Family::Sans,
        size: 13.0,
        weight: 400.0,
        color: Color::rgb(0),
    };

    /// A row in sight is set once, however many scroll past it, and what
    /// scrolled past does not pile up.
    #[test]
    fn a_line_drawn_in_each_frame_is_kept_and_others_go() {
        let mut lines = Lines::default();
        let line = Arc::new(Layout::default());
        lines.keep(asked("in sight", &PLAIN, 80.0), line.clone());
        for i in 0..5 * Lines::HALF {
            lines.keep(asked(&i.to_string(), &PLAIN, 80.0), Arc::default());
            let kept = lines.get(&asked("in sight", &PLAIN, 80.0));
            assert!(kept.is_some_and(|k| Arc::ptr_eq(&k, &line)), "gone at {i}");
            assert!(lines.newer.len() + lines.older.len() <= 2 * Lines::HALF);
        }
        assert!(lines.get(&asked("0", &PLAIN, 80.0)).is_none());
    }

    /// Chosen, a name is drawn in another colour and heavier; in a narrower
    /// window it is cut anew.
    #[test]
    fn a_line_is_kept_for_all_it_is_set_with() {
        let mut lines = Lines::default();
        lines.keep(asked("a", &PLAIN, 80.0), Arc::default());
        assert!(lines.get(&asked("a", &PLAIN, 80.0)).is_some());
        let other = |style: Style| asked("a", &style, 80.0);
        for (what, asked) in [
            ("text", asked("b", &PLAIN, 80.0)),
            ("room", asked("a", &PLAIN, 79.0)),
            (
                "colour",
                other(Style {
                    color: Color::rgb(0xffffff),
                    ..PLAIN
                }),
            ),
            (
                "weight",
                other(Style {
                    weight: 500.0,
                    ..PLAIN
                }),
            ),
            (
                "size",
                other(Style {
                    size: 11.0,
                    ..PLAIN
                }),
            ),
            (
                "family",
                other(Style {
                    family: Family::Mono,
                    ..PLAIN
                }),
            ),
        ] {
            assert!(lines.get(&asked).is_none(), "another {what}");
        }
    }

    /// The ST100's name as its firmware says it (0.5.139, `usb 1-10.4.1`).
    #[test]
    fn a_name_from_outside_shows_without_its_controls() {
        let name = printable("Corsair ST100 Headset Outpu\u{1C}t");
        assert_eq!(name, "Corsair ST100 Headset Output");
        assert_eq!(unseen(&name, 0), None);
        assert_eq!(printable("Joe’s iPhone\n"), "Joe’s iPhone");
        assert_eq!(printable("👩\u{200D}💻"), "👩\u{200D}💻");
    }
}

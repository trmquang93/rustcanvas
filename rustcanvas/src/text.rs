//! Text measurement, wrapping and shaping in Rust, so layout, `describe()` rects and the headless
//! PNG all come from the same glyph metrics.
//!
//! With a font the project provides (`App::fonts()`, or `assets/fonts` in headless runs) text is
//! **shaped** (kerning, ligatures, Arabic joining, Hebrew/Arabic bidi) by `swash`, broken at Unicode
//! line-break opportunities (UAX #14) and measured in points. Without a font it falls back to the
//! old approximation (`GLYPH_WIDTH` of the size per character), so apps that provide no font behave
//! exactly as before. rustcanvas embeds no font.
//!
//! Hosts still paint each line themselves with the system font unless they load the same font file,
//! so device pixels can differ from the measure; see docs/reference.md "Text".
use shaping::{segments, Cx};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::{Deref, Range};
use std::sync::{Arc, Mutex};

/// Approximate advance of one character, as a fraction of the font size (no font provided).
pub const GLYPH_WIDTH: f32 = 0.5;
/// Advance of one character of the code font when the project bundles none (the hosts' system monospace).
pub const MONO_WIDTH: f32 = 0.6;
/// Line box height as a multiple of the font size.
pub const LINE_HEIGHT: f32 = 1.35;
/// A line whose width exceeds the limit by less than this still fits (float noise).
const FIT_EPS: f32 = 0.05;
/// Shaped widths remembered per engine before the cache is dropped.
const CACHE_CAP: usize = 4096;

/// Font file bytes: borrowed from the binary (`include_bytes!`) or owned.
#[derive(Clone)]
pub enum Bytes {
    Static(&'static [u8]),
    Owned(Arc<[u8]>),
}

impl Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Bytes::Static(b) => b,
            Bytes::Owned(b) => b,
        }
    }
}

/// The project's font files (TTF/OTF). `bold` falls back to `regular` when `None`. `mono` is the code font
/// (`Ui::code`); `None` = the platform's monospace.
#[derive(Clone)]
pub struct FontSource {
    pub regular: Bytes,
    pub bold: Option<Bytes>,
    pub mono: Option<Bytes>,
    pub mono_bold: Option<Bytes>,
}

impl FontSource {
    /// Fonts compiled into the app: `FontSource::new(include_bytes!("../assets/fonts/Inter-Regular.otf"), None)`.
    pub fn new(regular: &'static [u8], bold: Option<&'static [u8]>) -> Self {
        FontSource {
            regular: Bytes::Static(regular),
            bold: bold.map(Bytes::Static),
            mono: None,
            mono_bold: None,
        }
    }

    /// Adds the code font compiled into the app (`Ui::code`).
    pub fn with_mono(mut self, regular: &'static [u8], bold: Option<&'static [u8]>) -> Self {
        self.mono = Some(Bytes::Static(regular));
        self.mono_bold = bold.map(Bytes::Static);
        self
    }

    /// Fonts read at run time (headless runs, tests).
    pub fn from_vecs(regular: Vec<u8>, bold: Option<Vec<u8>>) -> Self {
        FontSource {
            regular: Bytes::Owned(regular.into()),
            bold: bold.map(|b| Bytes::Owned(b.into())),
            mono: None,
            mono_bold: None,
        }
    }

    /// Loads every `.ttf` / `.otf` in `dir`: a file whose name contains "bold" (e.g. `Inter-SemiBold.otf`,
    /// `Roboto-Bold.ttf`) is the bold face, the first other file is the regular one. One file alone
    /// serves for both. A file whose name contains "mono" is the code font (and its bold), not the text font,
    /// unless it is the only kind there is.
    #[cfg(feature = "render")]
    pub fn from_dir(dir: &std::path::Path) -> Result<FontSource, String> {
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .map_err(|e| format!("cannot read font folder {}: {e}", dir.display()))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                matches!(
                    p.extension()
                        .and_then(|e| e.to_str())
                        .map(str::to_lowercase)
                        .as_deref(),
                    Some("ttf" | "otf")
                )
            })
            .collect();
        files.sort();
        let named = |p: &std::path::PathBuf, word: &str| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().to_lowercase().contains(word))
        };
        let (mono, mut text): (Vec<_>, Vec<_>) = files.iter().partition(|p| named(p, "mono"));
        if text.is_empty() {
            text = mono.clone();
        }
        let is_bold = |p: &std::path::PathBuf| named(p, "bold");
        let regular = *text
            .iter()
            .find(|p| !is_bold(p))
            .or(text.first())
            .ok_or_else(|| format!("no .ttf or .otf font in {}", dir.display()))?;
        let bold = text.iter().copied().find(|p| is_bold(p));
        let read = |p: &std::path::PathBuf| {
            std::fs::read(p).map_err(|e| format!("cannot read {}: {e}", p.display()))
        };
        let mut source = FontSource::from_vecs(read(regular)?, bold.map(read).transpose()?);
        let owned = |p: &std::path::PathBuf| read(p).map(|b| Bytes::Owned(b.into()));
        source.mono = mono
            .iter()
            .find(|p| !is_bold(p))
            .or(mono.first())
            .map(|p| owned(p))
            .transpose()?;
        source.mono_bold = mono
            .iter()
            .find(|p| is_bold(p))
            .map(|p| owned(p))
            .transpose()?;
        Ok(source)
    }

    /// The project's fonts: the folder in `RUSTCANVAS_FONTS` (reflex `--fonts DIR`), else
    /// `$CARGO_MANIFEST_DIR/assets/fonts` (set by `cargo run` / `cargo test` for the app's crate),
    /// else `./assets/fonts`.
    #[cfg(feature = "render")]
    pub fn for_project() -> Result<FontSource, String> {
        let dir = match (
            std::env::var_os("RUSTCANVAS_FONTS"),
            std::env::var_os("CARGO_MANIFEST_DIR"),
        ) {
            (Some(d), _) => std::path::PathBuf::from(d),
            (None, Some(m)) => std::path::Path::new(&m).join("assets/fonts"),
            (None, None) => std::path::PathBuf::from("assets/fonts"),
        };
        FontSource::from_dir(&dir).map_err(|e| format!("{e}; text needs a font the project provides: put a .ttf/.otf (e.g. Inter, SIL OFL) in <project>/assets/fonts or pass --fonts DIR"))
    }
}

struct Face {
    data: Bytes,
}

/// One glyph of a shaped line, in visual (left to right) order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedGlyph {
    /// Glyph index in the font file.
    pub id: u16,
    /// Pen position of the glyph's origin from the line's left edge, in points.
    pub x: f32,
    /// Vertical offset from the baseline (positive = up), for marks.
    pub y: f32,
}

/// A line of text shaped at one size.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapedLine {
    pub width: f32,
    pub glyphs: Vec<PlacedGlyph>,
}

/// Measures, wraps and shapes text. `TextEngine::approximate()` needs no font.
pub struct TextEngine {
    source: Option<FontSource>,
    faces: Vec<Face>,
    /// The code font, regular and bold.
    mono: Vec<Face>,
    cx: Mutex<Cx>,
    widths: Mutex<HashMap<(String, u32, u8), f32>>,
}

/// Which face: bit 0 = bold, bit 1 = code font.
const MONO: u8 = 2;

/// Advance of a colour emoji at `size` points: the hosts draw emoji with the system emoji font, whose advance is
/// wider than the size at small sizes (Apple Color Emoji, measured with CoreText: 17 pt at 12, 23 at 17, 38 at 34).
pub fn emoji_advance(size: f32) -> f32 {
    const AT: [(f32, f32); 7] = [
        (12.0, 17.0),
        (13.0, 19.0),
        (15.0, 21.0),
        (17.0, 23.0),
        (20.0, 25.0),
        (24.0, 27.0),
        (34.0, 38.0),
    ];
    let (first, last) = (AT[0], AT[AT.len() - 1]);
    if size <= first.0 {
        return size * first.1 / first.0;
    }
    AT.windows(2)
        .find(|w| size <= w[1].0)
        .map_or(size * last.1 / last.0, |w| {
            w[0].1 + (size - w[0].0) * (w[1].1 - w[0].1) / (w[1].0 - w[0].0)
        })
}

/// Is this grapheme drawn as a colour emoji?
fn is_emoji(grapheme: &str) -> bool {
    let Some(first) = grapheme.chars().next() else {
        return false;
    };
    if grapheme.contains('\u{FE0E}') {
        return false;
    }
    if grapheme.contains('\u{FE0F}') || grapheme.contains('\u{20E3}') {
        return true;
    }
    matches!(first as u32,
        0x1F000..=0x1FAFF
        // The older symbols that are emoji without a variation selector (Unicode `Emoji_Presentation`).
        | 0x231A..=0x231B | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 | 0x25FD..=0x25FE | 0x2614..=0x2615
        | 0x2648..=0x2653 | 0x267F | 0x2693 | 0x26A1 | 0x26AA..=0x26AB | 0x26BD..=0x26BE | 0x26C4..=0x26C5
        | 0x26CE | 0x26D4 | 0x26EA | 0x26F2..=0x26F3 | 0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A..=0x270B
        | 0x2728 | 0x274C | 0x274E | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27B0 | 0x27BF
        | 0x2B1B..=0x2B1C | 0x2B50 | 0x2B55)
}

/// Width without a font: `each` of the size per character, an emoji as the hosts draw it.
fn approximate_width(text: &str, size: f32, each: f32) -> f32 {
    if text.chars().all(|c| (c as u32) < 0x2000) {
        return text.chars().count() as f32 * size * each;
    }
    let b = shaping::boundaries(text);
    if b.len() < 2 {
        return text.chars().count() as f32 * size * each;
    }
    b.windows(2)
        .map(|w| {
            let g = &text[w[0]..w[1]];
            if is_emoji(g) {
                emoji_advance(size)
            } else {
                g.chars().count() as f32 * size * each
            }
        })
        .sum()
}

impl TextEngine {
    /// No font: `GLYPH_WIDTH` per character. What apps that provide no font get.
    pub fn approximate() -> Self {
        TextEngine {
            source: None,
            faces: Vec::new(),
            mono: Vec::new(),
            cx: Mutex::new(Cx::default()),
            widths: Mutex::new(HashMap::new()),
        }
    }

    /// Shapes with the given fonts. Fails if a file is not a font.
    pub fn new(source: FontSource) -> Result<Self, String> {
        let regular = Face {
            data: source.regular.clone(),
        };
        let bold = Face {
            data: source
                .bold
                .clone()
                .unwrap_or_else(|| source.regular.clone()),
        };
        for (name, f) in [("regular", &regular), ("bold", &bold)] {
            shaping::check(&f.data).map_err(|e| format!("the {name} font file: {e}"))?;
        }
        let mono = source.mono.clone().zip(Some(source.mono_bold.clone()));
        let mut engine = TextEngine {
            source: Some(source),
            faces: vec![regular, bold],
            mono: Vec::new(),
            cx: Mutex::new(Cx::default()),
            widths: Mutex::new(HashMap::new()),
        };
        if let Some((regular, bold)) = mono {
            engine.set_mono(regular, bold)?;
        }
        Ok(engine)
    }

    /// Measures and draws code text with these files from now on (`bold` falls back to `regular`).
    pub fn set_mono(&mut self, regular: Bytes, bold: Option<Bytes>) -> Result<(), String> {
        let bold = bold.unwrap_or_else(|| regular.clone());
        for f in [&regular, &bold] {
            shaping::check(f).map_err(|e| format!("the code font file: {e}"))?;
        }
        self.mono = vec![Face { data: regular }, Face { data: bold }];
        self.widths.lock().unwrap().clear();
        Ok(())
    }

    /// Takes the code font `other` had, when the text font is replaced.
    pub(crate) fn keep_mono(&mut self, other: &TextEngine) {
        if self.mono.is_empty() {
            self.mono = other
                .mono
                .iter()
                .map(|f| Face {
                    data: f.data.clone(),
                })
                .collect();
        }
    }

    /// The code font's regular and bold files, if there is one.
    pub fn mono_files(&self) -> Option<(&Bytes, &Bytes)> {
        self.mono
            .first()
            .zip(self.mono.get(1))
            .map(|(a, b)| (&a.data, &b.data))
    }

    /// The engine for app `A`: its `App::fonts()`, else (headless builds) the project's `assets/fonts`,
    /// else approximate. A font that cannot be read also falls back to approximate.
    pub fn for_app<A: crate::App>() -> Self {
        let source = A::fonts();
        #[cfg(feature = "render")]
        let source = source.or_else(|| FontSource::for_project().ok());
        source
            .and_then(|s| TextEngine::new(s).ok())
            .unwrap_or_else(TextEngine::approximate)
    }

    /// The font files this engine shapes with (`None` = approximate).
    pub fn source(&self) -> Option<&FontSource> {
        self.source.as_ref()
    }

    /// `"font"` when real glyph metrics are used, `"approximate"` otherwise.
    pub fn metrics_name(&self) -> &'static str {
        if self.source.is_some() {
            "font"
        } else {
            "approximate"
        }
    }

    /// Width in points of the widest line of `text` (lines split on `\n`), no wrapping.
    pub fn measure(&self, text: &str, size: f32, bold: bool) -> f32 {
        text.split('\n')
            .map(|l| self.line_width(l, size, bold.into()))
            .fold(0.0, f32::max)
    }

    /// Width of the widest unbreakable piece (a word): the narrowest the text can be wrapped.
    pub fn min_content(&self, text: &str, size: f32, bold: bool) -> f32 {
        let mut widest = 0.0f32;
        for para in text.split('\n') {
            for (a, b) in segments(para) {
                widest = widest.max(self.line_width(para[a..b].trim_end(), size, bold.into()));
            }
        }
        widest
    }

    /// Greedy line breaking at Unicode break opportunities; a word wider than `width` is broken
    /// between characters. `\n` always breaks; trailing spaces hang. Never returns an empty list.
    pub fn wrap(&self, text: &str, width: f32, size: f32, bold: bool) -> Vec<String> {
        self.wrap_ranges(text, width, size, bold)
            .into_iter()
            .map(|r| text[r].to_string())
            .collect()
    }

    /// The same lines as `wrap`, as byte ranges into `text` (a line's text is `text[range]`). What
    /// selection needs: a point on a line maps back to a position in the whole text.
    pub fn wrap_ranges(&self, text: &str, width: f32, size: f32, bold: bool) -> Vec<Range<usize>> {
        self.wrap_styled(text, width, size, bold.into())
    }

    /// `measure` in the code font.
    pub fn measure_code(&self, text: &str, size: f32, bold: bool) -> f32 {
        text.split('\n')
            .map(|l| self.line_width(l, size, MONO | u8::from(bold)))
            .fold(0.0, f32::max)
    }

    /// `wrap` in the code font.
    pub fn wrap_code(&self, text: &str, width: f32, size: f32, bold: bool) -> Vec<String> {
        self.wrap_styled(text, width, size, MONO | u8::from(bold))
            .into_iter()
            .map(|r| text[r].to_string())
            .collect()
    }

    fn wrap_styled(&self, text: &str, width: f32, size: f32, style: u8) -> Vec<Range<usize>> {
        let mut lines = Vec::new();
        let mut base = 0;
        for para in text.split('\n') {
            self.wrap_paragraph(para, base, width, size, style, &mut lines);
            base += para.len() + 1;
        }
        lines
    }

    fn fits(&self, s: &str, width: f32, size: f32, style: u8) -> bool {
        self.line_width(s.trim_end(), size, style) <= width + FIT_EPS
    }

    fn wrap_paragraph(
        &self,
        para: &str,
        base: usize,
        width: f32,
        size: f32,
        style: u8,
        out: &mut Vec<Range<usize>>,
    ) {
        // The line being built is `para[ls..le]` (empty when `le == ls`).
        let (mut ls, mut le) = (0, 0);
        let trimmed = |ls: usize, le: usize| base + ls..base + ls + para[ls..le].trim_end().len();
        for (a, b) in segments(para) {
            if le > ls {
                if self.fits(&para[ls..b], width, size, style) {
                    le = b;
                    continue;
                }
                out.push(trimmed(ls, le));
            }
            (ls, le) = (a, a);
            if self.fits(&para[a..b], width, size, style) {
                le = b;
                continue;
            }
            // A word wider than the line: fill lines character by character.
            for (i, ch) in para[a..b].char_indices() {
                let end = a + i + ch.len_utf8();
                if le > ls && !self.fits(&para[ls..end], width, size, style) {
                    out.push(base + ls..base + le);
                    ls = a + i;
                }
                le = end;
            }
        }
        out.push(trimmed(ls, le));
    }

    /// The glyphs of one line in visual order, with the line width. `None` without a font.
    pub fn shape_line(&self, text: &str, size: f32, bold: bool) -> Option<ShapedLine> {
        let face = self.faces.get(usize::from(bold))?;
        Some(self.shape(face, text, size))
    }

    /// `shape_line` in the code font; `None` when the project has none.
    pub fn shape_code_line(&self, text: &str, size: f32, bold: bool) -> Option<ShapedLine> {
        let face = self.mono.get(usize::from(bold))?;
        Some(self.shape(face, text, size))
    }

    /// Directional runs of one line in visual order (byte range, right to left?).
    fn runs(&self, line: &str) -> Vec<(Range<usize>, bool)> {
        if self.faces.is_empty() || line.is_empty() {
            vec![(0..line.len(), false)]
        } else {
            shaping::runs(line)
        }
    }

    /// Where bytes `a..b` of `line` are drawn: horizontal spans `(x0, x1)` in points from the line's
    /// left edge, left to right. One span for plain text; a range that crosses a direction change
    /// (Latin inside Hebrew) gives one span per run it touches.
    pub fn spans(&self, line: &str, a: usize, b: usize, size: f32, bold: bool) -> Vec<(f32, f32)> {
        let mut out: Vec<(f32, f32)> = Vec::new();
        let mut x = 0.0;
        for (r, rtl) in self.runs(line) {
            let w = self.line_width(&line[r.clone()], size, bold.into());
            let (lo, hi) = (a.max(r.start), b.min(r.end));
            if lo < hi {
                let (from, to) = (
                    self.line_width(&line[r.start..lo], size, bold.into()),
                    self.line_width(&line[r.start..hi], size, bold.into()),
                );
                let span = if rtl {
                    (x + w - to, x + w - from)
                } else {
                    (x + from, x + to)
                };
                match out.last_mut() {
                    Some(last) if (last.1 - span.0).abs() < 0.01 => last.1 = span.1,
                    _ => out.push(span),
                }
            }
            x += w;
        }
        out
    }

    /// The x of the caret before byte `idx` of `line` (points from the line's left edge).
    pub fn caret_x(&self, line: &str, idx: usize, size: f32, bold: bool) -> f32 {
        let mut x = 0.0;
        let mut found = None;
        for (r, rtl) in self.runs(line) {
            let w = self.line_width(&line[r.clone()], size, bold.into());
            if found.is_none() && r.start <= idx && idx <= r.end {
                let before = self.line_width(&line[r.start..idx], size, bold.into());
                found = Some(if rtl { x + w - before } else { x + before });
                if idx < r.end {
                    break;
                }
            }
            x += w;
        }
        found.unwrap_or(x)
    }

    /// The byte index in `line` of the character boundary nearest to the point `x` (points from the
    /// line's left edge): where a touch at `x` puts the caret.
    pub fn index_at(&self, line: &str, x: f32, size: f32, bold: bool) -> usize {
        boundaries(line)
            .into_iter()
            .map(|i| (i, (self.caret_x(line, i, size, bold) - x).abs()))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(0, |(i, _)| i)
    }

    fn line_width(&self, text: &str, size: f32, style: u8) -> f32 {
        if text.is_empty() || size <= 0.0 {
            return 0.0;
        }
        let (faces, each) = if style & MONO != 0 {
            (&self.mono, MONO_WIDTH)
        } else {
            (&self.faces, GLYPH_WIDTH)
        };
        let Some(face) = faces.get(usize::from(style & 1)) else {
            return approximate_width(text, size, each);
        };
        let key = (text.to_string(), size.to_bits(), style);
        if let Some(w) = self.widths.lock().unwrap().get(&key) {
            return *w;
        }
        let w = self.shape(face, text, size).width;
        let mut cache = self.widths.lock().unwrap();
        if cache.len() >= CACHE_CAP {
            cache.clear();
        }
        cache.insert(key, w);
        w
    }

    fn shape(&self, face: &Face, text: &str, size: f32) -> ShapedLine {
        shaping::shape(&mut self.cx.lock().unwrap(), &face.data, text, size)
    }
}

/// Shaping with `swash` (kerning, ligatures, complex scripts), `unicode-bidi` (RTL runs) and UAX #14
/// line breaking. Behind the `shaping` cargo feature (on by default): the biggest part of the
/// text engine's size on a device build.
#[cfg(feature = "shaping")]
mod shaping {
    use super::{Bytes, PlacedGlyph, ShapedLine};
    use swash::shape::{Direction, ShapeContext};
    use swash::text::cluster::Boundary;
    use swash::text::{analyze, ClusterBreak, Codepoint, Script};
    use swash::FontRef;
    use unicode_bidi::BidiInfo;

    pub type Cx = ShapeContext;

    pub fn check(data: &Bytes) -> Result<(), String> {
        FontRef::from_index(data, 0)
            .map(|_| ())
            .ok_or_else(|| "is not a readable TTF/OTF font".to_string())
    }

    pub fn shape(cx: &mut Cx, data: &Bytes, text: &str, size: f32) -> ShapedLine {
        let Some(font) = FontRef::from_index(data, 0) else {
            return ShapedLine::default();
        };
        let mut line = ShapedLine::default();
        // Direction comes from the real characters; only then are the ones the font lacks swapped.
        for (range, rtl) in visual_runs(text) {
            let part = &text[range];
            let mut run = String::with_capacity(part.len());
            for w in boundaries(part).windows(2) {
                let grapheme = &part[w[0]..w[1]];
                if super::is_emoji(grapheme) {
                    run.push(EMOJI);
                } else {
                    run.extend(grapheme.chars().map(|c| drawable(&font, c)));
                }
            }
            shape_run(cx, font, &run, size, rtl, &mut line);
        }
        line
    }

    /// Stands for one emoji grapheme while a run is shaped.
    const EMOJI: char = '\u{FFFC}';

    /// Shapes one directional run and appends it to `line` (glyphs in visual order).
    fn shape_run(
        cx: &mut ShapeContext,
        font: FontRef<'_>,
        run: &str,
        size: f32,
        rtl: bool,
        line: &mut ShapedLine,
    ) {
        let script = run
            .chars()
            .map(Codepoint::script)
            .find(|s| !matches!(s, Script::Common | Script::Inherited | Script::Unknown))
            .unwrap_or(Script::Latin);
        let mut shaper = cx
            .builder(font)
            .script(script)
            .direction(if rtl {
                Direction::RightToLeft
            } else {
                Direction::LeftToRight
            })
            .size(size)
            .build();
        shaper.add_str(run);
        shaper.shape_with(|cluster| {
            // One emoji: the width the host's emoji font takes. The headless PNG shows an empty square there.
            if run[cluster.source.start as usize..].starts_with(EMOJI) {
                let advance = super::emoji_advance(size);
                let square = font.charmap().map('\u{25A1}');
                let width = font.glyph_metrics(&[]).scale(size).advance_width(square);
                line.glyphs.push(PlacedGlyph {
                    id: square,
                    x: line.width + (advance - width) / 2.0,
                    y: 0.0,
                });
                line.width += advance;
                return;
            }
            for g in cluster.glyphs {
                line.glyphs.push(PlacedGlyph {
                    id: g.id,
                    x: line.width + g.x,
                    y: g.y,
                });
                line.width += g.advance;
            }
        });
    }

    /// Directional runs of `text` in visual order: byte range and whether it runs right to left.
    fn visual_runs(text: &str) -> Vec<(std::ops::Range<usize>, bool)> {
        // Fast path: nothing here can be right to left.
        if text.chars().all(|c| (c as u32) < 0x590) {
            return vec![(0..text.len(), false)];
        }
        let bidi = BidiInfo::new(text, None);
        let mut runs = Vec::new();
        for para in &bidi.paragraphs {
            let (levels, ranges) = bidi.visual_runs(para, para.range.clone());
            for r in ranges {
                let rtl = levels[r.start].is_rtl();
                runs.push((r, rtl));
            }
        }
        runs
    }

    /// Directional runs of one line in visual order.
    pub fn runs(line: &str) -> Vec<(std::ops::Range<usize>, bool)> {
        visual_runs(line)
    }

    /// Byte offsets of the character (grapheme cluster) boundaries of `text`, `0` and `text.len()`
    /// included: no boundary inside CR LF, before a combining mark, joiner, variation selector or
    /// skin-tone modifier, after a joiner that continues an emoji, inside a Hangul syllable or a
    /// pair of regional indicators. A simplified UAX #29 from swash's character properties.
    pub fn boundaries(text: &str) -> Vec<usize> {
        use ClusterBreak::*;
        let mut out = vec![0];
        let mut prev: Option<ClusterBreak> = None;
        // `ri`: regional indicators just before; `pict`: the text ends in `ExtPict Extend*`;
        // `pict_zwj`: it ends in `ExtPict Extend* ZWJ` (the next pictograph joins).
        let (mut ri, mut pict, mut pict_zwj) = (0usize, false, false);
        for (i, ch) in text.char_indices() {
            let cb = ch.cluster_break();
            if let Some(pcb) = prev {
                let joined = match (pcb, cb) {
                    (CR, LF) => true,
                    (CN | CR | LF, _) | (_, CN | CR | LF) => false,
                    (L, L | V | LV | LVT) | (LV | V, V | T) | (LVT | T, T) => true,
                    (_, EX | ZWJ | SM) | (PP, _) => true,
                    (RI, RI) => ri % 2 == 1,
                    (ZWJ, _) => pict_zwj && ch.is_extended_pictographic(),
                    _ => false,
                };
                if !joined {
                    out.push(i);
                }
            }
            ri = if cb == RI { ri + 1 } else { 0 };
            match cb {
                EX => pict_zwj = false,
                ZWJ => (pict_zwj, pict) = (pict, false),
                _ => (pict, pict_zwj) = (ch.is_extended_pictographic(), false),
            }
            prev = Some(cb);
        }
        if !text.is_empty() {
            out.push(text.len());
        }
        out
    }

    /// Byte ranges of `para` between line-break opportunities (each keeps its trailing spaces).
    pub fn segments(para: &str) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut start = 0;
        for ((i, _), (_, boundary)) in para.char_indices().zip(analyze(para.chars())) {
            if i > start && matches!(boundary, Boundary::Line | Boundary::Mandatory) {
                out.push((start, i));
                start = i;
            }
        }
        if start < para.len() {
            out.push((start, para.len()));
        }
        out
    }

    /// The char to draw for `ch`: fonts lack some symbols apps use, so map the known ones to a close
    /// glyph and anything else the font cannot draw to an empty square instead of the notdef box.
    fn drawable(font: &FontRef<'_>, ch: char) -> char {
        let map = |c: char| font.charmap().map(c);
        let ignorable = matches!(ch as u32, 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x2069 | 0xFE00..=0xFE0F | 0xFEFF);
        if ch.is_whitespace() || ch.is_control() || ignorable || map(ch) != 0 {
            return ch;
        }
        let near = match ch {
            '\u{2715}' | '\u{2716}' | '\u{2573}' => '\u{00D7}',
            '\u{2714}' => '\u{2713}',
            _ => '\u{25A1}',
        };
        if map(near) != 0 {
            near
        } else {
            '?'
        }
    }
}

/// Built without the `shaping` feature: no font is ever loaded, text stays approximate.
#[cfg(not(feature = "shaping"))]
mod shaping {
    use super::{Bytes, ShapedLine};

    #[derive(Default)]
    pub struct Cx;

    pub fn check(_: &Bytes) -> Result<(), String> {
        Err("rustcanvas was built without the `shaping` feature".to_string())
    }

    pub fn shape(_: &mut Cx, _: &Bytes, _: &str, _: f32) -> ShapedLine {
        ShapedLine::default()
    }

    pub fn runs(line: &str) -> Vec<(std::ops::Range<usize>, bool)> {
        vec![(0..line.len(), false)]
    }

    pub fn boundaries(text: &str) -> Vec<usize> {
        text.char_indices()
            .map(|(i, _)| i)
            .chain((!text.is_empty()).then_some(text.len()))
            .collect()
    }

    pub fn segments(para: &str) -> Vec<(usize, usize)> {
        let (mut out, mut start, mut prev) = (Vec::new(), 0, ' ');
        for (i, c) in para.char_indices() {
            if i > start && prev.is_whitespace() && !c.is_whitespace() {
                out.push((start, i));
                start = i;
            }
            prev = c;
        }
        if start < para.len() {
            out.push((start, para.len()));
        }
        out
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<TextEngine>>> = const { RefCell::new(None) };
}

/// Makes `engine` the one `measure`, `wrap` and `Node::solve` use on this thread until the guard drops.
pub(crate) fn enter(engine: &Arc<TextEngine>) -> Scope {
    Scope(CURRENT.with(|c| c.replace(Some(engine.clone()))))
}

pub struct Scope(Option<Arc<TextEngine>>);

impl Drop for Scope {
    fn drop(&mut self) {
        CURRENT.with(|c| *c.borrow_mut() = self.0.take());
    }
}

fn with_engine<R>(f: impl FnOnce(&TextEngine) -> R) -> R {
    match CURRENT.with(|c| c.borrow().clone()) {
        Some(e) => f(&e),
        None => f(&TextEngine::approximate()),
    }
}

/// Character (grapheme cluster) boundaries of `text` as byte offsets, `0` and `text.len()` included
/// (`[0]` for the empty string). Selections only start and end on these.
pub fn boundaries(text: &str) -> Vec<usize> {
    let mut b = shaping::boundaries(text);
    if b.is_empty() {
        b.push(0);
    }
    b
}

/// The length of `text` in UTF-16 units, how platform text APIs count.
pub fn utf16_len(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

/// The byte offset of UTF-16 offset `at` in `text`: clamped to the end, and never inside a character.
pub fn byte_of_utf16(text: &str, at: u32) -> usize {
    let mut units = 0;
    for (i, c) in text.char_indices() {
        units += c.len_utf16() as u32;
        if units > at {
            return i;
        }
    }
    text.len()
}

/// The word around byte `idx` of `text`, for a long press: the run of letters and digits (a punctuation
/// run, a whitespace run) of character clusters that touches `idx`, preferring the cluster that starts
/// at `idx` and, on whitespace, the word just before it. Empty only for the empty text.
pub fn word_at(text: &str, idx: usize) -> Range<usize> {
    let b = boundaries(text);
    if text.is_empty() {
        return 0..0;
    }
    let class = |i: usize| {
        let c = text[b[i]..b[i + 1]].chars().next().unwrap_or(' ');
        if c.is_alphanumeric() || c == '_' || c == '\'' || c == '\u{2019}' {
            1
        } else if c.is_whitespace() {
            0
        } else {
            2
        }
    };
    let n = b.len() - 1;
    let mut k = b
        .iter()
        .rposition(|&x| x <= idx.min(text.len()))
        .unwrap_or(0)
        .min(n - 1);
    // On whitespace, a word right before is the better guess than the gap itself.
    if class(k) == 0 && k > 0 && class(k - 1) == 1 {
        k -= 1;
    }
    let c = class(k);
    let (mut lo, mut hi) = (k, k + 1);
    while lo > 0 && class(lo - 1) == c {
        lo -= 1;
    }
    while hi < n && class(hi) == c {
        hi += 1;
    }
    b[lo]..b[hi]
}

/// Byte ranges of the lines `wrap` returns, with the current app's text engine.
pub fn wrap_ranges(text: &str, width: f32, size: f32, bold: bool) -> Vec<Range<usize>> {
    with_engine(|e| e.wrap_ranges(text, width, size, bold))
}

/// Horizontal spans of bytes `a..b` of one line (see `TextEngine::spans`), current engine.
pub fn spans(line: &str, a: usize, b: usize, size: f32, bold: bool) -> Vec<(f32, f32)> {
    with_engine(|e| e.spans(line, a, b, size, bold))
}

/// Caret x of byte `idx` of one line (see `TextEngine::caret_x`), current engine.
pub fn caret_x(line: &str, idx: usize, size: f32, bold: bool) -> f32 {
    with_engine(|e| e.caret_x(line, idx, size, bold))
}

/// Nearest character boundary of one line to the point `x` (see `TextEngine::index_at`), current engine.
pub fn index_at(line: &str, x: f32, size: f32, bold: bool) -> usize {
    with_engine(|e| e.index_at(line, x, size, bold))
}

/// Width in points of the widest line, with the current app's text engine (approximate outside a frame).
pub fn measure(text: &str, size: f32, bold: bool) -> f32 {
    with_engine(|e| e.measure(text, size, bold))
}

/// Narrowest width the text can wrap to (its longest word).
pub fn min_content(text: &str, size: f32, bold: bool) -> f32 {
    with_engine(|e| e.min_content(text, size, bold))
}

/// `measure` in the code font, with the current app's text engine.
pub fn measure_code(text: &str, size: f32, bold: bool) -> f32 {
    with_engine(|e| e.measure_code(text, size, bold))
}

/// `wrap` in the code font, with the current app's text engine.
pub fn wrap_code(text: &str, width: f32, size: f32, bold: bool) -> Vec<String> {
    with_engine(|e| e.wrap_code(text, width, size, bold))
}

/// Lines of `text` wrapped to `width` points, with the current app's text engine.
pub fn wrap(text: &str, width: f32, size: f32, bold: bool) -> Vec<String> {
    with_engine(|e| e.wrap(text, width, size, bold))
}

/// The longest tail of `text` that fits in `width`, for a single-line field showing the end.
pub fn tail_that_fits(text: &str, width: f32, size: f32, bold: bool) -> String {
    with_engine(|e| {
        let starts: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
        // Fewest characters dropped from the front such that the rest fits (widths shrink as we drop).
        let (mut lo, mut hi) = (0, starts.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if e.line_width(&text[starts[mid]..], size, bold.into()) <= width + FIT_EPS {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        starts
            .get(lo)
            .map_or(String::new(), |&i| text[i..].to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_at_picks_the_word_the_index_touches_and_prefers_the_word_before_a_gap() {
        let t = "Rust paints, it's 👍🏽 ok";
        let w = |i: usize| &t[word_at(t, i)];
        assert_eq!(w(0), "Rust");
        assert_eq!(w(2), "Rust");
        assert_eq!(w(4), "Rust", "at the space after a word: that word");
        assert_eq!(w(7), "paints");
        assert_eq!(w(t.find(',').unwrap()), ",", "punctuation is its own run");
        assert_eq!(
            w(t.find("it").unwrap() + 1),
            "it's",
            "an apostrophe stays inside a word"
        );
        assert_eq!(
            w(t.find('👍').unwrap()),
            "👍🏽",
            "an emoji cluster is one character"
        );
        assert_eq!(w(t.len()), "ok");
        assert_eq!(word_at("", 0), 0..0);
    }

    fn inter() -> TextEngine {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/fonts");
        TextEngine::new(FontSource::from_dir(&dir).unwrap()).unwrap()
    }

    #[test]
    fn approximate_is_half_a_glyph_per_char_and_wraps_on_words() {
        let e = TextEngine::approximate();
        assert_eq!(e.measure("hello", 20.0, false), 50.0);
        assert_eq!(
            e.wrap("aaa bbb ccc", 7.0 * 16.0 * GLYPH_WIDTH, 16.0, false),
            vec!["aaa bbb", "ccc"]
        );
        assert_eq!(e.wrap("a\nb", 1000.0, 16.0, false), vec!["a", "b"]);
        assert_eq!(e.wrap("", 100.0, 16.0, false), vec![""]);
    }

    #[test]
    fn real_widths_come_from_the_font_not_the_character_count() {
        let e = inter();
        let (i, m) = (
            e.measure("iiiiiiii", 16.0, false),
            e.measure("MMMMMMMM", 16.0, false),
        );
        assert!(m > i * 2.0, "wide letters are wider: i={i} M={m}");
        assert!(
            e.measure("hello", 32.0, false) > 1.9 * e.measure("hello", 16.0, false),
            "scales with size"
        );
        assert!(
            e.measure("hello", 16.0, true) > e.measure("hello", 16.0, false),
            "bold is wider"
        );
    }

    #[test]
    fn kerning_pulls_pairs_closer() {
        let e = inter();
        let apart = e.measure("A", 48.0, false) + e.measure("V", 48.0, false);
        assert!(
            e.measure("AV", 48.0, false) < apart - 1.0,
            "AV {} vs A+V {}",
            e.measure("AV", 48.0, false),
            apart
        );
    }

    #[test]
    fn wrapping_fits_every_line_and_loses_no_words() {
        let e = inter();
        let text = "The quick brown fox jumps over the lazy dog and keeps running";
        for width in [60.0, 100.0, 150.0, 220.0] {
            let lines = e.wrap(text, width, 16.0, false);
            assert!(lines.len() > 1 || width > 220.0);
            for l in &lines {
                assert!(
                    e.measure(l, 16.0, false) <= width + 0.1,
                    "'{l}' is {} wide, limit {width}",
                    e.measure(l, 16.0, false)
                );
            }
            assert_eq!(lines.join(" "), text, "width {width}");
        }
    }

    #[test]
    fn a_width_computed_from_the_text_never_rewraps_it() {
        let e = inter();
        let t = "Buy oat milk & eggs";
        assert_eq!(e.wrap(t, e.measure(t, 17.0, false), 17.0, false), vec![t]);
    }

    #[test]
    fn a_word_wider_than_the_line_breaks_between_characters() {
        let e = inter();
        let lines = e.wrap("Supercalifragilistic", 60.0, 16.0, false);
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|l| e.measure(l, 16.0, false) <= 60.1));
        assert_eq!(lines.concat(), "Supercalifragilistic");
    }

    #[test]
    fn min_content_is_the_longest_word() {
        let e = inter();
        assert_eq!(
            e.min_content("aa bbbbbb c", 16.0, false),
            e.measure("bbbbbb", 16.0, false)
        );
    }

    #[test]
    fn cjk_breaks_between_characters() {
        let e = TextEngine::approximate();
        // No spaces, but UAX #14 allows a break between ideographs.
        let lines = e.wrap("你好世界你好", 4.0 * 10.0 * GLYPH_WIDTH, 10.0, false);
        assert_eq!(lines, vec!["你好世界", "你好"]);
    }

    #[test]
    fn a_right_to_left_paragraph_is_laid_out_in_visual_order() {
        let e = inter();
        let a = e.shape_line("a", 16.0, false).unwrap().glyphs[0].id;
        // Hebrew first in logical order makes the paragraph right to left: the Latin word is drawn at its left.
        let rtl = e
            .shape_line("\u{5D0}\u{5D1}\u{5D2} abc", 16.0, false)
            .unwrap();
        assert_eq!(
            rtl.glyphs[0].id, a,
            "visual order starts with the Latin run"
        );
        let ltr = e
            .shape_line("abc \u{5D0}\u{5D1}\u{5D2}", 16.0, false)
            .unwrap();
        assert_eq!(ltr.glyphs[0].id, a);
        assert!(
            (rtl.width - ltr.width).abs() < 0.01,
            "same glyphs, same width"
        );
        assert!(
            rtl.glyphs.windows(2).all(|w| w[0].x <= w[1].x),
            "pen positions grow left to right"
        );
    }

    #[test]
    fn missing_glyphs_map_to_a_close_glyph_or_an_empty_square() {
        let e = inter();
        let x = e.shape_line("\u{2715}", 16.0, false).unwrap();
        let times = e.shape_line("\u{00D7}", 16.0, false).unwrap();
        assert_eq!(
            x.glyphs, times.glyphs,
            "a missing cross is drawn as the multiplication sign"
        );
        assert!(
            e.shape_line("\u{1F600}", 16.0, false).unwrap().width > 0.0,
            "an unknown symbol still takes room"
        );
    }

    #[test]
    fn tail_keeps_the_end_of_a_long_value() {
        let engine = Arc::new(inter());
        let _g = enter(&engine);
        let t = tail_that_fits("0123456789 abcdefghij", 60.0, 16.0, false);
        assert!(t.len() < 21 && "0123456789 abcdefghij".ends_with(&t) && !t.is_empty());
        assert!(measure(&t, 16.0, false) <= 60.1);
        assert_eq!(tail_that_fits("hi", 60.0, 16.0, false), "hi");
    }

    #[test]
    fn wrap_ranges_are_the_lines_wrap_returns_with_their_place_in_the_text() {
        let e = inter();
        let text = "The quick brown fox\njumps over the lazy dog and keeps running, Supercalifragilisticexpialidocious!\n\nend";
        for width in [40.0, 90.0, 150.0, 400.0] {
            let ranges = e.wrap_ranges(text, width, 16.0, false);
            let lines = e.wrap(text, width, 16.0, false);
            assert_eq!(
                ranges.iter().map(|r| &text[r.clone()]).collect::<Vec<_>>(),
                lines,
                "width {width}"
            );
            assert!(
                ranges.windows(2).all(|w| w[0].end <= w[1].start),
                "in order, no overlap: {ranges:?}"
            );
        }
        assert_eq!(e.wrap_ranges("", 100.0, 16.0, false), vec![0..0]);
        assert_eq!(
            e.wrap_ranges("a\n\nb", 100.0, 16.0, false),
            vec![0..1, 2..2, 3..4]
        );
    }

    #[test]
    fn a_range_is_drawn_where_its_prefix_ends() {
        let e = inter();
        let line = "Hello brave new world";
        let spans = e.spans(line, 6, 11, 16.0, false);
        assert_eq!(spans.len(), 1);
        assert!(
            (spans[0].0 - e.measure("Hello ", 16.0, false)).abs() < 0.01,
            "starts after the prefix: {spans:?}"
        );
        assert!((spans[0].1 - e.measure("Hello brave", 16.0, false)).abs() < 0.01);
        assert_eq!(
            e.spans(line, 0, line.len(), 16.0, false),
            vec![(0.0, e.measure(line, 16.0, false))]
        );
        assert!(e.spans(line, 3, 3, 16.0, false).is_empty());
    }

    #[test]
    fn a_touch_maps_to_the_nearest_boundary_and_back() {
        let e = inter();
        let line = "Hello brave new world";
        for idx in [0, 5, 6, 11, line.len()] {
            let x = e.caret_x(line, idx, 16.0, false);
            assert_eq!(e.index_at(line, x, 16.0, false), idx, "caret {idx} at {x}");
        }
        assert_eq!(e.index_at(line, -20.0, 16.0, false), 0, "left of the line");
        assert_eq!(
            e.index_at(line, 1000.0, 16.0, false),
            line.len(),
            "right of the line"
        );
        let mid = (e.caret_x(line, 5, 16.0, false) + e.caret_x(line, 6, 16.0, false)) / 2.0;
        assert!([5, 6].contains(&e.index_at(line, mid + 0.2, 16.0, false)));
    }

    #[test]
    fn a_range_that_crosses_a_direction_change_gives_one_span_per_run() {
        let e = inter();
        // Logical order: Latin, Hebrew, Latin. The Hebrew run sits in the middle of the line.
        let line = "ab \u{5D0}\u{5D1}\u{5D2} cd";
        let (alef, end) = (line.find('\u{5D0}').unwrap(), line.find(" cd").unwrap());
        let whole = e.measure(line, 16.0, false);
        let hebrew = e.spans(line, alef, end, 16.0, false);
        assert_eq!(hebrew.len(), 1);
        assert!(
            hebrew[0].0 > 0.0 && hebrew[0].1 < whole,
            "{hebrew:?} inside 0..{whole}"
        );
        let w = e.measure("\u{5D0}\u{5D1}\u{5D2}", 16.0, false);
        assert!((hebrew[0].1 - hebrew[0].0 - w).abs() < 0.01);
        // Inside the right-to-left run, a later letter is drawn further left.
        let (first, last) = (
            e.spans(line, alef, alef + 2, 16.0, false)[0],
            e.spans(line, alef + 4, end, 16.0, false)[0],
        );
        assert!(
            last.1 <= first.0 + 0.01,
            "later Hebrew letters are to the left: {first:?} {last:?}"
        );
        // The whole line is one covered stretch.
        let all = e.spans(line, 0, line.len(), 16.0, false);
        assert_eq!(all.len(), 1, "{all:?}");
        assert!((all[0].1 - all[0].0 - whole).abs() < 0.05);
    }

    #[test]
    fn boundaries_keep_clusters_together() {
        let b = |t: &str| boundaries(t);
        assert_eq!(b(""), vec![0]);
        assert_eq!(b("ab"), vec![0, 1, 2]);
        assert_eq!(b("a\r\nb"), vec![0, 1, 3, 4], "CR LF is one");
        assert_eq!(
            b("e\u{301}x"),
            vec![0, 3, 4],
            "a combining accent stays with its letter"
        );
        let thumbs = "\u{1F44D}\u{1F3FD}";
        assert_eq!(
            b(thumbs),
            vec![0, thumbs.len()],
            "a skin tone stays with its emoji"
        );
        let flags = "\u{1F1FB}\u{1F1F3}\u{1F1EB}\u{1F1F7}";
        assert_eq!(b(flags), vec![0, 8, 16], "regional indicators pair up");
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        assert_eq!(b(family), vec![0, family.len()], "a ZWJ sequence is one");
        assert_eq!(
            b("a\u{200D}b"),
            vec![0, 4, 5],
            "a joiner does not glue letters that are no pictographs"
        );
        assert_eq!(
            b("\u{1100}\u{1161}\u{11A8}"),
            vec![0, 9],
            "Hangul jamo make a syllable"
        );
    }

    #[test]
    fn the_scope_restores_the_previous_engine() {
        assert_eq!(
            measure("hello", 20.0, false),
            50.0,
            "approximate outside a frame"
        );
        let engine = Arc::new(inter());
        {
            let _g = enter(&engine);
            assert_ne!(measure("hello", 20.0, false), 50.0);
        }
        assert_eq!(measure("hello", 20.0, false), 50.0);
    }
}

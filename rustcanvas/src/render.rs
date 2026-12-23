//! Headless renderer: rasterizes the `DrawCmd` list of a frame to pixels (PNG), in pure Rust.
//! Behind the `render` cargo feature, so device builds do not carry it; the reflex CLI has it.
//!
//! Shapes, clipping and template images follow the host contract exactly (`draw.rs`): the same
//! frame an iOS or Android host paints. Text is shaped by the same engine layout measured with
//! (`text::TextEngine`, the project's font; rustcanvas embeds none) and rasterized by `fontdue`, so lines
//! break and align exactly as Rust laid them out. A host that draws with the system font instead
//! differs in glyph shapes and widths: use the PNG to check layout, colors, clipping and what is on
//! screen, not to compare text pixel for pixel.
use crate::app::App;
use crate::draw::{Argb, DrawCmd, ImageAsset, TextAlign};
use crate::runtime::Runtime;
use crate::text::{FontSource, TextEngine};
use std::collections::HashMap;
use std::sync::Arc;
use tiny_skia::{
    FillRule, FilterQuality, IntRect, LineCap, LineJoin, Mask, Paint, PathBuilder, Pattern, Pixmap,
    PixmapPaint, Rect as SkRect, SpreadMode, Stroke, Transform,
};

/// Largest output side in pixels, so a typo like `screenshot x.png 500` cannot allocate gigabytes.
const MAX_SIDE: f32 = 8192.0;

/// A rendered frame: premultiplied RGBA pixels.
pub struct Image {
    pixmap: Pixmap,
}

impl Image {
    pub fn width(&self) -> u32 {
        self.pixmap.width()
    }
    pub fn height(&self) -> u32 {
        self.pixmap.height()
    }
    /// The pixel at (x, y) as straight (non-premultiplied) `[r, g, b, a]`.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let c = self
            .pixmap
            .pixel(x, y)
            .expect("pixel in range")
            .demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    }
    pub fn to_png(&self) -> Result<Vec<u8>, String> {
        self.pixmap.encode_png().map_err(|e| e.to_string())
    }
}

/// Renders `cmds` for a `width` x `height` pt view at `scale` pixels per point, on white.
pub fn render(
    cmds: &[DrawCmd],
    images: &[ImageAsset],
    fonts: Fonts,
    width: f32,
    height: f32,
    scale: f32,
) -> Result<Image, String> {
    if scale.is_nan()
        || width.is_nan()
        || height.is_nan()
        || scale <= 0.0
        || width <= 0.0
        || height <= 0.0
    {
        return Err(format!(
            "nothing to render: size {width}x{height} at scale {scale}"
        ));
    }
    let (pw, ph) = (
        (width * scale).round().max(1.0),
        (height * scale).round().max(1.0),
    );
    if pw > MAX_SIDE || ph > MAX_SIDE {
        return Err(format!("{pw}x{ph} px is too large (limit {MAX_SIDE})"));
    }
    let mut pixmap = Pixmap::new(pw as u32, ph as u32).ok_or("could not allocate the image")?;
    pixmap.fill(tiny_skia::Color::WHITE);
    let mut canvas = Canvas {
        pixmap,
        scale,
        clips: Vec::new(),
        fonts,
        icons: decode_images(images),
        crops: HashMap::new(),
    };
    for cmd in cmds {
        canvas.draw(cmd);
    }
    Ok(Image {
        pixmap: canvas.pixmap,
    })
}

fn decode_images(images: &[ImageAsset]) -> HashMap<String, Pixmap> {
    images
        .iter()
        .filter_map(|a| Pixmap::decode_png(&a.png).ok().map(|p| (a.name.clone(), p)))
        .collect()
}

/// The fonts used to rasterize text, and the engine that shapes it (the same one layout measures with).
pub struct Fonts {
    regular: fontdue::Font,
    bold: fontdue::Font,
    /// The code font, regular and bold.
    mono: Option<(fontdue::Font, fontdue::Font)>,
    engine: Arc<TextEngine>,
}

impl Fonts {
    /// From font file bytes (TTF/OTF). `bold` falls back to `regular` when `None`.
    pub fn from_bytes(regular: &[u8], bold: Option<&[u8]>) -> Result<Fonts, String> {
        Fonts::from_source(FontSource::from_vecs(
            regular.to_vec(),
            bold.map(<[u8]>::to_vec),
        ))
    }

    /// From a font source; shapes with a fresh `TextEngine` over the same files.
    pub fn from_source(source: FontSource) -> Result<Fonts, String> {
        let engine = Arc::new(TextEngine::new(source)?);
        Fonts::with_engine(engine)
    }

    /// Rasterizes with the fonts `engine` shapes with, so the PNG matches the measured layout.
    pub fn with_engine(engine: Arc<TextEngine>) -> Result<Fonts, String> {
        let source = engine.source().ok_or("no font to draw text with: the app provides none (App::fonts or <project>/assets/fonts)")?;
        let load = |bytes: &[u8]| {
            fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
                .map_err(|e| e.to_string())
        };
        let regular = load(&source.regular)?;
        let bold = load(source.bold.as_deref().unwrap_or(&source.regular))?;
        let mono = match engine.mono_files() {
            Some((r, b)) => Some((load(r)?, load(b)?)),
            None => None,
        };
        Ok(Fonts {
            regular,
            bold,
            mono,
            engine,
        })
    }

    /// Loads every `.ttf` / `.otf` in `dir` (see `FontSource::from_dir`).
    pub fn from_dir(dir: &std::path::Path) -> Result<Fonts, String> {
        Fonts::from_source(FontSource::from_dir(dir)?)
    }

    /// The project's fonts (see `FontSource::for_project`).
    pub fn for_project() -> Result<Fonts, String> {
        Fonts::from_source(FontSource::for_project()?)
    }
}

struct Canvas {
    pixmap: Pixmap,
    scale: f32,
    /// Active clip masks, innermost last; `None` means everything outside is clipped away.
    clips: Vec<Option<Mask>>,
    fonts: Fonts,
    icons: HashMap<String, Pixmap>,
    /// Cropped sprites, by image name and pixel rect, so a sub-rect is cut once.
    crops: HashMap<(String, [u32; 4]), Pixmap>,
}

fn color(argb: Argb) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(
        (argb >> 16) as u8,
        (argb >> 8) as u8,
        argb as u8,
        (argb >> 24) as u8,
    )
}

fn rect_path(x: f32, y: f32, w: f32, h: f32) -> Option<tiny_skia::Path> {
    PathBuilder::from_rect(SkRect::from_xywh(x, y, w, h)?).into()
}

/// A rectangle with circular corners (`radius` is clamped to half the shorter side).
fn round_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<tiny_skia::Path> {
    let r = radius.clamp(0.0, w.min(h) / 2.0);
    if r <= 0.0 {
        return rect_path(x, y, w, h);
    }
    const K: f32 = 0.552_284_8; // cubic Bezier circle approximation
    let (x2, y2, c) = (x + w, y + h, r * (1.0 - K));
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x2 - r, y);
    p.cubic_to(x2 - c, y, x2, y + c, x2, y + r);
    p.line_to(x2, y2 - r);
    p.cubic_to(x2, y2 - c, x2 - c, y2, x2 - r, y2);
    p.line_to(x + r, y2);
    p.cubic_to(x + c, y2, x, y2 - c, x, y2 - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + c, x + c, y, x + r, y);
    p.close();
    p.finish()
}

/// Three box blurs of radius `r` over RGBA8 pixels (`w` x `h`, row-major), horizontally then vertically, edges clamped.
fn box_blur3(data: &mut [u8], w: usize, h: usize, r: usize) {
    let mut tmp = vec![0u8; data.len()];
    for _ in 0..3 {
        box_pass(data, &mut tmp, w, h, r, true);
        box_pass(&tmp, data, w, h, r, false);
    }
}

fn box_pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, horizontal: bool) {
    let (lines, len, step, line_step) = if horizontal {
        (h, w, 4, w * 4)
    } else {
        (w, h, w * 4, 4)
    };
    let n = (2 * r + 1) as u32;
    for line in 0..lines {
        let base = line * line_step;
        for c in 0..4 {
            let at = |i: isize| src[base + i.clamp(0, len as isize - 1) as usize * step + c] as u32;
            let mut sum: u32 = (0..=2 * r as isize).map(|k| at(k - r as isize)).sum();
            for i in 0..len {
                dst[base + i * step + c] = ((sum + n / 2) / n) as u8;
                sum = sum + at((i + r + 1) as isize) - at(i as isize - r as isize);
            }
        }
    }
}

impl Canvas {
    /// True when the innermost clip is empty, so nothing inside can be seen.
    fn clipped_out(&self) -> bool {
        matches!(self.clips.last(), Some(None))
    }

    fn draw(&mut self, cmd: &DrawCmd) {
        let s = self.scale;
        match cmd {
            DrawCmd::PushClip { x, y, w, h } => {
                let parent = self.clips.last().cloned();
                let next = match parent {
                    Some(None) => None,
                    _ => rect_path(x * s, y * s, w * s, h * s).and_then(|path| {
                        let mut m = match parent {
                            Some(Some(m)) => m,
                            _ => {
                                // First clip: start from "everything visible", then intersect.
                                let mut all = Mask::new(self.pixmap.width(), self.pixmap.height())?;
                                all.fill_path(
                                    &rect_path(
                                        0.0,
                                        0.0,
                                        self.pixmap.width() as f32,
                                        self.pixmap.height() as f32,
                                    )?,
                                    FillRule::Winding,
                                    false,
                                    Transform::identity(),
                                );
                                all
                            }
                        };
                        m.intersect_path(&path, FillRule::Winding, true, Transform::identity());
                        Some(m)
                    }),
                };
                self.clips.push(next);
            }
            DrawCmd::PopClip => {
                self.clips.pop();
            }
            _ if self.clipped_out() => {}
            DrawCmd::Backdrop {
                x,
                y,
                w,
                h,
                radius,
                blur,
                tint,
                edge,
                ..
            } => self.backdrop(*x, *y, *w, *h, *radius, *blur, *tint, *edge),
            DrawCmd::RoundRect {
                x,
                y,
                w,
                h,
                radius,
                color: c,
            } => {
                if let Some(path) = round_rect_path(x * s, y * s, w * s, h * s, radius * s) {
                    let mut paint = Paint::default();
                    paint.set_color(color(*c));
                    paint.anti_alias = true;
                    self.pixmap.fill_path(
                        &path,
                        &paint,
                        FillRule::Winding,
                        Transform::identity(),
                        self.clips.last().and_then(|m| m.as_ref()),
                    );
                }
            }
            DrawCmd::Image {
                name,
                x,
                y,
                w,
                h,
                tint,
            } => self.image(name, x * s, y * s, w * s, h * s, *tint),
            DrawCmd::Sprite {
                name,
                x,
                y,
                w,
                h,
                src,
                rot,
                px,
                py,
                flip_x,
                flip_y,
                tint,
            } => self.sprite(
                name,
                (x * s, y * s, w * s, h * s),
                *src,
                (*rot, *px, *py),
                (*flip_x, *flip_y),
                *tint,
            ),
            DrawCmd::Line {
                x1,
                y1,
                x2,
                y2,
                width,
                color: c,
            } => {
                let mut pb = PathBuilder::new();
                pb.move_to(x1 * s, y1 * s);
                // A zero-length segment still shows its round caps as a dot.
                pb.line_to(x2 * s + f32::from(x1 == x2 && y1 == y2) * 0.001, y2 * s);
                if let Some(path) = pb.finish() {
                    let mut paint = Paint::default();
                    paint.set_color(color(*c));
                    paint.anti_alias = true;
                    let stroke = Stroke {
                        width: width * s,
                        line_cap: LineCap::Round,
                        ..Stroke::default()
                    };
                    self.pixmap.stroke_path(
                        &path,
                        &paint,
                        &stroke,
                        Transform::identity(),
                        self.clips.last().and_then(|m| m.as_ref()),
                    );
                }
            }
            DrawCmd::Path {
                points,
                closed,
                fill,
                stroke,
                width,
            } => self.path(points, *closed, *fill, *stroke, *width),
            DrawCmd::Text {
                text,
                x,
                y,
                w,
                h,
                size,
                bold,
                color: c,
                align,
            } => self.text(
                text,
                x * s,
                y * s,
                w * s,
                h * s,
                size * s,
                *bold,
                *c,
                *align,
            ),
        }
    }

    /// `DrawCmd::Path`: fill, then stroke with round joins and caps.
    fn path(&mut self, points: &[[f32; 2]], closed: bool, fill: Argb, stroke: Argb, width: f32) {
        let Some(([x, y], rest)) = points.split_first() else {
            return;
        };
        let s = self.scale;
        let mut pb = PathBuilder::new();
        pb.move_to(x * s, y * s);
        for [x, y] in rest {
            pb.line_to(x * s, y * s);
        }
        if closed {
            pb.close();
        }
        let Some(path) = pb.finish() else { return };
        let clip = self.clips.last().and_then(|m| m.as_ref());
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        if fill >> 24 != 0 {
            paint.set_color(color(fill));
            self.pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                clip,
            );
        }
        if stroke >> 24 != 0 && width > 0.0 {
            paint.set_color(color(stroke));
            let st = Stroke {
                width: width * s,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            self.pixmap
                .stroke_path(&path, &paint, &st, Transform::identity(), clip);
        }
    }

    /// `DrawCmd::Backdrop`: a blurred copy of what is already painted, through the rounded rect, then `tint`.
    /// The blur is three box passes (a close Gaussian) over the rect grown by 3 sigma, edges clamped.
    #[allow(clippy::too_many_arguments)]
    fn backdrop(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        blur: f32,
        tint: Argb,
        edge: Argb,
    ) {
        let s = self.scale;
        let Some(path) = round_rect_path(x * s, y * s, w * s, h * s, radius * s) else {
            return;
        };
        let mask = self.clips.last().and_then(|m| m.as_ref());
        let sigma = blur * s;
        if sigma > 0.1 {
            let (pw, ph) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
            let grow = (sigma * 3.0).ceil() as i32;
            let x0 = ((x * s).floor() as i32 - grow).clamp(0, pw);
            let y0 = ((y * s).floor() as i32 - grow).clamp(0, ph);
            let x1 = (((x + w) * s).ceil() as i32 + grow).clamp(0, pw);
            let y1 = (((y + h) * s).ceil() as i32 + grow).clamp(0, ph);
            if let (true, Some(rect)) = (
                x1 > x0 && y1 > y0,
                IntRect::from_xywh(x0, y0, (x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32),
            ) {
                if let Some(mut region) = self.pixmap.clone_rect(rect) {
                    let ideal = (12.0 * sigma * sigma / 3.0 + 1.0).sqrt();
                    let r = (((ideal - 1.0) / 2.0).round() as usize).max(1);
                    let (rw, rh) = (region.width() as usize, region.height() as usize);
                    box_blur3(region.data_mut(), rw, rh, r);
                    let paint = Paint {
                        shader: Pattern::new(
                            region.as_ref(),
                            SpreadMode::Pad,
                            FilterQuality::Nearest,
                            1.0,
                            Transform::from_translate(x0 as f32, y0 as f32),
                        ),
                        anti_alias: true,
                        ..Paint::default()
                    };
                    self.pixmap.fill_path(
                        &path,
                        &paint,
                        FillRule::Winding,
                        Transform::identity(),
                        mask,
                    );
                }
            }
        }
        let mut paint = Paint::default();
        paint.set_color(color(tint));
        paint.anti_alias = true;
        self.pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            mask,
        );
        if edge >> 24 != 0 {
            // a 1 pt rim just inside the shape
            if let Some(ring) = round_rect_path(
                (x + 0.5) * s,
                (y + 0.5) * s,
                (w - 1.0) * s,
                (h - 1.0) * s,
                (radius - 0.5).max(0.0) * s,
            ) {
                let mut paint = Paint::default();
                paint.set_color(color(edge));
                paint.anti_alias = true;
                let stroke = Stroke {
                    width: s,
                    ..Stroke::default()
                };
                self.pixmap
                    .stroke_path(&ring, &paint, &stroke, Transform::identity(), mask);
            }
        }
    }

    /// Template image: only the alpha of the PNG is used, painted in `tint`.
    fn image(&mut self, name: &str, x: f32, y: f32, w: f32, h: f32, tint: Argb) {
        let Some(src) = self.icons.get(name) else {
            return;
        };
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let (r, g, b, a) = (
            (tint >> 16) & 0xFF,
            (tint >> 8) & 0xFF,
            tint & 0xFF,
            tint >> 24,
        );
        let mut tinted = src.clone();
        for px in tinted.pixels_mut() {
            let alpha = px.alpha() as u32 * a / 255;
            let mul = |c: u32| (c * alpha / 255) as u8;
            *px = tiny_skia::PremultipliedColorU8::from_rgba(mul(r), mul(g), mul(b), alpha as u8)
                .unwrap_or(*px);
        }
        let ts = Transform::from_translate(x, y)
            .pre_scale(w / tinted.width() as f32, h / tinted.height() as f32);
        let paint = PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..PixmapPaint::default()
        };
        self.pixmap.draw_pixmap(
            0,
            0,
            tinted.as_ref(),
            &paint,
            ts,
            self.clips.last().and_then(|m| m.as_ref()),
        );
    }

    /// An image in its own colors: crop `src`, scale into `dst` (x, y, w, h), flip, rotate `rot` degrees
    /// clockwise around the pivot (fractions of `dst`), multiply by `tint`. Pixel units.
    fn sprite(
        &mut self,
        name: &str,
        dst: (f32, f32, f32, f32),
        src: Option<[f32; 4]>,
        (rot, px, py): (f32, f32, f32),
        (flip_x, flip_y): (bool, bool),
        tint: Argb,
    ) {
        let (x, y, w, h) = dst;
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let Some(full) = self.icons.get(name) else {
            return;
        };
        let key = src.map(|r| r.map(|v| v.round().max(0.0) as u32));
        if let Some(k) = key {
            if let std::collections::hash_map::Entry::Vacant(slot) =
                self.crops.entry((name.to_string(), k))
            {
                let Some(crop) = IntRect::from_xywh(k[0] as i32, k[1] as i32, k[2], k[3])
                    .and_then(|r| full.clone_rect(r))
                else {
                    return;
                };
                slot.insert(crop);
            }
        }
        let base = match key {
            Some(k) => &self.crops[&(name.to_string(), k)],
            None => full,
        };
        let mut tinted;
        let pixmap = if tint == 0xFFFF_FFFF {
            base
        } else {
            tinted = base.clone();
            let (tr, tg, tb, ta) = (
                (tint >> 16) & 0xFF,
                (tint >> 8) & 0xFF,
                tint & 0xFF,
                tint >> 24,
            );
            for px in tinted.pixels_mut() {
                let m = |c: u8, t: u32| (c as u32 * t * ta / (255 * 255)) as u8;
                let a = (px.alpha() as u32 * ta / 255) as u8;
                *px = tiny_skia::PremultipliedColorU8::from_rgba(
                    m(px.red(), tr).min(a),
                    m(px.green(), tg).min(a),
                    m(px.blue(), tb).min(a),
                    a,
                )
                .unwrap_or(*px);
            }
            &tinted
        };
        let (sw, sh) = (pixmap.width() as f32, pixmap.height() as f32);
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let (fx, fy) = (
            if flip_x { -1.0 } else { 1.0 },
            if flip_y { -1.0 } else { 1.0 },
        );
        // Applied right to left: scale the crop into the box, flip around its center, rotate around the pivot.
        let ts = Transform::from_rotate_at(rot.to_degrees(), x + px * w, y + py * h)
            .pre_translate(cx, cy)
            .pre_scale(fx, fy)
            .pre_translate(-cx, -cy)
            .pre_translate(x, y)
            .pre_scale(w / sw, h / sh);
        let Some(rect) = SkRect::from_xywh(0.0, 0.0, sw, sh) else {
            return;
        };
        let paint = Paint {
            shader: Pattern::new(
                pixmap.as_ref(),
                SpreadMode::Pad,
                FilterQuality::Bilinear,
                1.0,
                Transform::identity(),
            ),
            anti_alias: true,
            ..Paint::default()
        };
        self.pixmap
            .fill_rect(rect, &paint, ts, self.clips.last().and_then(|m| m.as_ref()));
    }

    /// One line of text in the box, anchored like the hosts do: horizontally by `align`, the line
    /// box centered vertically. Pixel units.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        size: f32,
        bold: bool,
        c: Argb,
        align: TextAlign,
    ) {
        if size <= 0.0 || text.is_empty() {
            return;
        }
        let (mono, text) = crate::draw::split_mono(text);
        let mut font = if bold {
            &self.fonts.bold
        } else {
            &self.fonts.regular
        };
        let mut shaped = None;
        if mono {
            if let Some((r, b)) = &self.fonts.mono {
                font = if bold { b } else { r };
                shaped = self.fonts.engine.shape_code_line(text, size, bold);
            }
        }
        let Some(lm) = font.horizontal_line_metrics(size) else {
            return;
        };
        let shaped = match shaped {
            Some(line) => Some(line),
            // No code font: the text face, one cell per character, as wide as layout measured it.
            None if mono => Some(cells(font, text, size)),
            None => self.fonts.engine.shape_line(text, size, bold),
        };
        let Some(line) = shaped else {
            return;
        };
        let width = line.width;
        let left = match align {
            TextAlign::Left => x,
            TextAlign::Center => x + (w - width) / 2.0,
            TextAlign::Right => x + w - width,
        };
        let baseline = (y + h / 2.0 - (lm.ascent - lm.descent) / 2.0 + lm.ascent).round();
        let (cr, cg, cb, ca) = (
            ((c >> 16) & 0xFF) as f32,
            ((c >> 8) & 0xFF) as f32,
            (c & 0xFF) as f32,
            (c >> 24) as f32 / 255.0,
        );
        let mask = self.clips.last().and_then(|m| m.as_ref());
        let (pw, ph) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
        let stride = pw as usize;
        let data = self.pixmap.pixels_mut();
        for glyph in &line.glyphs {
            let (m, bitmap) = font.rasterize_indexed(glyph.id, size);
            let gx = (left + glyph.x + m.xmin as f32).round() as i32;
            let gy = (baseline - glyph.y).round() as i32 - m.ymin - m.height as i32;
            for row in 0..m.height {
                let py = gy + row as i32;
                if py < 0 || py >= ph {
                    continue;
                }
                for col in 0..m.width {
                    let px = gx + col as i32;
                    if px < 0 || px >= pw {
                        continue;
                    }
                    let mut cover = bitmap[row * m.width + col] as f32 / 255.0 * ca;
                    if let Some(mask) = mask {
                        cover *= mask.data()[py as usize * stride + px as usize] as f32 / 255.0;
                    }
                    if cover <= 0.0 {
                        continue;
                    }
                    // Source-over onto a premultiplied destination.
                    let dst = &mut data[py as usize * stride + px as usize];
                    let blend = |d: u8, s: f32| {
                        (s * cover + d as f32 * (1.0 - cover))
                            .round()
                            .clamp(0.0, 255.0) as u8
                    };
                    let (a, rr, gg, bb) = (
                        blend(dst.alpha(), 255.0),
                        blend(dst.red(), cr),
                        blend(dst.green(), cg),
                        blend(dst.blue(), cb),
                    );
                    *dst = tiny_skia::PremultipliedColorU8::from_rgba(
                        rr.min(a),
                        gg.min(a),
                        bb.min(a),
                        a,
                    )
                    .unwrap_or(*dst);
                }
            }
        }
    }
}

/// `text` set in fixed cells with a proportional font: the stand-in for a code font the project does not have.
fn cells(font: &fontdue::Font, text: &str, size: f32) -> crate::text::ShapedLine {
    let cell = size * crate::text::MONO_WIDTH;
    let glyphs = text
        .chars()
        .enumerate()
        .map(|(i, c)| crate::text::PlacedGlyph {
            id: font.lookup_glyph_index(c),
            x: i as f32 * cell + (cell - font.metrics(c, size).advance_width).max(0.0) / 2.0,
            y: 0.0,
        })
        .collect();
    crate::text::ShapedLine {
        width: text.chars().count() as f32 * cell,
        glyphs,
    }
}

impl<A: App> Runtime<A> {
    /// Renders the settled current frame at `scale` pixels per point (2.0 is a typical phone).
    pub fn screenshot(&mut self, scale: f32) -> Result<Image, String> {
        self.settle();
        self.screenshot_now(scale)
    }

    /// Like `screenshot`, but of this very moment: the clock is not moved, so an animation is caught in the middle and
    /// a real-time app (a game that steps in `App::tick`) does not run on.
    pub fn screenshot_now(&mut self, scale: f32) -> Result<Image, String> {
        let frame = self.frame();
        // The engine layout measured with; apps without a font fall back to the project's folder (or say so).
        let fonts = if self.text.source().is_some() {
            Fonts::with_engine(self.text.clone())?
        } else {
            Fonts::for_project()?
        };
        let mut images = crate::draw::host_images(A::images(), A::atlases());
        images.extend(
            self.images_since(0)
                .into_iter()
                .map(|(name, png)| ImageAsset { name, png }),
        );
        render(&frame.cmds, &images, fonts, self.width, self.height, scale)
    }

    /// Agent command: `screenshot <out.png> [scale]` writes a PNG and replies with its size.
    pub(crate) fn screenshot_command(&mut self, args: &[&str]) -> String {
        use serde_json::json;
        let usage = json!({ "ok": false, "error": "usage: screenshot <out.png> [scale] (scale: pixels per point, default 2)" }).to_string();
        let (Some(path), true) = (args.first(), args.len() <= 2) else {
            return usage;
        };
        let scale = match args.get(1) {
            Some(s) => match s.trim_end_matches('x').parse::<f32>() {
                Ok(v) if v > 0.0 => v,
                _ => return usage,
            },
            None => 2.0,
        };
        let result = self.screenshot(scale).and_then(|img| {
            let png = img.to_png()?;
            std::fs::write(path, png).map_err(|e| format!("cannot write {path}: {e}"))?;
            Ok((img.width(), img.height()))
        });
        match result {
            Ok((w, h)) => json!({ "ok": true, "path": path, "width_px": w, "height_px": h, "scale": scale, "screen": self.app.screen() }).to_string(),
            Err(e) => json!({ "ok": false, "error": e }).to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Argb = 0xFFFF0000;
    const WHITE: [u8; 4] = [255, 255, 255, 255];

    fn rect(x: f32, y: f32, w: f32, h: f32, radius: f32, color: Argb) -> DrawCmd {
        DrawCmd::RoundRect {
            x,
            y,
            w,
            h,
            radius,
            color,
        }
    }

    fn fonts() -> Fonts {
        Fonts::from_dir(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/fonts"))
            .unwrap()
    }

    fn render1(cmds: &[DrawCmd], images: &[ImageAsset], w: f32, h: f32, scale: f32) -> Image {
        render(cmds, images, fonts(), w, h, scale).unwrap()
    }

    /// Bounding box (px) of every pixel that differs from white, or None.
    fn ink(img: &Image) -> Option<(u32, u32, u32, u32)> {
        let mut b: Option<(u32, u32, u32, u32)> = None;
        for y in 0..img.height() {
            for x in 0..img.width() {
                if img.pixel(x, y) != WHITE {
                    let (x0, y0, x1, y1) = b.unwrap_or((x, y, x, y));
                    b = Some((x0.min(x), y0.min(y), x1.max(x), y1.max(y)));
                }
            }
        }
        b
    }

    #[test]
    fn size_follows_points_and_scale() {
        let img = render1(&[], &[], 100.0, 50.0, 2.0);
        assert_eq!((img.width(), img.height()), (200, 100));
        let img = render1(&[], &[], 100.0, 50.0, 1.0);
        assert_eq!((img.width(), img.height()), (100, 50));
        assert!(render(&[], &[], fonts(), 0.0, 50.0, 2.0).is_err());
        assert!(render(&[], &[], fonts(), 100.0, 50.0, 0.0).is_err());
        assert!(render(&[], &[], fonts(), 100.0, 50.0, 1000.0).is_err());
    }

    #[test]
    fn round_rect_is_filled_with_rounded_corners_at_scale() {
        let img = render1(
            &[rect(10.0, 10.0, 40.0, 40.0, 12.0, RED)],
            &[],
            60.0,
            60.0,
            2.0,
        );
        assert_eq!(img.pixel(60, 60), [255, 0, 0, 255], "center");
        assert_eq!(
            img.pixel(21, 60),
            [255, 0, 0, 255],
            "left edge, just inside"
        );
        assert_eq!(img.pixel(18, 60), WHITE, "outside");
        assert_eq!(img.pixel(21, 21), WHITE, "the corner is cut by the radius");
        assert_eq!(ink(&img), Some((20, 20, 99, 99)));
    }

    fn backdrop(x: f32, y: f32, w: f32, h: f32, radius: f32, blur: f32, tint: Argb) -> DrawCmd {
        DrawCmd::Backdrop {
            x,
            y,
            w,
            h,
            radius,
            blur,
            tint,
            edge: 0,
            fallback: 0xFFFF_FFFF,
        }
    }

    #[test]
    fn backdrop_blurs_what_is_below_inside_its_rect_only() {
        // black left half, white right half; the seam is at x = 50
        let below = rect(0.0, 0.0, 50.0, 40.0, 0.0, 0xFF00_0000);
        let seam_in = |img: &Image| img.pixel(48, 20)[0];
        let sharp = render1(std::slice::from_ref(&below), &[], 100.0, 40.0, 1.0);
        assert_eq!(
            (seam_in(&sharp), sharp.pixel(52, 20)[0]),
            (0, 255),
            "no backdrop: a hard edge"
        );
        let glass = render1(
            &[
                below,
                backdrop(20.0, 10.0, 60.0, 20.0, 8.0, 4.0, 0x0000_0000),
            ],
            &[],
            100.0,
            40.0,
            1.0,
        );
        let (l, r) = (glass.pixel(48, 20)[0], glass.pixel(52, 20)[0]);
        assert!(
            (20..=235).contains(&l) && (20..=235).contains(&r) && l < r,
            "seam softened inside: {l} {r}"
        );
        assert_eq!(glass.pixel(10, 20)[0], 0, "outside the rect stays sharp");
        assert_eq!(glass.pixel(48, 5)[0], 0, "above the rect stays sharp");
        assert_eq!(glass.pixel(48, 34)[0], 0, "below the rect stays sharp");
        assert_eq!(
            glass.pixel(21, 11)[0],
            0,
            "outside the rounded corner stays sharp"
        );
    }

    #[test]
    fn backdrop_tint_covers_and_drawing_after_it_stays_sharp() {
        let below = rect(0.0, 0.0, 100.0, 40.0, 0.0, 0xFF00_0000);
        let glass = render1(
            &[
                below,
                backdrop(10.0, 10.0, 80.0, 20.0, 0.0, 3.0, 0x80FF_FFFF),
                rect(40.0, 15.0, 4.0, 10.0, 0.0, 0xFFFF_0000),
            ],
            &[],
            100.0,
            40.0,
            1.0,
        );
        let [r, g, _, _] = glass.pixel(20, 20);
        assert!(
            (120..=135).contains(&r) && r == g,
            "50% white over black is mid grey, got {r}"
        );
        assert_eq!(
            glass.pixel(42, 20),
            [255, 0, 0, 255],
            "content after the backdrop is not blurred"
        );
    }

    #[test]
    fn backdrop_edge_is_a_rim_just_inside_the_shape() {
        let below = rect(0.0, 0.0, 100.0, 40.0, 0.0, 0xFF00_0000);
        let mut glass = backdrop(10.0, 10.0, 80.0, 20.0, 0.0, 3.0, 0x0000_0000);
        if let DrawCmd::Backdrop { edge, .. } = &mut glass {
            *edge = 0xFFFF_FFFF;
        }
        let img = render1(&[below, glass], &[], 100.0, 40.0, 1.0);
        assert_eq!(img.pixel(50, 10)[0], 255, "top rim row is white");
        assert_eq!(img.pixel(50, 15)[0], 0, "inside stays the blurred black");
        assert_eq!(img.pixel(50, 9)[0], 0, "nothing outside the shape");
    }

    #[test]
    fn backdrop_respects_clips_and_scale() {
        let below = rect(0.0, 0.0, 50.0, 40.0, 0.0, 0xFF00_0000);
        let clip = DrawCmd::PushClip {
            x: 0.0,
            y: 0.0,
            w: 50.0,
            h: 40.0,
        };
        let img = render1(
            &[
                below,
                clip,
                backdrop(20.0, 10.0, 60.0, 20.0, 0.0, 4.0, 0x0000_0000),
                DrawCmd::PopClip,
            ],
            &[],
            100.0,
            40.0,
            2.0,
        );
        assert_eq!(
            img.pixel(110, 40)[0],
            255,
            "outside the clip nothing changes"
        );
        let near = img.pixel(98, 40)[0];
        assert!(
            (10..=245).contains(&near),
            "inside the clip the seam is soft at 2x: {near}"
        );
    }

    #[test]
    fn alpha_blends_over_what_is_below() {
        let img = render1(
            &[rect(0.0, 0.0, 10.0, 10.0, 0.0, 0x80000000)],
            &[],
            10.0,
            10.0,
            1.0,
        );
        let [r, g, b, a] = img.pixel(5, 5);
        assert_eq!(a, 255);
        assert!(
            (120..=135).contains(&r) && r == g && g == b,
            "50% black on white is mid gray, got {r}"
        );
    }

    #[test]
    fn clips_cut_shapes_and_nest() {
        let clip = DrawCmd::PushClip {
            x: 10.0,
            y: 10.0,
            w: 20.0,
            h: 20.0,
        };
        let big = rect(0.0, 0.0, 100.0, 100.0, 0.0, RED);
        let img = render1(
            &[clip.clone(), big.clone(), DrawCmd::PopClip],
            &[],
            100.0,
            100.0,
            1.0,
        );
        assert_eq!(ink(&img), Some((10, 10, 29, 29)));

        let inner = DrawCmd::PushClip {
            x: 20.0,
            y: 0.0,
            w: 50.0,
            h: 15.0,
        };
        let img = render1(
            &[
                clip.clone(),
                inner,
                big.clone(),
                DrawCmd::PopClip,
                DrawCmd::PopClip,
            ],
            &[],
            100.0,
            100.0,
            1.0,
        );
        assert_eq!(ink(&img), Some((20, 10, 29, 14)), "nested clips intersect");

        let img = render1(
            &[
                clip,
                big.clone(),
                DrawCmd::PopClip,
                rect(60.0, 60.0, 5.0, 5.0, 0.0, RED),
            ],
            &[],
            100.0,
            100.0,
            1.0,
        );
        assert_eq!(
            img.pixel(62, 62),
            [255, 0, 0, 255],
            "PopClip restores drawing"
        );
    }

    #[test]
    fn disjoint_clip_hides_everything_inside() {
        let cmds = [
            DrawCmd::PushClip {
                x: 0.0,
                y: 0.0,
                w: 10.0,
                h: 10.0,
            },
            DrawCmd::PushClip {
                x: 50.0,
                y: 50.0,
                w: 10.0,
                h: 10.0,
            },
            rect(0.0, 0.0, 100.0, 100.0, 0.0, RED),
            DrawCmd::PopClip,
            DrawCmd::PopClip,
        ];
        assert_eq!(ink(&render1(&cmds, &[], 100.0, 100.0, 1.0)), None);
    }

    fn text(s: &str, x: f32, y: f32, w: f32, h: f32, size: f32, align: TextAlign) -> DrawCmd {
        DrawCmd::Text {
            text: s.into(),
            x,
            y,
            w,
            h,
            size,
            bold: false,
            color: 0xFF000000,
            align,
        }
    }

    #[test]
    fn text_is_drawn_inside_its_box_and_aligned() {
        let (bx, by, bw, bh) = (20.0, 30.0, 160.0, 40.0);
        for (align, name) in [
            (TextAlign::Left, "left"),
            (TextAlign::Center, "center"),
            (TextAlign::Right, "right"),
        ] {
            let img = render1(
                &[text("Hello", bx, by, bw, bh, 17.0, align)],
                &[],
                200.0,
                100.0,
                2.0,
            );
            let (x0, y0, x1, y1) = ink(&img).unwrap_or_else(|| panic!("{name}: nothing drawn"));
            assert!(
                x0 >= 40 && x1 < 360 && y0 >= 60 && y1 < 140,
                "{name}: ink {x0},{y0}..{x1},{y1} must stay in the box"
            );
            let (cx, cy) = ((x0 + x1) as f32 / 4.0, (y0 + y1) as f32 / 4.0);
            assert!(
                (cy - (by + bh / 2.0)).abs() < 8.0,
                "{name}: vertically centered, got {cy}"
            );
            match align {
                TextAlign::Left => assert!(x0 <= 46, "starts at the left edge: {x0}"),
                TextAlign::Right => assert!(x1 >= 354, "ends at the right edge: {x1}"),
                TextAlign::Center => assert!((cx - (bx + bw / 2.0)).abs() < 4.0, "centered: {cx}"),
            }
        }
    }

    #[test]
    fn bold_is_heavier_and_size_scales() {
        let ink_sum = |c: DrawCmd, scale| -> u64 {
            let img = render1(&[c], &[], 200.0, 60.0, scale);
            (0..img.height())
                .flat_map(|y| (0..img.width()).map(move |x| (x, y)))
                .map(|(x, y)| 255 - img.pixel(x, y)[0] as u64)
                .sum()
        };
        let regular = ink_sum(
            text("Hamburg", 0.0, 0.0, 200.0, 60.0, 20.0, TextAlign::Left),
            2.0,
        );
        let bold = ink_sum(
            DrawCmd::Text {
                text: "Hamburg".into(),
                x: 0.0,
                y: 0.0,
                w: 200.0,
                h: 60.0,
                size: 20.0,
                bold: true,
                color: 0xFF000000,
                align: TextAlign::Left,
            },
            2.0,
        );
        assert!(bold > regular, "semibold covers more: {bold} vs {regular}");
        let small = ink_sum(
            text("Hamburg", 0.0, 0.0, 200.0, 60.0, 10.0, TextAlign::Left),
            2.0,
        );
        assert!(regular > small * 2, "bigger text covers much more");
    }

    #[test]
    fn text_respects_clip_and_color() {
        let cmds = [
            DrawCmd::PushClip {
                x: 0.0,
                y: 0.0,
                w: 30.0,
                h: 100.0,
            },
            DrawCmd::Text {
                text: "WWWWWWWW".into(),
                x: 0.0,
                y: 0.0,
                w: 200.0,
                h: 40.0,
                size: 20.0,
                bold: true,
                color: 0xFF0000FF,
                align: TextAlign::Left,
            },
            DrawCmd::PopClip,
        ];
        let img = render1(&cmds, &[], 200.0, 40.0, 1.0);
        let (_, _, x1, _) = ink(&img).expect("some text inside the clip");
        assert!(x1 < 30, "text is cut at the clip, got {x1}");
        let blue = (0..40)
            .flat_map(|y| (0..30).map(move |x| (x, y)))
            .map(|(x, y)| img.pixel(x, y))
            .find(|p| p[2] == 255 && p[0] < 20);
        assert!(blue.is_some(), "solid glyph pixels have the text color");
    }

    #[test]
    fn missing_glyphs_do_not_vanish() {
        // Not in Inter: drawn as a stand-in, so a describe()d label is still visible in the PNG.
        let img = render1(
            &[text(
                "\u{1F600}",
                0.0,
                0.0,
                40.0,
                40.0,
                20.0,
                TextAlign::Center,
            )],
            &[],
            40.0,
            40.0,
            2.0,
        );
        assert!(ink(&img).is_some());
    }

    fn icon_png() -> Vec<u8> {
        // 2x2 white glyph: left column opaque, right column transparent.
        let mut p = Pixmap::new(2, 2).unwrap();
        for (i, px) in p.pixels_mut().iter_mut().enumerate() {
            *px = if i % 2 == 0 {
                tiny_skia::PremultipliedColorU8::from_rgba(255, 255, 255, 255).unwrap()
            } else {
                tiny_skia::PremultipliedColorU8::TRANSPARENT
            };
        }
        p.encode_png().unwrap()
    }

    #[test]
    fn template_image_uses_only_alpha_and_the_tint() {
        let assets = [ImageAsset {
            name: "dot".into(),
            png: icon_png(),
        }];
        let cmd = |tint| DrawCmd::Image {
            name: "dot".into(),
            x: 0.0,
            y: 0.0,
            w: 20.0,
            h: 20.0,
            tint,
        };
        let img = render1(&[cmd(0xFF3366CC)], &assets, 20.0, 20.0, 1.0);
        let [r, g, b, a] = img.pixel(2, 10);
        let near = |v: u8, want: i32| (v as i32 - want).abs() <= 8; // bicubic scaling overshoots a little
        assert!(
            near(r, 0x33) && near(g, 0x66) && near(b, 0xCC) && a == 255,
            "opaque part takes the tint, not the white of the PNG: {r},{g},{b},{a}"
        );
        assert_eq!(img.pixel(17, 10), WHITE, "transparent part stays untouched");
        let img = render1(&[cmd(0x80000000)], &assets, 20.0, 20.0, 1.0);
        assert!(
            (120..=135).contains(&img.pixel(2, 10)[0]),
            "tint alpha applies"
        );
        // Unknown image names draw nothing instead of failing.
        let missing = DrawCmd::Image {
            name: "nope".into(),
            x: 0.0,
            y: 0.0,
            w: 20.0,
            h: 20.0,
            tint: RED,
        };
        assert_eq!(ink(&render1(&[missing], &assets, 20.0, 20.0, 1.0)), None);
    }

    #[test]
    fn fonts_come_from_the_given_folder_and_a_missing_one_says_so() {
        let dir = std::env::temp_dir().join(format!("rustcanvas-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let err = Fonts::from_dir(&dir).err().unwrap();
        assert!(err.contains("no .ttf or .otf"), "{err}");
        // A single file serves for regular and bold.
        std::fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("testdata/fonts/Inter-Regular.otf"),
            dir.join("Only.otf"),
        )
        .unwrap();
        assert!(Fonts::from_dir(&dir).is_ok());
        std::fs::remove_dir_all(&dir).ok();
        assert!(Fonts::from_dir(&dir)
            .err()
            .unwrap()
            .contains("cannot read font folder"));
    }

    /// A 4x2 PNG: left half pure red, right half pure blue (all opaque).
    fn two_color_png() -> Vec<u8> {
        let mut p = Pixmap::new(4, 2).unwrap();
        for (i, px) in p.pixels_mut().iter_mut().enumerate() {
            *px = if i % 4 < 2 {
                tiny_skia::PremultipliedColorU8::from_rgba(255, 0, 0, 255).unwrap()
            } else {
                tiny_skia::PremultipliedColorU8::from_rgba(0, 0, 255, 255).unwrap()
            };
        }
        p.encode_png().unwrap()
    }

    fn two_color() -> [ImageAsset; 1] {
        [ImageAsset {
            name: "rb".into(),
            png: two_color_png(),
        }]
    }

    #[allow(clippy::too_many_arguments)]
    fn sprite(x: f32, y: f32, w: f32, h: f32, f: impl FnOnce(&mut DrawCmd)) -> DrawCmd {
        let mut c = DrawCmd::Sprite {
            name: "rb".into(),
            x,
            y,
            w,
            h,
            src: None,
            rot: 0.0,
            px: 0.5,
            py: 0.5,
            flip_x: false,
            flip_y: false,
            tint: 0xFFFF_FFFF,
        };
        f(&mut c);
        c
    }

    const RED_PX: [u8; 4] = [255, 0, 0, 255];
    const BLUE_PX: [u8; 4] = [0, 0, 255, 255];

    #[test]
    fn sprite_keeps_its_own_colours() {
        let img = render1(
            &[sprite(0.0, 0.0, 20.0, 10.0, |_| {})],
            &two_color(),
            20.0,
            10.0,
            1.0,
        );
        assert_eq!(img.pixel(3, 5), RED_PX, "left half keeps its red");
        assert_eq!(img.pixel(16, 5), BLUE_PX, "right half keeps its blue");
    }

    #[test]
    fn sprite_rotated_90_swaps_axes() {
        // 20x10 box centered in a 20x20 view; a clockwise quarter turn puts the left (red) end on top.
        let cmd = sprite(0.0, 5.0, 20.0, 10.0, |c| {
            if let DrawCmd::Sprite { rot, .. } = c {
                *rot = std::f32::consts::FRAC_PI_2;
            }
        });
        let img = render1(&[cmd], &two_color(), 20.0, 20.0, 1.0);
        assert_eq!(img.pixel(10, 3), RED_PX, "red end is now on top");
        assert_eq!(img.pixel(10, 16), BLUE_PX, "blue end is now at the bottom");
        assert_eq!(img.pixel(2, 10), WHITE, "the old wide extent is empty");
        assert_eq!(img.pixel(17, 10), WHITE);
    }

    #[test]
    fn sprite_flip_x_mirrors() {
        let cmd = sprite(0.0, 0.0, 20.0, 10.0, |c| {
            if let DrawCmd::Sprite { flip_x, .. } = c {
                *flip_x = true;
            }
        });
        let img = render1(&[cmd], &two_color(), 20.0, 10.0, 1.0);
        assert_eq!(img.pixel(3, 5), BLUE_PX);
        assert_eq!(img.pixel(16, 5), RED_PX);
        let cmd = sprite(0.0, 0.0, 20.0, 10.0, |c| {
            if let DrawCmd::Sprite { flip_y, .. } = c {
                *flip_y = true;
            }
        });
        let img = render1(&[cmd], &two_color(), 20.0, 10.0, 1.0);
        assert_eq!(
            img.pixel(3, 5),
            RED_PX,
            "flip_y leaves a left/right split alone"
        );
    }

    #[test]
    fn sprite_src_crops() {
        // Only the right half (x 2..4 of the 4x2 PNG) fills the whole box: all blue, no red.
        let cmd = sprite(0.0, 0.0, 20.0, 10.0, |c| {
            if let DrawCmd::Sprite { src, .. } = c {
                *src = Some([2.0, 0.0, 2.0, 2.0]);
            }
        });
        let img = render1(&[cmd], &two_color(), 20.0, 10.0, 1.0);
        assert_eq!(img.pixel(1, 5), BLUE_PX);
        assert_eq!(img.pixel(18, 5), BLUE_PX);
    }

    #[test]
    fn sprite_tint_halves_alpha() {
        let cmd = sprite(0.0, 0.0, 20.0, 10.0, |c| {
            if let DrawCmd::Sprite { tint, .. } = c {
                *tint = 0x80FF_FFFF;
            }
        });
        let img = render1(&[cmd], &two_color(), 20.0, 10.0, 1.0);
        let [r, g, b, _] = img.pixel(3, 5);
        // Half red over white: red channel stays high, green/blue come up to about half.
        assert!(
            r >= 250 && (120..=135).contains(&g) && (120..=135).contains(&b),
            "{r},{g},{b}"
        );
        // A channel tint multiplies: a green-only tint removes the red.
        let cmd = sprite(0.0, 0.0, 20.0, 10.0, |c| {
            if let DrawCmd::Sprite { tint, .. } = c {
                *tint = 0xFF00_FF00;
            }
        });
        let img = render1(&[cmd], &two_color(), 20.0, 10.0, 1.0);
        assert_eq!(img.pixel(3, 5), [0, 0, 0, 255], "red x green = black");
    }

    #[test]
    fn sprite_respects_clips_and_missing_names() {
        let clip = DrawCmd::PushClip {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
        };
        let img = render1(
            &[clip, sprite(0.0, 0.0, 20.0, 10.0, |_| {}), DrawCmd::PopClip],
            &two_color(),
            20.0,
            10.0,
            1.0,
        );
        assert_eq!(img.pixel(3, 5), RED_PX);
        assert_eq!(img.pixel(16, 5), WHITE, "outside the clip stays untouched");
        let missing = sprite(0.0, 0.0, 20.0, 10.0, |c| {
            if let DrawCmd::Sprite { name, .. } = c {
                *name = "nope".into();
            }
        });
        assert_eq!(
            ink(&render1(&[missing], &two_color(), 20.0, 10.0, 1.0)),
            None
        );
    }

    #[test]
    fn line_has_round_caps_and_the_given_width() {
        let line = DrawCmd::Line {
            x1: 10.0,
            y1: 10.0,
            x2: 40.0,
            y2: 10.0,
            width: 8.0,
            color: RED,
        };
        let img = render1(&[line], &[], 50.0, 20.0, 1.0);
        assert_eq!(img.pixel(25, 10), RED_PX, "on the line");
        assert_eq!(img.pixel(25, 7), RED_PX, "within half the width");
        assert_eq!(img.pixel(25, 4), WHITE, "beyond half the width");
        assert_eq!(
            img.pixel(7, 10),
            RED_PX,
            "the round cap extends past the start"
        );
        assert_eq!(img.pixel(6, 6), WHITE, "a round cap has no square corner");
        assert_eq!(img.pixel(45, 10), WHITE, "nothing past the end cap");
        let (x0, y0, x1, y1) = ink(&img).unwrap();
        assert_eq!(
            (x0, x1, y0, y1),
            (6, 43, 6, 13),
            "ink spans the caps: 10-4 .. 40+4"
        );
    }

    #[test]
    fn path_fills_the_inside_strokes_the_outline_and_does_not_darken_at_joints() {
        const HALF: Argb = 0x80FF_0000;
        let path = |points: &[[f32; 2]], closed, fill, stroke, width| DrawCmd::Path {
            points: points.to_vec(),
            closed,
            fill,
            stroke,
            width,
        };
        // an L: concave, so a convex fill or a bounding box would paint the notch
        let l = [
            [10.0, 10.0],
            [50.0, 10.0],
            [50.0, 30.0],
            [30.0, 30.0],
            [30.0, 50.0],
            [10.0, 50.0],
        ];
        let img = render1(&[path(&l, true, RED, 0, 6.0)], &[], 60.0, 60.0, 1.0);
        assert_eq!(img.pixel(20, 20), RED_PX, "inside");
        assert_eq!(img.pixel(42, 42), WHITE, "the notch stays empty");
        assert_eq!(img.pixel(8, 20), WHITE, "no stroke with alpha 0");
        let open = render1(&[path(&l, false, 0, RED, 6.0)], &[], 60.0, 60.0, 1.0);
        assert_eq!(open.pixel(30, 10), RED_PX, "on the outline");
        assert_eq!(open.pixel(20, 20), WHITE, "no fill with alpha 0");
        assert_eq!(
            open.pixel(10, 30),
            WHITE,
            "an open path leaves the last edge out"
        );
        let closed = render1(&[path(&l, true, 0, RED, 10.0)], &[], 60.0, 60.0, 1.0);
        assert_eq!(closed.pixel(10, 30), RED_PX, "a closed one strokes it");
        assert_eq!(
            closed.pixel(5, 5),
            WHITE,
            "round joins have no miter corner"
        );
        // one translucent stroke: the joint is as light as the middle of a segment
        let bent = [[10.0, 30.0], [30.0, 30.0], [50.0, 30.0]];
        let t = render1(&[path(&bent, false, 0, HALF, 10.0)], &[], 60.0, 60.0, 1.0);
        assert_eq!(t.pixel(30, 30), t.pixel(20, 30));
        assert_ne!(t.pixel(20, 30), WHITE);
        // the renderer's scale multiplies points and width
        let big = render1(&[path(&bent, false, 0, RED, 10.0)], &[], 60.0, 60.0, 2.0);
        assert_eq!(big.pixel(60, 52), RED_PX);
        assert_eq!(big.pixel(60, 48), WHITE);
    }

    #[test]
    fn png_output_decodes_back() {
        let img = render1(
            &[rect(0.0, 0.0, 10.0, 10.0, 0.0, RED)],
            &[],
            10.0,
            10.0,
            1.0,
        );
        let back = Pixmap::decode_png(&img.to_png().unwrap()).unwrap();
        assert_eq!((back.width(), back.height()), (10, 10));
    }
}

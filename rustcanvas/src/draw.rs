//! What hosts paint and what they forward. This is the whole host contract.

use crate::geom::Rect;

/// Colors are 0xAARRGGBB.
pub type Argb = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    /// Centered in the box, horizontally and vertically.
    Center,
    /// Starts at the box's left edge, vertically centered.
    Left,
    /// Ends at the box's right edge, vertically centered.
    Right,
}

/// First character of a [`DrawCmd::Text`] that is drawn with the code font (`Ui::code`). A Unicode noncharacter, reserved
/// for in-process signals, so no real text starts with it. A mark in the string (not a new field or command) keeps the
/// host contract's shape: a host that never sees code text needs no change.
pub const MONO_MARK: char = '\u{FDD0}';

/// Splits the text of a [`DrawCmd::Text`] into "draw with the code font?" and the characters to draw.
pub fn split_mono(text: &str) -> (bool, &str) {
    match text.strip_prefix(MONO_MARK) {
        Some(rest) => (true, rest),
        None => (false, text),
    }
}

/// Width and height in pixels of a PNG, from its header; `None` if `bytes` is not a PNG.
pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || bytes[..8] != *b"\x89PNG\r\n\x1a\n" || bytes[12..16] != *b"IHDR" {
        return None;
    }
    let n = |i: usize| u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    Some((n(16), n(20)))
}

/// One thing to paint, back to front. The host never wraps, measures or lays out.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawCmd {
    RoundRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: Argb,
    },
    Text {
        text: String,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        size: f32,
        bold: bool,
        color: Argb,
        align: TextAlign,
    },
    /// A bundled PNG scaled into the box; the host keeps its alpha and paints it with `tint`.
    Image {
        name: String,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        tint: Argb,
    },
    /// A bundled image painted in its own colors. `src` crops the image (pixels: x, y, w, h; `None` = the
    /// whole image). The crop is scaled into (x, y, w, h), flipped, then rotated by `rot` radians
    /// (clockwise on screen) around the pivot (`px`, `py`: fractions of the destination rect, 0.5 / 0.5 =
    /// center). `tint` multiplies each channel and the alpha (0xFFFFFFFF = unchanged, 0x80FFFFFF = half
    /// transparent). Clips apply to the painted pixels like any draw; hit testing never sees the rotation.
    Sprite {
        name: String,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        src: Option<[f32; 4]>,
        rot: f32,
        px: f32,
        py: f32,
        flip_x: bool,
        flip_y: bool,
        tint: Argb,
    },
    /// A straight line from (x1, y1) to (x2, y2), `width` points thick, with round caps.
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: Argb,
    },
    /// A polygon or a polyline through `points`: the inside is filled with `fill` (non-zero winding, always as if closed),
    /// then the outline is stroked `width` points thick with `stroke`, round joins and round caps, centered on
    /// the points. `closed` strokes the edge from the last point back to the first. Alpha 0 = no fill / no stroke.
    Path {
        points: Vec<[f32; 2]>,
        closed: bool,
        fill: Argb,
        stroke: Argb,
        width: f32,
    },
    /// Everything until the matching `PopClip` is painted only inside this rect. Nests (intersects).
    PushClip {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    PopClip,
    /// Replaces the pixels inside the rounded rect by a blurred copy of what the commands *before* this one
    /// painted there, then paints `tint` over it (a frosted-glass surface; whatever is drawn after it stays sharp).
    /// `blur` is the Gaussian sigma in points. `edge` (alpha 0 = none) is a 1 pt rim drawn just inside the shape, over the
    /// tint. A host that cannot blur paints `fallback` (an opaque-ish colour) instead of the blur and tint.
    Backdrop {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        blur: f32,
        tint: Argb,
        edge: Argb,
        fallback: Argb,
    },
}

impl DrawCmd {
    /// The box this command can paint into, rotation and line caps included; `None` for clip commands.
    pub fn bounds(&self) -> Option<Rect> {
        match self {
            DrawCmd::RoundRect { x, y, w, h, .. }
            | DrawCmd::Text { x, y, w, h, .. }
            | DrawCmd::Image { x, y, w, h, .. }
            | DrawCmd::Backdrop { x, y, w, h, .. } => Some(Rect::new(*x, *y, *w, *h)),
            DrawCmd::Sprite {
                x,
                y,
                w,
                h,
                rot,
                px,
                py,
                ..
            } => {
                if *rot == 0.0 {
                    return Some(Rect::new(*x, *y, *w, *h));
                }
                let (sin, cos) = rot.sin_cos();
                let (cx, cy) = (x + px * w, y + py * h);
                let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for (cx_, cy_) in [(*x, *y), (x + w, *y), (x + w, y + h), (*x, y + h)] {
                    let (dx, dy) = (cx_ - cx, cy_ - cy);
                    let (rx, ry) = (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos);
                    x0 = x0.min(rx);
                    y0 = y0.min(ry);
                    x1 = x1.max(rx);
                    y1 = y1.max(ry);
                }
                Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
            }
            DrawCmd::Line {
                x1,
                y1,
                x2,
                y2,
                width,
                ..
            } => {
                let r = width.max(0.0) / 2.0;
                let (x0, y0) = (x1.min(*x2) - r, y1.min(*y2) - r);
                Some(Rect::new(
                    x0,
                    y0,
                    x1.max(*x2) + r - x0,
                    y1.max(*y2) + r - y0,
                ))
            }
            DrawCmd::Path {
                points,
                stroke,
                width,
                ..
            } => {
                let r = if stroke >> 24 == 0 {
                    0.0
                } else {
                    width.max(0.0) / 2.0
                };
                let [x, y] = *points.first()?;
                let (mut x0, mut y0, mut x1, mut y1) = (x, y, x, y);
                for [x, y] in points {
                    (x0, y0) = (x0.min(*x), y0.min(*y));
                    (x1, y1) = (x1.max(*x), y1.max(*y));
                }
                Some(Rect::new(
                    x0 - r,
                    y0 - r,
                    x1 - x0 + 2.0 * r,
                    y1 - y0 + 2.0 * r,
                ))
            }
            DrawCmd::PushClip { .. } | DrawCmd::PopClip => None,
        }
    }
}

/// A bundled PNG the host decodes once (white glyph on transparent).
#[derive(Clone, Debug, PartialEq)]
pub struct ImageAsset {
    pub name: String,
    pub png: Vec<u8>,
}

/// Every PNG a host decodes: the images, then the atlases under their own names (a `Sprite` that names an atlas
/// frame is rewritten by the runtime to name its atlas and crop to its frame, so hosts know no atlas concept).
pub fn host_images(images: Vec<ImageAsset>, atlases: Vec<AtlasAsset>) -> Vec<ImageAsset> {
    images
        .into_iter()
        .chain(atlases.into_iter().map(|a| ImageAsset {
            name: a.name,
            png: a.png,
        }))
        .collect()
}

/// Frame name -> (atlas name, frame rect in pixels).
pub(crate) type FrameIndex = std::collections::HashMap<String, (String, [f32; 4])>;

pub(crate) fn frame_index(atlases: &[AtlasAsset]) -> FrameIndex {
    let mut out = FrameIndex::new();
    for a in atlases {
        for (frame, r) in &a.frames {
            out.insert(frame.clone(), (a.name.clone(), r.map(|v| v as f32)));
        }
    }
    out
}

/// Points every `Sprite` that names an atlas frame at its atlas: the name becomes the atlas's and `src`
/// becomes the frame's rect (a `src` the app gave is relative to the frame and cut to it).
pub(crate) fn resolve_frames(cmds: &mut [DrawCmd], frames: &FrameIndex) {
    if frames.is_empty() {
        return;
    }
    for c in cmds {
        let DrawCmd::Sprite { name, src, .. } = c else {
            continue;
        };
        let Some((atlas, f)) = frames.get(name.as_str()) else {
            continue;
        };
        *src = Some(match *src {
            None => *f,
            Some([sx, sy, sw, sh]) => {
                let (sx, sy) = (sx.max(0.0), sy.max(0.0));
                [
                    f[0] + sx,
                    f[1] + sy,
                    sw.min(f[2] - sx).max(0.0),
                    sh.min(f[3] - sy).max(0.0),
                ]
            }
        });
        *name = atlas.clone();
    }
}

/// A bundled PNG holding many images: the host decodes it once and each frame is a pixel rect of it
/// (x, y, w, h). `ui.sprite("<frame name>", r)` draws a frame; frame names are global across atlases.
#[derive(Clone, Debug, PartialEq)]
pub struct AtlasAsset {
    pub name: String,
    pub png: Vec<u8>,
    pub frames: Vec<(String, [u32; 4])>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Move,
    Up,
    Cancel,
}

/// Non-text keys a host forwards (text itself arrives through `text_input`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Backspace,
    Enter,
}

/// Which key the soft keyboard shows where Return is (`UIReturnKeyType`, SwiftUI `submitLabel`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReturnKey {
    /// "return" (the default of a `TextField` and a `TextEditor`).
    #[default]
    Return,
    /// "done" (`.submitLabel(.done)`).
    Done,
    /// "search" (`.submitLabel(.search)`).
    Search,
}

impl Key {
    pub fn parse(s: &str) -> Option<Key> {
        match s.trim().to_lowercase().as_str() {
            "backspace" | "delete" => Some(Key::Backspace),
            "enter" | "return" | "submit" => Some(Key::Enter),
            _ => None,
        }
    }
}

/// What a text field receives (see `App::on_input`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Typed, pasted or IME-committed text, appended at the caret (the end).
    Text(String),
    Backspace,
    /// The Enter / Return / Done key.
    Submit,
}

impl Input {
    /// Applies a text or backspace edit to `buf`; true if it changed. `Submit` never edits.
    pub fn apply(&self, buf: &mut String) -> bool {
        match self {
            Input::Text(t) => {
                // A host may deliver a newline for the return key: that is a submit, not text.
                let t: String = t.chars().filter(|c| !c.is_control()).collect();
                buf.push_str(&t);
                !t.is_empty()
            }
            Input::Backspace => buf.pop().is_some(),
            Input::Submit => false,
        }
    }
}

/// An edit at the caret (see `App::on_edit`): replace the bytes `range` of the field's value with `text`.
/// Typing is an empty range with the typed text, a backspace an empty `text`, a paste or typing over a
/// selection both at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: std::ops::Range<usize>,
    pub text: String,
}

impl Edit {
    /// Applies the edit to `buf`; true if it changed. A range that is out of bounds or splits a character
    /// changes nothing. Control characters in `text` are dropped, like `Input::apply` does, except the line
    /// break of `Cx::insert_newline`.
    pub fn apply(&self, buf: &mut String) -> bool {
        let (std::ops::Range { start, end }, text) = (
            self.range.clone(),
            self.text
                .chars()
                .filter(|c| !c.is_control() || *c == '\n')
                .collect::<String>(),
        );
        if start > end
            || end > buf.len()
            || !buf.is_char_boundary(start)
            || !buf.is_char_boundary(end)
        {
            return false;
        }
        buf.replace_range(start..end, &text);
        start != end || !text.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    pub const ALL: [Dir; 4] = [Dir::Up, Dir::Down, Dir::Left, Dir::Right];
    pub fn name(self) -> &'static str {
        match self {
            Dir::Up => "Up",
            Dir::Down => "Down",
            Dir::Left => "Left",
            Dir::Right => "Right",
        }
    }
    pub fn parse(s: &str) -> Option<Dir> {
        Dir::ALL
            .into_iter()
            .find(|d| d.name().eq_ignore_ascii_case(s.trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprite(name: &str, src: Option<[f32; 4]>) -> DrawCmd {
        DrawCmd::Sprite {
            name: name.into(),
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
            src,
            rot: 0.0,
            px: 0.5,
            py: 0.5,
            flip_x: false,
            flip_y: false,
            tint: 0xFFFF_FFFF,
        }
    }

    fn src_of(c: &DrawCmd) -> (String, Option<[f32; 4]>) {
        match c {
            DrawCmd::Sprite { name, src, .. } => (name.clone(), *src),
            _ => unreachable!(),
        }
    }

    #[test]
    fn atlas_frames_resolve_to_the_atlas_and_a_src_is_relative_to_the_frame() {
        let atlases = [AtlasAsset {
            name: "sheet".into(),
            png: Vec::new(),
            frames: vec![("a".into(), [10, 20, 30, 40]), ("b".into(), [0, 0, 8, 8])],
        }];
        let idx = frame_index(&atlases);
        let mut cmds = [
            sprite("a", None),
            sprite("a", Some([5.0, 5.0, 100.0, 100.0])),
            sprite("b", None),
            sprite("plain", None),
            sprite("plain", Some([1.0, 2.0, 3.0, 4.0])),
        ];
        resolve_frames(&mut cmds, &idx);
        assert_eq!(
            src_of(&cmds[0]),
            ("sheet".into(), Some([10.0, 20.0, 30.0, 40.0]))
        );
        assert_eq!(
            src_of(&cmds[1]),
            ("sheet".into(), Some([15.0, 25.0, 25.0, 35.0])),
            "offset into the frame, cut to its edge"
        );
        assert_eq!(
            src_of(&cmds[2]),
            ("sheet".into(), Some([0.0, 0.0, 8.0, 8.0]))
        );
        assert_eq!(
            src_of(&cmds[3]),
            ("plain".into(), None),
            "not a frame: untouched"
        );
        assert_eq!(
            src_of(&cmds[4]),
            ("plain".into(), Some([1.0, 2.0, 3.0, 4.0]))
        );
    }

    #[test]
    fn hosts_decode_atlases_next_to_the_images() {
        let all = host_images(
            vec![ImageAsset {
                name: "icon".into(),
                png: vec![1],
            }],
            vec![AtlasAsset {
                name: "sheet".into(),
                png: vec![2],
                frames: Vec::new(),
            }],
        );
        assert_eq!(
            all.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
            ["icon", "sheet"]
        );
    }
}

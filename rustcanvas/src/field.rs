//! Native text fields (opt-in, `Runtime::set_native_fields`): the host puts a real platform text view where the
//! canvas would have painted the value, the caret and the selection, so suggestions, autocorrect, the loupe, the
//! space-bar trackpad, selection handles, the edit menu and dictation are the system's own. Rust still lays the
//! field out, draws what is behind it and its placeholder, and owns the text. Only for apps with `App::caret_editing`.

use crate::draw::{Argb, DrawCmd};
use crate::geom::Rect;

/// What the keyboard may do with a field's text (`App::input_traits`). The default is a prose field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputTraits {
    /// Autocorrect, spell check and suggestions. Off for secrets, paths and code.
    pub autocorrect: bool,
    /// A capital letter at the start of a sentence.
    pub capitalize: bool,
    /// Curly quotes and "--" to a dash. Off where the text goes to a terminal or a parser.
    pub smart_punctuation: bool,
}

impl Default for InputTraits {
    fn default() -> Self {
        InputTraits {
            autocorrect: true,
            capitalize: true,
            smart_punctuation: true,
        }
    }
}

impl InputTraits {
    /// The text is taken as typed: code, a path, a command, a key.
    pub const PLAIN: InputTraits = InputTraits {
        autocorrect: false,
        capitalize: false,
        smart_punctuation: false,
    };
}

/// One field the host shows as a platform text view, above the canvas (points).
#[derive(Clone, Debug, PartialEq)]
pub struct NativeField {
    pub id: String,
    pub text: String,
    /// The placeholder (the id without one): the view's accessibility label.
    pub label: String,
    /// The whole field; the text starts `pad_x`, `pad_y` inside it.
    pub rect: Rect,
    /// The part of `rect` on screen (scroll areas cut it).
    pub visible: Rect,
    pub pad_x: f32,
    pub pad_y: f32,
    pub size: f32,
    pub line_h: f32,
    pub color: Argb,
    /// The caret and selection colour.
    pub accent: Argb,
    pub multiline: bool,
    /// False: touches go to the canvas (an unfocused field in a scrolling area, so a drag on it still scrolls).
    pub interactive: bool,
    pub traits: InputTraits,
}

/// A field as `view()` drew it: what a `NativeField` is made of, and which commands painted the value.
#[derive(Clone, Debug)]
pub(crate) struct FieldSlot {
    pub id: String,
    pub text: String,
    pub label: String,
    pub rect: Rect,
    pub visible: Rect,
    pub pad_x: f32,
    pub pad_y: f32,
    pub size: f32,
    pub line_h: f32,
    pub color: Argb,
    pub accent: Argb,
    pub multiline: bool,
    pub in_scroll: bool,
    /// The commands that paint the value: left out of the host's frame while the platform view shows it.
    pub cmds: std::ops::Range<usize>,
}

impl FieldSlot {
    /// Is something painted after the field over its text? A platform view would sit above that, so the
    /// canvas keeps the field then.
    pub fn covered(&self, cmds: &[DrawCmd]) -> bool {
        let text = Rect::new(
            self.rect.x + self.pad_x,
            self.rect.y + self.pad_y,
            (self.rect.w - 2.0 * self.pad_x).max(0.0),
            (self.rect.h - 2.0 * self.pad_y).max(0.0),
        );
        // Nothing of it on screen (scrolled out, or sliding in): nothing to cover, and the view can
        // already take the keyboard.
        let Some(text) = text.intersect(&self.visible) else {
            return false;
        };
        let mut clips: Vec<Option<Rect>> = Vec::new();
        for (i, c) in cmds.iter().enumerate() {
            match c {
                DrawCmd::PushClip { x, y, w, h } => {
                    let r = Rect::new(*x, *y, *w, *h);
                    let cut = match clips.last() {
                        Some(outer) => outer.and_then(|o| o.intersect(&r)),
                        None => Some(r),
                    };
                    clips.push(cut);
                }
                DrawCmd::PopClip => {
                    clips.pop();
                }
                _ if i >= self.cmds.end => {
                    let shown = c.bounds().and_then(|b| match clips.last() {
                        Some(clip) => clip.and_then(|k| k.intersect(&b)),
                        None => Some(b),
                    });
                    if shown.is_some_and(|b| b.intersect(&text).is_some()) {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }
}

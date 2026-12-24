//! Text selection: the state the runtime keeps (`Selection`), what a selectable widget reports each
//! frame (`SelectableInfo`) and the two actions of the Rust-drawn bubble (`SelOp`).
//!
//! A text becomes selectable with `Ui::selectable_paragraph` / `Ui::selectable_label` and a stable id.
//! The runtime owns the one selection there can be (per widget, never across widgets) and checks it
//! against every frame: the widget gone, or its text changed, clears it. Offsets are byte offsets into
//! the widget's text on character (grapheme cluster) boundaries.
//!
//! A text field edited at the caret (`App::caret_editing`) reuses the same pieces: its range is a `Caret`,
//! the geometry it reports each frame is a `SelectableInfo` (`FieldInfo::view`), its bubble and handles are
//! drawn by the same code, and the bubble's actions are `SelOp`s (Cut and Paste only exist there).
use crate::geom::Rect;
use std::ops::Range;

/// What the bubble's two buttons do; also the ids of the actions an agent sees while a selection exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelOp {
    /// Copy the selected text to the clipboard (`cx.copy`) and clear the selection.
    Copy,
    /// Select the whole text of the widget.
    SelectAll,
    /// Text field only: copy the selected text and delete it.
    Cut,
    /// Text field only: replace the selected text (or insert at the caret) with the system clipboard's text.
    Paste,
}

impl SelOp {
    /// `Selection:Copy` / `Selection:SelectAll`.
    pub fn id(self) -> &'static str {
        match self {
            SelOp::Copy => "Selection:Copy",
            SelOp::SelectAll => "Selection:SelectAll",
            SelOp::Cut => "Selection:Cut",
            SelOp::Paste => "Selection:Paste",
        }
    }

    pub fn parse(id: &str) -> Option<SelOp> {
        [SelOp::Copy, SelOp::SelectAll, SelOp::Cut, SelOp::Paste]
            .into_iter()
            .find(|o| o.id().eq_ignore_ascii_case(id.trim()))
    }

    pub fn label(self) -> &'static str {
        match self {
            SelOp::Copy => "Copy",
            SelOp::SelectAll => "Select All",
            SelOp::Cut => "Cut",
            SelOp::Paste => "Paste",
        }
    }
}

/// The selected part of one selectable text. `anchor` is where it started, `focus` the end that moves
/// (equal order is not required: `focus < anchor` is a selection made backwards).
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    /// The widget's id.
    pub id: String,
    /// The widget's whole text when the selection was made (a changed text clears the selection).
    pub text: String,
    pub anchor: usize,
    pub focus: usize,
}

impl Selection {
    /// The selected bytes of `text`, start before end.
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.focus)..self.anchor.max(self.focus)
    }

    /// The selected text.
    pub fn selected(&self) -> &str {
        &self.text[self.range()]
    }
}

/// The caret (or range) of the focused text field of an app that edits at the caret. Byte offsets into the
/// field's value; `anchor == focus` is a plain caret. The runtime keeps it between frames and re-checks it
/// every frame: the field gone clears it, a shorter value clamps it, a caret that sat at the end of the
/// value follows the end when the app changes the value.
#[derive(Clone, Debug, PartialEq)]
pub struct Caret {
    pub id: String,
    pub anchor: usize,
    pub focus: usize,
    /// Where the visible part of the value starts (the field scrolls sideways to keep the caret in view).
    pub from: usize,
    /// The bubble is up although nothing is selected (a long press on an empty spot).
    pub menu: bool,
    /// The value's length when the caret was last checked.
    pub len: usize,
}

impl Caret {
    pub fn at(id: &str, at: usize, len: usize) -> Caret {
        Caret {
            id: id.to_string(),
            anchor: at,
            focus: at,
            from: 0,
            menu: false,
            len,
        }
    }

    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.focus)..self.anchor.max(self.focus)
    }

    pub fn is_collapsed(&self) -> bool {
        self.anchor == self.focus
    }
}

/// The largest character boundary of `text` that is at most `i`.
pub(crate) fn floor_boundary(text: &str, i: usize) -> usize {
    let mut i = i.min(text.len());
    while !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// A selectable text that was built this frame (`Ui::selectables`), with what it drew for the selection.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectableInfo {
    pub id: String,
    pub text: String,
    /// Union of the lines (clipped by scroll areas it sits in only through `visible`).
    pub rect: Rect,
    /// Byte range of each drawn line.
    pub lines: Vec<Range<usize>>,
    /// False once a scroll area or the view clips it away completely: it cannot be acted on then.
    pub visible: bool,
    /// The highlight rectangles drawn for the selection (empty when this text is not selected).
    pub sel_rects: Vec<Rect>,
    /// The bubble drawn above (or below) the selection, if any.
    pub bubble: Option<Rect>,
    /// The box each line is drawn in (same order as `lines`), size and weight of the text: what turns a
    /// touch point into a byte offset (`point_index`) and a byte offset into a point (`caret_point`).
    pub boxes: Vec<Rect>,
    pub size: f32,
    pub bold: bool,
    /// The two handles' knobs (start, end) drawn for the selection (empty when this text is not selected).
    pub handles: Vec<Rect>,
}

impl SelectableInfo {
    /// The byte offset (a character boundary) a touch at (`x`, `y`) points at: the nearest line by `y`
    /// (above the first or below the last it is the first / last line), then the nearest boundary by `x`.
    pub fn point_index(&self, x: f32, y: f32) -> usize {
        let Some(i) = self
            .boxes
            .iter()
            .enumerate()
            .min_by(|a, b| dist_y(a.1, y).total_cmp(&dist_y(b.1, y)))
            .map(|(i, _)| i)
        else {
            return 0;
        };
        let (range, b) = (&self.lines[i], &self.boxes[i]);
        range.start
            + crate::text::index_at(&self.text[range.clone()], x - b.x, self.size, self.bold)
    }

    /// Where the caret before byte `idx` is: its x and the vertical middle of its line.
    pub fn caret_point(&self, idx: usize) -> (f32, f32) {
        let i = self
            .lines
            .iter()
            .position(|r| idx >= r.start && idx <= r.end)
            .unwrap_or(self.lines.len().saturating_sub(1));
        let (Some(range), Some(b)) = (self.lines.get(i), self.boxes.get(i)) else {
            return (self.rect.x, self.rect.y);
        };
        let at = idx.clamp(range.start, range.end) - range.start;
        (
            b.x + crate::text::caret_x(&self.text[range.clone()], at, self.size, self.bold),
            b.y + b.h / 2.0,
        )
    }

    pub(crate) fn shift(&mut self, dx: f32) {
        self.rect.x += dx;
        for r in self.boxes.iter_mut().chain(&mut self.handles) {
            r.x += dx;
        }
        for r in &mut self.sel_rects {
            r.x += dx;
        }
        if let Some(b) = &mut self.bubble {
            b.x += dx;
        }
    }
}

fn dist_y(b: &Rect, y: f32) -> f32 {
    if y < b.y {
        b.y - y
    } else if y > b.bottom() {
        y - b.bottom()
    } else {
        0.0
    }
}

/// Ids of the gesture regions a selectable text registers: the runtime handles them itself and the app
/// never sees them (`App::on_gesture` is not called for an id starting with `PREFIX`).
pub(crate) mod region {
    pub const PREFIX: &str = "rustcanvas.sel.";
    pub const TEXT: &str = "rustcanvas.sel.text:";
    /// A block the host's text view selects in (`Ui::selectable_since`).
    pub const NATIVE: &str = "rustcanvas.sel.native:";
    pub const START: &str = "rustcanvas.sel.start:";
    pub const END: &str = "rustcanvas.sel.end:";
    /// The same three for a text field edited at the caret.
    pub const FIELD_PREFIX: &str = "rustcanvas.fld.";
    pub const FIELD_TEXT: &str = "rustcanvas.fld.text:";
    pub const FIELD_START: &str = "rustcanvas.fld.start:";
    pub const FIELD_END: &str = "rustcanvas.fld.end:";

    /// Is this one of the runtime's own regions (never delivered to the app)?
    pub fn is_own(id: &str) -> bool {
        id.starts_with(PREFIX) || id.starts_with(FIELD_PREFIX)
    }
}

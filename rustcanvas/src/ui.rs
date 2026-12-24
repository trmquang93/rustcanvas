//! Immediate-mode UI. A widget draws and registers its tappable region in one call, so what is
//! drawn and what can be tapped cannot disagree.
use crate::a11y::{Live, Node, Role};
use crate::draw::{Argb, DrawCmd, TextAlign};
use crate::field::FieldSlot;
use crate::geom::{Edges, Insets, Rect};
use crate::gesture::{GestureInfo, Kinds};
use crate::native::{NativeInfo, Touch, Widget};
use crate::native_text::TextSlot;
use crate::select::{floor_boundary, region, Caret, SelOp, SelectableInfo, Selection};
use crate::theme::{with_alpha, Theme};
use serde_json::Value;
use std::collections::HashMap;

pub use crate::text::{GLYPH_WIDTH, LINE_HEIGHT};
pub const TAB_H: f32 = 56.0;
/// Radius of a selection handle's knob and the side of the square that grabs it (points).
const HANDLE_R: f32 = 6.0;
const HANDLE_HIT: f32 = 44.0;

/// Greedy word wrap with the app's text engine: real glyph metrics when the app provides a font
/// (`App::fonts()`), else an approximate glyph width. Regular weight.
pub fn wrap(text: &str, width: f32, size: f32) -> Vec<String> {
    crate::text::wrap(text, width, size, false)
}

pub fn paragraph_height(text: &str, width: f32, size: f32) -> f32 {
    wrap(text, width, size).len() as f32 * size * LINE_HEIGHT
}

/// The look of a text field (`Ui::text_field_styled`). `Default` is `text_field`'s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldStyle {
    pub size: f32,
    pub pad_x: f32,
    /// Draw the rounded fill and the focus ring.
    pub chrome: bool,
}

impl Default for FieldStyle {
    fn default() -> Self {
        FieldStyle {
            size: 17.0,
            pad_x: 14.0,
            chrome: true,
        }
    }
}

/// The look of a `Ui::text_area`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AreaStyle {
    pub size: f32,
    /// Distance from one line to the next.
    pub line_h: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    /// At most this many lines are shown; a longer text scrolls to keep the caret in view.
    pub max_lines: usize,
    pub color: Argb,
    pub placeholder: Argb,
}

/// Options for [`Ui::sprite_with`]. `SpriteOpts::default()` draws the whole image, unrotated and unflipped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteOpts {
    /// Crop of the image in pixels (x, y, w, h); `None` = the whole image.
    pub src: Option<[f32; 4]>,
    /// Rotation in radians, clockwise on screen.
    pub rot: f32,
    /// Rotation center as fractions of the destination rect (0.5, 0.5 = center).
    pub pivot: (f32, f32),
    pub flip_x: bool,
    pub flip_y: bool,
    /// Multiplies each channel and the alpha; `None` = unchanged (0xFFFFFFFF).
    pub tint: Option<Argb>,
}

impl Default for SpriteOpts {
    fn default() -> Self {
        SpriteOpts {
            src: None,
            rot: 0.0,
            pivot: (0.5, 0.5),
            flip_x: false,
            flip_y: false,
            tint: None,
        }
    }
}

/// Options for [`Ui::path`]. The default is an open path with neither fill nor stroke: set at least one colour.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PathOpts {
    /// Stroke the edge from the last point back to the first too.
    pub closed: bool,
    /// Colour of the inside (non-zero winding, as if closed); alpha 0 = none.
    pub fill: Argb,
    /// Colour of the outline, painted over the fill and centered on the points; alpha 0 = none.
    pub stroke: Argb,
    /// Outline thickness in points, round joins and caps.
    pub width: f32,
}

/// What a tappable region does.
#[derive(Clone, Debug, PartialEq)]
pub enum Target<A> {
    /// Run the app's action.
    Action(A),
    /// Give a text field keyboard focus (the field id).
    Focus(String),
    /// A button of the selection bubble: the runtime handles it, the app never sees it.
    Selection(SelOp),
}

/// A tappable region and what tapping it does.
#[derive(Clone, Debug)]
pub struct Hit<A> {
    pub rect: Rect,
    pub target: Target<A>,
    /// What a long press here runs instead of the tap (`Ui::hit_long`).
    pub long: Option<A>,
    /// Registration order, shared with gesture regions: a larger one is drawn later, so it is on top.
    pub(crate) order: u32,
}

impl<A> Hit<A> {
    pub fn action(&self) -> Option<&A> {
        match &self.target {
            Target::Action(a) => Some(a),
            Target::Focus(_) | Target::Selection(_) => None,
        }
    }
}

/// A text field that is on screen this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldInfo {
    pub id: String,
    pub rect: Rect,
    pub value: String,
    /// The value as the field shows it, for turning touch points into byte offsets and back (`point_index`,
    /// `caret_point`): one line, the visible tail or window of the value. With `App::caret_editing` it also
    /// carries the highlight, handles and bubble drawn for a selection in the field.
    pub view: SelectableInfo,
}

/// Which way a scroll area moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Vertical,
    Horizontal,
}

impl Axis {
    pub fn name(self) -> &'static str {
        match self {
            Axis::Vertical => "vertical",
            Axis::Horizontal => "horizontal",
        }
    }
}

/// A scroll area that is on screen this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollInfo {
    pub id: String,
    pub axis: Axis,
    pub rect: Rect,
    /// Content size along the axis (height for vertical areas, width for horizontal ones), padding included.
    pub content_len: f32,
    /// Where the content is scrolled to (0 = start). Inside `0..=max_offset` at rest; a little
    /// outside while the user pulls past an end or the bounce settles (it matches the pixels).
    pub offset: f32,
    /// True for a variable-height list that has rows it never measured: `content_len` (and so the
    /// range) counts those at the list's estimated height and can change as rows are built.
    pub estimated: bool,
}

/// What a variable-height list has learned about its rows. The runtime keeps one per list between
/// frames (a `Ui` lives for one frame); apps never touch it.
#[derive(Clone, Debug, Default)]
pub struct ListMeasure {
    /// Width the heights were measured at: a different width measures everything again.
    width: f32,
    estimate: f32,
    /// Measured height of each row, `NAN` until the row has been built once.
    heights: Vec<f32>,
    /// `tops[i]` is where row `i` starts (`tops[count]` is the total); recomputed when `dirty`.
    tops: Vec<f32>,
    dirty: bool,
    unmeasured: usize,
}

impl ListMeasure {
    fn height(&self, i: usize) -> f32 {
        let h = self.heights[i];
        if h.is_nan() {
            self.estimate
        } else {
            h
        }
    }

    fn rebuild(&mut self) {
        if !self.dirty && self.tops.len() == self.heights.len() + 1 {
            return;
        }
        self.tops.clear();
        self.tops.reserve(self.heights.len() + 1);
        let mut y = 0.0;
        self.unmeasured = 0;
        for i in 0..self.heights.len() {
            self.tops.push(y);
            y += self.height(i);
            self.unmeasured += usize::from(self.heights[i].is_nan());
        }
        self.tops.push(y);
        self.dirty = false;
    }

    /// The row that contains row-space position `y` (the first row above it, the last row below it).
    fn locate(&self, y: f32) -> usize {
        let n = self.heights.len();
        self.tops[..n]
            .partition_point(|&t| t <= y)
            .saturating_sub(1)
    }

    /// Follows the list's size: a new row count or width keeps the row at the viewport top (`top`
    /// is its row-space position) as the anchor and forgets heights that no longer apply.
    fn sync(&mut self, count: usize, width: f32, estimate: f32, top: &mut f32) {
        self.rebuild();
        if (self.width - width).abs() > 0.01 || self.estimate != estimate {
            let n = self.heights.len();
            let (a, within) = if n == 0 {
                (0, 0.0)
            } else {
                let a = self.locate(*top);
                (a, (*top - self.tops[a]).max(0.0))
            };
            self.heights.clear();
            self.width = width;
            self.estimate = estimate;
            self.heights.resize(count, f32::NAN);
            self.dirty = true;
            self.rebuild();
            if count > 0 && n > 0 {
                let a = a.min(count - 1);
                *top = self.tops[a] + within.min(estimate);
            }
        } else if self.heights.len() != count {
            self.heights.resize(count, f32::NAN);
            self.dirty = true;
            self.rebuild();
        }
    }
}

impl ScrollInfo {
    /// Size of the visible window along the axis.
    pub fn viewport_len(&self) -> f32 {
        match self.axis {
            Axis::Vertical => self.rect.h,
            Axis::Horizontal => self.rect.w,
        }
    }
    pub fn max_offset(&self) -> f32 {
        (self.content_len - self.viewport_len()).max(0.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Danger,
}

/// A point in a frame under construction: everything registered after it belongs to one screen
/// (see `Ui::snapshot`, `Ui::shift_since`, `Ui::inert_since`).
#[derive(Clone, Copy, Debug)]
pub struct Mark {
    /// Index of the first draw command after the mark (for `transform_since`).
    pub cmds: usize,
    hits: usize,
    nodes: usize,
    fields: usize,
    scrolls: usize,
    gestures: usize,
    selectables: usize,
    natives: usize,
    field_slots: usize,
    text_slots: usize,
}

/// Builds one frame. `A` is the app's action type.
pub struct Ui<A> {
    pub cmds: Vec<DrawCmd>,
    pub hits: Vec<Hit<A>>,
    /// Accessibility nodes, registered by the same widget calls that draw and hit-test.
    pub nodes: Vec<Node<A>>,
    pub theme: Theme,
    /// Whole view, including areas under the notch and home indicator.
    pub viewport: Rect,
    /// View minus the system insets.
    pub safe: Rect,
    /// The raw system insets (notch, home indicator, keyboard, side cutouts).
    pub insets: Insets,
    /// Height the soft keyboard covers (0 = hidden); already folded into `insets.bottom` and `safe`.
    pub keyboard: f32,
    /// The bottom inset without the keyboard (the home indicator). Chrome that the keyboard covers instead of
    /// riding above it (a tab bar) is placed with this, see `bar_inset`.
    home_bottom: f32,
    /// Milliseconds on the app clock; drive animations from this.
    pub now: u64,
    /// Latest time at which something is still moving (see `animate_until`).
    pub busy_until: u64,
    /// The action under the finger right now (drives the pressed look).
    pub pressed: Option<A>,
    /// The focused text field, if any.
    pub focus: Option<String>,
    /// Scroll position of each scroll area by id (the runtime owns it; areas clamp it).
    pub scroll_offsets: HashMap<String, f32>,
    /// Scroll areas that snap (`snap_scroll`): id -> range from the top, handed to the runtime each frame.
    pub scroll_snaps: HashMap<String, f32>,
    /// See `scroll_dismisses_keyboard`.
    pub keyboard_scrolls: Vec<String>,
    /// See `follow_end`.
    pub follow_ends: Vec<String>,
    /// Row heights of the variable-height lists, handed in and out by the runtime.
    pub lists: HashMap<String, ListMeasure>,
    /// Offset corrections a list made this frame (it measured a row above the viewport top): the
    /// runtime adds each to its scroll state so the content keeps still instead of jumping.
    pub scroll_shifts: HashMap<String, f32>,
    pub fields: Vec<FieldInfo>,
    pub scrolls: Vec<ScrollInfo>,
    /// Gesture regions (`gesture`), registered where they are drawn.
    pub gestures: Vec<GestureInfo>,
    /// The current selection (the runtime hands it in): a selectable text with this id draws it.
    pub selection: Option<Selection>,
    /// A finger is moving the selection (long press hold or handle): the bubble is not drawn meanwhile.
    pub sel_dragging: bool,
    /// The app edits its fields at a caret (`App::caret_editing`): fields draw the caret model.
    pub caret_edits: bool,
    /// The host shows fields as platform text views (`Runtime::set_native_fields`): no caret, selection or edit
    /// bubble is drawn, and each field leaves a slot for the view.
    pub(crate) native_fields: bool,
    pub(crate) field_slots: Vec<FieldSlot>,
    /// The host takes over a long-pressed block of text (`Runtime::set_native_text`).
    pub(crate) native_text: bool,
    pub(crate) text_slots: Vec<TextSlot>,
    /// The caret of the focused field (the runtime hands it in; only used when `caret_edits`).
    pub caret: Option<Caret>,
    /// Selectable texts built this frame (`selectable_paragraph`, `selectable_label`).
    pub selectables: Vec<SelectableInfo>,
    /// Native views placed this frame (`native`, `widget`): where a host puts the real view.
    pub natives: Vec<NativeInfo>,
    /// Slots the runtime made not-live for this frame (`inert_since` on a screen on its way out).
    inert_natives: bool,
    /// Counts hits and gesture regions as they are registered (their stacking order).
    order: u32,
    /// The scroll areas being built, outermost first: what a bubble has to stay inside.
    clips: Vec<Rect>,
}

impl<A: Clone + PartialEq> Ui<A> {
    pub fn new(
        width: f32,
        height: f32,
        insets: Insets,
        theme: Theme,
        now: u64,
        pressed: Option<A>,
    ) -> Self {
        let viewport = Rect::new(0.0, 0.0, width, height);
        let safe = Rect::new(
            insets.left,
            insets.top,
            (width - insets.left - insets.right).max(0.0),
            (height - insets.top - insets.bottom).max(0.0),
        );
        Ui {
            cmds: Vec::with_capacity(64),
            hits: Vec::new(),
            nodes: Vec::new(),
            theme,
            viewport,
            safe,
            insets,
            keyboard: 0.0,
            home_bottom: insets.bottom,
            now,
            busy_until: 0,
            pressed,
            focus: None,
            scroll_offsets: HashMap::new(),
            scroll_snaps: HashMap::new(),
            keyboard_scrolls: Vec::new(),
            follow_ends: Vec::new(),
            lists: HashMap::new(),
            scroll_shifts: HashMap::new(),
            fields: Vec::new(),
            scrolls: Vec::new(),
            gestures: Vec::new(),
            selection: None,
            sel_dragging: false,
            caret_edits: false,
            native_fields: false,
            field_slots: Vec::new(),
            native_text: false,
            text_slots: Vec::new(),
            caret: None,
            selectables: Vec::new(),
            natives: Vec::new(),
            inert_natives: false,
            order: 0,
            clips: Vec::new(),
        }
    }

    /// Tells the frame that the soft keyboard covers `height` points of the bottom. `safe` and `insets.bottom`
    /// grow to the keyboard (content and fields stay above it); `bar_inset` keeps the home-indicator inset alone.
    pub fn with_keyboard(mut self, height: f32) -> Self {
        let kb = if height.is_finite() {
            height.max(0.0)
        } else {
            0.0
        };
        self.keyboard = kb;
        self.insets.bottom = self.home_bottom.max(kb);
        self.safe = Rect::new(
            self.insets.left,
            self.insets.top,
            self.safe.w,
            (self.viewport.h - self.insets.top - self.insets.bottom).max(0.0),
        );
        self
    }

    /// The bottom inset for chrome that stays behind the keyboard (a tab bar): the home indicator, never the
    /// keyboard. `viewport.bottom() - safe.bottom()` is not that, it includes the keyboard.
    pub fn bar_inset(&self) -> f32 {
        self.home_bottom
    }

    /// Declares that something animates until `time` (ms on the app clock).
    pub fn animate_until(&mut self, time: u64) {
        self.busy_until = self.busy_until.max(time);
    }

    // ---- primitives ---------------------------------------------------------------------------

    pub fn fill(&mut self, r: Rect, radius: f32, color: Argb) {
        self.cmds.push(DrawCmd::RoundRect {
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
            radius,
            color,
        });
    }

    /// A frosted-glass surface. Blurs (Gaussian `blur` pt) what is drawn before this call inside the rounded
    /// rect, then paints `tint` and a 1 pt `edge` rim (alpha 0 = none) over it; draw the content on top afterwards.
    /// `fallback` is what a host without blur paints instead.
    pub fn backdrop(
        &mut self,
        r: Rect,
        radius: f32,
        blur: f32,
        tint: Argb,
        edge: Argb,
        fallback: Argb,
    ) {
        self.cmds.push(DrawCmd::Backdrop {
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
            radius,
            blur,
            tint,
            edge,
            fallback,
        });
    }

    pub fn text(
        &mut self,
        s: impl Into<String>,
        r: Rect,
        size: f32,
        bold: bool,
        color: Argb,
        align: TextAlign,
    ) {
        self.cmds.push(DrawCmd::Text {
            text: s.into(),
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
            size,
            bold,
            color,
            align,
        });
    }

    /// Wrapped multi-line text; returns the height used. One `DrawCmd::Text` per line, but ONE accessibility
    /// node for the whole paragraph: its label is the full text, its rect the union of the lines, so a
    /// screen reader reads it as one element whatever the width wraps it to.
    pub fn paragraph(&mut self, s: &str, r: Rect, size: f32, color: Argb) -> f32 {
        let lh = size * LINE_HEIGHT;
        let lines = wrap(s, r.w, size);
        for (i, line) in lines.iter().enumerate() {
            self.text(
                line.clone(),
                Rect::new(r.x, r.y + i as f32 * lh, r.w, lh),
                size,
                false,
                color,
                TextAlign::Left,
            );
        }
        if !lines.is_empty() {
            let mut n = Node::new(
                Role::Text,
                Rect::new(r.x, r.y, r.w, lines.len() as f32 * lh),
            );
            n.label = Some(s.to_string());
            n.lines = Some(lines.len() as u32);
            self.nodes.push(n);
        }
        lines.len() as f32 * lh
    }

    /// Text a screen reader speaks whenever it changes (a status line, "Saved", a validation error),
    /// drawn like `label`. `id` must be stable and unique on screen. The runtime compares the text
    /// between frames and calls `cx.announce` / `announce_assertive` once per change, the same on every
    /// host; the first frame a region appears with text only records it. An empty text speaks nothing.
    pub fn live_region(&mut self, id: &str, r: Rect, text: &str, level: Live) {
        if !text.is_empty() {
            self.label(text, r, 16.0, false);
        }
        let mut n = Node::new(Role::Text, r);
        n.label = Some(text.to_string());
        n.id = Some(id.to_string());
        n.live = Some(level);
        self.nodes.push(n);
    }

    /// A `paragraph` the user can select (by an agent's `select <id> ..`, later by long press): wrapped
    /// like `paragraph`, with the selection highlighted behind the text and, while one exists, a bubble
    /// with Copy / Select All above it. `id` must be stable and unique on screen; it is the agent's
    /// handle (`Select:<id>`). Returns the height used.
    pub fn selectable_paragraph(
        &mut self,
        id: &str,
        s: &str,
        r: Rect,
        size: f32,
        color: Argb,
    ) -> f32 {
        let lh = size * LINE_HEIGHT;
        let lines = crate::text::wrap_ranges(s, r.w, size, false);
        let boxes: Vec<Rect> = (0..lines.len())
            .map(|i| Rect::new(r.x, r.y + i as f32 * lh, r.w, lh))
            .collect();
        let height = lines.len() as f32 * lh;
        self.selectable_lines(id, s, size, false, color, lines, boxes);
        height
    }

    /// One line of selectable text, drawn like `label` (no wrapping, `\n` is not special). Same
    /// selection, bubble and agent handle as `selectable_paragraph`.
    pub fn selectable_label(&mut self, id: &str, s: &str, r: Rect, size: f32, bold: bool) {
        let c = self.theme.text;
        self.selectable_lines(
            id,
            s,
            size,
            bold,
            c,
            std::iter::once(0..s.len()).collect(),
            vec![r],
        );
    }

    /// The shared body of the selectable widgets: highlight, the lines, the node, the bubble.
    #[allow(clippy::too_many_arguments)]
    fn selectable_lines(
        &mut self,
        id: &str,
        s: &str,
        size: f32,
        bold: bool,
        color: Argb,
        lines: Vec<std::ops::Range<usize>>,
        boxes: Vec<Rect>,
    ) {
        let lh = size * LINE_HEIGHT;
        let sel = self
            .selection
            .as_ref()
            .filter(|x| x.id == id && x.text == s)
            .map(Selection::range)
            .filter(|r| !r.is_empty());
        // The line box the highlight covers: `lh` tall, centered in the box the text is drawn in.
        let band = |b: &Rect| Rect::new(b.x, b.y + (b.h - lh) / 2.0, b.w, lh);
        let mut sel_rects = Vec::new();
        if let Some(sel) = &sel {
            let tint = with_alpha(self.theme.accent, 0.35);
            for (range, b) in lines.iter().zip(&boxes) {
                let (a, z) = (sel.start.max(range.start), sel.end.min(range.end));
                if a >= z {
                    continue;
                }
                let line = &s[range.clone()];
                for (x0, x1) in
                    crate::text::spans(line, a - range.start, z - range.start, size, bold)
                {
                    let hl = band(b);
                    let rect = Rect::new(b.x + x0, hl.y, x1 - x0, hl.h);
                    self.fill(rect, 3.0, tint);
                    sel_rects.push(rect);
                }
            }
        }
        for (range, b) in lines.iter().zip(&boxes) {
            self.text(
                s[range.clone()].to_string(),
                *b,
                size,
                bold,
                color,
                TextAlign::Left,
            );
        }
        let union = boxes
            .iter()
            .fold(None, |u: Option<Rect>, b| {
                Some(u.map_or(*b, |u| u.union(b)))
            })
            .unwrap_or_default();
        let mut n = Node::new(Role::Text, union);
        n.label = Some(s.to_string());
        n.lines = Some(lines.len() as u32);
        n.id = Some(id.to_string());
        n.selectable = true;
        n.selected_text = sel.as_ref().map(|r| s[r.clone()].to_string());
        self.nodes.push(n);
        // The runtime's own long press region (never reaches the app): it starts a selection at the touch.
        self.gesture(&format!("{}{id}", region::TEXT), union, Kinds::LONG_PRESS);
        let mut info = SelectableInfo {
            id: id.to_string(),
            text: s.to_string(),
            rect: union,
            lines,
            visible: true,
            sel_rects,
            bubble: None,
            boxes,
            size,
            bold,
            handles: Vec::new(),
        };
        if let (Some(first), Some(last)) = (
            info.sel_rects.first().copied(),
            info.sel_rects.last().copied(),
        ) {
            let ends = [
                (region::START, first.x, first),
                (region::END, last.right(), last),
            ];
            info.handles = self.selection_handles(&info.id, &ends);
            // While a finger drags the selection the bubble stays out of the way.
            if !self.sel_dragging {
                let all = sel.as_ref().is_some_and(|r| r.len() < s.len());
                let ops = if all {
                    vec![SelOp::Copy, SelOp::SelectAll]
                } else {
                    vec![SelOp::Copy]
                };
                info.bubble = self.selection_bubble(first, last, &ops);
            }
        }
        self.selectables.push(info);
    }

    /// Draws the two handles of a selection (a knob on a stem below the start and the end of the highlight)
    /// and registers a `GRAB` region of `HANDLE_HIT` points on each, so a touch on one moves that end and
    /// no scroll area under it can take the touch. Returns the knobs' rectangles (start, end).
    fn selection_handles(&mut self, id: &str, ends: &[(&str, f32, Rect)]) -> Vec<Rect> {
        let accent = self.theme.accent;
        let mut knobs = Vec::new();
        for &(name, x, line) in ends {
            let knob = Rect::new(
                x - HANDLE_R,
                line.bottom() + 1.0,
                HANDLE_R * 2.0,
                HANDLE_R * 2.0,
            );
            self.fill(Rect::new(x - 1.0, line.y, 2.0, line.h + 2.0), 1.0, accent);
            self.fill(knob, HANDLE_R, accent);
            let c = knob.center();
            self.gesture(
                &format!("{name}{id}"),
                Rect::new(
                    c.0 - HANDLE_HIT / 2.0,
                    line.bottom() - 4.0,
                    HANDLE_HIT,
                    HANDLE_HIT,
                ),
                Kinds::GRAB,
            );
            knobs.push(knob);
        }
        knobs
    }

    /// Draws the bubble for a selection (`first` and `last` are its first and last highlight rectangles, or the
    /// caret's) and registers one button per op. It sits above the first line (below the last one when there
    /// is no room), inside the safe area.
    fn selection_bubble(&mut self, first: Rect, last: Rect, ops: &[SelOp]) -> Option<Rect> {
        let widths: Vec<f32> = ops
            .iter()
            .map(|o| crate::text::measure(o.label(), 15.0, true) + 28.0)
            .collect();
        let (w, h) = (widths.iter().sum::<f32>(), 36.0);
        // Inside the safe area and every scroll area the text sits in, or it would be clipped away.
        let bound = self
            .clips
            .iter()
            .fold(self.safe, |b, c| b.intersect(c).unwrap_or(b));
        let x = (first.x + first.w / 2.0 - w / 2.0)
            .clamp(bound.x + 4.0, (bound.right() - w - 4.0).max(bound.x + 4.0));
        let (above, below) = (first.y - h - 6.0, last.bottom() + 2.0 * HANDLE_R + 8.0);
        let y = if above >= bound.y + 2.0 {
            above
        } else if below + h <= bound.bottom() - 2.0 {
            below
        } else {
            (bound.y + 4.0).min((bound.bottom() - h - 2.0).max(bound.y))
        };
        let bubble = Rect::new(x, y, w, h);
        self.fill(bubble, 10.0, 0xF2262628);
        let mut bx = x;
        for (op, bw) in ops.iter().zip(widths) {
            let b = Rect::new(bx, y, bw, h);
            if bx > x {
                self.fill(Rect::new(bx, y + 8.0, 1.0, h - 16.0), 0.5, 0x40FFFFFF);
            }
            self.text(op.label(), b, 15.0, true, 0xFFFFFFFF, TextAlign::Center);
            let mut n = Node::new(Role::Button, b);
            n.label = Some(op.label().to_string());
            self.interactive(n, Target::Selection(*op));
            bx += bw;
        }
        Some(bubble)
    }

    pub fn image(&mut self, name: &str, r: Rect, tint: Argb) {
        self.cmds.push(DrawCmd::Image {
            name: name.to_string(),
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
            tint,
        });
    }

    /// A bundled image in its own colors (a PNG from `App::images()` or a frame of `App::atlases()`),
    /// scaled into `r`. Unlike [`Ui::image`] (a template: only its alpha, one tint) this keeps the
    /// artwork's colors. Missing name: nothing is drawn.
    pub fn sprite(&mut self, name: &str, r: Rect) {
        self.sprite_with(name, r, SpriteOpts::default());
    }

    /// `sprite` with a source crop, rotation, flip and tint (see [`SpriteOpts`]). Rotation is draw-only:
    /// `hit` / `hit_labeled` keep using the unrotated `r`.
    pub fn sprite_with(&mut self, name: &str, r: Rect, o: SpriteOpts) {
        self.cmds.push(DrawCmd::Sprite {
            name: name.to_string(),
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
            src: o.src,
            rot: o.rot,
            px: o.pivot.0,
            py: o.pivot.1,
            flip_x: o.flip_x,
            flip_y: o.flip_y,
            tint: o.tint.unwrap_or(0xFFFF_FFFF),
        });
    }

    /// A straight line from `a` to `b`, `width` points thick, with round caps.
    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, color: Argb) {
        self.cmds.push(DrawCmd::Line {
            x1: a.0,
            y1: a.1,
            x2: b.0,
            y2: b.1,
            width,
            color,
        });
    }

    /// A filled and / or outlined shape through `points` (terrain, a drawn stroke, a chart): one command however
    /// many points, so a translucent stroke does not darken at its joints like a chain of `line`s.
    /// Fewer than two points draw nothing.
    pub fn path(&mut self, points: &[(f32, f32)], o: PathOpts) {
        if points.len() < 2 {
            return;
        }
        self.cmds.push(DrawCmd::Path {
            points: points.iter().map(|p| [p.0, p.1]).collect(),
            closed: o.closed,
            fill: o.fill,
            stroke: o.stroke,
            width: o.width,
        });
    }

    // ---- native views -------------------------------------------------------------------------

    /// Places a native view (a map, a video surface, a web view) at `r`: a plugin's `ns` and view
    /// `kind`, the instance `id` (stable and unique on screen) and what it shows (`props`).
    ///
    /// Rust draws a **placeholder** here (a round rect plus the label) and registers one
    /// [`NativeSlot`](crate::native::NativeSlot); the host puts the real view at the slot, above the
    /// canvas. The same call registers the `Role::Native` accessibility node and the entry
    /// `describe()["natives"]` shows, so pixels, tree and description cannot disagree.
    ///
    /// Inside a scroll area the slot's visible part is clipped like a hit; `Ui::shift_since` moves it
    /// (a navigation slide) and `Ui::inert_since` hides the view (placeholder only) on a screen that
    /// is on its way out. Typed sugar: `Ui::widget`.
    #[allow(clippy::too_many_arguments)]
    pub fn native(
        &mut self,
        id: &str,
        ns: &str,
        kind: &str,
        r: Rect,
        props: Value,
        label: &str,
        touch: Touch,
    ) {
        self.native_with(id, ns, kind, r, props, label, touch, self.theme.card)
    }

    /// `native` with an explicit placeholder fill (the default is the theme's card colour).
    #[allow(clippy::too_many_arguments)]
    pub fn native_with(
        &mut self,
        id: &str,
        ns: &str,
        kind: &str,
        r: Rect,
        props: Value,
        label: &str,
        touch: Touch,
        fill: Argb,
    ) {
        let radius = 12.0;
        let (text_color, muted) = (self.theme.text, self.theme.muted);
        self.fill(r, radius, fill);
        // The label says what this is, so the placeholder is never mistaken for the real view.
        let inner = Rect::new(r.x + 10.0, r.y, (r.w - 20.0).max(0.0), r.h);
        let size = 15.0;
        let line = crate::text::tail_that_fits(label, inner.w, size, true);
        let at = (inner.y + (inner.h - size * crate::text::LINE_HEIGHT) / 2.0).max(inner.y);
        self.text(
            line,
            Rect::new(inner.x, at, inner.w, size * crate::text::LINE_HEIGHT),
            size,
            true,
            text_color,
            TextAlign::Left,
        );
        // A one-pixel frame, so a host view that fails to appear is easy to spot on a screenshot.
        self.text(
            format!("{ns}.{kind}"),
            Rect::new(inner.x, r.bottom() - 22.0, inner.w, 16.0),
            12.0,
            false,
            muted,
            TextAlign::Left,
        );
        let mut n = Node::new(Role::Native, r);
        n.label = Some(label.to_string());
        n.id = Some(format!("{ns}:{id}"));
        self.nodes.push(n);
        let visible = r.intersect(&self.native_clip()).unwrap_or_default();
        self.natives.push(NativeInfo {
            id: id.to_string(),
            ns: ns.to_string(),
            kind: kind.to_string(),
            rect: r,
            visible,
            radius,
            alpha: 1.0,
            live: !self.inert_natives,
            interactive: touch.interactive(),
            label: label.to_string(),
            props,
            cmds_from: self.cmds.len(),
        });
    }

    /// The typed form of `native`: `ui.widget(&Map::new("m").center(la, lo), rect)`.
    pub fn widget<W: Widget>(&mut self, w: &W, r: Rect) {
        let (id, label, touch, props) = (w.id().to_string(), w.label(), w.touch(), w.props());
        self.native(&id, W::NS, W::KIND, r, props, &label, touch);
    }

    /// `widget` with an explicit placeholder fill.
    pub fn widget_with<W: Widget>(&mut self, w: &W, r: Rect, fill: Argb) {
        let (id, label, touch, props) = (w.id().to_string(), w.label(), w.touch(), w.props());
        self.native_with(&id, W::NS, W::KIND, r, props, &label, touch, fill);
    }

    /// Makes a region tappable. Later hits are on top and win.
    /// Its accessibility label is the text drawn inside it; use `hit_labeled` to say more.
    pub fn hit(&mut self, r: Rect, action: A) {
        self.interactive(Node::new(Role::Button, r), Target::Action(action));
    }

    /// `hit` with an explicit accessibility label (e.g. "Delete Buy milk" for a bare "✕").
    pub fn hit_labeled(&mut self, r: Rect, label: &str, action: A) {
        let mut n = Node::new(Role::Button, r);
        n.label = Some(label.to_string());
        self.interactive(n, Target::Action(action));
    }

    /// `hit` for a check box row: accessibility says "checkbox", the label, and whether it is checked.
    pub fn hit_checkbox(&mut self, r: Rect, label: &str, checked: bool, action: A) {
        let mut n = Node::new(Role::Checkbox, r);
        n.label = Some(label.to_string());
        n.checked = Some(checked);
        self.interactive(n, Target::Action(action));
    }

    /// A tappable region with a second action for a long press (500 ms of stillness, see `gesture`):
    /// the tap runs `tap`, the long press runs `long` instead (an ordinary action: it has an id, an
    /// agent lists it with `"via":"long_press"`, and VoiceOver / TalkBack get it as a custom action).
    pub fn hit_long(&mut self, r: Rect, tap: A, long: A) {
        let mut n = Node::new(Role::Button, r);
        n.long = Some(long);
        self.interactive(n, Target::Action(tap));
    }

    /// Asks for gestures on a region (see `Kinds`): the app receives them in `App::on_gesture(id, ..)`.
    /// Call it where the region is drawn, like any widget: inside a scroll area it is clipped to it and
    /// moves with it. A later region is on top of an earlier one; the innermost long press wins.
    /// `id` must be stable and unique on screen.
    pub fn gesture(&mut self, id: &str, r: Rect, kinds: Kinds) {
        self.order += 1;
        self.gestures.push(GestureInfo {
            id: id.to_string(),
            rect: r,
            kinds,
            order: self.order,
        });
    }

    /// `hit_checkbox` with a long press action (see `hit_long`).
    pub fn hit_checkbox_long(&mut self, r: Rect, label: &str, checked: bool, tap: A, long: A) {
        let mut n = Node::new(Role::Checkbox, r);
        n.label = Some(label.to_string());
        n.checked = Some(checked);
        n.long = Some(long);
        self.interactive(n, Target::Action(tap));
    }

    /// Registers a tappable region and its accessibility node together.
    fn interactive(&mut self, mut node: Node<A>, target: Target<A>) {
        self.order += 1;
        self.hits.push(Hit {
            rect: node.rect,
            target: target.clone(),
            long: node.long.clone(),
            order: self.order,
        });
        node.target = Some(target);
        self.nodes.push(node);
    }

    pub fn is_pressed(&self, action: &A) -> bool {
        self.pressed.as_ref() == Some(action)
    }

    // ---- widgets ------------------------------------------------------------------------------

    /// Makes the text painted since `m` selectable: a long press inside `r` shows it in a platform text view
    /// (`Runtime::set_native_text`; without it this does nothing) and runs no tap. `source` is the text the block
    /// was made from, to tell a wrapped line from a new one in what is copied; "" keeps each line its own.
    /// `id` must be stable and unique on screen.
    pub fn selectable_since(&mut self, m: Mark, id: &str, r: Rect, source: &str) {
        if !self.native_text || self.inert_natives {
            return;
        }
        let runs = crate::native_text::runs(&self.cmds[m.cmds..], source);
        if runs.is_empty() {
            return;
        }
        self.gesture(&format!("{}{id}", region::NATIVE), r, Kinds::LONG_PRESS);
        self.text_slots.push(TextSlot {
            id: id.to_string(),
            rect: r,
            visible: r.intersect(&self.native_clip()).unwrap_or_default(),
            runs,
            accent: self.theme.accent,
            cmds: m.cmds..self.cmds.len(),
        });
    }

    /// Index of the next draw command, for `fade_since`.
    pub fn mark(&self) -> usize {
        self.cmds.len()
    }

    /// Fades everything drawn since `mark` (alpha 0..1) and shifts it by (dx, dy).
    pub fn transform_since(&mut self, mark: usize, dx: f32, dy: f32, alpha: f32) {
        for c in &mut self.cmds[mark..] {
            match c {
                DrawCmd::RoundRect { x, y, color, .. } => {
                    *x += dx;
                    *y += dy;
                    *color = with_alpha(*color, alpha);
                }
                DrawCmd::Text { x, y, color, .. } => {
                    *x += dx;
                    *y += dy;
                    *color = with_alpha(*color, alpha);
                }
                DrawCmd::Image { x, y, tint, .. } => {
                    *x += dx;
                    *y += dy;
                    *tint = with_alpha(*tint, alpha);
                }
                DrawCmd::Sprite { x, y, tint, .. } => {
                    *x += dx;
                    *y += dy;
                    *tint = with_alpha(*tint, alpha);
                }
                DrawCmd::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    color,
                    ..
                } => {
                    *x1 += dx;
                    *y1 += dy;
                    *x2 += dx;
                    *y2 += dy;
                    *color = with_alpha(*color, alpha);
                }
                DrawCmd::Path {
                    points,
                    fill,
                    stroke,
                    ..
                } => {
                    for p in points {
                        p[0] += dx;
                        p[1] += dy;
                    }
                    *fill = with_alpha(*fill, alpha);
                    *stroke = with_alpha(*stroke, alpha);
                }
                DrawCmd::PushClip { x, y, .. } => {
                    *x += dx;
                    *y += dy;
                }
                DrawCmd::PopClip => {}
                DrawCmd::Backdrop {
                    x,
                    y,
                    tint,
                    edge,
                    fallback,
                    ..
                } => {
                    *x += dx;
                    *y += dy;
                    *tint = with_alpha(*tint, alpha);
                    *edge = with_alpha(*edge, alpha);
                    *fallback = with_alpha(*fallback, alpha);
                }
            }
        }
    }

    /// Where everything drawn and registered so far ends: pass it to `shift_since` / `inert_since`.
    pub fn snapshot(&self) -> Mark {
        Mark {
            cmds: self.cmds.len(),
            hits: self.hits.len(),
            nodes: self.nodes.len(),
            fields: self.fields.len(),
            scrolls: self.scrolls.len(),
            gestures: self.gestures.len(),
            selectables: self.selectables.len(),
            natives: self.natives.len(),
            field_slots: self.field_slots.len(),
            text_slots: self.text_slots.len(),
        }
    }

    /// Moves everything added since `m` sideways by `dx`: pixels, taps, accessibility nodes, fields
    /// and scroll areas together, so they keep agreeing. What ends up fully outside the view stops
    /// being tappable and is dropped from the tree; the rest is clipped to the view.
    pub fn shift_since(&mut self, m: Mark, dx: f32) {
        self.transform_since(m.cmds, dx, 0.0, 1.0);
        let view = self.viewport;
        let place = |r: &mut Rect| {
            r.x += dx;
            match r.intersect(&view) {
                Some(c) => {
                    *r = c;
                    true
                }
                None => false,
            }
        };
        let hits: Vec<Hit<A>> = self.hits.drain(m.hits..).collect();
        self.hits.extend(
            hits.into_iter()
                .filter_map(|mut h| place(&mut h.rect).then_some(h)),
        );
        let nodes: Vec<Node<A>> = self.nodes.drain(m.nodes..).collect();
        self.nodes.extend(
            nodes
                .into_iter()
                .filter_map(|mut n| place(&mut n.rect).then_some(n)),
        );
        let fields: Vec<FieldInfo> = self.fields.drain(m.fields..).collect();
        self.fields.extend(fields.into_iter().filter_map(|mut f| {
            f.view.shift(dx);
            place(&mut f.rect).then_some(f)
        }));
        for s in &mut self.scrolls[m.scrolls..] {
            s.rect.x += dx;
        }
        let gestures: Vec<GestureInfo> = self.gestures.drain(m.gestures..).collect();
        self.gestures.extend(
            gestures
                .into_iter()
                .filter_map(|mut g| place(&mut g.rect).then_some(g)),
        );
        for s in &mut self.selectables[m.selectables..] {
            s.shift(dx);
            s.visible &= s.rect.intersect(&view).is_some();
        }
        // A native view travels with its screen: the layout rect and the visible part both move.
        let clip = self.native_clip();
        for s in &mut self.natives[m.natives..] {
            s.rect.x += dx;
            s.visible.x += dx;
            let shown = s.visible.intersect(&clip);
            s.visible = shown.unwrap_or_default();
        }
        for s in &mut self.text_slots[m.text_slots..] {
            s.rect.x += dx;
            s.visible.x += dx;
            s.visible = s.visible.intersect(&clip).unwrap_or_default();
            for run in &mut s.runs {
                run.x += dx;
            }
        }
        for s in &mut self.field_slots[m.field_slots..] {
            s.rect.x += dx;
            s.visible.x += dx;
            s.visible = s.visible.intersect(&clip).unwrap_or_default();
        }
    }

    /// Keeps what was drawn since `m` but makes it untouchable: no taps, accessibility nodes,
    /// fields or scroll areas. For a screen that is only on its way out. A native view drawn since
    /// `m` stays where it is but goes `live: false`, so the host hides the real view and the
    /// placeholder (drawn by the same call) stays on screen.
    pub fn inert_since(&mut self, m: Mark) {
        self.hits.truncate(m.hits);
        self.nodes.truncate(m.nodes);
        self.fields.truncate(m.fields);
        self.scrolls.truncate(m.scrolls);
        self.gestures.truncate(m.gestures);
        self.selectables.truncate(m.selectables);
        self.field_slots.truncate(m.field_slots);
        self.text_slots.truncate(m.text_slots);
        for s in &mut self.natives[m.natives..] {
            s.live = false;
            s.interactive = false;
        }
    }

    /// Everything after `m` is drawn by a screen on its way out: from now on its native slots are
    /// registered not-live (see `inert_since`).
    pub fn set_inert(&mut self, inert: bool) {
        self.inert_natives = inert;
    }

    /// Leaves a slot for the platform view of a field (not for a screen on its way out).
    fn field_slot(&mut self, mut slot: FieldSlot) {
        if !self.inert_natives {
            slot.visible = slot.rect.intersect(&self.native_clip()).unwrap_or_default();
            self.field_slots.push(slot);
        }
    }

    /// The rectangle a native view is clipped to: the viewport intersected with every scroll area
    /// being built. A slot registered outside a scroll area is clipped to the viewport only.
    fn native_clip(&self) -> Rect {
        self.clips
            .iter()
            .fold(self.viewport, |b, c| b.intersect(c).unwrap_or_default())
    }

    /// One line in the code font (`App::fonts().with_mono(..)`, else the platform's monospace), left aligned.
    /// A tab draws as four spaces. No accessibility node: use `code_paragraph` for text a reader should hear.
    pub fn code(&mut self, s: &str, r: Rect, size: f32, bold: bool, color: Argb) {
        let text = format!("{}{}", crate::draw::MONO_MARK, s.replace('\t', "    "));
        self.text(text, r, size, bold, color, TextAlign::Left);
    }

    /// `paragraph` in the code font: wrapped to the rect, one accessibility node with the whole text.
    /// Returns the height used.
    pub fn code_paragraph(&mut self, s: &str, r: Rect, size: f32, color: Argb) -> f32 {
        let lh = size * LINE_HEIGHT;
        let spaced = s.replace('\t', "    ");
        let lines = crate::text::wrap_code(&spaced, r.w, size, false);
        for (i, line) in lines.iter().enumerate() {
            let at = Rect::new(r.x, r.y + i as f32 * lh, r.w, lh);
            self.code(line, at, size, false, color);
        }
        let height = lines.len() as f32 * lh;
        if !s.is_empty() {
            let mut n = Node::new(Role::Text, Rect::new(r.x, r.y, r.w, height));
            n.label = Some(s.to_string());
            n.lines = Some(lines.len() as u32);
            self.nodes.push(n);
        }
        height
    }

    pub fn label(&mut self, s: &str, r: Rect, size: f32, bold: bool) {
        let c = self.theme.text;
        self.text(s, r, size, bold, c, TextAlign::Left);
    }

    pub fn muted(&mut self, s: &str, r: Rect, size: f32) {
        let c = self.theme.muted;
        self.text(s, r, size, false, c, TextAlign::Left);
    }

    pub fn card(&mut self, r: Rect) {
        let c = self.theme.card;
        self.fill(r, 14.0, c);
    }

    /// A filled button with a centered label; dims while pressed.
    pub fn button(&mut self, r: Rect, label: &str, kind: ButtonKind, action: A) {
        let t = &self.theme;
        let (bg, fg) = match kind {
            ButtonKind::Primary => (t.accent, 0xFFFFFFFF),
            ButtonKind::Secondary => (t.card, t.text),
            ButtonKind::Danger => (t.danger, 0xFFFFFFFF),
        };
        let a = if self.is_pressed(&action) { 0.8 } else { 1.0 };
        self.fill(r, 14.0, with_alpha(bg, a));
        self.text(label, r, 17.0, true, fg, TextAlign::Center);
        self.hit_labeled(r, label, action);
    }

    /// A card row with a label on the left and an on/off switch on the right; tapping anywhere toggles.
    pub fn toggle_row(&mut self, r: Rect, label: &str, on: bool, action: A) {
        self.card(r);
        let t = &self.theme;
        let (track_off, track_on, text) = (t.muted, t.accent, t.text);
        self.text(
            label,
            Rect::new(r.x + 16.0, r.y, r.w - 90.0, r.h),
            17.0,
            false,
            text,
            TextAlign::Left,
        );
        let track = Rect::new(r.right() - 66.0, r.y + (r.h - 30.0) / 2.0, 50.0, 30.0);
        self.fill(
            track,
            15.0,
            if on {
                track_on
            } else {
                with_alpha(track_off, 0.5)
            },
        );
        let knob_x = if on {
            track.right() - 27.0
        } else {
            track.x + 3.0
        };
        self.fill(
            Rect::new(knob_x, track.y + 3.0, 24.0, 24.0),
            12.0,
            0xFFFFFFFF,
        );
        let mut n = Node::new(Role::Switch, r);
        n.label = Some(label.to_string());
        n.checked = Some(on);
        self.interactive(n, Target::Action(action));
    }

    /// A disabled button: drawn dimmed and NOT tappable (so agents do not see it as an action).
    pub fn disabled_button(&mut self, r: Rect, label: &str) {
        let (card, muted) = (self.theme.card, self.theme.muted);
        self.fill(r, 14.0, with_alpha(card, 0.6));
        self.text(
            label,
            r,
            17.0,
            true,
            with_alpha(muted, 0.7),
            TextAlign::Center,
        );
        let mut n = Node::new(Role::Button, r);
        n.label = Some(label.to_string());
        n.enabled = false;
        self.nodes.push(n);
    }

    /// A single-line text field. The app owns `value` and edits it in `App::on_input` (or `on_edit` with
    /// `App::caret_editing`); the runtime owns focus. Tapping the field focuses it (and the host shows the
    /// keyboard). The caret is at the end, or wherever the user put it when the app edits at the caret.
    /// `id` must be stable and unique on screen: it is the agent's handle too.
    pub fn text_field(&mut self, id: &str, r: Rect, value: &str, placeholder: &str) {
        self.text_field_styled(id, r, value, placeholder, FieldStyle::default());
    }

    /// `text_field` with its look chosen by the caller (a SwiftUI `TextField` drawn inside the caller's own
    /// bar: no fill, no focus ring, its own font size).
    pub fn text_field_styled(
        &mut self,
        id: &str,
        r: Rect,
        value: &str,
        placeholder: &str,
        style: FieldStyle,
    ) {
        let focused = self.focus.as_deref() == Some(id);
        let t = &self.theme;
        let (card, text, muted, accent) = (t.card, t.text, t.muted, t.accent);
        if !style.chrome {
            // nothing behind the text: the caller drew the bar
        } else if focused {
            // The ring sits 2 pt outside the field. A field as wide as its scroll area (or the screen) would have
            // the outer half cut off by that clip, so the ring then goes inside the field instead.
            let bg = self.theme.bg;
            let out = r.inset(-2.0);
            let room = self.native_clip();
            if out.x >= room.x
                && out.y >= room.y
                && out.right() <= room.right()
                && out.bottom() <= room.bottom()
            {
                self.fill(out, 14.0, accent);
                self.fill(r, 12.0, bg);
            } else {
                self.fill(r, 12.0, accent);
                self.fill(r.inset(2.0), 10.0, bg);
            }
        } else {
            self.fill(r, 12.0, card);
        }
        let size = style.size;
        let inner = Rect::new(
            r.x + style.pad_x,
            r.y,
            (r.w - 2.0 * style.pad_x).max(0.0),
            r.h,
        );
        let native = self.native_fields && self.caret_edits;
        let caret = self
            .caret
            .clone()
            .filter(|c| c.id == id && focused && self.caret_edits && !native);
        let mut painted = 0..0;
        let mut view = SelectableInfo {
            id: id.to_string(),
            text: value.to_string(),
            rect: inner,
            lines: Vec::new(),
            visible: true,
            sel_rects: Vec::new(),
            bubble: None,
            boxes: vec![inner],
            size,
            bold: false,
            handles: Vec::new(),
        };
        let mut bar = None;
        let mut selection = None;
        match &caret {
            // Without a caret model: show the tail when the value is wider than the field, caret at the end.
            None => {
                let shown = crate::text::tail_that_fits(value, inner.w, size, false);
                view.lines.push(value.len() - shown.len()..value.len());
                if value.is_empty() {
                    self.text(placeholder, inner, size, false, muted, TextAlign::Left);
                } else {
                    painted.start = self.cmds.len();
                    self.text(shown.clone(), inner, size, false, text, TextAlign::Left);
                    painted.end = self.cmds.len();
                }
                if focused && !native {
                    let cx = (inner.x + crate::text::measure(&shown, size, false) + 1.0)
                        .min(inner.right());
                    self.fill(
                        Rect::new(cx, r.y + (r.h - size * 1.2) / 2.0, 2.0, size * 1.2),
                        1.0,
                        accent,
                    );
                }
            }
            Some(c) => {
                let (anchor, focus) = (
                    floor_boundary(value, c.anchor),
                    floor_boundary(value, c.focus),
                );
                let (lo, hi) = (anchor.min(focus), anchor.max(focus));
                // The visible window keeps the caret in view and never scrolls further than the end needs.
                let room = (inner.w - 2.0).max(0.0);
                let tail_from =
                    value.len() - crate::text::tail_that_fits(value, room, size, false).len();
                let mut from = floor_boundary(value, c.from).min(tail_from);
                if focus < from {
                    from = focus;
                } else if crate::text::measure(&value[from..focus], size, false) > room {
                    from = focus
                        - crate::text::tail_that_fits(&value[..focus], room, size, false).len();
                }
                view.lines.push(from..value.len());
                let line = &value[from..];
                let clip = Rect::new(inner.x, r.y, inner.w, r.h);
                self.cmds.push(DrawCmd::PushClip {
                    x: clip.x,
                    y: clip.y,
                    w: clip.w,
                    h: clip.h,
                });
                let lh = size * LINE_HEIGHT;
                let band = Rect::new(inner.x, r.y + (r.h - lh) / 2.0, inner.w, lh);
                if lo < hi {
                    let tint = with_alpha(accent, 0.35);
                    for (x0, x1) in crate::text::spans(
                        line,
                        lo.max(from) - from,
                        hi.max(from) - from,
                        size,
                        false,
                    ) {
                        if let Some(rect) =
                            Rect::new(inner.x + x0, band.y, x1 - x0, lh).intersect(&clip)
                        {
                            self.fill(rect, 3.0, tint);
                            view.sel_rects.push(rect);
                        }
                    }
                }
                if value.is_empty() {
                    self.text(placeholder, inner, size, false, muted, TextAlign::Left);
                } else {
                    self.text(line, inner, size, false, text, TextAlign::Left);
                }
                let at = inner.x + crate::text::caret_x(line, focus - from, size, false);
                if lo == hi {
                    self.fill(
                        Rect::new(
                            (at + 1.0).min(inner.right() - 1.0),
                            r.y + (r.h - size * 1.2) / 2.0,
                            2.0,
                            size * 1.2,
                        ),
                        1.0,
                        accent,
                    );
                    bar = Some(Rect::new(at, band.y, 0.0, lh));
                }
                self.cmds.push(DrawCmd::PopClip);
                selection = Some((lo, hi, from, c.menu));
            }
        }
        self.fields.push(FieldInfo {
            id: id.to_string(),
            rect: r,
            value: value.to_string(),
            view: view.clone(),
        });
        let mut n = Node::new(Role::TextField, r);
        n.label = Some(
            if placeholder.is_empty() {
                id
            } else {
                placeholder
            }
            .to_string(),
        );
        n.value = Some(value.to_string());
        n.focused = focused;
        n.id = Some(id.to_string());
        if let Some((lo, hi, _, _)) = selection.filter(|(lo, hi, _, _)| lo < hi) {
            n.selected_text = Some(value[lo..hi].to_string());
        }
        self.interactive(n, Target::Focus(id.to_string()));
        // A long press selects a word (or shows the menu on an empty spot), also in a field that has no focus yet.
        if native {
            self.field_slot(FieldSlot {
                id: id.to_string(),
                text: value.to_string(),
                label: if placeholder.is_empty() {
                    id
                } else {
                    placeholder
                }
                .to_string(),
                rect: r,
                visible: r,
                pad_x: style.pad_x,
                pad_y: ((r.h - size * LINE_HEIGHT) / 2.0).max(0.0),
                size,
                line_h: size * LINE_HEIGHT,
                color: text,
                accent,
                multiline: false,
                in_scroll: false,
                cmds: painted,
            });
        } else if self.caret_edits {
            self.gesture(&format!("{}{id}", region::FIELD_TEXT), r, Kinds::LONG_PRESS);
        }
        if let Some((lo, hi, from, menu)) = selection {
            // Handles and bubble come after the field's own hit so they are on top of it.
            let mut info = view;
            if let (Some(first), Some(last)) = (
                info.sel_rects.first().copied(),
                info.sel_rects.last().copied(),
            ) {
                let mut ends = Vec::new();
                if lo >= from {
                    ends.push((region::FIELD_START, first.x, first));
                }
                if last.right() < inner.right() - 0.5 {
                    ends.push((region::FIELD_END, last.right(), last));
                }
                info.handles = self.selection_handles(id, &ends);
            }
            if !self.sel_dragging && (lo < hi || menu) {
                let mut ops = Vec::new();
                if lo < hi {
                    ops.extend([SelOp::Cut, SelOp::Copy]);
                }
                ops.push(SelOp::Paste);
                if !value.is_empty() && !(lo == 0 && hi == value.len()) {
                    ops.push(SelOp::SelectAll);
                }
                let (first, last) = (
                    info.sel_rects.first().copied().or(bar),
                    info.sel_rects.last().copied().or(bar),
                );
                if let (Some(first), Some(last)) = (first, last) {
                    info.bubble = self.selection_bubble(first, last, &ops);
                }
            }
            if let Some(f) = self.fields.last_mut() {
                f.view = info;
            }
        }
    }

    /// A multi-line text field (SwiftUI `TextField(axis: .vertical)`): the value wraps to `r`'s width.
    /// Focus, the caret, tapping into a line, selection and the edit bubble work as in `text_field`. Nothing is drawn
    /// behind the text (the caller draws the box, whose height it chooses from the number of lines).
    pub fn text_area(
        &mut self,
        id: &str,
        r: Rect,
        value: &str,
        placeholder: &str,
        style: AreaStyle,
    ) {
        let focused = self.focus.as_deref() == Some(id);
        let accent = self.theme.accent;
        let size = style.size;
        let inner = Rect::new(
            r.x + style.pad_x,
            r.y + style.pad_y,
            (r.w - 2.0 * style.pad_x).max(0.0),
            (r.h - 2.0 * style.pad_y).max(0.0),
        );
        let native = self.native_fields && self.caret_edits;
        let caret = self
            .caret
            .clone()
            .filter(|c| c.id == id && focused && self.caret_edits && !native);
        let mut lines = crate::text::wrap_ranges(value, inner.w, size, false);
        if lines.is_empty() {
            lines.push(0..0);
        }
        // Wrapping trims the spaces a line ends with; the caret must still be able to stand after them.
        for i in 0..lines.len() {
            let limit = lines.get(i + 1).map_or(value.len(), |n| n.start);
            while lines[i].end < limit && value[lines[i].end..].starts_with(' ') {
                lines[i].end += 1;
            }
        }
        let (anchor, focus) = caret.as_ref().map_or((value.len(), value.len()), |c| {
            (
                floor_boundary(value, c.anchor),
                floor_boundary(value, c.focus),
            )
        });
        let (lo, hi) = (anchor.min(focus), anchor.max(focus));
        let max = style.max_lines.max(1);
        let caret_line = lines.iter().rposition(|l| l.start <= focus).unwrap_or(0);
        let mut first = lines.len().saturating_sub(max);
        if focused && caret_line < first {
            first = caret_line;
        }
        let shown: Vec<std::ops::Range<usize>> = lines.into_iter().skip(first).take(max).collect();
        let boxes: Vec<Rect> = (0..shown.len())
            .map(|i| {
                Rect::new(
                    inner.x,
                    inner.y + i as f32 * style.line_h,
                    inner.w,
                    style.line_h,
                )
            })
            .collect();
        let from = shown.first().map_or(0, |l| l.start);
        let mut view = SelectableInfo {
            id: id.to_string(),
            text: value.to_string(),
            rect: inner,
            lines: shown.clone(),
            visible: true,
            sel_rects: Vec::new(),
            bubble: None,
            boxes: boxes.clone(),
            size,
            bold: false,
            handles: Vec::new(),
        };
        let mut bar = None;
        self.cmds.push(DrawCmd::PushClip {
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
        });
        if value.is_empty() {
            let first_line = Rect::new(inner.x, inner.y, inner.w, style.line_h);
            self.text(
                placeholder,
                first_line,
                size,
                false,
                style.placeholder,
                TextAlign::Left,
            );
        }
        let mut painted = self.cmds.len()..0;
        for (range, b) in shown.iter().zip(&boxes) {
            let line = &value[range.clone()];
            if caret.is_some() && lo < hi && lo < range.end && hi > range.start {
                for (x0, x1) in crate::text::spans(
                    line,
                    lo.max(range.start) - range.start,
                    hi.min(range.end) - range.start,
                    size,
                    false,
                ) {
                    if let Some(rect) = Rect::new(b.x + x0, b.y, x1 - x0, b.h).intersect(&r) {
                        self.fill(rect, 3.0, with_alpha(accent, 0.35));
                        view.sel_rects.push(rect);
                    }
                }
            }
            if !line.is_empty() {
                self.text(
                    line.to_string(),
                    *b,
                    size,
                    false,
                    style.color,
                    TextAlign::Left,
                );
            }
        }
        painted.end = self.cmds.len();
        if focused && lo == hi && !native {
            let (cx, cy) = view.caret_point(focus);
            let h = size * 1.2;
            self.fill(
                Rect::new(cx.min(inner.right() - 1.0), cy - h / 2.0, 2.0, h),
                1.0,
                accent,
            );
            bar = Some(Rect::new(cx, cy - style.line_h / 2.0, 0.0, style.line_h));
        }
        self.cmds.push(DrawCmd::PopClip);
        self.fields.push(FieldInfo {
            id: id.to_string(),
            rect: r,
            value: value.to_string(),
            view: view.clone(),
        });
        let mut n = Node::new(Role::TextField, r);
        n.label = Some(
            if placeholder.is_empty() {
                id
            } else {
                placeholder
            }
            .to_string(),
        );
        n.value = Some(value.to_string());
        n.focused = focused;
        n.id = Some(id.to_string());
        if caret.is_some() && lo < hi {
            n.selected_text = Some(value[lo..hi].to_string());
        }
        self.interactive(n, Target::Focus(id.to_string()));
        if native {
            self.field_slot(FieldSlot {
                id: id.to_string(),
                text: value.to_string(),
                label: if placeholder.is_empty() {
                    id
                } else {
                    placeholder
                }
                .to_string(),
                rect: r,
                visible: r,
                pad_x: style.pad_x,
                pad_y: style.pad_y,
                size,
                line_h: style.line_h,
                color: style.color,
                accent,
                multiline: true,
                in_scroll: false,
                cmds: painted,
            });
        } else if self.caret_edits {
            self.gesture(&format!("{}{id}", region::FIELD_TEXT), r, Kinds::LONG_PRESS);
        }
        if let Some(menu) = caret.map(|c| c.menu) {
            let mut info = view;
            if let (Some(a), Some(b)) = (
                info.sel_rects.first().copied(),
                info.sel_rects.last().copied(),
            ) {
                let mut ends = Vec::new();
                if lo >= from {
                    ends.push((region::FIELD_START, a.x, a));
                }
                ends.push((region::FIELD_END, b.right(), b));
                info.handles = self.selection_handles(id, &ends);
            }
            if !self.sel_dragging && (lo < hi || menu) {
                let mut ops = Vec::new();
                if lo < hi {
                    ops.extend([SelOp::Cut, SelOp::Copy]);
                }
                ops.push(SelOp::Paste);
                if !value.is_empty() && !(lo == 0 && hi == value.len()) {
                    ops.push(SelOp::SelectAll);
                }
                let (a, b) = (
                    info.sel_rects.first().copied().or(bar),
                    info.sel_rects.last().copied().or(bar),
                );
                if let (Some(a), Some(b)) = (a, b) {
                    info.bubble = self.selection_bubble(a, b, &ops);
                }
            }
            if let Some(f) = self.fields.last_mut() {
                f.view = info;
            }
        }
    }

    /// The area `id` snaps like UIKit's `targetContentOffset`: when a release would come to rest strictly
    /// between 0 and `range`, it settles at 0 (rest point in the first half) or at `range` (the second half) instead.
    /// Call it on the same frame as the `scroll_area`.
    pub fn snap_scroll(&mut self, id: &str, range: f32) {
        self.scroll_snaps.insert(id.to_string(), range);
    }

    /// Dragging scroll area `id` down onto the soft keyboard hides it
    /// (`.scrollDismissesKeyboard(.interactively)`, without the keyboard following the finger).
    pub fn scroll_dismisses_keyboard(&mut self, id: &str) {
        self.keyboard_scrolls.push(id.to_string());
    }

    /// The vertical area `id` (drawn this frame) stays at its end: it opens there, and while it rests there,
    /// content that grows (or a viewport that shrinks, as when the keyboard comes up) keeps the end in view. A
    /// reader who scrolled up is left where they are. A chat or a log.
    pub fn follow_end(&mut self, id: &str) {
        self.follow_ends.push(id.to_string());
    }

    /// A vertically scrolling, clipped area. Lay content out inside the rect handed to `content`
    /// (its top is shifted up by the scroll offset; its height is `content_h`). Hit regions inside
    /// are clipped to the area. Drag, fling and bounce are handled by the runtime. `id` must be stable.
    pub fn scroll_area(
        &mut self,
        id: &str,
        r: Rect,
        content_h: f32,
        content: impl FnOnce(&mut Self, Rect),
    ) {
        self.scroll_area_padded(id, r, 0.0, 0.0, content_h, content);
    }

    /// Like `scroll_area`, with empty space of `pad_top` before and `pad_bottom` after the content.
    /// Give `r` the full-bleed area (e.g. under the status bar and home indicator) and pass the
    /// insets as padding: content scrolls under the bars but rests clear of them.
    pub fn scroll_area_padded(
        &mut self,
        id: &str,
        r: Rect,
        pad_top: f32,
        pad_bottom: f32,
        content_h: f32,
        content: impl FnOnce(&mut Self, Rect),
    ) {
        self.scroll_area_axis(
            id,
            Axis::Vertical,
            r,
            pad_top,
            pad_bottom,
            content_h,
            content,
        );
    }

    /// `scroll_area_padded` without the scroll indicator line (SwiftUI `ScrollView(showsIndicators: false)`).
    pub fn scroll_area_padded_bare(
        &mut self,
        id: &str,
        r: Rect,
        pad_top: f32,
        pad_bottom: f32,
        content_h: f32,
        content: impl FnOnce(&mut Self, Rect),
    ) {
        self.scroll_area_axis_with(
            id,
            Axis::Vertical,
            r,
            pad_top,
            pad_bottom,
            content_h,
            false,
            content,
        );
    }

    /// A horizontally scrolling, clipped area: `scroll_area` turned sideways. `content` gets a rect
    /// `content_w` wide whose left edge is shifted left by the scroll offset.
    pub fn hscroll_area(
        &mut self,
        id: &str,
        r: Rect,
        content_w: f32,
        content: impl FnOnce(&mut Self, Rect),
    ) {
        self.scroll_area_axis(id, Axis::Horizontal, r, 0.0, 0.0, content_w, content);
    }

    /// `hscroll_area` without the scroll indicator line (SwiftUI `ScrollView(.horizontal, showsIndicators: false)`).
    pub fn hscroll_area_bare(
        &mut self,
        id: &str,
        r: Rect,
        content_w: f32,
        content: impl FnOnce(&mut Self, Rect),
    ) {
        self.scroll_area_axis_with(id, Axis::Horizontal, r, 0.0, 0.0, content_w, false, content);
    }

    /// The one scroll widget behind `scroll_area` and `hscroll_area`: `content_len` is measured along
    /// `axis`, with `pad_start` / `pad_end` of empty space before and after it.
    #[allow(clippy::too_many_arguments)]
    pub fn scroll_area_axis(
        &mut self,
        id: &str,
        axis: Axis,
        r: Rect,
        pad_start: f32,
        pad_end: f32,
        content_len: f32,
        content: impl FnOnce(&mut Self, Rect),
    ) {
        self.scroll_area_axis_with(id, axis, r, pad_start, pad_end, content_len, true, content);
    }

    /// `scroll_area_axis` with the scroll indicator line switched on or off.
    #[allow(clippy::too_many_arguments)]
    fn scroll_area_axis_with(
        &mut self,
        id: &str,
        axis: Axis,
        r: Rect,
        pad_start: f32,
        pad_end: f32,
        content_len: f32,
        indicator: bool,
        content: impl FnOnce(&mut Self, Rect),
    ) {
        let content_len = content_len + pad_start + pad_end;
        let view = match axis {
            Axis::Vertical => r.h,
            Axis::Horizontal => r.w,
        };
        let max = (content_len - view).max(0.0);
        // The runtime may hand over an offset past either end (rubber band): draw it as is.
        let offset = self
            .scroll_offsets
            .get(id)
            .copied()
            .unwrap_or(0.0)
            .clamp(-view, max + view);
        self.cmds.push(DrawCmd::PushClip {
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
        });
        self.clips.push(r);
        let slot_mark = self.field_slots.len();
        let text_mark = self.text_slots.len();
        let (hit_mark, node_mark, gesture_mark, sel_mark, native_mark) = (
            self.hits.len(),
            self.nodes.len(),
            self.gestures.len(),
            self.selectables.len(),
            self.natives.len(),
        );
        let body = content_len - pad_start - pad_end;
        content(
            self,
            match axis {
                Axis::Vertical => Rect::new(r.x, r.y + pad_start - offset, r.w, body),
                Axis::Horizontal => Rect::new(r.x + pad_start - offset, r.y, body, r.h),
            },
        );
        self.clips.pop();
        self.cmds.push(DrawCmd::PopClip);
        // Taps only count where the content is actually visible.
        let inner: Vec<Hit<A>> = self.hits.drain(hit_mark..).collect();
        for mut h in inner {
            if let Some(clipped) = h.rect.intersect(&r) {
                h.rect = clipped;
                self.hits.push(h);
            }
        }
        let inner: Vec<Node<A>> = self.nodes.drain(node_mark..).collect();
        for mut n in inner {
            if let Some(clipped) = n.rect.intersect(&r) {
                n.rect = clipped;
                self.nodes.push(n);
            }
        }
        let inner: Vec<GestureInfo> = self.gestures.drain(gesture_mark..).collect();
        for mut g in inner {
            if let Some(clipped) = g.rect.intersect(&r) {
                g.rect = clipped;
                self.gestures.push(g);
            }
        }
        for s in &mut self.selectables[sel_mark..] {
            s.visible &= s.rect.intersect(&r).is_some();
        }
        // A native view inside the area is cut to it, like a hit (the slot keeps its layout rect).
        for s in &mut self.natives[native_mark..] {
            s.visible = s.visible.intersect(&r).unwrap_or_default();
        }
        for s in &mut self.text_slots[text_mark..] {
            s.visible = s.visible.intersect(&r).unwrap_or_default();
        }
        for s in &mut self.field_slots[slot_mark..] {
            s.visible = s.visible.intersect(&r).unwrap_or_default();
            s.in_scroll |= max > 0.0;
        }
        if indicator && max > 0.0 {
            let (track_len, track) = match axis {
                Axis::Vertical => (
                    (r.h - 4.0).max(0.0),
                    Rect::new(r.right() - 5.0, r.y + 2.0, 3.0, (r.h - 4.0).max(0.0)),
                ),
                Axis::Horizontal => (
                    (r.w - 4.0).max(0.0),
                    Rect::new(r.x + 2.0, r.bottom() - 5.0, (r.w - 4.0).max(0.0), 3.0),
                ),
            };
            let thumb_len = (track_len * view / content_len).max(24.0).min(track_len);
            let thumb_at = (track_len - thumb_len) * offset.clamp(0.0, max) / max;
            let muted = self.theme.muted;
            let thumb = match axis {
                Axis::Vertical => Rect::new(track.x, track.y + thumb_at, track.w, thumb_len),
                Axis::Horizontal => Rect::new(track.x + thumb_at, track.y, thumb_len, track.h),
            };
            self.fill(thumb, 1.5, with_alpha(muted, 0.6));
        }
        self.scrolls.push(ScrollInfo {
            id: id.to_string(),
            axis,
            rect: r,
            content_len,
            offset,
            estimated: false,
        });
        let mut n = Node::new(Role::ScrollArea, r);
        n.label = Some(id.to_string());
        n.id = Some(id.to_string());
        n.scroll = Some((offset, max));
        self.nodes.push(n);
    }

    /// A scrolling list of `count` equal-height rows. Only the rows that are visible are built, so
    /// a long list costs the same as a short one. `row(ui, index, rect)` draws one row.
    pub fn list(
        &mut self,
        id: &str,
        r: Rect,
        row_h: f32,
        count: usize,
        row: impl FnMut(&mut Self, usize, Rect),
    ) {
        self.list_padded(id, r, 0.0, 0.0, row_h, count, row);
    }

    /// `list` with padding before the first and after the last row (see `scroll_area_padded`).
    #[allow(clippy::too_many_arguments)]
    pub fn list_padded(
        &mut self,
        id: &str,
        r: Rect,
        pad_top: f32,
        pad_bottom: f32,
        row_h: f32,
        count: usize,
        mut row: impl FnMut(&mut Self, usize, Rect),
    ) {
        self.scroll_area_padded(
            id,
            r,
            pad_top,
            pad_bottom,
            row_h * count as f32,
            |ui, content| {
                let top = r.y - content.y; // distance from the first row's top to the viewport's top
                let first = (top / row_h).floor().max(0.0) as usize;
                let last = (((top + r.h) / row_h).ceil() as usize).min(count);
                for i in first..last {
                    row(
                        ui,
                        i,
                        Rect::new(content.x, content.y + i as f32 * row_h, content.w, row_h),
                    );
                }
            },
        );
    }

    /// A scrolling list whose rows differ in height, e.g. wrapped text. Only the rows in view are
    /// built, and `height(i, width)` is only asked for those (it must return what `row` will draw
    /// for row `i` at that width; `ui::paragraph_height` is the usual building block).
    ///
    /// Rows that were never in view count as `estimate_h`, so the scroll range is an estimate until
    /// they are reached (`describe()` marks it `"estimated"`). When a row is measured above the
    /// viewport's top edge (scrolling up into new rows, or a row there changed height) the offset is
    /// corrected by the difference, so what is on screen stays where it is. A different width
    /// (rotation) measures everything again around the row at the top. Heights are kept by row
    /// index: after inserting or removing rows above the viewport they are corrected as rows come
    /// into view again.
    pub fn list_var(
        &mut self,
        id: &str,
        r: Rect,
        count: usize,
        estimate_h: f32,
        height: impl FnMut(usize, f32) -> f32,
        row: impl FnMut(&mut Self, usize, Rect),
    ) {
        self.list_var_padded(id, r, 0.0, 0.0, count, estimate_h, height, row);
    }

    /// `list_var` with padding before the first and after the last row (see `scroll_area_padded`).
    #[allow(clippy::too_many_arguments)]
    pub fn list_var_padded(
        &mut self,
        id: &str,
        r: Rect,
        pad_top: f32,
        pad_bottom: f32,
        count: usize,
        estimate_h: f32,
        mut height: impl FnMut(usize, f32) -> f32,
        mut row: impl FnMut(&mut Self, usize, Rect),
    ) {
        let estimate = estimate_h.max(1.0);
        let mut m = self.lists.remove(id).unwrap_or_default();
        let offset_in = self.scroll_offsets.get(id).copied().unwrap_or(0.0);
        // `top`: the viewport's top edge in row space (0 = the first row's top edge).
        let mut top = offset_in - pad_top;
        m.sync(count, r.w, estimate, &mut top);

        // Measure the rows in view, top to bottom, starting at the one cut by the top edge. Only that
        // row can move what is at or above the edge, so only it corrects the offset (keeping the
        // rows below it still). If that makes the edge cut an earlier row, which was never built,
        // start again from there: the rows already measured this frame are not asked twice.
        let mut fresh: Vec<(usize, f32)> = Vec::with_capacity(16);
        let mut changed = false;
        let mut built = Vec::new();
        if count > 0 {
            loop {
                let first = m.locate(top);
                let mut y = m.tops[first];
                built = Vec::with_capacity(16);
                let mut moved_top = false;
                for i in first..count {
                    let h = match fresh.iter().find(|(j, _)| *j == i) {
                        Some(&(_, h)) => h,
                        None => {
                            let h = height(i, r.w).max(0.0);
                            fresh.push((i, h));
                            let before = m.height(i);
                            if h != before || m.heights[i].is_nan() {
                                if y < top {
                                    top += h - before;
                                    moved_top = true;
                                }
                                changed = true;
                            }
                            m.heights[i] = h;
                            h
                        }
                    };
                    built.push((i, y, h));
                    y += h;
                    if y >= top + r.h {
                        break;
                    }
                }
                if changed {
                    m.dirty = true;
                    m.rebuild();
                }
                if !(moved_top && first > 0 && top < m.tops[first]) {
                    break;
                }
            }
        }
        let offset = top + pad_top;
        if (offset - offset_in).abs() > 1e-4 {
            self.scroll_shifts
                .insert(id.to_string(), offset - offset_in);
        }
        self.scroll_offsets.insert(id.to_string(), offset);
        let total = m.tops[count];
        self.scroll_area_padded(id, r, pad_top, pad_bottom, total, |ui, content| {
            for (i, y, h) in built {
                row(ui, i, Rect::new(content.x, content.y + y, content.w, h));
            }
        });
        if let Some(info) = self.scrolls.last_mut() {
            info.estimated = m.unmeasured > 0;
        }
        self.lists.insert(id.to_string(), m);
    }

    /// A bottom tab bar (clears the home indicator). Returns the content area above it, inset by 16.
    pub fn tab_bar(&mut self, tabs: &[(&str, A, bool)]) -> Rect {
        let insets_bottom = self.bar_inset();
        let bar_h = TAB_H + insets_bottom;
        let bar = Rect::new(0.0, self.viewport.bottom() - bar_h, self.viewport.w, bar_h);
        let card = self.theme.card;
        self.fill(bar, 0.0, card);
        let strip = Rect::new(self.safe.x, bar.y, self.safe.w, TAB_H.min(bar_h));
        let (accent, muted) = (self.theme.accent, self.theme.muted);
        for (r, (label, action, selected)) in
            strip.columns(tabs.len().max(1), 0.0).into_iter().zip(tabs)
        {
            self.text(
                *label,
                r,
                14.0,
                *selected,
                if *selected { accent } else { muted },
                TextAlign::Center,
            );
            let mut n = Node::new(Role::Button, r);
            n.label = Some(label.to_string());
            n.selected = Some(*selected);
            self.interactive(n, Target::Action(action.clone()));
        }
        // With the keyboard up the bar is behind it: content ends at the keyboard, not at the hidden bar.
        let bottom = bar.y.min(self.safe.bottom());
        Rect::new(
            self.safe.x,
            self.safe.y,
            self.safe.w,
            (bottom - self.safe.y).max(0.0),
        )
        .inset(16.0)
    }

    /// The view minus the system insets on only the given edges: `safe_edges(Edges::TOP)` keeps
    /// clear of the notch but runs under the home indicator.
    pub fn safe_edges(&self, edges: Edges) -> Rect {
        let i = self.insets.only(edges);
        Rect::new(
            i.left,
            i.top,
            (self.viewport.w - i.left - i.right).max(0.0),
            (self.viewport.h - i.top - i.bottom).max(0.0),
        )
    }

    /// Paints the theme background over the whole view. Call first.
    pub fn background(&mut self) {
        let (v, bg) = (self.viewport, self.theme.bg);
        self.fill(v, 0.0, bg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain_ui() -> Ui<u8> {
        Ui::<u8>::new(400.0, 800.0, Insets::default(), Theme::new(false), 0, None)
    }

    #[test]
    fn backdrop_is_one_command_that_moves_and_fades_with_its_group() {
        let mut ui = plain_ui();
        let m = ui.snapshot();
        ui.backdrop(
            Rect::new(10.0, 20.0, 30.0, 40.0),
            12.0,
            8.0,
            0x80FF_FFFF,
            0x40FF_FFFF,
            0xF0FF_FFFF,
        );
        ui.shift_since(m, 100.0);
        assert_eq!(
            ui.cmds[0],
            DrawCmd::Backdrop {
                x: 110.0,
                y: 20.0,
                w: 30.0,
                h: 40.0,
                radius: 12.0,
                blur: 8.0,
                tint: 0x80FF_FFFF,
                edge: 0x40FF_FFFF,
                fallback: 0xF0FF_FFFF
            }
        );
        assert_eq!(
            ui.cmds[0].bounds(),
            Some(Rect::new(110.0, 20.0, 30.0, 40.0))
        );
        ui.transform_since(0, 0.0, 5.0, 0.5);
        assert_eq!(
            ui.cmds[0],
            DrawCmd::Backdrop {
                x: 110.0,
                y: 25.0,
                w: 30.0,
                h: 40.0,
                radius: 12.0,
                blur: 8.0,
                tint: 0x40FF_FFFF,
                edge: 0x20FF_FFFF,
                fallback: 0x78FF_FFFF
            },
            "moved, alpha of tint and fallback halved"
        );
    }

    #[test]
    fn sprite_survives_shift_since_and_fades_like_an_image() {
        let mut ui = plain_ui();
        let m = ui.snapshot();
        ui.sprite_with(
            "hero",
            Rect::new(10.0, 20.0, 30.0, 40.0),
            SpriteOpts {
                src: Some([0.0, 0.0, 8.0, 8.0]),
                rot: 1.0,
                pivot: (0.25, 0.75),
                flip_x: true,
                tint: Some(0xFF11_2233),
                ..SpriteOpts::default()
            },
        );
        ui.line((0.0, 0.0), (10.0, 20.0), 4.0, 0xFFFF_0000);
        ui.shift_since(m, 100.0);
        assert_eq!(
            ui.cmds[0],
            DrawCmd::Sprite {
                name: "hero".into(),
                x: 110.0,
                y: 20.0,
                w: 30.0,
                h: 40.0,
                src: Some([0.0, 0.0, 8.0, 8.0]),
                rot: 1.0,
                px: 0.25,
                py: 0.75,
                flip_x: true,
                flip_y: false,
                tint: 0xFF11_2233,
            },
            "moved, everything else kept"
        );
        assert_eq!(
            ui.cmds[1],
            DrawCmd::Line {
                x1: 100.0,
                y1: 0.0,
                x2: 110.0,
                y2: 20.0,
                width: 4.0,
                color: 0xFFFF_0000,
            }
        );
        ui.transform_since(0, 0.0, 0.0, 0.5);
        let DrawCmd::Sprite { tint, .. } = &ui.cmds[0] else {
            panic!()
        };
        assert_eq!(tint >> 24, 0x80, "fade halves the tint alpha");
        let DrawCmd::Line { color, .. } = &ui.cmds[1] else {
            panic!()
        };
        assert_eq!(color >> 24, 0x80);
    }

    #[test]
    fn a_path_is_one_command_that_moves_and_fades_with_its_group_and_bounds_its_stroke() {
        let mut ui = plain_ui();
        let m = ui.snapshot();
        let o = PathOpts {
            closed: true,
            fill: 0xFF11_2233,
            stroke: 0xFF00_0000,
            width: 4.0,
        };
        ui.path(&[(1.0, 1.0)], o);
        assert!(ui.cmds.is_empty(), "one point is no path");
        ui.path(&[(10.0, 10.0), (30.0, 10.0), (20.0, 40.0)], o);
        assert_eq!(ui.cmds.len(), 1);
        assert_eq!(
            ui.cmds[0].bounds(),
            Some(Rect::new(8.0, 8.0, 24.0, 34.0)),
            "the points grown by half the stroke"
        );
        ui.shift_since(m, 100.0);
        ui.transform_since(0, 0.0, 5.0, 0.5);
        let DrawCmd::Path {
            points,
            fill,
            stroke,
            closed: true,
            width: 4.0,
        } = &ui.cmds[0]
        else {
            panic!("{:?}", ui.cmds[0])
        };
        assert_eq!(points, &[[110.0, 15.0], [130.0, 15.0], [120.0, 45.0]]);
        assert_eq!((fill >> 24, stroke >> 24), (0x80, 0x80));
    }

    #[test]
    fn sprite_defaults_are_the_whole_image_unrotated_and_untinted() {
        let mut ui = plain_ui();
        ui.sprite("a", Rect::new(1.0, 2.0, 3.0, 4.0));
        assert_eq!(
            ui.cmds[0],
            DrawCmd::Sprite {
                name: "a".into(),
                x: 1.0,
                y: 2.0,
                w: 3.0,
                h: 4.0,
                src: None,
                rot: 0.0,
                px: 0.5,
                py: 0.5,
                flip_x: false,
                flip_y: false,
                tint: 0xFFFF_FFFF,
            }
        );
        assert!(ui.hits.is_empty(), "a sprite is not tappable by itself");
    }

    #[test]
    fn rotated_sprite_and_line_bounds_cover_what_they_paint() {
        let sprite = |rot| DrawCmd::Sprite {
            name: "a".into(),
            x: 0.0,
            y: 5.0,
            w: 20.0,
            h: 10.0,
            src: None,
            rot,
            px: 0.5,
            py: 0.5,
            flip_x: false,
            flip_y: false,
            tint: 0xFFFF_FFFF,
        };
        assert_eq!(sprite(0.0).bounds(), Some(Rect::new(0.0, 5.0, 20.0, 10.0)));
        let r = sprite(std::f32::consts::FRAC_PI_2).bounds().unwrap();
        let near = |a: f32, b: f32| (a - b).abs() < 0.001;
        assert!(
            near(r.x, 5.0) && near(r.y, 0.0) && near(r.w, 10.0) && near(r.h, 20.0),
            "a quarter turn swaps the extents around the center: {r:?}"
        );
        let line = DrawCmd::Line {
            x1: 30.0,
            y1: 10.0,
            x2: 10.0,
            y2: 20.0,
            width: 6.0,
            color: 0,
        };
        assert_eq!(line.bounds(), Some(Rect::new(7.0, 7.0, 26.0, 16.0)));
    }

    #[test]
    fn wrap_breaks_on_words_and_respects_newlines() {
        assert_eq!(
            wrap("aaa bbb ccc", 7.0 * 16.0 * GLYPH_WIDTH, 16.0),
            vec!["aaa bbb", "ccc"]
        );
        assert_eq!(wrap("a\nb", 1000.0, 16.0), vec!["a", "b"]);
    }

    #[test]
    fn tab_bar_stays_behind_the_keyboard_and_the_content_ends_at_it() {
        let insets = Insets {
            top: 50.0,
            left: 0.0,
            bottom: 34.0,
            right: 0.0,
        };
        let mut plain = Ui::<u8>::new(400.0, 800.0, insets, Theme::new(false), 0, None);
        let rest = plain.tab_bar(&[("A", 1, true), ("B", 2, false)]);
        let mut ui =
            Ui::<u8>::new(400.0, 800.0, insets, Theme::new(false), 0, None).with_keyboard(300.0);
        assert_eq!(
            ui.safe.bottom(),
            500.0,
            "fields still lay out above the keyboard"
        );
        assert_eq!(ui.bar_inset(), 34.0, "the bar ignores the keyboard");
        let content = ui.tab_bar(&[("A", 1, true), ("B", 2, false)]);
        let hit = |ui: &Ui<u8>| ui.hits.iter().map(|h| h.rect.bottom()).fold(0.0, f32::max);
        assert_eq!(hit(&ui), hit(&plain), "tab bar hit areas did not move");
        assert!(
            content.bottom() <= 500.0 + 0.01 && content.bottom() < rest.bottom(),
            "content ends at the keyboard"
        );
    }

    #[test]
    fn tab_bar_clears_the_home_indicator_and_returns_the_content_area() {
        let mut ui = Ui::<u8>::new(
            400.0,
            800.0,
            Insets {
                top: 50.0,
                left: 0.0,
                bottom: 34.0,
                right: 0.0,
            },
            Theme::new(false),
            0,
            None,
        );
        let content = ui.tab_bar(&[("A", 1, true), ("B", 2, false)]);
        assert!(content.bottom() <= 800.0 - 34.0 - TAB_H);
        assert!(content.y >= 50.0);
        assert!(ui
            .hits
            .iter()
            .all(|h| h.rect.bottom() <= 800.0 - 34.0 + 0.01));
    }

    #[test]
    fn safe_edges_respects_only_the_chosen_sides() {
        let ui = Ui::<u8>::new(
            400.0,
            800.0,
            Insets {
                top: 50.0,
                left: 10.0,
                bottom: 34.0,
                right: 20.0,
            },
            Theme::new(false),
            0,
            None,
        );
        assert_eq!(ui.safe_edges(Edges::ALL), ui.safe);
        assert_eq!(ui.safe_edges(Edges::NONE), ui.viewport);
        assert_eq!(
            ui.safe_edges(Edges::TOP),
            Rect::new(0.0, 50.0, 400.0, 750.0)
        );
        assert_eq!(
            ui.safe_edges(Edges::TOP | Edges::RIGHT),
            Rect::new(0.0, 50.0, 380.0, 750.0)
        );
        assert_eq!(
            ui.safe_edges(Edges::VERTICAL),
            Rect::new(0.0, 50.0, 400.0, 716.0)
        );
        assert_eq!(ui.insets.bottom, 34.0);
    }

    #[test]
    fn padded_list_scrolls_under_the_bars_but_rests_clear_of_them() {
        let mut ui = Ui::<u8>::new(
            400.0,
            800.0,
            Insets {
                top: 50.0,
                left: 0.0,
                bottom: 34.0,
                right: 0.0,
            },
            Theme::new(false),
            0,
            None,
        );
        let mut rows = Vec::new();
        ui.list_padded("l", ui.viewport, 50.0, 34.0, 100.0, 20, |_, i, r| {
            rows.push((i, r.y))
        });
        assert_eq!(rows[0], (0, 50.0), "first row starts below the status bar");
        ui.scroll_offsets.insert("l".into(), 1284.0); // the end: 20 rows of 100 + both paddings - 800
        let mut rows = Vec::new();
        ui.list_padded("l", ui.viewport, 50.0, 34.0, 100.0, 20, |_, i, r| {
            rows.push((i, r.y))
        });
        let (last, y) = *rows.last().unwrap();
        assert_eq!(last, 19);
        assert_eq!(
            y + 100.0,
            800.0 - 34.0,
            "last row rests above the home indicator"
        );
        assert!(
            rows[0].1 < 0.0 || rows[0].0 > 0,
            "earlier rows scroll under the top bar"
        );
    }

    #[test]
    fn a_variable_list_builds_from_the_top_with_padding_and_counts_unseen_rows_at_the_estimate() {
        let mut ui = Ui::<u8>::new(
            400.0,
            800.0,
            Insets {
                top: 50.0,
                left: 0.0,
                bottom: 34.0,
                right: 0.0,
            },
            Theme::new(false),
            0,
            None,
        );
        let mut rows = Vec::new();
        // Rows alternate 100 / 200 pt; the estimate is 120.
        ui.list_var_padded(
            "v",
            ui.viewport,
            50.0,
            34.0,
            100,
            120.0,
            |i, _| if i % 2 == 0 { 100.0 } else { 200.0 },
            |_, i, r| rows.push((i, r.y, r.h)),
        );
        assert_eq!(
            rows[0],
            (0, 50.0, 100.0),
            "the first row starts below the status bar"
        );
        assert_eq!(rows[1], (1, 150.0, 200.0));
        let n = rows.len();
        assert!(n < 10, "only what fits is built: {n}");
        let info = &ui.scrolls[0];
        let measured = [100.0, 200.0, 100.0, 200.0, 100.0, 200.0][..n.min(6)]
            .iter()
            .sum::<f32>();
        assert!(info.estimated);
        assert!(
            info.content_len > measured,
            "{} unseen rows count too",
            100 - n
        );
        let seen: f32 = rows.iter().map(|r| r.2).sum();
        assert_eq!(
            info.content_len,
            50.0 + 34.0 + seen + (100 - n) as f32 * 120.0
        );
        assert!(
            ui.scroll_shifts.is_empty(),
            "nothing was above the top edge, so nothing moves"
        );
    }

    #[test]
    fn a_variable_list_that_knows_every_row_is_not_an_estimate() {
        let mut ui = Ui::<u8>::new(400.0, 800.0, Insets::default(), Theme::new(false), 0, None);
        ui.list_var("v", ui.viewport, 3, 50.0, |_, _| 70.0, |_, _, _| {});
        assert!(!ui.scrolls[0].estimated);
        assert_eq!(ui.scrolls[0].content_len, 210.0);
        ui.scrolls.clear();
        ui.list_var(
            "none",
            ui.viewport,
            0,
            50.0,
            |_, _| 70.0,
            |_, _, _| panic!("no rows"),
        );
        assert_eq!(
            (ui.scrolls[0].content_len, ui.scrolls[0].estimated),
            (0.0, false)
        );
    }
}

//! Gesture regions: the app asks for a long press or a drag on a rect (`Ui::gesture`) or gives a
//! tappable region a second action for a long press (`Ui::hit_long`). Who wins a touch is the arena
//! in `runtime.rs`; this file only holds the vocabulary.
use crate::geom::Rect;

/// A long press fires when the finger has stayed within the touch slop for this long, measured on
/// the Rust clock (milliseconds). Both platforms, no timers: `Runtime::frame` and every pointer event poll.
pub const LONG_PRESS_MS: u64 = 500;

/// Which gestures a region (`Ui::gesture`) wants. Combine with `|`: `Kinds::LONG_PRESS | Kinds::DRAG`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kinds(u8);

impl Kinds {
    pub const NONE: Kinds = Kinds(0);
    /// Fires `GestureEvent::LongPress` after `LONG_PRESS_MS` of stillness, then `HoldMove` / `HoldEnd`.
    pub const LONG_PRESS: Kinds = Kinds(1);
    /// Claims the touch once it moves past the slop (competing with scroll areas by nesting) and
    /// delivers `DragStart` / `DragMove` / `DragEnd`.
    pub const DRAG: Kinds = Kinds(2);
    /// With `DRAG`: claims the touch at touch-down instead of after the slop, so a scroll area
    /// under it cannot take the touch (handles, sliders, thumbs). Implies `DRAG`.
    pub const GRAB: Kinds = Kinds(4 | 2);
    /// Two fingers: claims a touch that has no owner yet when a second finger goes down with the
    /// midpoint of both inside the region, and delivers `GestureEvent::Pinch` (scale, rotation, centre).
    /// A second finger while a scroll, a drag or a long press owns the touch is ignored.
    pub const PINCH: Kinds = Kinds(8);
    /// With `DRAG`: claims the touch only when its first decisive move is mostly horizontal
    /// (a swipe row inside a vertical list); a vertical move stays with the scroll area underneath. Implies `DRAG`.
    pub const HORIZONTAL: Kinds = Kinds(16 | 2);

    pub fn contains(self, other: Kinds) -> bool {
        self.0 & other.0 == other.0
    }

    /// The kind names `describe()` lists for a region, e.g. `["long_press", "drag"]`.
    pub fn names(self) -> Vec<&'static str> {
        let mut v = Vec::new();
        if self.contains(Kinds::LONG_PRESS) {
            v.push("long_press");
        }
        if self.contains(Kinds::DRAG) {
            v.push("drag");
        }
        if self.contains(Kinds(4)) {
            v.push("grab");
        }
        if self.contains(Kinds::PINCH) {
            v.push("pinch");
        }
        if self.contains(Kinds(16)) {
            v.push("horizontal");
        }
        v
    }
}

impl std::ops::BitOr for Kinds {
    type Output = Kinds;
    fn bitor(self, o: Kinds) -> Kinds {
        Kinds(self.0 | o.0)
    }
}

/// A gesture region that is on screen this frame (`describe()["gestures"]`).
#[derive(Clone, Debug, PartialEq)]
pub struct GestureInfo {
    pub id: String,
    pub rect: Rect,
    pub kinds: Kinds,
    /// Registration order, shared with hits: a larger one is drawn later, so it is on top.
    pub(crate) order: u32,
}

/// Where a pinch is in its sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinchPhase {
    /// The second finger went down: scale 1, rotation 0, centre between the fingers.
    Begin,
    /// A finger moved.
    Change,
    /// A finger lifted (or the touch was cancelled); carries the last values.
    End,
}

/// What `App::on_gesture` receives. Positions are view points; one touch is one sequence:
/// `LongPress`, any number of `HoldMove`, one `HoldEnd`, or `DragStart`, any number of `DragMove`, one `DragEnd`,
/// or `Pinch` `Begin`, any number of `Change`, one `End`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GestureEvent {
    /// The finger stayed still for `LONG_PRESS_MS` on a `LONG_PRESS` region; at the touch point.
    LongPress { x: f32, y: f32 },
    /// The finger moved after the long press fired (a scroll area cannot take the touch any more).
    HoldMove { x: f32, y: f32 },
    /// The finger lifted (or the touch was cancelled) after the long press fired.
    HoldEnd { x: f32, y: f32 },
    /// A `DRAG` region claimed the touch; at the point where the finger went down.
    DragStart { x: f32, y: f32 },
    /// The finger moved: its position and its travel since `DragStart`.
    DragMove { x: f32, y: f32, dx: f32, dy: f32 },
    /// The finger lifted (or the touch was cancelled, speed 0), with its release speed in points per ms.
    DragEnd { x: f32, y: f32, vx: f32, vy: f32 },
    /// Two fingers on a `PINCH` region. Values are cumulative since `Begin`, so an app keeps its own
    /// zoom state and a test can replay the sequence: `scale` is the finger distance over its distance at
    /// `Begin` (1 = unchanged), `rotation` the turn of the line between the fingers in radians (positive
    /// = clockwise on screen, not wrapped to one turn), and `cx` / `cy` the midpoint in view points.
    Pinch {
        phase: PinchPhase,
        scale: f32,
        rotation: f32,
        cx: f32,
        cy: f32,
    },
}

/// How far from the left screen edge (points) a touch may start to be a back drag.
pub const EDGE_BACK_W: f32 = 24.0;

/// What `App::back_drag` receives while the finger that started at the left screen edge moves right
/// (the interactive swipe back). One touch is any number of `Update`, then one `Commit` or `Cancel`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BackDrag {
    /// The finger moved: `p` is how far it has travelled right since the touch began, as a fraction of
    /// the view width (0..1). The top screen follows: `Nav::drag(p, cx)`.
    Update(f32),
    /// The finger lifted past the point of no return. `v` is its release speed in view widths per
    /// ms (positive = still moving right). Go back from where the screen is now: `Nav::drag_end(true, v, cx)`.
    Commit { v: f32 },
    /// The finger lifted too early, or the touch was cancelled (`v` = 0): spring back to the top screen.
    Cancel { v: f32 },
}

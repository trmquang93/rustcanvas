//! Runs an `App`: owns size, clock, pointer tracking, keyboard focus, scroll positions and
//! animation state. Hosts talk to this (through the `host!` bindings) and nothing else.
use crate::a11y::{Live, Node};
use crate::anim::Clock;
use crate::app::{App, Cx, Env, ScrollRequest};
use crate::draw::{Dir, DrawCmd, Edit, Input, Key, Phase};
use crate::field::{FieldSlot, NativeField};
use crate::geom::{Insets, Rect};
use crate::gesture::{
    BackDrag, GestureEvent, GestureInfo, Kinds, PinchPhase, EDGE_BACK_W, LONG_PRESS_MS,
};
use crate::native::{NativeInfo, NativeSlot};
use crate::native_text::{NativeText, TextSlot};
use crate::plugin::{Haptic, Host, PluginCall, NATIVE_DESTROY_MS, OP_DESTROY, OP_PROPS};
use crate::select::{floor_boundary, region, Caret, SelOp, SelectableInfo, Selection};
use crate::theme::Theme;
use crate::ui::{Axis, FieldInfo, Hit, ListMeasure, ScrollInfo, Target, Ui};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

/// Finger travel (points, straight-line distance) before a touch is more than a tap and the gesture
/// arena picks its winner. Points are about the same physical size on every screen, so the slop is
/// the same in points; `Runtime::set_density` only rounds it up to whole device pixels.
pub const TOUCH_SLOP: f32 = 10.0;
/// Fling deceleration: velocity decays as `e^(-FLING_K * ms)`. UIScrollView's `.normal` deceleration rate keeps
/// 0.998 of the speed per ms, so k = -ln(0.998); a fling coasts as far as it does in a UIKit list (was 0.003).
const FLING_K: f32 = 0.002002;
/// A fling stops once it is slower than this (points per ms).
const FLING_STOP: f32 = 0.02;
/// Releases slower than this (points per ms) do not fling.
const FLING_START: f32 = 0.15;
const FLING_MAX: f32 = 8.0;
/// Rubber band: pulling `d` points past an end moves the content `dim * (1 - 1 / (d * c / dim + 1))`.
const BAND_C: f32 = 0.55;
/// Bounce spring (critically damped): natural frequency per ms. About 450 ms to rest.
const SPRING_W: f32 = 0.02;
/// The bounce is at rest within this distance (points) and speed (points per ms) of the edge.
const SPRING_REST_POS: f32 = 0.25;
const SPRING_REST_V: f32 = 0.01;
/// A back drag the app follows (`Update` returned true) commits when its progress, projected this many
/// ms ahead at the release speed, reaches `BACK_COMMIT` of the width.
const BACK_PROJECT_MS: f32 = 150.0;
const BACK_COMMIT: f32 = 0.5;
/// An app that does not follow the drag commits it after this much travel (points), as the iOS edge swipe always did.
const BACK_LEGACY_PT: f32 = 60.0;

pub struct Frame<A> {
    pub cmds: Vec<DrawCmd>,
    pub hits: Vec<Hit<A>>,
    pub nodes: Vec<Node<A>>,
    pub fields: Vec<FieldInfo>,
    pub scrolls: Vec<ScrollInfo>,
    pub gestures: Vec<GestureInfo>,
    pub selectables: Vec<SelectableInfo>,
    /// Native views placed this frame (`Ui::native`): where the host puts the real view. Empty for an
    /// app without natives, so the common path costs one `Vec::new` per frame.
    pub natives: Vec<NativeInfo>,
    /// The fields a host with platform text views takes over (`Runtime::set_native_fields`).
    pub(crate) field_slots: Vec<FieldSlot>,
    /// The blocks a long press hands to the host's text view (`Runtime::set_native_text`).
    pub(crate) text_slots: Vec<TextSlot>,
}

/// A scroll gesture that has started (the touch moved past the slop along an area's axis).
struct Active {
    id: String,
    axis: Axis,
    /// Finger position along the axis, and the unbanded offset, at touch-down.
    anchor_pos: f32,
    anchor_raw: f32,
}

/// Who owns a pointer sequence. One recognizer wins each sequence, at most once, and the sequence
/// stays with it until the finger lifts.
enum Claim {
    /// Nobody yet: the finger is within the slop, or moves along an axis no area scrolls on.
    Open,
    /// A scroll area follows the finger.
    Scroll(Active),
    /// The app's swipe (`App::on_swipe`): a drag that started on empty space. Delivered on release.
    Swipe,
    /// A long press fired (rule 0): the region's id, or None for a `hit_long` action, which has no
    /// further events. Nothing else can take the sequence.
    Hold(Option<String>),
    /// A `DRAG` gesture region follows the finger (`App::on_gesture`).
    Drag(String),
    /// A second finger started a pinch on a `PINCH` region (`Runtime::pinch` holds the numbers). When
    /// the pinch ends the sequence stays here, inert, until the first finger lifts.
    Pinch,
    /// The interactive swipe back (`App::back_drag`): the touch began at the left screen edge and moved
    /// right. `follow`: the app moved something for an `Update`, so the commit rule is progress-based.
    Back { follow: bool },
}

/// Two fingers on a `PINCH` region: what `GestureEvent::Pinch` is computed from.
struct Pinch {
    region: String,
    /// Touch id of the second finger (the first is `Runtime::primary`).
    second: u32,
    p1: (f32, f32),
    p2: (f32, f32),
    /// Finger distance at `Begin` (at least 1 pt, so scale is always defined).
    dist0: f32,
    /// Angle of the line between the fingers at the last event, and the turn so far (radians, unwrapped).
    angle: f32,
    rotation: f32,
}

impl Pinch {
    /// Distance between the fingers and the angle of the line from the first to the second.
    fn geometry(&self) -> (f32, f32) {
        let (dx, dy) = (self.p2.0 - self.p1.0, self.p2.1 - self.p1.1);
        ((dx * dx + dy * dy).sqrt(), dy.atan2(dx))
    }
    fn center(&self) -> (f32, f32) {
        ((self.p1.0 + self.p2.0) / 2.0, (self.p1.1 + self.p2.1) / 2.0)
    }
    fn event(&self, phase: PinchPhase) -> GestureEvent {
        let (dist, _) = self.geometry();
        let (cx, cy) = self.center();
        GestureEvent::Pinch {
            phase,
            scale: dist.max(1.0) / self.dist0,
            rotation: self.rotation,
            cx,
            cy,
        }
    }
}

/// What a long press runs when it fires.
enum LongWhat<A> {
    /// A `hit_long` region's action.
    Action(A),
    /// A `LONG_PRESS` gesture region (its id): `App::on_gesture(id, LongPress)`.
    Region(String),
}

/// The long press candidate of a touch: due at `at` (ms on the Rust clock) if the finger stays still.
struct LongCand<A> {
    at: u64,
    what: LongWhat<A>,
}

/// A recognizer that competes for the first move past the slop, innermost first (rule 2).
enum Rival {
    Scroll(String, Axis),
    Drag(String, bool),
}

/// The gesture arena's entry for one pointer sequence: the candidates found at touch-down and,
/// once the finger has moved past the slop, the winner. The rules, in order:
///
/// 0. A touch that went down on a **long press** region (`hit_long`, or `gesture` with `LONG_PRESS`; the
///    innermost one) and did not catch a coasting list is a long press candidate. If the finger is
///    still within the slop when the Rust clock reaches touch-down + `LONG_PRESS_MS`, it **claims**
///    the sequence: it fires once, the tap is cancelled, a medium haptic plays, and later moves and
///    the lift are `HoldMove` / `HoldEnd` (nothing can take it away). If the finger leaves the slop
///    first, the candidate is dead for good and rules 2 to 4 decide. Polled by `frame()` and by
///    every pointer event (an `Up` first), so no timer exists anywhere.
/// 1. Within the slop nothing wins. A release there is a **tap** on the widget under the touch
///    (or, on empty space, the keyboard-dismissing tap).
/// 2. The first move past the slop looks at the dominant axis of the movement from touch-down
///    (vertical on a tie). The innermost recognizer under the touch that can move that way claims
///    the sequence: a scroll area that scrolls on that axis and has room to move, or a `DRAG`
///    gesture region (any axis; it is innermost against a scroll area when its rect is smaller, a
///    tie goes to the region). A `GRAB` region claims at touch-down instead, before any of this, unless a widget
///    drawn after it (on top of it) is under the finger: that touch belongs to the widget. The tap is cancelled (no press look, no tap on
///    release) and the area keeps the sequence, locked to its axis, even if the finger turns.
/// 3. If no area scrolls that way and the touch began on empty space of an app that handles swipes,
///    the **swipe** claims it.
///
/// 1b. Before rule 2: a touch that began within `EDGE_BACK_W` of the left screen edge, in an app whose
///    `back()` is Some, **claims** the sequence on the first move past the slop that is mostly
///    rightward (the swipe back). Every later move is `App::back_drag(Update(p))`; the lift is
///    `Commit` or `Cancel`. A first move that is mostly vertical leaves the touch to rule 2.
/// 4. Otherwise the sequence stays open and is decided again on every move; an open sequence that
///    ends on the widget it began on is still a tap (a button inside a list that cannot scroll, or
///    along the other axis, stays pressable even if the finger wobbles more than the slop).
struct Drag<A> {
    start: (f32, f32),
    current: (f32, f32),
    /// The widget under the touch-down: the **tap** candidate.
    tap: Option<Hit<A>>,
    /// The scroll areas and `DRAG` regions under the finger at touch-down, innermost first.
    rivals: Vec<Rival>,
    /// The **long press** candidate (None once the finger left the slop, or if there never was one).
    long: Option<LongCand<A>>,
    /// The touch began on empty space: the **swipe** candidate.
    swipe: bool,
    /// The touch began within `EDGE_BACK_W` of the left screen edge and the app can go back: the
    /// **edge-back** candidate, which wins over scroll and tap on the first rightward move.
    edge: bool,
    /// Areas this touch caught while they were moving: held where they are while the finger is
    /// down, released (to coast on or bounce back) when it lifts without scrolling them.
    caught: Vec<String>,
    claim: Claim,
    /// Recent (time, x, y) samples, for the fling velocity.
    samples: Vec<(u64, f32, f32)>,
}

/// What an area looks like to the scroll math (learned from the last frame).
#[derive(Clone, Copy)]
struct AreaGeom {
    max: f32,
    view: f32,
}

/// Content motion after release. A pure function of time, so tests and agents can fast-forward it.
/// Times are f64 ms so a fling can hand over to the bounce at its exact edge-crossing instant.
#[derive(Clone, Copy, Debug)]
enum Motion {
    /// Coasting with decaying velocity `v` (points per ms, in offset direction).
    Fling { start: f64, from: f32, v: f32 },
    /// Critically damped spring back to `edge`: `x0` is the displacement from it, `v0` the speed.
    Spring {
        start: f64,
        edge: f32,
        x0: f32,
        v0: f32,
    },
}

fn spring_at(x0: f32, v0: f32, dt: f32) -> (f32, f32) {
    let (w, b) = (SPRING_W, v0 + SPRING_W * x0);
    let e = (-w * dt).exp();
    ((x0 + b * dt) * e, (v0 - w * b * dt) * e)
}

/// Milliseconds until a bounce starting at (`x0`, `v0`) is at rest.
fn spring_rest(x0: f32, v0: f32) -> f64 {
    let mut t = 0.0;
    while t < 4000.0 {
        let (x, v) = spring_at(x0, v0, t);
        if x.abs() < SPRING_REST_POS && v.abs() < SPRING_REST_V {
            break;
        }
        t += 8.0;
    }
    t as f64
}

impl Motion {
    /// Where a fling meets an end: (ms after the start, edge, displacement past it, speed there).
    fn crossing(start_from: f32, v: f32, max: f32) -> Option<(f64, f32, f32, f32)> {
        if v == 0.0 {
            return None;
        }
        let edge = if v > 0.0 { max } else { 0.0 };
        let dist = edge - start_from;
        if (v > 0.0 && dist <= 0.0) || (v < 0.0 && dist >= 0.0) {
            return Some((0.0, edge, -dist, v));
        }
        let arg = 1.0 - dist * FLING_K / v;
        (arg > 0.0).then(|| {
            let dt = -(arg.ln() / FLING_K);
            (dt as f64, edge, 0.0, v * (-FLING_K * dt).exp())
        })
    }

    fn fling_rest(v: f32) -> f64 {
        ((v.abs() / FLING_STOP).ln() / FLING_K).max(0.0) as f64
    }

    /// The position at `now` and the motion still in progress (None once at rest).
    fn at(self, now: u64, max: f32) -> (f32, Option<Motion>) {
        self.at_ms(now as f64, max)
    }

    fn at_ms(self, now: f64, max: f32) -> (f32, Option<Motion>) {
        match self {
            Motion::Fling { start, from, v } => {
                let dt = (now - start).max(0.0);
                match Motion::crossing(from, v, max) {
                    Some((tc, edge, x0, vc)) if dt >= tc => Motion::Spring {
                        start: start + tc,
                        edge,
                        x0,
                        v0: vc,
                    }
                    .at_ms(now, max),
                    _ if dt >= Motion::fling_rest(v) => (
                        from + v / FLING_K * (1.0 - (-FLING_K * dt as f32).exp()),
                        None,
                    ),
                    _ => (
                        from + v / FLING_K * (1.0 - (-FLING_K * dt as f32).exp()),
                        Some(self),
                    ),
                }
            }
            Motion::Spring {
                start,
                edge,
                x0,
                v0,
            } => {
                let dt = (now - start).max(0.0);
                if dt >= spring_rest(x0, v0) {
                    return (edge, None);
                }
                (edge + spring_at(x0, v0, dt as f32).0, Some(self))
            }
        }
    }

    /// When the motion is at rest (ms on the clock).
    fn end(self, max: f32) -> u64 {
        let t = match self {
            Motion::Fling { start, from, v } => match Motion::crossing(from, v, max) {
                Some((tc, _, x0, vc)) => start + tc + spring_rest(x0, vc),
                None => start + Motion::fling_rest(v),
            },
            Motion::Spring { start, x0, v0, .. } => start + spring_rest(x0, v0),
        };
        t.ceil() as u64
    }
}

/// Offset to show for a raw (finger-space) offset: past an end it resists like a rubber band.
fn band(raw: f32, max: f32, dim: f32) -> f32 {
    let rubber = |d: f32| {
        if dim <= 0.0 {
            0.0
        } else {
            dim * (1.0 - 1.0 / (d * BAND_C / dim + 1.0))
        }
    };
    if raw < 0.0 {
        -rubber(-raw)
    } else if raw > max {
        max + rubber(raw - max)
    } else {
        raw
    }
}

/// Inverse of `band`.
fn unband(shown: f32, max: f32, dim: f32) -> f32 {
    let unrubber = |s: f32| {
        if dim <= 0.0 {
            0.0
        } else {
            dim / BAND_C * s / (dim - s.min(dim * 0.999))
        }
    };
    if shown < 0.0 {
        -unrubber(-shown)
    } else if shown > max {
        max + unrubber(shown - max)
    } else {
        shown
    }
}

/// How much the shown offset moves per point of finger movement at this raw offset.
fn band_slope(raw: f32, max: f32, dim: f32) -> f32 {
    let past = if raw < 0.0 {
        -raw
    } else {
        (raw - max).max(0.0)
    };
    if dim <= 0.0 {
        return 1.0;
    }
    let u = past * BAND_C / dim + 1.0;
    1.0 / (u * u)
}

#[derive(Default)]
struct ScrollState {
    /// Shown offset when nothing moves it (past an end only mid-drag; frames clamp it otherwise).
    offset: f32,
    motion: Option<Motion>,
}

pub struct Runtime<A: App> {
    pub app: A,
    pub data_dir: String,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) insets: Insets,
    /// Height the soft keyboard covers, kept apart from `insets` (see `Ui::with_keyboard`).
    pub(crate) keyboard: f32,
    pub clock: Clock,
    pub(crate) busy_until: u64,
    /// The time of the last frame built: a horizon beyond it has not been painted through yet.
    drawn_at: u64,
    drag: Option<Drag<A::Action>>,
    /// Touch id of the finger `drag` follows (`touch`; `pointer` is id 0).
    primary: Option<u32>,
    /// The two-finger gesture in progress, if a second finger started one.
    pinch: Option<Pinch>,
    /// Pinches begun so far (agents and tests read it).
    pub(crate) pinches: u32,
    /// The focused text field (validated every frame: it must still be on screen).
    pub(crate) focus: Option<String>,
    scrolls: HashMap<String, ScrollState>,
    /// Extent of each scroll area, learned from the last frame.
    geoms: HashMap<String, AreaGeom>,
    /// `Ui::snap_scroll` ranges of the last frame.
    snaps: HashMap<String, f32>,
    /// Scroll areas that hide the keyboard when a drag reaches it (`Ui::scroll_dismisses_keyboard`).
    keyboard_scrolls: Vec<String>,
    /// The `follow_end` areas of the last frame, each with the longest offset it had then.
    follow: HashMap<String, f32>,
    /// The focused field has to be scrolled above the keyboard (see `reveal_focus`).
    reveal: bool,
    /// The host shows text fields as platform views (`set_native_fields`).
    native_fields: bool,
    /// The fields of the last `scene()` it shows that way.
    shown_fields: Vec<NativeField>,
    /// The host selects in painted text with a platform view (`set_native_text`).
    native_text: bool,
    /// The block a long press picked, and where the finger was.
    reading: Option<(String, f32, f32)>,
    /// That place from the block's top left.
    reading_at: Option<(f32, f32)>,
    /// The block of the last `scene()` the host shows that way.
    shown_text: Option<NativeText>,
    /// The field that had focus in the last frame, to see it change.
    last_focus: Option<String>,
    /// Measures, wraps and shapes this app's text (see `text`).
    pub(crate) text: std::sync::Arc<crate::text::TextEngine>,
    /// Atlas frames by name (`App::atlases`), so sprites that name one are pointed at their atlas.
    atlas_frames: crate::draw::FrameIndex,
    /// `Cx::put_image` images by name with the revision that set them; empty bytes = removed.
    images: BTreeMap<String, (u32, Vec<u8>)>,
    images_rev: u32,
    /// Row heights of the variable-height lists (`Ui::list_var`), kept between frames.
    lists: HashMap<String, ListMeasure>,
    /// Device pixels per point, if the host said (1 = unknown).
    density: f32,
    /// Plugin calls, events and log (see `plugin`).
    pub(crate) host: Host,
    /// Long presses fired so far (agents and tests read it).
    pub(crate) long_presses: u32,
    /// The text each live region (`Ui::live_region`) had in the last frame, by id.
    live: HashMap<String, String>,
    /// The selected text, if any (validated every frame: its widget must still be there with the same text).
    pub(crate) selection: Option<Selection>,
    /// A finger is moving the selection: a long press hold that extends it, or a handle drag.
    sel_drag: Option<SelDrag>,
    /// The selected widget as the last frame built it: what a drag turns touch points into offsets with.
    sel_cache: Option<SelectableInfo>,
    /// The caret or range of the focused field (only for apps with `App::caret_editing`).
    pub(crate) caret: Option<Caret>,
    /// The caret field's value as the last frame showed it (what a paste reply edits).
    caret_value: String,
    /// The focused field as the last frame left it, for the host's input method (see `editor`).
    editor: Option<Editor>,
    editor_rev: u32,
    /// The clipboard read a field asked for: its token and the field.
    pub(crate) paste_for: Option<(crate::plugin::Token, String)>,
    /// What is wrong with the native slots of the current frame (see `native_overdraw`); shown by
    /// `describe()["native_warnings"]`. Empty for a zero-slot frame, so apps without natives are
    /// unaffected.
    pub(crate) native_warnings: Vec<String>,
    /// The native views the platform currently holds, by slot id: what the frame drew them with. A
    /// view whose props change (a new center, a new url) gets one `native.props`; one that stopped
    /// being drawn starts the destroy timer. Empty for an app without natives, so a zero-slot frame
    /// does no work at all.
    pub(crate) native_live: BTreeMap<String, NativeView>,
    /// `native.destroy` calls waiting for their deadline: id -> the Rust-clock ms at which the view
    /// stops being worth keeping (see `NATIVE_DESTROY_MS`). The app may draw it again before then, so
    /// the call is emitted from `poll_native_destroy`, never carried in a frame.
    pub(crate) native_dying: BTreeMap<String, u64>,
    /// Views the host reported it could not create (`native.error`), by id: the placeholder stays and
    /// `describe()["natives"][i]["error"]` says what happened.
    pub(crate) native_errors: BTreeMap<String, String>,
}

/// A native view the platform holds, as the last frame described it.
#[derive(Clone)]
pub(crate) struct NativeView {
    pub(crate) ns: String,
    pub(crate) kind: String,
    /// The props the view was last told about, compared by value: unchanged props cost no call.
    pub(crate) props: Value,
    /// Whether the second half declared this kind and accepted the create (a `native.error` clears it).
    pub(crate) ok: bool,
}

/// What a finger that owns a selection gesture is doing (the runtime's own gesture regions, `select::region`).
#[derive(Clone)]
enum SelDrag {
    /// Long press hold: the word that was selected first; moving past it extends from its far end.
    Hold(Range<usize>),
    /// Handle drag: the end that stays put, and where the finger is from the caret it moves (so the
    /// selection follows the finger without jumping to it).
    Handle { fixed: usize, off: (f32, f32) },
}

/// The focused text field as a platform input method sees it (`Runtime::editor`). `selection` is in bytes, empty = a caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Editor {
    pub field: String,
    pub text: String,
    pub selection: Range<usize>,
}

/// The one replacement that turns `old` into `new`: bytes `start..end` of `old` become the returned text.
fn replacement<'a>(old: &str, new: &'a str) -> (usize, usize, &'a str) {
    let same = |a: &(char, char)| a.0 == a.1;
    let start: usize = old
        .chars()
        .zip(new.chars())
        .take_while(same)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let tail: usize = old[start..]
        .chars()
        .rev()
        .zip(new[start..].chars().rev())
        .take_while(same)
        .map(|(c, _)| c.len_utf8())
        .sum();
    (start, old.len() - tail, &new[start..new.len() - tail])
}

impl<A: App> Runtime<A> {
    pub fn new(data_dir: &str) -> Self {
        let env = Env {
            data_dir: data_dir.to_string(),
            mailbox: Default::default(),
        };
        Runtime {
            host: Host::new::<A>(&env),
            app: A::new(&env),
            data_dir: data_dir.to_string(),
            width: 0.0,
            height: 0.0,
            insets: Insets::default(),
            keyboard: 0.0,
            clock: Clock::default(),
            busy_until: 0,
            drawn_at: 0,
            drag: None,
            primary: None,
            pinch: None,
            pinches: 0,
            focus: None,
            scrolls: HashMap::new(),
            geoms: HashMap::new(),
            snaps: HashMap::new(),
            keyboard_scrolls: Vec::new(),
            follow: HashMap::new(),
            reveal: false,
            native_fields: false,
            shown_fields: Vec::new(),
            native_text: false,
            reading: None,
            reading_at: None,
            shown_text: None,
            last_focus: None,
            lists: HashMap::new(),
            density: 1.0,
            long_presses: 0,
            live: HashMap::new(),
            selection: None,
            caret: None,
            caret_value: String::new(),
            editor: None,
            editor_rev: 0,
            paste_for: None,
            sel_drag: None,
            sel_cache: None,
            native_warnings: Vec::new(),
            native_live: BTreeMap::new(),
            native_dying: BTreeMap::new(),
            native_errors: BTreeMap::new(),
            text: std::sync::Arc::new(crate::text::TextEngine::for_app::<A>()),
            atlas_frames: crate::draw::frame_index(&A::atlases()),
            images: BTreeMap::new(),
            images_rev: 0,
        }
    }

    /// Measure and shape text with these font files from now on (a host that bundles the project's
    /// font passes it here). False, changing nothing, if they are not readable fonts. Cached row
    /// heights of variable-height lists are dropped, since they were measured with the old font.
    pub fn set_fonts(&mut self, source: crate::text::FontSource) -> bool {
        match crate::text::TextEngine::new(source) {
            Ok(mut engine) => {
                engine.keep_mono(&self.text);
                self.text = std::sync::Arc::new(engine);
                self.lists.clear();
                true
            }
            Err(_) => false,
        }
    }

    /// Measure and draw code text (`Ui::code`) with these files (a host that bundles the project's code font).
    /// False, changing nothing, if they are not readable fonts.
    pub fn set_mono_fonts(&mut self, regular: Vec<u8>, bold: Option<Vec<u8>>) -> bool {
        use crate::text::{Bytes, TextEngine};
        let mut engine = match self.text.source() {
            Some(source) => match TextEngine::new(source.clone()) {
                Ok(engine) => engine,
                Err(_) => return false,
            },
            None => TextEngine::approximate(),
        };
        let owned = |b: Vec<u8>| Bytes::Owned(b.into());
        if engine.set_mono(owned(regular), bold.map(owned)).is_err() {
            return false;
        }
        self.text = std::sync::Arc::new(engine);
        self.lists.clear();
        true
    }

    pub(crate) fn store_image(&mut self, name: String, png: Vec<u8>) {
        if png.is_empty() && !self.images.contains_key(&name) {
            return;
        }
        self.images_rev += 1;
        self.images.insert(name, (self.images_rev, png));
    }

    /// Changes each time an image is put or removed (`Cx::put_image`): the host then asks `images_since`.
    pub fn images_rev(&self) -> u32 {
        self.images_rev
    }

    /// The run-time images put or removed after revision `rev` (0 = all), by name; empty bytes = removed.
    pub fn images_since(&self, rev: u32) -> Vec<(String, Vec<u8>)> {
        self.images
            .iter()
            .filter(|(_, (at, _))| *at > rev)
            .map(|(name, (_, png))| (name.clone(), png.clone()))
            .collect()
    }

    /// The host's device pixels per point (`UIScreen.scale`, Android's `density`). Optional: without
    /// it the slop is `TOUCH_SLOP` points; with it, that distance rounded up to whole device pixels.
    pub fn set_density(&mut self, pixels_per_point: f32) {
        self.density = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
            pixels_per_point
        } else {
            1.0
        };
    }

    /// How far (points) a finger may travel before it is more than a tap.
    pub fn touch_slop(&self) -> f32 {
        (TOUCH_SLOP * self.density).ceil() / self.density
    }

    pub fn resize(&mut self, width: f32, height: f32, insets: Insets) {
        self.width = width.max(0.0);
        self.height = height.max(0.0);
        self.insets = insets;
    }

    /// The height (points) the soft keyboard covers at the bottom, 0 when hidden. Pass the system insets to
    /// `resize` WITHOUT the keyboard: it grows `safe` for fields and content but not the home-indicator inset a tab bar uses.
    pub fn set_keyboard_height(&mut self, height: f32) {
        let height = if height.is_finite() {
            height.max(0.0)
        } else {
            0.0
        };
        if height != self.keyboard {
            self.reveal = true;
        }
        self.keyboard = height;
    }

    pub fn now(&self) -> u64 {
        self.clock.now()
    }

    /// True while something is moving on the app clock (what tests and agents ask).
    pub fn is_animating(&self) -> bool {
        self.now() < self.busy_until || self.host.has_events()
    }

    /// What a host asks: true until a frame has been built at or after the declared horizon, whatever the clock says.
    /// A host that stalls (a busy main thread, a slow first paint, a stop in a debugger) longer than the horizon still
    /// draws the next frame, where an app that declares it again keeps moving and one that does not shows its end state.
    /// Asking `is_animating` there would answer "no" and the host would stop for good.
    pub fn wants_frame(&self) -> bool {
        self.drawn_at < self.busy_until || self.host.has_events()
    }

    /// Fast-forwards every animation (agents and tests; results are always the settled state).
    pub fn settle(&mut self) {
        self.clock.skip(10_000);
    }

    pub(crate) fn cx(&self) -> Cx {
        Cx {
            blur: false,
            newline: false,
            focus: None,
            images: Vec::new(),
            now: self.now(),
            busy_until: self.busy_until,
            calls: Vec::new(),
            scrolls: Vec::new(),
            next_token: self.host.next_token,
        }
    }

    /// The native views the current frame places, in z-order: the host puts a real view at each slot,
    /// above the canvas, and reads `visible` / `alpha` / `live` from here. Empty for an app without
    /// natives. This is the same list `scene()` carries, so a host needs no second foreign call.
    pub fn slots(&mut self) -> Vec<NativeSlot> {
        let frame = self.frame();
        Self::slots_of(&frame.natives)
    }

    /// One frame's draw commands and its native slots, from a single frame build: what the hosts' `scene()`
    /// returns (the slots ride after the commands, so a host needs no second foreign call per frame).
    pub fn scene(&mut self) -> (Vec<DrawCmd>, Vec<NativeSlot>) {
        let mut frame = self.frame();
        self.take_native_text(&mut frame);
        self.take_native_fields(&mut frame);
        let slots = if frame.natives.is_empty() {
            Vec::new()
        } else {
            Self::slots_of(&frame.natives)
        };
        (frame.cmds, slots)
    }

    /// The host shows text fields as real platform text views from now on: read them with `native_fields`
    /// after each `scene()`, which then leaves their text out. Only an app with `App::caret_editing` has any:
    /// the view edits anywhere in the value. `describe` and screenshots are unchanged.
    pub fn set_native_fields(&mut self, on: bool) {
        self.native_fields = on;
    }

    /// Do fields get platform views? Then the focused one's view holds the keyboard, and the host needs no
    /// other keyboard view.
    pub fn shows_native_fields(&self) -> bool {
        self.native_fields && A::caret_editing()
    }

    /// The fields of the last `scene()` that the host shows as platform views. A field that is not here (under
    /// a sheet, on a screen sliding away, covered) is painted in full by the canvas.
    pub fn native_fields(&self) -> &[NativeField] {
        &self.shown_fields
    }

    /// The host selects in painted text with a platform view from now on: a long press on a block marked with
    /// `Ui::selectable_since` puts it in `native_text` after the next `scene()`, which then leaves its text out.
    pub fn set_native_text(&mut self, on: bool) {
        self.native_text = on;
    }

    /// The block being selected in, as of the last `scene()`.
    pub fn native_text(&self) -> Option<&NativeText> {
        self.shown_text.as_ref()
    }

    /// The host's text view is done: the canvas paints the block again. False if there was none.
    pub fn end_native_text(&mut self) -> bool {
        self.shown_text = None;
        self.reading.take().is_some()
    }

    fn take_native_text(&mut self, frame: &mut Frame<A::Action>) {
        self.shown_text = None;
        let Some((id, x, y)) = self.reading.clone() else {
            return;
        };
        // gone from the screen (another screen, a sheet over it, scrolled far off): nothing to select in
        let Some(slot) = std::mem::take(&mut frame.text_slots)
            .into_iter()
            .find(|s| s.id == id)
        else {
            self.reading = None;
            return;
        };
        for c in &mut frame.cmds[slot.cmds.clone()] {
            if let DrawCmd::Text { text, .. } = c {
                text.clear();
            }
        }
        // where the press was is remembered inside the block, which may move (the keyboard leaving, a scroll)
        let at = match self.reading_at {
            Some(at) => at,
            None => *self.reading_at.insert((x - slot.rect.x, y - slot.rect.y)),
        };
        self.shown_text = Some(NativeText {
            id,
            rect: slot.rect,
            visible: slot.visible,
            runs: slot.runs,
            at,
            accent: slot.accent,
        });
    }

    /// Picks the fields the host takes over and drops the commands that paint their text.
    fn take_native_fields(&mut self, frame: &mut Frame<A::Action>) {
        self.shown_fields.clear();
        let mut painted: Vec<Range<usize>> = Vec::new();
        for s in std::mem::take(&mut frame.field_slots) {
            let focused = self.focus.as_deref() == Some(s.id.as_str());
            // The focused field always has its view, which holds the keyboard. Covered, the view is out of
            // sight and the canvas paints the text.
            let covered = s.covered(&frame.cmds);
            if covered && !focused {
                continue;
            }
            if !covered {
                painted.push(s.cmds.clone());
            }
            self.shown_fields.push(NativeField {
                traits: self.app.input_traits(&s.id),
                interactive: !covered && (focused || !s.in_scroll),
                id: s.id,
                text: s.text,
                label: s.label,
                rect: s.rect,
                visible: if covered { Rect::default() } else { s.visible },
                pad_x: s.pad_x,
                pad_y: s.pad_y,
                size: s.size,
                line_h: s.line_h,
                color: s.color,
                accent: s.accent,
                multiline: s.multiline,
            });
        }
        if !painted.is_empty() {
            let mut i = 0;
            frame.cmds.retain(|_| {
                i += 1;
                !painted.iter().any(|r| r.contains(&(i - 1)))
            });
        }
    }

    /// The host's view of field `id` lost the keyboard. False if the field did not have the focus.
    pub fn blur_field(&mut self, id: &str) -> bool {
        if self.focus.as_deref() != Some(id) {
            return false;
        }
        self.focus = None;
        true
    }

    /// With the soft keyboard up, scrolls the innermost vertical scroll area around the focused field
    /// just far enough that the whole field shows above the keyboard (a SwiftUI `ScrollView` does this for a focused
    /// `TextField` / `TextEditor`). True if an offset moved, so the frame has to be built again.
    fn reveal_focus<AA>(&mut self, ui: &crate::ui::Ui<AA>) -> bool {
        const MARGIN: f32 = 8.0;
        if !self.reveal || self.keyboard <= 0.0 {
            return false;
        }
        self.reveal = false;
        let Some(f) = self
            .focus
            .as_ref()
            .and_then(|id| ui.fields.iter().find(|x| &x.id == id))
        else {
            return false;
        };
        let (fr, cx, cy) = (f.rect, f.rect.x + f.rect.w / 2.0, f.rect.y + f.rect.h / 2.0);
        // the area that holds the field: its content (scrolled by `offset`) spans the field's middle
        let Some(area) = ui
            .scrolls
            .iter()
            .filter(|s| {
                s.axis == crate::ui::Axis::Vertical
                    && cx >= s.rect.x
                    && cx <= s.rect.right()
                    && cy >= s.rect.y - s.offset
                    && cy <= s.rect.y - s.offset + s.content_len
            })
            .min_by(|a, b| (a.rect.w * a.rect.h).total_cmp(&(b.rect.w * b.rect.h)))
        else {
            return false;
        };
        let (top, bottom) = (area.rect.y, area.rect.bottom());
        let by = if fr.h + 2.0 * MARGIN >= bottom - top || fr.y < top + MARGIN {
            fr.y - (top + MARGIN) // too tall to fit, or above the view: its top at the view's top
        } else if fr.bottom() > bottom - MARGIN {
            fr.bottom() - (bottom - MARGIN)
        } else {
            return false;
        };
        let to = (area.offset + by).clamp(0.0, area.max_offset());
        if (to - area.offset).abs() < 0.01 {
            return false;
        }
        let id = area.id.clone();
        self.scroll_to(&id, to);
        true
    }

    /// Applies a user action (tap or agent) to the app.
    pub fn dispatch(&mut self, action: A::Action) -> bool {
        let mut cx = self.cx();
        self.app.update(action, &mut cx);
        self.end_cx(cx);
        true
    }

    pub fn autoplay(&mut self, n: u32) {
        let mut cx = self.cx();
        self.app.autoplay(n, &mut cx);
        self.end_cx(cx);
    }

    // ---- scrolling ----------------------------------------------------------------------------

    fn geom(&self, id: &str) -> AreaGeom {
        self.geoms.get(id).copied().unwrap_or(AreaGeom {
            max: f32::MAX,
            view: 0.0,
        })
    }

    /// Current scroll offset of an area, as drawn: coasting and bounce included, so it is a little
    /// outside `0..=max` while the user pulls past an end or the bounce settles.
    pub fn scroll_offset(&self, id: &str) -> f32 {
        let Some(s) = self.scrolls.get(id) else {
            return 0.0;
        };
        match s.motion {
            Some(m) => m.at(self.now(), self.geom(id).max).0,
            None => s.offset,
        }
    }

    /// Jumps to an offset (clamped, no bounce) and stops any motion. Used by agents.
    pub fn scroll_to(&mut self, id: &str, offset: f32) {
        let o = offset.clamp(0.0, self.geom(id).max);
        let s = self.scrolls.entry(id.to_string()).or_default();
        s.offset = o;
        s.motion = None;
    }

    /// Jumps to the very end of an area. A variable-height list only knows its length once it has
    /// built the rows, so this goes there, looks again, and repeats until the end stays put.
    pub fn scroll_to_end(&mut self, id: &str) {
        for _ in 0..16 {
            let Some(max) = self
                .frame()
                .scrolls
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.max_offset())
            else {
                return;
            };
            if self.scroll_offset(id) >= max - 0.01 && self.scroll_offset(id) <= max + 0.01 {
                return;
            }
            self.scroll_to(id, max);
        }
    }

    /// Stops a coasting or bouncing area where it is. True if it was moving.
    fn stop_motion(&mut self, id: &str) -> bool {
        let o = self.scroll_offset(id);
        match self.scrolls.get_mut(id) {
            Some(s) if s.motion.is_some() => {
                s.offset = o;
                s.motion = None;
                true
            }
            _ => false,
        }
    }

    /// Where a release settles when the area snaps (`Ui::snap_scroll`): the rest point the fling
    /// would reach, if it lies inside `(0, range)`, picks 0 or `range` (UIKit `scrollViewWillEndDragging`).
    fn snap_motion(&self, id: &str, shown: f32, v: f32, now: u64) -> Option<Motion> {
        let range = *self.snaps.get(id)?;
        let target = if v.abs() >= FLING_START {
            shown + v / FLING_K
        } else {
            shown
        };
        if !(target > 0.0 && target < range) {
            return None;
        }
        let edge = if target > range * 0.5 { range } else { 0.0 };
        Some(Motion::Spring {
            start: now as f64,
            edge,
            x0: shown - edge,
            v0: v,
        })
    }

    /// The finger lifted (or the touch was cancelled) after scrolling `id`, moving at `v` points per
    /// ms in offset direction: coast if it is inside its range, bounce back if it is past an end.
    fn release_scroll(&mut self, id: &str, v: f32) {
        let (g, now) = (self.geom(id), self.now());
        let shown = self.scroll_offset(id);
        let motion = if shown < 0.0 || shown > g.max {
            let edge = if shown < 0.0 { 0.0 } else { g.max };
            // The content moves slower than the finger while it is banded.
            let slope = band_slope(unband(shown, g.max, g.view), g.max, g.view);
            Some(Motion::Spring {
                start: now as f64,
                edge,
                x0: shown - edge,
                v0: v * slope,
            })
        } else if let Some(m) = self.snap_motion(id, shown, v, now) {
            Some(m)
        } else if v.abs() >= FLING_START {
            Some(Motion::Fling {
                start: now as f64,
                from: shown,
                v,
            })
        } else {
            None
        };
        let s = self.scrolls.entry(id.to_string()).or_default();
        s.offset = shown;
        s.motion = motion;
        if let Some(m) = motion {
            self.busy_until = self.busy_until.max(m.end(g.max));
        }
    }

    /// Wheel / trackpad scrolling at (`x`, `y`): `dx` / `dy` are points to move the content toward its
    /// end (positive `dy` scrolls down, positive `dx` scrolls right; a host with "natural" scrolling
    /// flips the sign before calling). Moves the innermost area under the pointer that scrolls that
    /// way. It stops any coast, clamps at the ends and does not bounce (trackpads send their own
    /// momentum as more events). True if something moved.
    pub fn wheel(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> bool {
        let frame = self.frame();
        let mut moved = false;
        for (axis, delta) in [(Axis::Vertical, dy), (Axis::Horizontal, dx)] {
            if delta == 0.0 || !delta.is_finite() {
                continue;
            }
            let Some(area) = frame
                .scrolls
                .iter()
                .find(|s| s.axis == axis && s.max_offset() > 0.0 && s.rect.contains(x, y))
            else {
                continue;
            };
            let before = self.scroll_offset(&area.id);
            self.scroll_to(&area.id, before + delta);
            moved |= self.scroll_offset(&area.id) != before;
        }
        moved
    }

    // ---- frames -------------------------------------------------------------------------------

    /// Builds the current frame (and learns how long it keeps animating). If an area at rest was
    /// out of range (the content got shorter, or a list learned its true length), the frame is built
    /// again with the corrected offset, so the one returned is never a frame that is about to change.
    pub fn frame(&mut self) -> Frame<A::Action> {
        self.poll();
        {
            // `App::tick`: work due at a time runs before the frame is built.
            let mut cx = self.cx();
            self.app.tick(cx.now, &mut cx);
            self.end_cx(cx);
        }
        self.poll_native_destroy();
        self.deliver_events();
        let mut passes = 0;
        loop {
            let (frame, again) = self.build_frame();
            passes += 1;
            if !again || passes == 3 {
                return frame;
            }
        }
    }

    /// The native slots of a frame: the layout rect of each `NativeInfo`, its visible part, and the
    /// rules a host needs (see `NativeSlot`). Sorted by z-order (registration order), so a host may
    /// create the views in list order.
    fn slots_of(natives: &[NativeInfo]) -> Vec<NativeSlot> {
        natives
            .iter()
            .map(|n| {
                let visible = n.visible;
                NativeSlot {
                    id: n.id.clone(),
                    ns: n.ns.clone(),
                    kind: n.kind.clone(),
                    x: n.rect.x,
                    y: n.rect.y,
                    w: n.rect.w,
                    h: n.rect.h,
                    vx: visible.x,
                    vy: visible.y,
                    vw: visible.w,
                    vh: visible.h,
                    radius: n.radius,
                    alpha: n.alpha,
                    live: n.live,
                    interactive: n.interactive,
                }
            })
            .collect()
    }

    /// Turns this frame's slots into the plugin calls a host needs: `native.props` when a view first
    /// appears or its properties change, and the start (or cancellation) of the destroy timer when a
    /// view stops being drawn. Nothing is emitted for a view that is unchanged, so an idle frame with
    /// live views costs nothing and a frame with no natives at all never enters this function.
    fn sync_native_views(&mut self, natives: &[NativeInfo]) {
        let now = self.now();
        let mut calls: Vec<PluginCall> = Vec::new();
        let drawn: Vec<&NativeInfo> = natives
            .iter()
            .filter(|n| n.visible.w > 0.0 && n.visible.h > 0.0)
            .collect();
        for n in &drawn {
            // A view of a kind this plugin does not provide is a wiring mistake, not a call.
            let provides = self.host.plugins.provides(&n.ns, &n.kind);
            if !provides {
                continue;
            }
            let props = n.props.clone();
            let unchanged = self
                .native_live
                .get(&n.id)
                .is_some_and(|v| v.props == props && v.ns == n.ns && v.kind == n.kind);
            // Drawing it again cancels a pending destroy: a re-render or a scroll never churns views.
            self.native_dying.remove(&n.id);
            if unchanged {
                continue;
            }
            calls.push(native_call(
                &n.ns,
                OP_PROPS,
                &json!({ "id": n.id, "kind": n.kind, "props": props }),
            ));
            self.native_live.insert(
                n.id.clone(),
                NativeView {
                    ns: n.ns.clone(),
                    kind: n.kind.clone(),
                    props,
                    ok: true,
                },
            );
        }
        // Views that are no longer drawn (or are scrolled fully out) die `NATIVE_DESTROY_MS` later.
        let live: Vec<String> = drawn.iter().map(|n| n.id.clone()).collect();
        let gone: Vec<String> = self
            .native_live
            .keys()
            .filter(|id| !live.contains(id))
            .cloned()
            .collect();
        for id in gone {
            self.native_dying
                .entry(id.clone())
                .or_insert(now + NATIVE_DESTROY_MS);
        }
        for call in calls {
            self.route_call(call);
        }
        // A pending destroy keeps the host ticking, so the runtime sees its deadline without a frame
        // of its own (the hosts already draw while `is_animating`).
        if let Some(at) = self.native_dying.values().min() {
            self.busy_until = self.busy_until.max(*at + 1);
        }
    }

    /// Emits the `native.destroy` of every view whose deadline has passed and forgets it. Called at
    /// the top of `frame()`, next to the long press poll.
    fn poll_native_destroy(&mut self) {
        if self.native_dying.is_empty() {
            return;
        }
        let now = self.now();
        let due: Vec<String> = self
            .native_dying
            .iter()
            .filter(|(_, at)| now >= **at)
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            self.native_dying.remove(&id);
            if let Some(view) = self.native_live.remove(&id) {
                self.route_call(native_call(&view.ns, OP_DESTROY, &json!({ "id": id })));
            }
        }
    }

    /// Warnings a native slot raises: rustcanvas drawn *inside* a live slot is overdrawn by the host's view
    /// (decision 1: warn, never auto-hide). Slots are read from the frame that was just built.
    fn native_overdraw(&self, natives: &[NativeInfo], cmds: &[DrawCmd]) -> Vec<String> {
        let mut out = Vec::new();
        for n in natives.iter().filter(|n| n.live) {
            // Commands the app drew *after* the slot was placed, inside it, are painted under the
            // host's view: those are overdrawn. The placeholder's own commands (index >= `cmds_from`)
            // and anything wider than the slot (the background behind it) do not count.
            let overdrawn = cmds
                .iter()
                .skip(n.cmds_from)
                .filter_map(DrawCmd::bounds)
                .any(|r| {
                    r.w > 0.0
                        && r.h > 0.0
                        && r.w <= n.rect.w + 0.01
                        && r.h <= n.rect.h + 0.01
                        && n.rect
                            .intersect(&r)
                            .is_some_and(|i| (i.w - r.w).abs() < 0.01 && (i.h - r.h).abs() < 0.01)
                });
            if overdrawn {
                out.push(format!(
                    "native slot '{}' ({}:{}): rustcanvas draws inside it, so the host's view covers those commands (overdrawn)",
                    n.id, n.ns, n.kind
                ));
            }
        }
        out
    }

    fn build_frame(&mut self) -> (Frame<A::Action>, bool) {
        let now = self.now();
        self.drawn_at = now;
        let pressed = self.pressed();
        let mut ui = Ui::new(
            self.width,
            self.height,
            self.insets,
            Theme::new(self.app.dark()),
            now,
            pressed,
        )
        .with_keyboard(self.keyboard);
        ui.focus = self.focus.clone();
        ui.selection = self.selection.clone();
        ui.sel_dragging = self.sel_drag.is_some();
        ui.caret_edits = A::caret_editing();
        ui.native_fields = self.native_fields;
        ui.native_text = self.native_text;
        ui.caret = self.caret.clone();
        ui.lists = std::mem::take(&mut self.lists);
        for id in self.scrolls.keys() {
            ui.scroll_offsets.insert(id.clone(), self.scroll_offset(id));
        }
        ui.background();
        let _text = crate::text::enter(&self.text);
        if self.host.blocking().is_empty() {
            self.app.view(&mut ui);
        } else {
            crate::plugin::draw_error_screen(&mut ui, self.host.blocking());
        }
        self.busy_until = self.busy_until.max(ui.busy_until);
        self.lists = std::mem::take(&mut ui.lists);
        self.snaps = std::mem::take(&mut ui.scroll_snaps);
        self.keyboard_scrolls = std::mem::take(&mut ui.keyboard_scrolls);
        // A variable-height list that measured rows above its top edge moved its offset to keep the
        // picture still: carry that into everything that remembers an offset.
        for (id, by) in std::mem::take(&mut ui.scroll_shifts) {
            self.shift_scroll(&id, by);
        }

        // Learn the scroll extents, then settle motion that has ended and clamp areas at rest.
        for s in &ui.scrolls {
            self.geoms.insert(
                s.id.clone(),
                AreaGeom {
                    max: s.max_offset(),
                    view: s.viewport_len(),
                },
            );
        }
        // Areas a finger holds keep their offset (it may be past an end) until it lets go.
        let held: Vec<String> = match self.drag.as_ref() {
            Some(d) => d
                .caught
                .iter()
                .cloned()
                .chain(if let Claim::Scroll(a) = &d.claim {
                    Some(a.id.clone())
                } else {
                    None
                })
                .collect(),
            None => Vec::new(),
        };
        let follow = std::mem::take(&mut ui.follow_ends);
        let (mut until, mut again) = (0, self.follow_ends(&follow, &held));
        for (id, st) in self.scrolls.iter_mut() {
            let max = self.geoms.get(id).map_or(f32::MAX, |g| g.max);
            match st.motion {
                Some(m) => match m.at(now, max) {
                    (at, Some(m)) => {
                        st.offset = at;
                        until = until.max(m.end(max));
                    }
                    (at, None) => {
                        st.offset = at.clamp(0.0, max);
                        st.motion = None;
                    }
                },
                None if !held.contains(id) => {
                    let at = st.offset.clamp(0.0, max);
                    again |= (at - st.offset).abs() > 0.01;
                    st.offset = at;
                }
                None => {}
            }
        }
        self.busy_until = self.busy_until.max(until);

        if self
            .focus
            .as_ref()
            .is_some_and(|f| !ui.fields.iter().any(|x| &x.id == f))
        {
            self.focus = None;
        }
        if self.selection.as_ref().is_some_and(|s| {
            !ui.selectables
                .iter()
                .any(|x| x.id == s.id && x.text == s.text)
        }) {
            self.selection = None;
        }
        // A field that gets focus (or a keyboard that comes up under it) is scrolled into view.
        if self.focus != self.last_focus {
            self.last_focus.clone_from(&self.focus);
            self.reveal = self.focus.is_some();
        }
        if self.focus.is_none() {
            self.reveal = false;
        }
        again |= self.reveal_focus(&ui);
        // The caret follows the focused field (only for apps that edit at the caret). A change that the frame
        // did not draw yet (a caret just created, a clamp) asks for one more pass.
        if A::caret_editing() {
            let before = self.caret.clone();
            self.check_caret(&ui.fields);
            again |= self.caret != before;
        } else {
            self.caret = None;
        }
        self.note_editor(&ui.fields);
        if self.selection.is_none() && self.caret.is_none() {
            self.sel_drag = None;
        }
        // While a selection exists, remember its widget as drawn: handle and hold drags map points with it.
        self.sel_cache = self
            .selection
            .as_ref()
            .and_then(|s| ui.selectables.iter().find(|x| x.id == s.id))
            .cloned()
            .or_else(|| {
                self.caret
                    .as_ref()
                    .and_then(|c| ui.fields.iter().find(|f| f.id == c.id))
                    .map(|f| f.view.clone())
            });
        self.announce_live(&ui.nodes);
        // Native views: the frame carries one slot each, and the host's view is above the canvas, so a
        // hit fully inside a live interactive slot can never be reached (dropped here, so `describe`
        // never lists an action the user cannot tap) and rustcanvas drawn inside it is overdrawn (a warning).
        let natives = std::mem::take(&mut ui.natives);
        let mut hits = ui.hits;
        // Recomputed from *this* frame every time (never carried over), so a warning disappears as
        // soon as the app stops drawing inside the slot.
        self.native_warnings = if natives.is_empty() {
            Vec::new()
        } else {
            drop_covered_hits(&natives, &mut hits);
            self.native_overdraw(&natives, &ui.cmds)
        };
        // Props and lifecycle travel as ordinary plugin calls, never inside a frame: a view that
        // appeared (or changed what it shows) gets one `native.props`, one that stopped being drawn
        // starts the destroy timer. A frame with no natives and no live view does nothing here.
        if !natives.is_empty() || !self.native_live.is_empty() || !self.native_dying.is_empty() {
            self.sync_native_views(&natives);
        }
        let mut cmds = ui.cmds;
        crate::draw::resolve_frames(&mut cmds, &self.atlas_frames);
        (
            Frame {
                cmds,
                hits,
                nodes: ui.nodes,
                fields: ui.fields,
                scrolls: ui.scrolls,
                gestures: ui.gestures,
                selectables: ui.selectables,
                natives,
                field_slots: ui.field_slots,
                text_slots: ui.text_slots,
            },
            again,
        )
    }

    /// Keeps the caret on the focused field: created at the end of the value when the field gets focus,
    /// clamped to the value, following the end when it sat there and the app changed the value.
    fn check_caret(&mut self, fields: &[FieldInfo]) {
        let Some(field) = self
            .focus
            .as_ref()
            .and_then(|f| fields.iter().find(|x| &x.id == f))
        else {
            self.caret = None;
            return;
        };
        let len = field.value.len();
        if self.caret.as_ref().is_none_or(|c| c.id != field.id) {
            self.caret = Some(Caret::at(&field.id, len, len));
        }
        let Some(c) = self.caret.as_mut() else { return };
        if c.is_collapsed() && c.focus == c.len && len != c.len {
            (c.anchor, c.focus) = (len, len);
        }
        c.len = len;
        c.anchor = floor_boundary(&field.value, c.anchor);
        c.focus = floor_boundary(&field.value, c.focus);
        c.from = field.view.lines.first().map_or(0, |l| l.start);
        self.caret_value = field.value.clone();
    }

    /// Remembers what the focused field holds; a change moves `editor_rev`, which is how a host knows to look again.
    fn note_editor(&mut self, fields: &[FieldInfo]) {
        let field = self
            .focus
            .as_ref()
            .and_then(|f| fields.iter().find(|x| &x.id == f));
        let selection = match (field, &self.caret) {
            (Some(_), Some(c)) => c.range(),
            (Some(f), None) => f.value.len()..f.value.len(),
            (None, _) => 0..0,
        };
        let same = match (field, &self.editor) {
            (Some(f), Some(e)) => e.field == f.id && e.text == f.value && e.selection == selection,
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.editor = field.map(|f| Editor {
                field: f.id.clone(),
                text: f.value.clone(),
                selection,
            });
            self.editor_rev = self.editor_rev.wrapping_add(1);
        }
    }

    /// Live regions: announces each one whose text changed since the last frame (once per change, same
    /// on every host). A region seen for the first time, or with empty text, only records its text.
    fn announce_live(&mut self, nodes: &[Node<A::Action>]) {
        let mut next = HashMap::new();
        let mut cx = self.cx();
        for n in nodes {
            let (Some(level), Some(id)) = (n.live, n.id.as_ref()) else {
                continue;
            };
            let text = n.label.clone().unwrap_or_default();
            if !text.is_empty() && self.live.get(id).is_some_and(|before| *before != text) {
                match level {
                    Live::Polite => cx.announce(&text),
                    Live::Assertive => cx.announce_assertive(&text),
                }
            }
            next.insert(id.clone(), text);
        }
        self.live = next;
        self.end_cx(cx);
    }

    /// Moves an area's remembered position by `by` (see `Ui::scroll_shifts`).
    /// `Cx::scroll_to_end` / `Cx::scroll_by`: the next frame clamps and draws it.
    pub(crate) fn request_scroll(&mut self, id: &str, req: ScrollRequest) {
        match req {
            ScrollRequest::End => {
                // Past any end: the frame clamps to the real one. A follow area then rests there.
                let s = self.scrolls.entry(id.to_string()).or_default();
                s.offset = f32::MAX;
                s.motion = None;
                self.follow.remove(id);
            }
            ScrollRequest::By(dy) => {
                self.shift_scroll(id, dy);
                // Rows added above are not growth at the end.
                if let Some(end) = self.follow.get_mut(id) {
                    *end += dy;
                }
            }
        }
    }

    /// `Ui::follow_end`: an area that just appeared, or rested at its end, goes to the new end.
    /// True if one moved and the frame must be built again.
    fn follow_ends(&mut self, ids: &[String], held: &[String]) -> bool {
        let mut moved = false;
        let mut seen = HashMap::new();
        for id in ids {
            let Some(max) = self.geoms.get(id).map(|g| g.max) else {
                continue;
            };
            let before = self.follow.get(id).copied();
            let s = self.scrolls.entry(id.clone()).or_default();
            let at_end = before.is_none_or(|end| s.offset >= end - 1.0);
            if at_end && s.motion.is_none() && !held.contains(id) && (s.offset - max).abs() > 0.01 {
                s.offset = max;
                moved = true;
            }
            seen.insert(id.clone(), max);
        }
        self.follow = seen;
        moved
    }

    fn shift_scroll(&mut self, id: &str, by: f32) {
        let s = self.scrolls.entry(id.to_string()).or_default();
        s.offset += by;
        match &mut s.motion {
            Some(Motion::Fling { from, .. }) => *from += by,
            Some(Motion::Spring { edge, .. }) if *edge > 0.0 => *edge += by,
            _ => {}
        }
        if let Some(Drag {
            claim: Claim::Scroll(a),
            ..
        }) = self.drag.as_mut()
        {
            if a.id == id {
                a.anchor_raw += by;
            }
        }
    }

    fn pressed(&self) -> Option<A::Action> {
        let d = self.drag.as_ref()?;
        if !matches!(d.claim, Claim::Open) {
            return None;
        }
        let t = d.tap.as_ref()?;
        t.rect
            .contains(d.current.0, d.current.1)
            .then(|| t.action().cloned())
            .flatten()
    }

    // ---- pointer ------------------------------------------------------------------------------

    /// Forward a touch / mouse event. Returns true if the scene changed. This is `touch` with id 0:
    /// a host that has one pointer only calls this.
    pub fn pointer(&mut self, phase: Phase, x: f32, y: f32) -> bool {
        self.touch(0, phase, x, y)
    }

    /// Forward the event of one finger. `id` is stable from the finger's `Down` to its `Up` / `Cancel`.
    /// The first finger down drives the arena exactly as `pointer` always did. A second finger that
    /// goes down while nothing has claimed the first one's touch, with the midpoint of both inside a
    /// `Kinds::PINCH` region, starts a pinch (the tap and long press are cancelled, `App::on_gesture`
    /// gets `GestureEvent::Pinch`). In every other case a second or third finger is ignored, so a
    /// scroll, drag or long press in progress is not disturbed. A `Down` with the first finger's id again
    /// means the host lost its `Up`: the old touch ends and a new one starts. If either finger of a
    /// pinch lifts the pinch ends; the other finger then does nothing.
    pub fn touch(&mut self, id: u32, phase: Phase, x: f32, y: f32) -> bool {
        match phase {
            Phase::Down => {
                if self.primary.is_some_and(|p| p != id) {
                    return self.second_down(id, x, y);
                }
                self.finish_pinch();
                self.primary = Some(id);
                self.arena(phase, x, y)
            }
            Phase::Move => {
                if self.primary == Some(id) {
                    if let Some(p) = self.pinch.as_mut() {
                        p.p1 = (x, y);
                        if let Some(d) = self.drag.as_mut() {
                            d.current = (x, y);
                        }
                        return self.pinch_changed();
                    }
                    self.arena(phase, x, y)
                } else if self.pinch.as_ref().is_some_and(|p| p.second == id) {
                    if let Some(p) = self.pinch.as_mut() {
                        p.p2 = (x, y);
                    }
                    self.pinch_changed()
                } else {
                    false
                }
            }
            Phase::Up | Phase::Cancel => {
                if self.primary == Some(id) {
                    let ended = self.finish_pinch();
                    self.primary = None;
                    self.arena(phase, x, y) | ended
                } else if self.pinch.as_ref().is_some_and(|p| p.second == id) {
                    self.finish_pinch()
                } else {
                    false
                }
            }
        }
    }

    /// A finger other than the first went down. Starts a pinch if the arena allows it, else ignores it.
    fn second_down(&mut self, id: u32, x: f32, y: f32) -> bool {
        if self.pinch.is_some()
            || !self
                .drag
                .as_ref()
                .is_some_and(|d| matches!(d.claim, Claim::Open))
        {
            return false;
        }
        let p1 = self.drag.as_ref().map_or((x, y), |d| d.current);
        let mid = ((p1.0 + x) / 2.0, (p1.1 + y) / 2.0);
        let frame = self.frame();
        let Some(region) = frame
            .gestures
            .iter()
            .filter(|g| g.kinds.contains(Kinds::PINCH) && g.rect.contains(mid.0, mid.1))
            .max_by_key(|g| g.order)
            .map(|g| g.id.clone())
        else {
            return false;
        };
        let mut pinch = Pinch {
            region,
            second: id,
            p1,
            p2: (x, y),
            dist0: 1.0,
            angle: 0.0,
            rotation: 0.0,
        };
        let (dist, angle) = pinch.geometry();
        (pinch.dist0, pinch.angle) = (dist.max(1.0), angle);
        let Some(d) = self.drag.as_mut() else {
            return false;
        };
        // The pinch claims the touch for good: no tap, no long press, no scroll.
        d.tap = None;
        d.long = None;
        d.claim = Claim::Pinch;
        let caught = std::mem::take(&mut d.caught);
        for a in &caught {
            self.release_scroll(a, 0.0);
        }
        self.pinches += 1;
        let (region, event) = (pinch.region.clone(), pinch.event(PinchPhase::Begin));
        self.pinch = Some(pinch);
        self.gesture(&region, event);
        true
    }

    /// A finger of the pinch moved: deliver the new scale, rotation and centre.
    fn pinch_changed(&mut self) -> bool {
        let Some(p) = self.pinch.as_mut() else {
            return false;
        };
        let (_, angle) = p.geometry();
        let mut delta = angle - p.angle;
        // The line between the fingers can cross the +-pi cut: take the short way round.
        if delta > std::f32::consts::PI {
            delta -= std::f32::consts::TAU;
        } else if delta < -std::f32::consts::PI {
            delta += std::f32::consts::TAU;
        }
        p.rotation += delta;
        p.angle = angle;
        let (region, event) = (p.region.clone(), p.event(PinchPhase::Change));
        self.gesture(&region, event);
        true
    }

    /// Ends the pinch in progress, if any (`End` carries the last values). True if one ended.
    fn finish_pinch(&mut self) -> bool {
        let Some(p) = self.pinch.take() else {
            return false;
        };
        self.gesture(&p.region, p.event(PinchPhase::End));
        true
    }

    /// One finger's events through the gesture arena (rules on `Drag`).
    fn arena(&mut self, phase: Phase, x: f32, y: f32) -> bool {
        match phase {
            Phase::Down => {
                // A touch that never got its Up or Cancel ends here, so its scroll still settles.
                if let Some(d) = self.drag.take() {
                    match d.claim {
                        Claim::Scroll(a) => self.release_scroll(&a.id, 0.0),
                        Claim::Hold(Some(id)) => {
                            self.gesture(
                                &id,
                                GestureEvent::HoldEnd {
                                    x: d.current.0,
                                    y: d.current.1,
                                },
                            );
                        }
                        Claim::Drag(id) => {
                            self.gesture(
                                &id,
                                GestureEvent::DragEnd {
                                    x: d.current.0,
                                    y: d.current.1,
                                    vx: 0.0,
                                    vy: 0.0,
                                },
                            );
                        }
                        Claim::Back { .. } => {
                            self.back_drag(BackDrag::Cancel { v: 0.0 });
                        }
                        _ => {}
                    }
                }
                let frame = self.frame();
                // Long press candidates: the innermost (topmost) `hit_long` or `LONG_PRESS` region under the finger.
                let long_hit = frame
                    .hits
                    .iter()
                    .rev()
                    .find(|h| h.long.is_some() && h.rect.contains(x, y));
                let long_region = frame
                    .gestures
                    .iter()
                    .filter(|g| g.kinds.contains(Kinds::LONG_PRESS) && g.rect.contains(x, y))
                    .max_by_key(|g| g.order);
                let long_what = match (long_hit, long_region) {
                    (Some(h), Some(g)) if g.order > h.order => Some(LongWhat::Region(g.id.clone())),
                    (Some(h), _) => h.long.clone().map(LongWhat::Action),
                    (None, Some(g)) => Some(LongWhat::Region(g.id.clone())),
                    (None, None) => None,
                };
                // A widget drawn on top of a `GRAB` region (a button over a drawing surface) keeps its touch.
                let on_top = frame
                    .hits
                    .iter()
                    .filter(|h| h.rect.contains(x, y))
                    .map(|h| h.order)
                    .max();
                let covered = |g: &GestureInfo| {
                    g.kinds.contains(Kinds::GRAB) && on_top.is_some_and(|o| o > g.order)
                };
                let grab = frame
                    .gestures
                    .iter()
                    .filter(|g| {
                        g.kinds.contains(Kinds::GRAB) && g.rect.contains(x, y) && !covered(g)
                    })
                    .max_by_key(|g| g.order)
                    .map(|g| g.id.clone());
                // Scroll areas and `DRAG` regions under the finger, innermost first. A scroll area is
                // recorded before the one it sits in; a region goes in front of the first area that is
                // not smaller than it.
                let mut rivals: Vec<(Rival, f32)> = frame
                    .scrolls
                    .iter()
                    .filter(|s| s.rect.contains(x, y))
                    .map(|s| (Rival::Scroll(s.id.clone(), s.axis), s.rect.w * s.rect.h))
                    .collect();
                let mut regions: Vec<&GestureInfo> = frame
                    .gestures
                    .iter()
                    .filter(|g| {
                        g.kinds.contains(Kinds::DRAG) && g.rect.contains(x, y) && !covered(g)
                    })
                    .collect();
                regions.sort_by_key(|g| std::cmp::Reverse(g.order));
                for g in regions {
                    let size = g.rect.w * g.rect.h;
                    let at = rivals
                        .iter()
                        .position(|(_, s)| *s >= size)
                        .unwrap_or(rivals.len());
                    rivals.insert(
                        at,
                        (
                            Rival::Drag(g.id.clone(), g.kinds.contains(Kinds::HORIZONTAL)),
                            size,
                        ),
                    );
                }
                let mut tap = frame.hits.into_iter().rev().find(|h| h.rect.contains(x, y));
                // Touching a coasting or bouncing list stops it, and that touch is not a tap.
                let mut caught = Vec::new();
                for (r, _) in &rivals {
                    if let Rival::Scroll(id, _) = r {
                        if self.stop_motion(id) {
                            caught.push(id.clone());
                        }
                    }
                }
                if !caught.is_empty() {
                    tap = None;
                }
                let pressed = tap.is_some() || !caught.is_empty();
                let swipe = tap.is_none();
                let now = self.now();
                let mut long = long_what
                    .filter(|_| caught.is_empty())
                    .map(|what| LongCand {
                        at: now + LONG_PRESS_MS,
                        what,
                    });
                if let Some(l) = &long {
                    // Hosts keep asking for frames until the press is due, and one more: the frame at the due time polls it.
                    self.busy_until = self.busy_until.max(l.at + 1);
                }
                let claim = match &grab {
                    Some(id) => Claim::Drag(id.clone()),
                    None => Claim::Open,
                };
                let rivals = rivals.into_iter().map(|(r, _)| r).collect();
                let edge = x < EDGE_BACK_W && grab.is_none() && self.app.back().is_some();
                // A touch outside the block being selected in ends that, and presses nothing: it may scroll.
                let ended = self
                    .shown_text
                    .as_ref()
                    .is_some_and(|t| !t.visible.contains(x, y));
                if ended {
                    self.end_native_text();
                    tap = None;
                    long = None;
                }
                self.drag = Some(Drag {
                    start: (x, y),
                    current: (x, y),
                    tap,
                    rivals,
                    long,
                    swipe,
                    edge,
                    caught,
                    claim,
                    samples: vec![(now, x, y)],
                });
                if let Some(id) = grab {
                    self.gesture(&id, GestureEvent::DragStart { x, y });
                    return true;
                }
                // ending the selection changes the frame even where nothing is pressed
                pressed || ended
            }
            Phase::Move => {
                self.poll();
                let before = self.pressed();
                let now = self.now();
                let slop = self.touch_slop();
                let Some(mut d) = self.drag.take() else {
                    return false;
                };
                d.current = (x, y);
                let moved = ((x - d.start.0).powi(2) + (y - d.start.1).powi(2)).sqrt();
                if moved > slop {
                    d.long = None; // the finger left the slop before the press was due: it is dead
                }
                let mut did = false;
                if matches!(d.claim, Claim::Open) {
                    d.claim = self.decide(&d, slop);
                    if matches!(d.claim, Claim::Open) && moved > slop {
                        d.edge = false; // the first move past the slop was not toward the right: no back drag for this touch
                    }
                    if let Claim::Drag(id) = &d.claim {
                        did |= self.gesture(
                            id,
                            GestureEvent::DragStart {
                                x: d.start.0,
                                y: d.start.1,
                            },
                        );
                    }
                }
                let mut scrolled = false;
                match &d.claim {
                    Claim::Scroll(a) => {
                        d.samples.push((now, x, y));
                        d.samples.retain(|(t, _, _)| now.saturating_sub(*t) <= 100);
                        let pos = if a.axis == Axis::Vertical { y } else { x };
                        // Fingers move up to scroll down: the content follows the finger, past the ends with resistance.
                        let g = self.geom(&a.id);
                        let shown = band(a.anchor_raw - (pos - a.anchor_pos), g.max, g.view);
                        let s = self.scrolls.entry(a.id.clone()).or_default();
                        s.offset = shown;
                        s.motion = None;
                        scrolled = true;
                        // The finger dragged down onto the keyboard.
                        if self.keyboard > 0.0
                            && y >= self.height - self.keyboard
                            && y > d.start.1
                            && self.keyboard_scrolls.contains(&a.id)
                        {
                            self.focus = None;
                        }
                    }
                    Claim::Hold(Some(id)) => {
                        scrolled = self.gesture(id, GestureEvent::HoldMove { x, y });
                    }
                    Claim::Drag(id) => {
                        d.samples.push((now, x, y));
                        d.samples.retain(|(t, _, _)| now.saturating_sub(*t) <= 100);
                        scrolled = self.gesture(
                            id,
                            GestureEvent::DragMove {
                                x,
                                y,
                                dx: x - d.start.0,
                                dy: y - d.start.1,
                            },
                        );
                    }
                    Claim::Back { .. } => {
                        d.samples.push((now, x, y));
                        d.samples.retain(|(t, _, _)| now.saturating_sub(*t) <= 100);
                        d.tap = None;
                        d.long = None;
                        let followed =
                            self.back_drag(BackDrag::Update(self.back_progress(d.start.0, x)));
                        if let Claim::Back { follow } = &mut d.claim {
                            *follow |= followed;
                        }
                        scrolled = followed;
                    }
                    _ => {}
                }
                self.drag = Some(d);
                did || scrolled || before != self.pressed()
            }
            Phase::Up => {
                // A long press that came due while the finger lay still fires before anything else happens.
                self.poll();
                // Some hosts and synthetic drags deliver only down and up: treat the jump as a move first.
                if self.drag.as_ref().is_some_and(|d| d.current != (x, y)) {
                    self.arena(Phase::Move, x, y);
                }
                let Some(d) = self.drag.take() else {
                    return false;
                };
                match &d.claim {
                    Claim::Hold(id) => {
                        if let Some(id) = id {
                            self.gesture(id, GestureEvent::HoldEnd { x, y });
                        }
                        return true;
                    }
                    Claim::Drag(id) => {
                        let (vx, vy) = release_speed(&d.samples, self.now(), x, y);
                        self.gesture(id, GestureEvent::DragEnd { x, y, vx, vy });
                        return true;
                    }
                    Claim::Pinch => return true,
                    Claim::Back { follow } => {
                        let (vx, _) = release_speed(&d.samples, self.now(), x, y);
                        let (p, v) = (self.back_progress(d.start.0, x), vx / self.width.max(1.0));
                        let (dx, dy) = (x - d.start.0, y - d.start.1);
                        let commit = if *follow {
                            p + v * BACK_PROJECT_MS >= BACK_COMMIT
                        } else {
                            dx > BACK_LEGACY_PT && dx > dy.abs()
                        };
                        self.back_drag(if commit {
                            BackDrag::Commit { v }
                        } else {
                            BackDrag::Cancel { v }
                        });
                        for id in &d.caught {
                            self.release_scroll(id, 0.0);
                        }
                        return true;
                    }
                    _ => {}
                }
                if let Claim::Scroll(a) = &d.claim {
                    let now = self.now();
                    let at = |s: &(u64, f32, f32)| if a.axis == Axis::Vertical { s.2 } else { s.1 };
                    let first = d.samples.first().copied().unwrap_or((now, x, y));
                    let dt = now.saturating_sub(first.0) as f32;
                    let pos = if a.axis == Axis::Vertical { y } else { x };
                    // Content velocity is opposite to the finger's.
                    let v = if dt >= 1.0 {
                        (-(pos - at(&first)) / dt).clamp(-FLING_MAX, FLING_MAX)
                    } else {
                        0.0
                    };
                    self.release_scroll(&a.id, v);
                    return true;
                }
                // Lifting a caught area that was held past an end lets it bounce back.
                for id in &d.caught {
                    self.release_scroll(id, 0.0);
                }
                if let Some(hit) = d.tap {
                    // A tap fires only if the finger is still on the widget it went down on.
                    if hit.rect.contains(x, y) {
                        // A tap anywhere but on the bubble ends the selection (the tap still happens).
                        if !matches!(hit.target, Target::Selection(_)) {
                            self.selection = None;
                            if let Some(c) = &mut self.caret {
                                (c.anchor, c.menu) = (c.focus, false);
                            }
                        }
                        match hit.target {
                            Target::Action(a) => {
                                self.dispatch(a);
                            }
                            Target::Focus(id) => {
                                self.focus = Some(id.clone());
                                self.place_caret(&id, x, y);
                            }
                            Target::Selection(op) => {
                                self.selection_op(op);
                            }
                        }
                    }
                    return true;
                }
                match swipe_direction(d.start, (x, y), self.app.swipe_min()) {
                    Some(dir) => {
                        let mut cx = self.cx();
                        let did = self.app.on_swipe(dir, &mut cx);
                        self.end_cx(cx);
                        did
                    }
                    // A tap on empty space dismisses the keyboard and the selection.
                    None => self.focus.take().is_some() | self.selection.take().is_some(),
                }
            }
            Phase::Cancel => {
                let Some(d) = self.drag.take() else {
                    return false;
                };
                match &d.claim {
                    Claim::Scroll(a) => self.release_scroll(&a.id, 0.0),
                    Claim::Hold(Some(id)) => {
                        self.gesture(
                            id,
                            GestureEvent::HoldEnd {
                                x: d.current.0,
                                y: d.current.1,
                            },
                        );
                    }
                    Claim::Drag(id) => {
                        self.gesture(
                            id,
                            GestureEvent::DragEnd {
                                x: d.current.0,
                                y: d.current.1,
                                vx: 0.0,
                                vy: 0.0,
                            },
                        );
                    }
                    Claim::Back { .. } => {
                        self.back_drag(BackDrag::Cancel { v: 0.0 });
                    }
                    _ => {}
                }
                for id in &d.caught {
                    self.release_scroll(id, 0.0);
                }
                d.tap.is_some() || !matches!(d.claim, Claim::Open)
            }
        }
    }

    /// How far a back drag has travelled: the finger's distance right of where it began, as a fraction of the width.
    fn back_progress(&self, start_x: f32, x: f32) -> f32 {
        ((x - start_x) / self.width.max(1.0)).clamp(0.0, 1.0)
    }

    /// Delivers a back-drag event to the app. True if the app moved something.
    fn back_drag(&mut self, event: BackDrag) -> bool {
        let mut cx = self.cx();
        let did = self.app.back_drag(event, &mut cx);
        self.end_cx(cx);
        did
    }

    /// Fires the long press if it is due: the finger is down on a candidate, nothing has claimed the
    /// touch, and the Rust clock has reached touch-down + `LONG_PRESS_MS`. Called first thing by
    /// `frame()` and by every pointer event, so it fires on the first look after the due time.
    fn poll(&mut self) {
        let now = self.now();
        let Some(d) = self.drag.as_mut() else { return };
        if !matches!(d.claim, Claim::Open) || !d.long.as_ref().is_some_and(|l| now >= l.at) {
            return;
        }
        let Some(LongCand { what, .. }) = d.long.take() else {
            return;
        };
        // The press claims the touch for good: the tap is gone, the finger cannot start a scroll any more.
        d.tap = None;
        let (x, y) = d.current;
        d.claim = Claim::Hold(match &what {
            LongWhat::Region(id) => Some(id.clone()),
            LongWhat::Action(_) => None,
        });
        self.long_presses += 1;
        let mut cx = self.cx();
        cx.haptic(Haptic::Medium);
        match what {
            LongWhat::Action(a) => self.app.update(a, &mut cx),
            LongWhat::Region(id) if region::is_own(&id) => {
                self.end_cx(cx);
                self.selection_gesture(&id, GestureEvent::LongPress { x, y });
                return;
            }
            LongWhat::Region(id) => {
                self.app
                    .on_gesture(&id, GestureEvent::LongPress { x, y }, &mut cx);
            }
        }
        self.end_cx(cx);
    }

    /// Delivers a gesture event to the app. True if the app changed something.
    fn gesture(&mut self, id: &str, event: GestureEvent) -> bool {
        // The runtime's own regions (selectable text, its handles) never reach the app.
        if region::is_own(id) {
            return self.selection_gesture(id, event);
        }
        let mut cx = self.cx();
        let did = self.app.on_gesture(id, event, &mut cx);
        self.end_cx(cx);
        did
    }

    /// System back (Android back press, iOS edge swipe): runs the app's `back` action. False when
    /// the app has nothing to go back to, so the host can let the system handle it.
    pub fn back(&mut self) -> bool {
        match self.app.back() {
            Some(a) => self.dispatch(a),
            None => false,
        }
    }

    /// The arena's decision for an open sequence (rules 2 to 4 on `Drag`).
    fn decide(&self, d: &Drag<A::Action>, slop: f32) -> Claim {
        let (dx, dy) = (d.current.0 - d.start.0, d.current.1 - d.start.1);
        if dx * dx + dy * dy <= slop * slop {
            return Claim::Open;
        }
        let axis = if dy.abs() >= dx.abs() {
            Axis::Vertical
        } else {
            Axis::Horizontal
        };
        if d.edge && dx > 0.0 && dx > dy.abs() {
            return Claim::Back { follow: false };
        }
        for rival in &d.rivals {
            match rival {
                // A HORIZONTAL region only claims a mostly horizontal move, so a vertical one reaches the list under it.
                Rival::Drag(id, horizontal_only) => {
                    if !*horizontal_only || axis == Axis::Horizontal {
                        return Claim::Drag(id.clone());
                    }
                }
                Rival::Scroll(id, a)
                    if *a == axis && self.geoms.get(id).is_some_and(|g| g.max > 0.0) =>
                {
                    let anchor_pos = if axis == Axis::Vertical {
                        d.start.1
                    } else {
                        d.start.0
                    };
                    let g = self.geom(id);
                    let shown = self.scrolls.get(id).map_or(0.0, |s| s.offset);
                    return Claim::Scroll(Active {
                        id: id.clone(),
                        axis,
                        anchor_pos,
                        anchor_raw: unband(shown, g.max, g.view),
                    });
                }
                Rival::Scroll(..) => {}
            }
        }
        if d.swipe && A::handles_swipes() {
            return Claim::Swipe;
        }
        Claim::Open
    }

    pub fn swipe(&mut self, dir: Dir) -> bool {
        let mut cx = self.cx();
        let did = self.app.on_swipe(dir, &mut cx);
        self.end_cx(cx);
        did
    }

    // ---- keyboard -----------------------------------------------------------------------------

    /// The Return key to show for the focused field.
    pub fn return_key(&self) -> crate::ReturnKey {
        self.focus
            .as_deref()
            .map(|f| self.app.return_key(f))
            .unwrap_or_default()
    }

    /// Should the host show the soft keyboard? (True while a text field has focus.)
    pub fn wants_keyboard(&mut self) -> bool {
        self.frame();
        self.focus.is_some()
    }

    pub fn focus(&self) -> Option<&str> {
        self.focus.as_deref()
    }

    /// Focuses a text field by id; false if it is not on screen.
    pub fn focus_field(&mut self, id: &str) -> bool {
        match self.frame().fields.iter().find(|f| f.id == id) {
            Some(f) => {
                self.focus = Some(f.id.clone());
                true
            }
            None => false,
        }
    }

    /// Typed, pasted or IME-committed text for the focused field. False if none is focused.
    pub fn text_input(&mut self, text: &str) -> bool {
        self.input(Input::Text(text.to_string()))
    }

    pub fn key(&mut self, key: Key) -> bool {
        self.input(match key {
            Key::Backspace => Input::Backspace,
            Key::Enter => Input::Submit,
        })
    }

    /// The focused field's value and selection: what a platform input method has to see to compose text in it
    /// (Telex turns "duocw" into "được" by rewriting what it finds before the caret). None without focus.
    pub fn editor(&mut self) -> Option<Editor> {
        self.frame();
        self.editor.clone()
    }

    /// Counts changes of `editor()` as of the last frame, so a host asks for the text only when it changed.
    pub fn editor_rev(&self) -> u32 {
        self.editor_rev
    }

    /// The input method edited field `field`: its value should now be `text` with `selection` (bytes) selected. The
    /// app gets the one replacement that leads there (`App::on_edit` with `caret_editing`; else `on_input`:
    /// backspaces, then the new tail), so composing rewrites only what changed. Control characters in the new part are
    /// dropped, as in `text_input`. False, changing nothing, if `field` lost the focus or nothing differs. The app has
    /// the last word on its text: read `editor()` afterwards.
    pub fn edit_text(&mut self, field: &str, text: &str, selection: Range<usize>) -> bool {
        if self.focus.as_deref() != Some(field) {
            return false;
        }
        let Some(old) = self.field_view(field).map(|f| f.value) else {
            return false;
        };
        // A platform multi-line view pastes and dictates line breaks; keep them, as it shows them.
        let lines = self.native_fields
            && self
                .frame()
                .field_slots
                .iter()
                .any(|s| s.id == field && s.multiline);
        let clean = |s: &str| {
            s.chars()
                .filter(|c| !c.is_control() || (lines && *c == '\n'))
                .collect::<String>()
        };
        let (start, end, insert) = replacement(&old, text);
        if !A::caret_editing() {
            let tail = clean(&text[start..]);
            let mut did = false;
            for _ in old[start..].chars() {
                did |= self.input(Input::Backspace);
            }
            return did | (!tail.is_empty() && self.input(Input::Text(tail)));
        }
        let mut did = false;
        if start < end || !insert.is_empty() {
            let edit = Edit {
                range: start..end,
                text: clean(insert),
            };
            if edit.range.is_empty() && edit.text.is_empty() {
                return false;
            }
            did = self.apply_edit(field, edit, old.len());
        }
        // The selection counts in `text`, so it only means something if the app now holds just that.
        if let Some((info, caret)) = self.caret_state().filter(|(info, _)| info.value == text) {
            let (anchor, focus) = (
                floor_boundary(&info.value, selection.start),
                floor_boundary(&info.value, selection.end),
            );
            if caret.range() != (anchor..focus) {
                if let Some(c) = self.caret.as_mut() {
                    (c.anchor, c.focus, c.menu) = (anchor, focus, false);
                }
                did = true;
            }
        }
        did
    }

    fn input(&mut self, input: Input) -> bool {
        let Some(field) = self.focus.clone() else {
            return false;
        };
        if A::caret_editing() && !matches!(input, Input::Submit) {
            return self.caret_input(&field, input);
        }
        let mut cx = self.cx();
        let did = self.app.on_input(&field, input, &mut cx);
        // `Cx::insert_newline`.
        let newline = cx.newline;
        self.end_cx(cx);
        if newline {
            if let Some((info, caret)) = self.caret_state() {
                let edit = Edit {
                    range: caret.range(),
                    text: "\n".into(),
                };
                return self.apply_edit(&field, edit, info.value.len());
            }
        }
        did
    }

    // ---- selection ----------------------------------------------------------------------------

    // ---- text field caret ---------------------------------------------------------------------

    /// The field `id` as the last frame drew it.
    fn field_view(&mut self, id: &str) -> Option<FieldInfo> {
        self.frame()
            .fields
            .into_iter()
            .find(|f| f.id.eq_ignore_ascii_case(id))
    }

    /// The focused field and its caret, as the frame shows them (None when the app does not edit at the caret).
    fn caret_state(&mut self) -> Option<(FieldInfo, Caret)> {
        if !A::caret_editing() {
            return None;
        }
        let focus = self.focus.clone()?;
        let field = self.field_view(&focus)?;
        let caret = self.caret.clone().filter(|c| c.id == field.id)?;
        Some((field, caret))
    }

    /// A tap on field `id` at (x, y): the caret goes where the finger is.
    fn place_caret(&mut self, id: &str, x: f32, y: f32) {
        if !A::caret_editing() {
            return;
        }
        let Some(field) = self.field_view(id) else {
            return;
        };
        let _text = crate::text::enter(&self.text);
        let at = field.view.point_index(x, y);
        self.caret = Some(Caret {
            from: field.view.lines.first().map_or(0, |l| l.start),
            ..Caret::at(&field.id, at, field.value.len())
        });
    }

    /// Typed or deleted text in an app that edits at the caret: it replaces the range the caret covers.
    fn caret_input(&mut self, field: &str, input: Input) -> bool {
        let Some((info, caret)) = self.caret_state() else {
            return false;
        };
        let range = caret.range();
        let edit = match input {
            Input::Text(t) => {
                let text: String = t.chars().filter(|c| !c.is_control()).collect();
                if text.is_empty() {
                    return false;
                }
                Edit { range, text }
            }
            Input::Backspace if !range.is_empty() => Edit {
                range,
                text: String::new(),
            },
            Input::Backspace => {
                let Some(prev) = crate::text::boundaries(&info.value)
                    .into_iter()
                    .rev()
                    .find(|b| *b < caret.focus)
                else {
                    return false;
                };
                Edit {
                    range: prev..caret.focus,
                    text: String::new(),
                }
            }
            Input::Submit => return false,
        };
        self.apply_edit(field, edit, info.value.len())
    }

    /// Hands an edit to the app; if it took it the caret goes after the new text.
    fn apply_edit(&mut self, field: &str, edit: Edit, len: usize) -> bool {
        let after = edit.range.start + edit.text.len();
        let new_len = len - edit.range.len() + edit.text.len();
        let mut cx = self.cx();
        let did = self.app.on_edit(field, edit, &mut cx);
        self.end_cx(cx);
        if did {
            if let Some(c) = self.caret.as_mut().filter(|c| c.id == field) {
                (c.anchor, c.focus, c.len, c.menu) = (after, after, new_len, false);
            }
        }
        did
    }

    /// The text of the system clipboard has arrived for a paste the runtime asked for: it replaces the range.
    pub(crate) fn paste_arrived(&mut self, field: &str, text: &str) {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        let Some(c) = self
            .caret
            .clone()
            .filter(|c| c.id == field && !text.is_empty())
        else {
            return;
        };
        let len = self.caret_value.len();
        self.apply_edit(
            field,
            Edit {
                range: c.range(),
                text,
            },
            len,
        );
    }

    /// Pastes the system clipboard into the focused field (asks the clipboard plugin; the text arrives with
    /// the reply and goes where the caret is then). False if no field of an app that edits at the caret is focused.
    pub fn paste(&mut self) -> bool {
        self.field_op(SelOp::Paste)
    }

    /// Selects bytes `start..end` of the text field `id` (a plain caret when equal) and focuses it.
    fn select_field(&mut self, id: &str, start: usize, end: usize) -> Result<(), String> {
        if !A::caret_editing() {
            return Err(format!(
                "the app does not edit '{id}' at a caret (App::caret_editing is false)"
            ));
        }
        let field = self.field_view(id).ok_or_else(|| {
            format!(
                "no text field '{id}' on the {} screen right now",
                self.app.screen()
            )
        })?;
        let bounds = crate::text::boundaries(&field.value);
        for (name, at) in [("start", start), ("end", end)] {
            if !bounds.contains(&at) {
                return Err(format!(
                    "{name} {at} is not a character boundary of '{}' ({} bytes)",
                    field.id,
                    field.value.len()
                ));
            }
        }
        self.focus = Some(field.id.clone());
        self.selection = None;
        let from = field.view.lines.first().map_or(0, |l| l.start);
        self.caret = Some(Caret {
            id: field.id.clone(),
            anchor: start,
            focus: end,
            from,
            menu: false,
            len: field.value.len(),
        });
        Ok(())
    }

    /// What the field's bubble buttons do.
    fn field_op(&mut self, op: SelOp) -> bool {
        let Some((info, caret)) = self.caret_state() else {
            return false;
        };
        let range = caret.range();
        let mut cx = self.cx();
        let did = match op {
            SelOp::Copy if !range.is_empty() => {
                cx.copy(&info.value[range.clone()]);
                cx.announce("Copied");
                if let Some(c) = self.caret.as_mut() {
                    (c.anchor, c.focus, c.menu) = (range.end, range.end, false);
                }
                true
            }
            SelOp::Cut if !range.is_empty() => {
                cx.copy(&info.value[range.clone()]);
                cx.announce("Cut");
                self.end_cx(cx);
                return self.apply_edit(
                    &info.id,
                    Edit {
                        range,
                        text: String::new(),
                    },
                    info.value.len(),
                );
            }
            SelOp::Paste => {
                let token = cx.paste();
                self.paste_for = Some((token, info.id.clone()));
                if let Some(c) = self.caret.as_mut() {
                    c.menu = false;
                }
                true
            }
            SelOp::SelectAll if !info.value.is_empty() => {
                if let Some(c) = self.caret.as_mut() {
                    (c.anchor, c.focus, c.menu) = (0, info.value.len(), false);
                }
                true
            }
            _ => false,
        };
        self.end_cx(cx);
        did
    }

    /// The current selection, if any.
    pub fn selection(&self) -> Option<&Selection> {
        self.selection.as_ref()
    }

    /// Selects bytes `start..end` of the selectable text `id` (it must be on screen, on character
    /// boundaries, not empty). `start > end` selects backwards. Err says why not.
    pub fn select(&mut self, id: &str, start: usize, end: usize) -> Result<(), String> {
        if self.is_field_only(id) {
            return self.select_field(id, start, end);
        }
        let info = self.selectable(id)?;
        let bounds = crate::text::boundaries(&info.text);
        for (name, at) in [("start", start), ("end", end)] {
            if !bounds.contains(&at) {
                return Err(format!(
                    "{name} {at} is not a character boundary of '{id}' ({} bytes)",
                    info.text.len()
                ));
            }
        }
        if start == end {
            return Err("an empty range selects nothing (use `deselect` to clear)".to_string());
        }
        self.selection = Some(Selection {
            id: info.id,
            text: info.text,
            anchor: start,
            focus: end,
        });
        self.collapse_caret();
        Ok(())
    }

    /// Selects all of the selectable text `id`.
    pub fn select_all(&mut self, id: &str) -> Result<(), String> {
        if self.is_field_only(id) {
            let len = self.field_view(id).map_or(0, |f| f.value.len());
            return self.select_field(id, 0, len);
        }
        let len = self.selectable(id)?.text.len();
        self.select(id, 0, len)
    }

    /// Clears the selection (a field's range becomes a plain caret). True if there was one.
    pub fn deselect(&mut self) -> bool {
        let range = self
            .caret
            .as_ref()
            .is_some_and(|c| !c.is_collapsed() || c.menu);
        self.collapse_caret();
        self.selection.take().is_some() | range
    }

    /// Is `id` a text field of an app that edits at the caret, and no selectable text?
    fn is_field_only(&mut self, id: &str) -> bool {
        let frame = self.frame();
        A::caret_editing()
            && !frame
                .selectables
                .iter()
                .any(|s| s.id.eq_ignore_ascii_case(id))
            && frame.fields.iter().any(|f| f.id.eq_ignore_ascii_case(id))
    }

    /// A field's range becomes a plain caret at its moving end and its bubble goes away.
    fn collapse_caret(&mut self) {
        if let Some(c) = &mut self.caret {
            (c.anchor, c.menu) = (c.focus, false);
        }
    }

    /// The selectable text `id` that is on screen now (ids match case-insensitively).
    fn selectable(&mut self, id: &str) -> Result<SelectableInfo, String> {
        let frame = self.frame();
        let visible: Vec<&SelectableInfo> =
            frame.selectables.iter().filter(|s| s.visible).collect();
        visible
            .iter()
            .find(|s| s.id.eq_ignore_ascii_case(id))
            .map(|s| (*s).clone())
            .ok_or_else(|| {
                let ids: Vec<&str> = visible.iter().map(|s| s.id.as_str()).collect();
                format!(
                    "no selectable text '{id}' on the {} screen right now (selectable: {})",
                    self.app.screen(),
                    ids.join(", ")
                )
            })
    }

    /// The whole text of the selectable widget `id` (see `select`).
    pub(crate) fn selectable_text(&mut self, id: &str) -> Result<String, String> {
        if self.is_field_only(id) {
            return self
                .field_view(id)
                .map(|f| f.value)
                .ok_or_else(|| format!("no text field '{id}'"));
        }
        self.selectable(id).map(|s| s.text)
    }

    /// The selectable widget `id` as the last frame drew it (the cache while it is selected, else a fresh frame).
    fn selectable_cached(&mut self, id: &str) -> Option<SelectableInfo> {
        match self.sel_cache.as_ref().filter(|c| c.id == id) {
            Some(c) => Some(c.clone()),
            None => self
                .selectable(id)
                .ok()
                .or_else(|| self.field_view(id).map(|f| f.view)),
        }
    }

    /// Gestures on the runtime's own regions: a long press on selectable text selects the word under the
    /// finger and holding on extends it; a handle moves one end of the selection. True if anything changed.
    fn selection_gesture(&mut self, region_id: &str, event: GestureEvent) -> bool {
        // Touch points become byte offsets with this app's font, not the approximate fallback.
        let _text = crate::text::enter(&self.text);
        let (kind, id) = match region_id.split_once(':') {
            Some((k, id)) => (k, id.to_string()),
            None => return false,
        };
        let field = kind.starts_with(region::FIELD_PREFIX.trim_end_matches('.'));
        match (kind, event) {
            ("rustcanvas.sel.native", GestureEvent::LongPress { x, y }) => {
                self.selection = None;
                self.reading = Some((id, x, y));
                self.reading_at = None;
                true
            }
            ("rustcanvas.sel.text", GestureEvent::LongPress { x, y }) => {
                let Some(info) = self.selectable(&id).ok() else {
                    return false;
                };
                let word = crate::text::word_at(&info.text, info.point_index(x, y));
                if word.is_empty() {
                    return false;
                }
                self.selection = Some(Selection {
                    id,
                    text: info.text.clone(),
                    anchor: word.start,
                    focus: word.end,
                });
                self.collapse_caret();
                self.sel_cache = Some(info);
                self.sel_drag = Some(SelDrag::Hold(word));
                true
            }
            ("rustcanvas.fld.text", GestureEvent::LongPress { x, y }) => {
                let Some(info) = self.field_view(&id) else {
                    return false;
                };
                // A long press focuses the field; on a word it selects it, elsewhere it puts the caret there and shows the menu.
                let at = info.view.point_index(x, y);
                let word = crate::text::word_at(&info.value, at);
                let (anchor, focus, menu) = if word.is_empty() {
                    (at, at, true)
                } else {
                    (word.start, word.end, false)
                };
                self.focus = Some(info.id.clone());
                self.selection = None;
                self.caret = Some(Caret {
                    id: info.id.clone(),
                    anchor,
                    focus,
                    from: info.view.lines.first().map_or(0, |l| l.start),
                    menu,
                    len: info.value.len(),
                });
                self.sel_cache = Some(info.view);
                self.sel_drag = Some(SelDrag::Hold(word));
                true
            }
            ("rustcanvas.sel.text" | "rustcanvas.fld.text", GestureEvent::HoldMove { x, y }) => {
                let (Some(SelDrag::Hold(word)), Some(info)) =
                    (self.sel_drag.clone(), self.selectable_cached(&id))
                else {
                    return false;
                };
                if word.is_empty() {
                    return false;
                }
                let at = info.point_index(x, y);
                let (anchor, focus) = if at < word.start {
                    (word.end, at)
                } else if at > word.end {
                    (word.start, at)
                } else {
                    (word.start, word.end)
                };
                self.move_selection(&id, anchor, focus)
            }
            ("rustcanvas.sel.text" | "rustcanvas.fld.text", GestureEvent::HoldEnd { .. })
            | (_, GestureEvent::DragEnd { .. }) => self.sel_drag.take().is_some(),
            (
                "rustcanvas.sel.start"
                | "rustcanvas.sel.end"
                | "rustcanvas.fld.start"
                | "rustcanvas.fld.end",
                GestureEvent::DragStart { x, y },
            ) => {
                let (Some(range), Some(info)) =
                    (self.current_range(&id, field), self.selectable_cached(&id))
                else {
                    return false;
                };
                let (fixed, moving) = if kind.ends_with("start") {
                    (range.end, range.start)
                } else {
                    (range.start, range.end)
                };
                let caret = info.caret_point(moving);
                self.sel_drag = Some(SelDrag::Handle {
                    fixed,
                    off: (caret.0 - x, caret.1 - y),
                });
                true
            }
            (
                "rustcanvas.sel.start"
                | "rustcanvas.sel.end"
                | "rustcanvas.fld.start"
                | "rustcanvas.fld.end",
                GestureEvent::DragMove { x, y, .. },
            ) => {
                let (Some(SelDrag::Handle { fixed, off }), Some(info)) =
                    (self.sel_drag.clone(), self.selectable_cached(&id))
                else {
                    return false;
                };
                let at = info.point_index(x + off.0, y + off.1);
                self.move_selection(&id, fixed, at)
            }
            _ => false,
        }
    }

    /// The selected bytes of widget `id`: a selectable text's selection, or (`field`) a field's range.
    fn current_range(&self, id: &str, field: bool) -> Option<Range<usize>> {
        if field {
            self.caret
                .as_ref()
                .filter(|c| c.id == id && !c.is_collapsed())
                .map(Caret::range)
        } else {
            self.selection
                .as_ref()
                .filter(|s| s.id == id)
                .map(Selection::range)
        }
    }

    /// Sets the selection (or a field's range) of widget `id` to `anchor..focus` unless that is empty (a selection never shrinks to nothing).
    fn move_selection(&mut self, id: &str, anchor: usize, focus: usize) -> bool {
        if let Some(c) = self
            .caret
            .as_mut()
            .filter(|c| c.id == id && self.selection.is_none())
        {
            if anchor == focus || (c.anchor, c.focus) == (anchor, focus) {
                return false;
            }
            (c.anchor, c.focus, c.menu) = (anchor, focus, false);
            return true;
        }
        match &mut self.selection {
            Some(sel)
                if sel.id == id
                    && anchor != focus
                    && (sel.anchor, sel.focus) != (anchor, focus) =>
            {
                (sel.anchor, sel.focus) = (anchor, focus);
                true
            }
            _ => false,
        }
    }

    /// What the bubble's buttons do (also `perform Selection:Copy` / `Selection:SelectAll`).
    pub(crate) fn selection_op(&mut self, op: SelOp) -> bool {
        if self.selection.is_none() && self.caret.is_some() {
            return self.field_op(op);
        }
        match op {
            SelOp::Copy => {
                let Some(sel) = self.selection.take() else {
                    return false;
                };
                let mut cx = self.cx();
                cx.copy(sel.selected());
                cx.announce("Copied");
                self.end_cx(cx);
                true
            }
            SelOp::SelectAll => match &mut self.selection {
                Some(sel) => {
                    (sel.anchor, sel.focus) = (0, sel.text.len());
                    true
                }
                None => false,
            },
            SelOp::Cut | SelOp::Paste => false,
        }
    }

    /// Makes this app's text engine the current one on this thread while the guard lives: what `SelectableInfo::
    /// point_index` / `caret_point` need to measure with the app's font when called outside a frame (tests, agents).
    pub fn text_scope(&self) -> crate::text::Scope {
        crate::text::enter(&self.text)
    }

    pub fn viewport(&self) -> Rect {
        Rect::new(0.0, 0.0, self.width, self.height)
    }
}

/// One call of the native-view channel (`native.props` / `native.cmd` / `native.destroy`): the same
/// envelope as every other plugin call, with the view id and the payload in the json.
pub(crate) fn native_call(ns: &str, op: &str, args: &Value) -> crate::plugin::PluginCall {
    crate::plugin::PluginCall {
        ns: ns.to_string(),
        op: op.to_string(),
        token: 0,
        json: args.to_string(),
        bytes: Vec::new(),
    }
}

/// Drops the hits a live interactive native slot covers: the host's view is above the canvas, so the
/// view keeps the touch and the tap could never arrive. A hit that only partly overlaps stays
/// (it is still reachable beside the view).
fn drop_covered_hits<A>(natives: &[NativeInfo], hits: &mut Vec<Hit<A>>) {
    let covers = |n: &NativeInfo, r: &Rect| {
        n.live
            && n.interactive
            && r.w > 0.0
            && r.h > 0.0
            && crate::geom::Rect::contains(&n.visible, r.x + r.w / 2.0, r.y + r.h / 2.0)
            && n.visible
                .intersect(r)
                .is_some_and(|c| (c.w - r.w).abs() < 0.01 && (c.h - r.h).abs() < 0.01)
    };
    hits.retain(|h| !natives.iter().any(|n| covers(n, &h.rect)));
}

/// The finger's speed (points per ms) over the recent samples up to the release at (`x`, `y`).
fn release_speed(samples: &[(u64, f32, f32)], now: u64, x: f32, y: f32) -> (f32, f32) {
    let Some(first) = samples.first() else {
        return (0.0, 0.0);
    };
    let dt = now.saturating_sub(first.0) as f32;
    if dt < 1.0 {
        return (0.0, 0.0);
    }
    (
        ((x - first.1) / dt).clamp(-FLING_MAX, FLING_MAX),
        ((y - first.2) / dt).clamp(-FLING_MAX, FLING_MAX),
    )
}

pub fn swipe_direction(start: (f32, f32), end: (f32, f32), min: f32) -> Option<Dir> {
    let (dx, dy) = (end.0 - start.0, end.1 - start.1);
    if dx.abs() < min && dy.abs() < min {
        return None;
    }
    Some(if dx.abs() > dy.abs() {
        if dx > 0.0 {
            Dir::Right
        } else {
            Dir::Left
        }
    } else if dy > 0.0 {
        Dir::Down
    } else {
        Dir::Up
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ButtonKind, Rect};

    /// A tiny app used to test the engine itself.
    struct Probe {
        taps: u32,
        swipes: Vec<Dir>,
    }

    impl App for Probe {
        type Action = u32;
        fn new(_: &Env) -> Self {
            Probe {
                taps: 0,
                swipes: vec![],
            }
        }
        fn view(&self, ui: &mut Ui<u32>) {
            ui.button(
                Rect::new(100.0, 100.0, 100.0, 50.0),
                "Tap me",
                ButtonKind::Primary,
                7,
            );
        }
        fn update(&mut self, a: u32, cx: &mut Cx) {
            self.taps += a;
            cx.animate(300.0);
        }
        fn action_id(a: &u32) -> String {
            format!("Tap:{a}")
        }
        fn parse_action(id: &str) -> Option<u32> {
            id.strip_prefix("Tap:")?.parse().ok()
        }
        fn handles_swipes() -> bool {
            true
        }
        fn on_swipe(&mut self, d: Dir, _: &mut Cx) -> bool {
            self.swipes.push(d);
            true
        }
    }

    fn rt() -> Runtime<Probe> {
        let mut r = Runtime::<Probe>::new("");
        r.resize(300.0, 600.0, Insets::default());
        r.clock.set(1000);
        r
    }

    #[test]
    fn tap_fires_only_when_released_on_the_same_widget() {
        let mut r = rt();
        r.pointer(Phase::Down, 150.0, 120.0);
        r.pointer(Phase::Up, 150.0, 120.0);
        assert_eq!(r.app.taps, 7);
        r.pointer(Phase::Down, 150.0, 120.0);
        r.pointer(Phase::Up, 150.0, 400.0); // slid off the button
        assert_eq!(r.app.taps, 7);
    }

    #[test]
    fn swipes_start_on_empty_space_and_respect_the_threshold() {
        let mut r = rt();
        r.pointer(Phase::Down, 50.0, 400.0);
        r.pointer(Phase::Up, 55.0, 402.0); // too short
        r.pointer(Phase::Down, 50.0, 400.0);
        r.pointer(Phase::Up, 150.0, 405.0);
        r.pointer(Phase::Down, 150.0, 400.0);
        r.pointer(Phase::Up, 140.0, 300.0);
        // Starting on the button is a drag of a widget, not a swipe.
        r.pointer(Phase::Down, 150.0, 120.0);
        r.pointer(Phase::Up, 150.0, 300.0);
        assert_eq!(r.app.swipes, vec![Dir::Right, Dir::Up]);
    }

    #[test]
    fn animation_runs_on_rust_clock_and_settle_finishes_it() {
        let mut r = rt();
        assert!(!r.is_animating());
        r.dispatch(1);
        assert!(r.is_animating());
        r.clock.skip(299);
        assert!(r.is_animating());
        r.clock.skip(2);
        assert!(!r.is_animating());
    }

    /// Declares its next frame from `view`, with a horizon far shorter than a stall of the main thread.
    struct Mover;

    impl App for Mover {
        type Action = u32;
        fn new(_: &Env) -> Self {
            Mover
        }
        fn view(&self, ui: &mut Ui<u32>) {
            ui.animate_until(ui.now + 40);
        }
        fn update(&mut self, _: u32, _: &mut Cx) {}
        fn action_id(a: &u32) -> String {
            a.to_string()
        }
        fn parse_action(id: &str) -> Option<u32> {
            id.parse().ok()
        }
    }

    #[test]
    fn a_host_that_stalls_past_the_horizon_still_owes_the_app_a_frame() {
        let mut r = Runtime::<Mover>::new("");
        r.resize(300.0, 600.0, Insets::default());
        r.clock.set(1000);
        r.frame();
        for stall in [0, 41, 150, 3_000, 600_000] {
            r.clock.skip(stall);
            assert!(r.wants_frame(), "stalled {stall} ms: asked before the draw");
            r.frame();
            assert!(r.wants_frame(), "stalled {stall} ms: asked after the draw");
        }
        // A tween that ran out unseen still gets its end state painted, then the host may sleep.
        let mut r = rt();
        r.frame();
        r.dispatch(1);
        r.clock.skip(5_000);
        assert!(!r.is_animating(), "on the app clock it is over");
        assert!(r.wants_frame(), "but its end was never painted");
        r.frame();
        assert!(!r.wants_frame());
    }

    #[test]
    fn describe_lists_actions_and_swipes_and_perform_refuses_unknown_ones() {
        let mut r = rt();
        let d: serde_json::Value = serde_json::from_str(&r.describe()).unwrap();
        let ids: Vec<&str> = d["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            [
                "Tap:7",
                "Swipe:Up",
                "Swipe:Down",
                "Swipe:Left",
                "Swipe:Right"
            ]
        );
        assert_eq!(d["actions"][0]["label"], "Tap me");
        let bad: serde_json::Value = serde_json::from_str(&r.perform("Tap:8")).unwrap();
        assert_eq!(bad["ok"], false);
        assert_eq!(bad["available"][0], "Tap:7");
        let good: serde_json::Value = serde_json::from_str(&r.perform("Tap:7")).unwrap();
        assert_eq!(good["ok"], true);
        assert_eq!(r.app.taps, 7);
    }

    /// A list of 40 rows of 50 pt in a 400 pt viewport at y = 100 (max offset 1600).
    struct ListApp {
        built: std::cell::Cell<usize>,
        taps: Vec<u32>,
    }

    impl App for ListApp {
        type Action = u32;
        fn new(_: &Env) -> Self {
            ListApp {
                built: Default::default(),
                taps: vec![],
            }
        }
        fn view(&self, ui: &mut Ui<u32>) {
            self.built.set(0);
            ui.list(
                "l",
                Rect::new(0.0, 100.0, 300.0, 400.0),
                50.0,
                40,
                |ui, i, r| {
                    self.built.set(self.built.get() + 1);
                    ui.button(
                        r.inset(2.0),
                        &format!("Row {i}"),
                        ButtonKind::Secondary,
                        i as u32,
                    );
                },
            );
        }
        fn update(&mut self, a: u32, _: &mut Cx) {
            self.taps.push(a);
        }
        fn action_id(a: &u32) -> String {
            format!("Row:{a}")
        }
        fn parse_action(id: &str) -> Option<u32> {
            id.strip_prefix("Row:")?.parse().ok()
        }
    }

    fn list_rt() -> Runtime<ListApp> {
        let mut r = Runtime::<ListApp>::new("");
        r.resize(300.0, 600.0, Insets::default());
        r.clock.set(1000);
        r.frame();
        r
    }

    fn texts(r: &mut Runtime<ListApp>) -> Vec<String> {
        let d: serde_json::Value = serde_json::from_str(&r.describe()).unwrap();
        d["texts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn a_list_only_builds_the_rows_that_are_visible() {
        let mut r = list_rt();
        r.frame();
        assert_eq!(r.app.built.get(), 8, "400 / 50 rows, not 40");
        r.scroll_to("l", 125.0);
        r.frame();
        assert_eq!(r.app.built.get(), 9, "a row is partly cut at both ends");
    }

    #[test]
    fn dragging_scrolls_by_the_finger_distance_and_is_not_a_tap() {
        let mut r = list_rt();
        r.pointer(Phase::Down, 150.0, 300.0); // on a row button
        r.pointer(Phase::Move, 150.0, 280.0);
        assert!(
            r.pressed().is_none(),
            "the press look goes away once it scrolls"
        );
        r.pointer(Phase::Move, 150.0, 200.0);
        r.pointer(Phase::Up, 150.0, 200.0); // same instant: no fling
        assert_eq!(r.scroll_offset("l"), 100.0);
        assert!(r.app.taps.is_empty());
        assert!(!r.is_animating());
    }

    #[test]
    fn a_drag_with_only_down_and_up_still_scrolls() {
        let mut r = list_rt();
        r.pointer(Phase::Down, 150.0, 400.0);
        r.pointer(Phase::Up, 150.0, 250.0);
        assert_eq!(r.scroll_offset("l"), 150.0);
        assert!(r.app.taps.is_empty());
    }

    #[test]
    fn small_movement_is_still_a_tap_and_taps_land_on_scrolled_rows() {
        let mut r = list_rt();
        r.scroll_to("l", 200.0);
        r.pointer(Phase::Down, 150.0, 130.0); // content y 230 = row 4
        r.pointer(Phase::Move, 152.0, 133.0);
        r.pointer(Phase::Up, 152.0, 133.0);
        assert_eq!(r.app.taps, vec![4]);
    }

    #[test]
    fn clipped_rows_are_neither_visible_nor_tappable() {
        let mut r = list_rt();
        r.scroll_to("l", 125.0);
        let t = texts(&mut r);
        assert!(
            !t.contains(&"Row 0".to_string()) && !t.contains(&"Row 1".to_string()),
            "{t:?}"
        );
        assert!(
            t.contains(&"Row 2".to_string()),
            "partly visible still counts"
        );
        // The strip above the list (y < 100) shows a row's top half in the content, but not on screen.
        r.pointer(Phase::Down, 150.0, 90.0);
        r.pointer(Phase::Up, 150.0, 90.0);
        assert!(r.app.taps.is_empty());
        let d: serde_json::Value = serde_json::from_str(&r.describe()).unwrap();
        assert_eq!(d["scrolls"][0]["offset"], 125.0);
        assert_eq!(d["scrolls"][0]["max_offset"], 1600.0);
        assert_eq!(d["scrolls"][0]["content_height"], 2000.0);
        let ids: Vec<&str> = d["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["id"].as_str().unwrap())
            .collect();
        assert!(!ids.contains(&"Row:0") && ids.contains(&"Row:2"));
    }

    #[test]
    fn scrolling_is_clamped_and_agents_can_jump() {
        let mut r = list_rt();
        r.pointer(Phase::Down, 150.0, 200.0);
        r.pointer(Phase::Move, 150.0, 400.0); // pulls past the top (rubber band)
        r.pointer(Phase::Up, 150.0, 400.0);
        assert!(
            r.scroll_offset("l") < 0.0,
            "it bounces back instead of snapping"
        );
        r.settle();
        r.frame();
        assert_eq!(r.scroll_offset("l"), 0.0);
        let reply: serde_json::Value =
            serde_json::from_str(&r.run_command("scroll l bottom")).unwrap();
        assert_eq!(reply["offset"], 1600.0);
        r.run_command("scroll l by -100");
        assert_eq!(r.scroll_offset("l"), 1500.0);
        r.run_command("scroll l 999999");
        assert_eq!(r.scroll_offset("l"), 1600.0);
        assert_eq!(texts(&mut r).last().unwrap(), "Row 39");
        let bad: serde_json::Value = serde_json::from_str(&r.run_command("scroll nope 3")).unwrap();
        assert_eq!(bad["areas"][0], "l");
    }

    #[test]
    fn a_fast_release_flings_and_decays_on_the_rust_clock() {
        let mut r = list_rt();
        r.pointer(Phase::Down, 150.0, 400.0);
        r.clock.set(1010);
        r.pointer(Phase::Move, 150.0, 360.0);
        r.clock.set(1040);
        // 2 pt/ms upward. It coasts v / FLING_K ~= 1000 pt, so it rests inside the 1600 pt range; a faster
        // release (the old 4 pt/ms) overshoots the end now that FLING_K is the iOS rate (0.002002, was 0.003).
        r.pointer(Phase::Move, 150.0, 320.0);
        r.pointer(Phase::Up, 150.0, 320.0);
        let at_release = r.scroll_offset("l");
        assert_eq!(at_release, 80.0);
        assert!(r.is_animating());
        r.clock.set(1140);
        r.frame();
        let mid = r.scroll_offset("l");
        assert!(mid > at_release + 100.0, "still coasting: {mid}");
        r.clock.skip(60_000);
        r.frame();
        let end = r.scroll_offset("l");
        assert!(
            end > mid && end < 1600.0,
            "came to rest before the end: {end}"
        );
        assert!(!r.is_animating());
        assert_eq!(r.scroll_offset("l"), end, "rest is stable");
    }

    #[test]
    fn a_fling_into_the_edge_stops_there() {
        let mut r = list_rt();
        r.scroll_to("l", 1500.0);
        r.pointer(Phase::Down, 150.0, 400.0);
        r.clock.set(1010);
        r.pointer(Phase::Move, 150.0, 350.0);
        r.clock.set(1020);
        r.pointer(Phase::Move, 150.0, 300.0);
        r.pointer(Phase::Up, 150.0, 300.0);
        r.clock.skip(60_000);
        r.frame();
        assert_eq!(r.scroll_offset("l"), 1600.0);
        assert!(!r.is_animating());
    }

    #[test]
    fn touching_a_coasting_list_stops_it_without_tapping() {
        let mut r = list_rt();
        r.pointer(Phase::Down, 150.0, 400.0);
        r.clock.set(1010);
        r.pointer(Phase::Move, 150.0, 360.0);
        r.clock.set(1020);
        r.pointer(Phase::Move, 150.0, 320.0);
        r.pointer(Phase::Up, 150.0, 320.0);
        r.clock.set(1100);
        r.frame();
        let before = r.scroll_offset("l");
        r.pointer(Phase::Down, 150.0, 300.0);
        r.pointer(Phase::Up, 150.0, 300.0);
        r.clock.skip(60_000);
        r.frame();
        assert_eq!(
            r.scroll_offset("l"),
            before,
            "it stopped where it was touched"
        );
        assert!(r.app.taps.is_empty());
        assert!(!r.is_animating());
    }

    /// Drags the list's finger from `y0` to `y1` over 20 ms (two moves), then lifts: the release
    /// speed is (y0 - y1) / 20 points per ms in offset direction.
    fn flick(r: &mut Runtime<ListApp>, y0: f32, y1: f32) {
        let t = r.now();
        r.pointer(Phase::Down, 150.0, y0);
        r.clock.set(t + 10);
        r.pointer(Phase::Move, 150.0, (y0 + y1) / 2.0);
        r.clock.set(t + 20);
        r.pointer(Phase::Move, 150.0, y1);
        r.pointer(Phase::Up, 150.0, y1);
    }

    #[test]
    fn pulling_past_the_top_resists_and_release_springs_back_on_the_rust_clock() {
        let mut r = list_rt();
        r.pointer(Phase::Down, 150.0, 200.0);
        r.pointer(Phase::Move, 150.0, 300.0); // 100 pt of finger
        let pulled = r.scroll_offset("l");
        assert!(pulled < -30.0 && pulled > -100.0, "resists: {pulled}");
        r.pointer(Phase::Move, 150.0, 500.0); // 300 pt of finger
        assert!(
            r.scroll_offset("l") > -400.0 && r.scroll_offset("l") < pulled,
            "keeps giving, ever less"
        );
        // What is drawn agrees: the first row sits below the list's top edge by the pull.
        let f = r.frame();
        assert!((f.scrolls[0].offset - r.scroll_offset("l")).abs() < 1e-3);
        let first = f.hits.iter().find(|h| h.action() == Some(&0)).unwrap();
        assert!((first.rect.y - (100.0 - r.scroll_offset("l") + 2.0)).abs() < 1e-3);
        r.pointer(Phase::Up, 150.0, 500.0);
        assert!(r.is_animating());
        let start = r.scroll_offset("l");
        r.clock.skip(100);
        let mid = r.scroll_offset("l");
        assert!(
            mid < 0.0 && mid > start,
            "on its way back: {start} -> {mid}"
        );
        r.clock.skip(1000);
        r.frame();
        assert_eq!(r.scroll_offset("l"), 0.0);
        assert!(!r.is_animating());
    }

    #[test]
    fn a_fling_into_the_end_overshoots_a_little_and_settles_exactly_on_it() {
        let mut r = list_rt();
        r.scroll_to("l", 1500.0);
        flick(&mut r, 400.0, 320.0); // 4 pt/ms toward the end
        let mut peak = 0.0f32;
        for _ in 0..200 {
            r.clock.skip(8);
            r.frame();
            peak = peak.max(r.scroll_offset("l"));
        }
        assert!(
            peak > 1600.0 + 5.0 && peak < 1600.0 + 120.0,
            "bounced past the end by {}",
            peak - 1600.0
        );
        assert_eq!(r.scroll_offset("l"), 1600.0);
        assert!(!r.is_animating());
    }

    #[test]
    fn the_bounce_is_the_same_whatever_the_frame_rate() {
        let run = |step: u64| {
            let mut r = list_rt();
            r.scroll_to("l", 1500.0);
            flick(&mut r, 400.0, 320.0);
            let t0 = r.now();
            let mut samples = Vec::new();
            for target in [40u64, 120, 240, 400, 600] {
                while r.now() - t0 < target {
                    r.clock.skip(step);
                    r.frame();
                }
                samples.push((r.now() - t0, r.scroll_offset("l")));
            }
            samples
        };
        let (a, b) = (run(8), run(1));
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.0, y.0);
            assert!((x.1 - y.1).abs() < 0.01, "{x:?} vs {y:?}");
        }
        assert_eq!(a.last().unwrap().1, 1600.0);
    }

    #[test]
    fn touching_a_bouncing_list_catches_it_where_it_is() {
        let mut r = list_rt();
        r.pointer(Phase::Down, 150.0, 200.0);
        r.pointer(Phase::Move, 150.0, 400.0);
        r.pointer(Phase::Up, 150.0, 400.0);
        r.clock.skip(60);
        r.frame();
        let held = r.scroll_offset("l");
        assert!(held < 0.0);
        r.pointer(Phase::Down, 150.0, 300.0);
        assert_eq!(r.scroll_offset("l"), held, "no jump when the finger lands");
        r.pointer(Phase::Up, 150.0, 300.0);
        assert!(r.app.taps.is_empty(), "catching it is not a tap");
    }

    #[test]
    fn a_cancelled_pull_still_springs_back() {
        let mut r = list_rt();
        r.pointer(Phase::Down, 150.0, 200.0);
        r.pointer(Phase::Move, 150.0, 400.0);
        assert!(r.pointer(Phase::Cancel, 0.0, 0.0));
        assert!(r.is_animating());
        r.clock.skip(1000);
        r.frame();
        assert_eq!(r.scroll_offset("l"), 0.0);
    }

    #[test]
    fn wheel_scrolls_the_area_under_the_pointer_and_clamps_without_bouncing() {
        let mut r = list_rt();
        assert!(r.wheel(150.0, 300.0, 0.0, 120.0));
        assert_eq!(r.scroll_offset("l"), 120.0);
        assert!(!r.wheel(150.0, 50.0, 0.0, 120.0), "outside the list");
        assert_eq!(r.scroll_offset("l"), 120.0);
        assert!(
            !r.wheel(150.0, 300.0, 50.0, 0.0),
            "a vertical list ignores sideways wheel"
        );
        r.wheel(150.0, 300.0, 0.0, -5000.0);
        assert_eq!(r.scroll_offset("l"), 0.0);
        assert!(!r.wheel(150.0, 300.0, 0.0, -10.0), "already at the top");
        assert!(!r.is_animating());
        let reply: serde_json::Value =
            serde_json::from_str(&r.run_command("wheel 150 300 0 60")).unwrap();
        assert_eq!(
            (reply["ok"].clone(), reply["changed"].clone()),
            (true.into(), true.into())
        );
        assert_eq!(r.scroll_offset("l"), 60.0);
    }

    /// A 300 pt wide strip of ten 60 pt chips (content 600, max offset 300) over a vertical list.
    struct StripApp {
        taps: Vec<u32>,
    }

    impl App for StripApp {
        type Action = u32;
        fn new(_: &Env) -> Self {
            StripApp { taps: vec![] }
        }
        fn view(&self, ui: &mut Ui<u32>) {
            ui.list(
                "page",
                Rect::new(0.0, 0.0, 300.0, 600.0),
                100.0,
                20,
                |ui, i, r| {
                    if i == 1 {
                        ui.hscroll_area("strip", Rect::new(r.x, r.y, r.w, 50.0), 600.0, |ui, c| {
                            for k in 0..10 {
                                ui.button(
                                    Rect::new(c.x + k as f32 * 60.0, c.y, 56.0, 50.0),
                                    &format!("Chip {k}"),
                                    ButtonKind::Secondary,
                                    100 + k,
                                );
                            }
                        });
                    }
                },
            );
        }
        fn update(&mut self, a: u32, _: &mut Cx) {
            self.taps.push(a);
        }
        fn action_id(a: &u32) -> String {
            format!("T:{a}")
        }
        fn parse_action(id: &str) -> Option<u32> {
            id.strip_prefix("T:")?.parse().ok()
        }
    }

    fn strip_rt() -> Runtime<StripApp> {
        let mut r = Runtime::<StripApp>::new("");
        r.resize(300.0, 600.0, Insets::default());
        r.clock.set(1000);
        r.frame();
        r
    }

    #[test]
    fn a_horizontal_area_scrolls_sideways_and_hit_tests_where_it_draws() {
        let mut r = strip_rt();
        let f = r.frame();
        let strip = f.scrolls.iter().find(|s| s.id == "strip").unwrap();
        assert_eq!(
            (
                strip.axis,
                strip.max_offset(),
                strip.viewport_len(),
                strip.content_len
            ),
            (Axis::Horizontal, 300.0, 300.0, 600.0)
        );
        r.pointer(Phase::Down, 250.0, 125.0); // on chip 4 (x 240..296)
        r.pointer(Phase::Move, 200.0, 126.0);
        r.pointer(Phase::Move, 100.0, 126.0);
        r.pointer(Phase::Up, 100.0, 126.0);
        assert_eq!(r.scroll_offset("strip"), 150.0);
        assert_eq!(
            r.scroll_offset("page"),
            0.0,
            "a sideways drag does not move the page"
        );
        assert!(r.app.taps.is_empty(), "a drag is not a tap");
        // Chip 4 (x 90..146 now, it was 240..296) is tappable there; the first chip is scrolled out.
        r.pointer(Phase::Down, 100.0, 125.0);
        r.pointer(Phase::Up, 100.0, 125.0);
        assert_eq!(r.app.taps, vec![104]);
        let ids: Vec<u32> = r
            .frame()
            .hits
            .iter()
            .filter_map(|h| h.action().copied())
            .filter(|a| *a >= 100)
            .collect();
        assert_eq!(
            ids,
            vec![102, 103, 104, 105, 106, 107],
            "chip 2 is half cut at the left edge, chips 0 1 8 9 are out of view"
        );
    }

    #[test]
    fn a_vertical_drag_on_a_horizontal_strip_scrolls_the_page_behind_it() {
        let mut r = strip_rt();
        r.pointer(Phase::Down, 150.0, 125.0);
        r.pointer(Phase::Move, 151.0, 80.0);
        r.pointer(Phase::Move, 152.0, 25.0);
        r.pointer(Phase::Up, 152.0, 25.0);
        assert_eq!(r.scroll_offset("page"), 100.0);
        assert_eq!(r.scroll_offset("strip"), 0.0);
    }

    #[test]
    fn a_horizontal_area_bounces_at_its_ends_and_takes_wheel_dx() {
        let mut r = strip_rt();
        r.pointer(Phase::Down, 100.0, 125.0);
        r.pointer(Phase::Move, 200.0, 125.0); // pulls the start edge right
        assert!(r.scroll_offset("strip") < -20.0);
        r.pointer(Phase::Up, 200.0, 125.0);
        r.clock.skip(1000);
        r.frame();
        assert_eq!(r.scroll_offset("strip"), 0.0);
        assert!(r.wheel(100.0, 125.0, 80.0, 0.0));
        assert_eq!(r.scroll_offset("strip"), 80.0);
        assert!(!r.wheel(100.0, 125.0, 0.0, 0.0));
        assert!(
            r.wheel(100.0, 125.0, 0.0, 70.0),
            "dy on a strip falls through to the page"
        );
        assert_eq!(
            (r.scroll_offset("strip"), r.scroll_offset("page")),
            (80.0, 70.0)
        );
        let d: serde_json::Value = serde_json::from_str(&r.describe()).unwrap();
        let strip = d["scrolls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == "strip")
            .unwrap()
            .clone();
        assert_eq!(
            (
                strip["axis"].clone(),
                strip["max_offset"].clone(),
                strip["content_size"].clone()
            ),
            ("horizontal".into(), 300.0.into(), 600.0.into())
        );
        assert!(strip.get("content_height").is_none());
    }

    // ---- the gesture arena ----------------------------------------------------------------------

    #[test]
    fn the_slop_is_a_straight_line_distance_and_the_host_density_rounds_it_to_whole_pixels() {
        let tap_after = |density: Option<f32>, dx: f32, dy: f32| {
            let mut r = list_rt();
            if let Some(d) = density {
                r.set_density(d);
            }
            r.pointer(Phase::Down, 100.0, 325.0);
            r.pointer(Phase::Move, 100.0 + dx, 325.0 + dy);
            r.pointer(Phase::Move, 100.0, 325.0); // back where it started
            r.pointer(Phase::Up, 100.0, 325.0);
            (r.app.taps.len(), r.scroll_offset("l"))
        };
        assert_eq!(
            tap_after(None, 0.0, 9.9).0,
            1,
            "inside the slop it is a tap"
        );
        assert_eq!(
            tap_after(None, 0.0, -10.1),
            (0, 0.0),
            "past it the list claims the touch (and is back at 0 when the finger returns)"
        );
        assert_eq!(
            tap_after(None, 7.0, 7.0).0,
            1,
            "9.9 pt along the diagonal is still a tap"
        );
        assert_eq!(
            tap_after(None, 8.0, 8.0).0,
            0,
            "11.3 pt along the diagonal is not: the slop is a distance, not a box"
        );
        let mut r = list_rt();
        assert_eq!(r.touch_slop(), 10.0);
        r.set_density(2.625);
        assert!(
            (r.touch_slop() - 27.0 / 2.625).abs() < 1e-5,
            "10 pt is 26.25 px: 27 whole pixels"
        );
        r.set_density(3.0);
        assert_eq!(r.touch_slop(), 10.0);
        r.set_density(f32::NAN);
        assert_eq!(r.touch_slop(), 10.0, "nonsense falls back to points");
        assert_eq!(
            tap_after(Some(2.625), 0.0, -10.2).0,
            1,
            "10.2 pt is inside the slop on a 2.625x screen"
        );
        assert_eq!(tap_after(Some(2.625), 0.0, -10.4).0, 0);
    }

    #[test]
    fn a_tap_on_a_button_in_a_scroll_area_and_a_swipe_from_it_each_have_one_winner() {
        let mut r = list_rt();
        // Tap: the button wins.
        r.pointer(Phase::Down, 150.0, 130.0);
        assert!(r.pressed().is_some(), "pressed while the finger is down");
        r.pointer(Phase::Up, 150.0, 130.0);
        assert_eq!((r.app.taps.clone(), r.scroll_offset("l")), (vec![0], 0.0));
        // Swipe from the very same button: the list wins, the button does not fire, and nothing is pressed.
        r.pointer(Phase::Down, 150.0, 130.0);
        r.pointer(Phase::Move, 150.0, 100.0);
        assert!(
            r.pressed().is_none(),
            "the press look goes as soon as the list claims the touch"
        );
        r.pointer(Phase::Move, 150.0, 60.0);
        assert_eq!(r.scroll_offset("l"), 70.0, "the list followed the finger");
        r.pointer(Phase::Up, 150.0, 130.0); // back over the button: still not a tap
        assert_eq!(
            r.app.taps,
            vec![0],
            "the second touch was a scroll, not a tap"
        );
    }

    #[test]
    fn the_first_area_to_claim_a_touch_keeps_it_even_if_the_finger_turns() {
        let mut r = strip_rt();
        r.pointer(Phase::Down, 250.0, 125.0); // on a chip, in the strip, in the page list
        r.pointer(Phase::Move, 200.0, 126.0); // sideways: the strip claims it
        r.pointer(Phase::Move, 200.0, 20.0); // now straight up
        r.pointer(Phase::Move, 150.0, -300.0);
        r.pointer(Phase::Up, 150.0, -300.0);
        assert_eq!(
            r.scroll_offset("page"),
            0.0,
            "the page did not get a share of it"
        );
        assert_eq!(
            r.scroll_offset("strip"),
            100.0,
            "the strip followed the x movement only"
        );
        assert!(r.app.taps.is_empty());
    }

    #[test]
    fn a_diagonal_drag_goes_to_the_axis_it_mostly_moves_on_and_a_tie_goes_to_the_vertical_one() {
        let run = |dx: f32, dy: f32| {
            let mut r = strip_rt();
            r.pointer(Phase::Down, 250.0, 125.0);
            r.pointer(Phase::Move, 250.0 - dx, 125.0 - dy);
            r.pointer(Phase::Up, 250.0 - dx, 125.0 - dy);
            (r.scroll_offset("strip"), r.scroll_offset("page"))
        };
        assert_eq!(run(60.0, 40.0), (60.0, 0.0));
        assert_eq!(run(40.0, 60.0), (0.0, 60.0));
        assert_eq!(run(50.0, 50.0), (0.0, 50.0));
    }

    /// A vertical list of 20 rows of 100 pt in a 300 x 400 area, each with a button on its left
    /// 100 pt and empty space on the right, in an app that handles swipes.
    struct SwipeList {
        taps: Vec<u32>,
        swipes: Vec<Dir>,
    }

    impl App for SwipeList {
        type Action = u32;
        fn new(_: &Env) -> Self {
            SwipeList {
                taps: vec![],
                swipes: vec![],
            }
        }
        fn view(&self, ui: &mut Ui<u32>) {
            ui.list(
                "l",
                Rect::new(0.0, 0.0, 300.0, 400.0),
                100.0,
                20,
                |ui, i, r| {
                    ui.button(
                        Rect::new(r.x, r.y + 10.0, 100.0, 80.0),
                        &format!("B{i}"),
                        ButtonKind::Secondary,
                        i as u32,
                    );
                },
            );
        }
        fn update(&mut self, a: u32, _: &mut Cx) {
            self.taps.push(a);
        }
        fn action_id(a: &u32) -> String {
            format!("B:{a}")
        }
        fn parse_action(id: &str) -> Option<u32> {
            id.strip_prefix("B:")?.parse().ok()
        }
        fn handles_swipes() -> bool {
            true
        }
        fn on_swipe(&mut self, d: Dir, _: &mut Cx) -> bool {
            self.swipes.push(d);
            true
        }
    }

    fn swipe_list() -> Runtime<SwipeList> {
        let mut r = Runtime::<SwipeList>::new("");
        r.resize(300.0, 600.0, Insets::default());
        r.clock.set(1000);
        r.frame();
        r
    }

    #[test]
    fn a_swipe_from_empty_space_is_the_apps_unless_an_area_can_scroll_that_way() {
        let mut r = swipe_list();
        // Sideways on empty space (x 200): nothing scrolls sideways, so the app's swipe claims it.
        r.pointer(Phase::Down, 250.0, 200.0);
        r.pointer(Phase::Move, 200.0, 202.0);
        r.pointer(Phase::Move, 100.0, 205.0);
        r.pointer(Phase::Up, 100.0, 205.0);
        assert_eq!(r.app.swipes, vec![Dir::Left]);
        // The claim is final: turning vertical afterwards does not scroll the list.
        r.pointer(Phase::Down, 250.0, 200.0);
        r.pointer(Phase::Move, 200.0, 200.0);
        r.pointer(Phase::Move, 200.0, 0.0);
        r.pointer(Phase::Up, 200.0, 0.0);
        assert_eq!(
            (r.scroll_offset("l"), r.app.swipes.clone()),
            (0.0, vec![Dir::Left, Dir::Up])
        );
        // Vertical on the same empty space scrolls the list and is not a swipe.
        r.pointer(Phase::Down, 250.0, 300.0);
        r.pointer(Phase::Move, 250.0, 250.0);
        r.pointer(Phase::Move, 250.0, 100.0);
        r.pointer(Phase::Up, 250.0, 100.0);
        assert_eq!((r.scroll_offset("l"), r.app.swipes.len()), (200.0, 2));
    }

    #[test]
    fn a_sideways_drag_that_starts_on_a_button_is_neither_a_swipe_nor_a_tap_once_it_leaves_the_button(
    ) {
        let mut r = swipe_list();
        r.pointer(Phase::Down, 50.0, 50.0);
        r.pointer(Phase::Move, 150.0, 52.0);
        r.pointer(Phase::Up, 250.0, 55.0);
        assert!(r.app.swipes.is_empty() && r.app.taps.is_empty());
        // A wobble of a few points beyond the slop that ends on the button is still its tap (nothing claimed it).
        r.pointer(Phase::Down, 30.0, 50.0);
        r.pointer(Phase::Move, 60.0, 52.0);
        r.pointer(Phase::Up, 60.0, 52.0);
        assert_eq!(r.app.taps, vec![0]);
    }

    #[test]
    fn a_touch_that_never_ended_is_finished_by_the_next_one() {
        let mut r = list_rt();
        r.pointer(Phase::Down, 150.0, 200.0);
        r.pointer(Phase::Move, 150.0, 350.0); // pulls past the top ...
        r.pointer(Phase::Down, 40.0, 450.0); // ... and the host lost the Up
        assert!(r.is_animating(), "the pulled list springs back");
        r.pointer(Phase::Up, 40.0, 450.0);
        r.clock.skip(1000);
        r.frame();
        assert_eq!(r.scroll_offset("l"), 0.0);
    }

    // ---- long press and drag regions in the arena ---------------------------------------------------

    /// Regions on a 300 x 600 screen, in registration order (the later one is on top where they overlap):
    /// `row` (a `hit_long`: tap 1, long 101) at (0,0,300,100); `under` (LONG_PRESS gesture) at (0,200,300,100)
    /// then `over_tap` (a `hit_long`: tap 2, long 102) inside it at (0,200,150,100); a `hit_long` (tap 3,
    /// long 103) at (0,320,300,100) then `over` (LONG_PRESS gesture) inside it at (150,320,150,100); a
    /// scroll area `s` (0,440,300,100, content 300) with `drag_in` (DRAG, 40x40) inside and `drag_out`
    /// (DRAG, 300x140) around it; `grab` (GRAB) at (0,560,40,40).
    struct Arena {
        acts: Vec<u32>,
        events: Vec<(String, GestureEvent)>,
    }

    impl App for Arena {
        type Action = u32;
        fn new(_: &Env) -> Self {
            Arena {
                acts: vec![],
                events: vec![],
            }
        }
        fn view(&self, ui: &mut Ui<u32>) {
            ui.hit_long(Rect::new(0.0, 0.0, 300.0, 100.0), 1, 101);
            ui.gesture(
                "under",
                Rect::new(0.0, 200.0, 300.0, 100.0),
                Kinds::LONG_PRESS,
            );
            ui.hit_long(Rect::new(0.0, 200.0, 150.0, 100.0), 2, 102);
            ui.hit_long(Rect::new(0.0, 320.0, 300.0, 100.0), 3, 103);
            ui.gesture(
                "over",
                Rect::new(150.0, 320.0, 150.0, 100.0),
                Kinds::LONG_PRESS,
            );
            ui.gesture("drag_out", Rect::new(0.0, 430.0, 300.0, 140.0), Kinds::DRAG);
            ui.hscroll_area("s", Rect::new(0.0, 440.0, 300.0, 100.0), 600.0, |ui, c| {
                ui.gesture("drag_in", Rect::new(c.x, c.y, 40.0, 40.0), Kinds::DRAG);
            });
            ui.gesture("grab", Rect::new(0.0, 560.0, 40.0, 40.0), Kinds::GRAB);
        }
        fn update(&mut self, a: u32, _: &mut Cx) {
            self.acts.push(a);
        }
        fn on_gesture(&mut self, id: &str, e: GestureEvent, _: &mut Cx) -> bool {
            self.events.push((id.to_string(), e));
            true
        }
        fn action_id(a: &u32) -> String {
            format!("A:{a}")
        }
        fn parse_action(id: &str) -> Option<u32> {
            id.strip_prefix("A:")?.parse().ok()
        }
    }

    fn arena() -> Runtime<Arena> {
        let mut r = Runtime::<Arena>::new("");
        r.resize(300.0, 600.0, Insets::default());
        r.clock.set(1000);
        r.frame();
        r
    }

    fn medium_haptics<A: App>(r: &mut Runtime<A>) -> usize {
        r.plugin::<crate::plugin::Haptics>()
            .unwrap()
            .played
            .iter()
            .filter(|h| **h == Haptic::Medium)
            .count()
    }

    #[test]
    fn a_long_press_is_due_at_exactly_down_plus_500_ms_and_fires_once() {
        let mut r = arena();
        r.pointer(Phase::Down, 150.0, 50.0);
        assert_eq!(
            r.busy_until, 1501,
            "hosts tick frames until the frame that polls it"
        );
        r.clock.set(1499);
        r.frame();
        assert!(r.app.acts.is_empty());
        r.clock.set(1500);
        r.frame();
        r.frame();
        r.pointer(Phase::Move, 151.0, 50.0);
        r.clock.set(9000);
        r.frame();
        r.pointer(Phase::Up, 151.0, 50.0);
        assert_eq!(
            (r.app.acts.clone(), r.long_presses, medium_haptics(&mut r)),
            (vec![101], 1, 1),
            "once, no tap, one medium haptic"
        );
    }

    #[test]
    fn leaving_the_slop_kills_the_long_press_for_good_even_if_the_finger_comes_back() {
        let mut r = arena();
        r.pointer(Phase::Down, 150.0, 50.0);
        r.clock.set(1100);
        r.pointer(Phase::Move, 150.0, 62.0); // 12 pt: nothing scrolls here, the sequence stays open
        r.pointer(Phase::Move, 150.0, 50.0); // back where it started
        r.clock.set(1700);
        r.frame();
        r.pointer(Phase::Up, 150.0, 50.0);
        assert_eq!(
            (r.app.acts.clone(), r.long_presses),
            (vec![1], 0),
            "it ends as the tap an open sequence is"
        );
    }

    #[test]
    fn the_innermost_long_press_region_wins_whatever_kind_it_is() {
        let mut r = arena();
        // A hit_long registered after a gesture region on top of it: the hit's action.
        r.pointer(Phase::Down, 50.0, 250.0);
        r.clock.set(1500);
        r.frame();
        r.pointer(Phase::Up, 50.0, 250.0);
        assert_eq!((r.app.acts.clone(), r.app.events.len()), (vec![102], 0));
        // Outside the hit, the gesture region under it.
        r.clock.set(2000);
        r.pointer(Phase::Down, 250.0, 250.0);
        r.clock.set(2500);
        r.frame();
        r.pointer(Phase::Up, 250.0, 250.0);
        assert!(
            matches!(r.app.events.as_slice(), [(id, GestureEvent::LongPress { x, y }), (_, GestureEvent::HoldEnd { .. })] if id == "under" && (*x, *y) == (250.0, 250.0))
        );
        // A gesture region registered after a hit_long, on top of it: the region.
        r.clock.set(3000);
        r.pointer(Phase::Down, 200.0, 370.0);
        r.clock.set(3500);
        r.frame();
        r.pointer(Phase::Up, 200.0, 370.0);
        assert!(
            matches!(r.app.events.get(2), Some((id, GestureEvent::LongPress { .. })) if id == "over"),
            "{:?}",
            r.app.events
        );
        assert_eq!(
            r.app.acts,
            vec![102],
            "the hit_long below it did not fire, nor did its tap"
        );
        // Beside the region, the hit_long.
        r.clock.set(4000);
        r.pointer(Phase::Down, 50.0, 370.0);
        r.clock.set(4500);
        r.frame();
        r.pointer(Phase::Up, 50.0, 370.0);
        assert_eq!(r.app.acts, vec![102, 103]);
    }

    #[test]
    fn a_drag_region_and_a_scroll_area_compete_by_nesting() {
        let mut r = arena();
        // `drag_in` (40 x 40) is inside the area `s`: it is the innermost, so it claims the move.
        r.pointer(Phase::Down, 20.0, 460.0);
        r.pointer(Phase::Move, 20.0, 440.0);
        r.pointer(Phase::Move, 20.0, 400.0);
        r.pointer(Phase::Up, 20.0, 400.0);
        assert!(
            matches!(r.app.events.first(), Some((id, GestureEvent::DragStart { .. })) if id == "drag_in")
        );
        // Past `drag_in`, still in `s` and inside the bigger `drag_out`: `s` (smaller) scrolls on its axis ...
        r.app.events.clear();
        r.pointer(Phase::Down, 250.0, 500.0);
        r.pointer(Phase::Move, 200.0, 502.0);
        r.pointer(Phase::Move, 150.0, 502.0);
        r.pointer(Phase::Up, 150.0, 502.0);
        assert!(r.app.events.is_empty(), "{:?}", r.app.events);
        assert_eq!(r.scroll_offset("s"), 100.0);
        // ... and on the axis it cannot scroll, the region around it claims the move.
        r.pointer(Phase::Down, 250.0, 500.0);
        r.pointer(Phase::Move, 250.0, 480.0);
        r.pointer(Phase::Move, 250.0, 430.0);
        r.pointer(Phase::Up, 250.0, 430.0);
        assert!(
            matches!(r.app.events.first(), Some((id, GestureEvent::DragStart { .. })) if id == "drag_out"),
            "{:?}",
            r.app.events
        );
    }

    #[test]
    fn a_grab_region_claims_at_touch_down_and_a_long_press_candidate_dies_with_the_drag() {
        let mut r = arena();
        r.pointer(Phase::Down, 20.0, 580.0);
        assert!(
            matches!(r.app.events.as_slice(), [(id, GestureEvent::DragStart { .. })] if id == "grab")
        );
        r.clock.set(2000);
        r.frame();
        r.pointer(Phase::Up, 20.0, 580.0);
        assert_eq!(r.long_presses, 0);
        assert!(matches!(
            r.app.events.last(),
            Some((_, GestureEvent::DragEnd { .. }))
        ));
    }

    /// A drawing surface (GRAB, the whole screen) with a button on it, and a button that lies under the surface.
    struct Paper(Vec<String>);

    impl App for Paper {
        type Action = u32;
        fn new(_: &Env) -> Self {
            Paper(vec![])
        }
        fn view(&self, ui: &mut Ui<u32>) {
            ui.hit(Rect::new(0.0, 0.0, 50.0, 50.0), 1);
            ui.gesture("paper", ui.viewport, Kinds::GRAB);
            ui.hit(Rect::new(100.0, 100.0, 50.0, 50.0), 2);
        }
        fn update(&mut self, a: u32, _: &mut Cx) {
            self.0.push(format!("tap {a}"));
        }
        fn on_gesture(&mut self, _: &str, e: GestureEvent, _: &mut Cx) -> bool {
            self.0.push(match e {
                GestureEvent::DragStart { .. } => "start".into(),
                GestureEvent::DragEnd { .. } => "end".into(),
                _ => return true,
            });
            true
        }
        fn action_id(a: &u32) -> String {
            format!("A:{a}")
        }
        fn parse_action(id: &str) -> Option<u32> {
            id.strip_prefix("A:")?.parse().ok()
        }
    }

    #[test]
    fn a_button_on_top_of_a_grab_region_keeps_its_touch() {
        let mut r = Runtime::<Paper>::new("");
        r.resize(300.0, 600.0, Insets::default());
        r.pointer(Phase::Down, 125.0, 125.0);
        r.pointer(Phase::Up, 125.0, 125.0);
        assert_eq!(r.app.0, ["tap 2"]);
        r.app.0.clear();
        // sliding off the button is no stroke either
        r.pointer(Phase::Down, 125.0, 125.0);
        r.pointer(Phase::Move, 200.0, 300.0);
        r.pointer(Phase::Up, 200.0, 300.0);
        assert!(r.app.0.is_empty(), "{:?}", r.app.0);
        // beside it, and over a button that was drawn before the region, the region grabs
        for (x, y) in [(200.0, 300.0), (25.0, 25.0)] {
            r.pointer(Phase::Down, x, y);
            r.pointer(Phase::Up, x, y);
        }
        assert_eq!(r.app.0, ["start", "end", "start", "end"]);
    }

    #[test]
    fn a_touch_that_never_ended_ends_its_hold_when_the_next_one_goes_down() {
        let mut r = arena();
        r.pointer(Phase::Down, 250.0, 250.0);
        r.clock.set(1500);
        r.frame();
        r.pointer(Phase::Down, 150.0, 50.0); // the host lost the Up
        let kinds: Vec<&str> = r
            .app
            .events
            .iter()
            .map(|(_, e)| {
                if matches!(e, GestureEvent::LongPress { .. }) {
                    "press"
                } else {
                    "end"
                }
            })
            .collect();
        assert_eq!(kinds, ["press", "end"]);
        r.pointer(Phase::Up, 150.0, 50.0);
        assert_eq!(r.app.acts, vec![1], "the new touch is its own tap");
    }

    #[test]
    fn describe_lists_the_long_press_actions_and_the_gesture_regions() {
        let mut r = arena();
        let d: serde_json::Value = serde_json::from_str(&r.describe()).unwrap();
        let via: Vec<&str> = d["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["via"] == "long_press")
            .map(|a| a["id"].as_str().unwrap())
            .collect();
        assert_eq!(via, ["A:101", "A:102", "A:103"]);
        let ids: Vec<&str> = d["gestures"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["under", "over", "drag_out", "drag_in", "grab"]);
        assert_eq!(
            d["gestures"][4]["kinds"],
            serde_json::json!(["drag", "grab"])
        );
        let bad: serde_json::Value = serde_json::from_str(&r.perform("A:101")).unwrap();
        assert_eq!(bad["ok"], true, "a long action is available to `do`");
    }
}

//! rustcanvas: write the whole app in Rust. State, layout, input, animation and drawing live here; each
//! platform host is ONE canvas view that reports its size, forwards pointer events and paints
//! the draw commands. Agents and tests drive the same app through a semantic JSON API.
//!
//! ```ignore
//! struct Counter { n: i64 }
//! impl rustcanvas::App for Counter { /* new, view, update, action_id, parse_action */ }
//! rustcanvas::host!(Counter);              // in the app's cdylib crate: generates the UniFFI surface
//! fn main() { rustcanvas::cli::run::<Counter>() }   // src/bin/reflex.rs: headless CLI
//! ```
pub mod a11y;
pub mod agent;
pub mod anim;
pub mod app;
pub mod cli;
pub mod draw;
pub mod field;
pub mod geom;
pub mod gesture;
pub mod layout;
pub mod native;
pub mod native_text;
pub mod nav;
pub mod plugin;
#[cfg(feature = "render")]
pub mod render;
pub mod runtime;
pub mod select;
pub mod text;
pub mod theme;
pub mod ui;

pub use a11y::{A11yNode, Live, Role};
pub use app::{App, Cx, Env};
pub use draw::{
    host_images, Argb, AtlasAsset, Dir, DrawCmd, Edit, ImageAsset, Input, Key, Phase, ReturnKey,
    TextAlign,
};
pub use field::{InputTraits, NativeField};
pub use geom::{Edges, Insets, Rect, Stack};
pub use gesture::{BackDrag, GestureEvent, Kinds, PinchPhase, EDGE_BACK_W};
pub use native::{NativeInfo, NativeSlot, Touch, Widget};
pub use native_text::{NativeText, TextRun};
pub use nav::Nav;
pub use plugin::{Haptic, Mailbox, NativeDecl, Plugin, PluginCall, PluginEvent, Plugins, Requires};
pub use runtime::{Editor, Runtime};
pub use select::{Caret, SelOp, SelectableInfo, Selection};
pub use text::{FontSource, TextEngine};
pub use ui::{AreaStyle, Axis, ButtonKind, FieldStyle, PathOpts, SpriteOpts, Target, Ui};

/// Generates the Swift/Kotlin API for an `App` through UniFFI. Use once, in the app's cdylib crate
/// (which needs `uniffi` as a dependency). Hosts get `UiApp` plus the draw/input types.
#[macro_export]
macro_rules! host {
    ($app:ty) => {
        ::uniffi::setup_scaffolding!();

        /// Generated host surface. Kept in a module so the app's own names never collide with it.
        #[allow(dead_code)]
        pub mod rustcanvas_host {
            use super::*;

            #[derive(Clone, Copy, Debug, Default, PartialEq, ::uniffi::Record)]
            pub struct Insets {
                pub top: f32,
                pub left: f32,
                pub bottom: f32,
                pub right: f32,
            }

            /// What the host needs to know after an event or a frame, in one call (a foreign call costs about
            /// 0.5 ms on a low-end Android phone, so hosts ask once instead of three times per frame).
            #[derive(Clone, Copy, Debug, PartialEq, Eq, ::uniffi::Record)]
            pub struct HostStatus {
                /// Something moves: keep requesting frames.
                pub animating: bool,
                /// A text field has focus: show the soft keyboard.
                pub keyboard: bool,
                /// Moves when the focused field's text or selection changed: read `UiApp::editor` again.
                pub editor_rev: u32,
                /// The Return key to show on that keyboard.
                pub return_key: HostReturnKey,
                /// Dark theme: match the system bars.
                pub dark: bool,
                /// The app can go back: intercept the system back press (`UiApp::back`).
                pub back: bool,
                /// Plugin calls wait for the host: call `UiApp::take_calls` once. Zero on idle frames, so
                /// the plugin channel costs no extra foreign call.
                pub calls: u32,
                /// Moves when `Cx::put_image` / `remove_image` ran: call `UiApp::images_changed`.
                pub images_rev: u32,
            }

            /// The focused text field for the platform's input method. Offsets are UTF-16 units, as in `NSString` and
            /// Java strings; `sel_start == sel_end` is a caret.
            #[derive(Clone, Debug, PartialEq, Eq, ::uniffi::Record)]
            pub struct HostEditor {
                pub field: String,
                pub text: String,
                pub sel_start: u32,
                pub sel_end: u32,
            }

            /// A text field the host shows as a platform text view above the canvas (`UiApp::text_fields`), in
            /// points: the field (`x, y, w, h`; the text starts `pad_x, pad_y` inside) and the part on screen (`v*`).
            #[derive(Clone, Debug, PartialEq, ::uniffi::Record)]
            pub struct HostField {
                pub id: String,
                pub text: String,
                pub label: String,
                pub x: f32,
                pub y: f32,
                pub w: f32,
                pub h: f32,
                pub vx: f32,
                pub vy: f32,
                pub vw: f32,
                pub vh: f32,
                pub pad_x: f32,
                pub pad_y: f32,
                pub size: f32,
                pub line_h: f32,
                pub color: u32,
                pub accent: u32,
                pub multiline: bool,
                /// False: let touches through to the canvas.
                pub interactive: bool,
                pub autocorrect: bool,
                pub capitalize: bool,
                pub smart_punctuation: bool,
            }

            /// One painted piece of the block being selected in (`UiApp::native_text`); `x` is its left edge.
            #[derive(Clone, Debug, PartialEq, ::uniffi::Record)]
            pub struct HostRun {
                pub text: String,
                pub x: f32,
                pub y: f32,
                pub w: f32,
                pub h: f32,
                pub size: f32,
                pub bold: bool,
                pub mono: bool,
                pub color: u32,
                pub line: u32,
                /// What stands before it in copied text.
                pub join: String,
            }

            /// The block a long press picked, for the host's text view: its place and the part on screen (`v*`),
            /// its runs in reading order, and where the press was from its top left (`at_x, at_y`).
            #[derive(Clone, Debug, PartialEq, ::uniffi::Record)]
            pub struct HostText {
                pub id: String,
                pub x: f32,
                pub y: f32,
                pub w: f32,
                pub h: f32,
                pub vx: f32,
                pub vy: f32,
                pub vw: f32,
                pub vh: f32,
                pub at_x: f32,
                pub at_y: f32,
                pub accent: u32,
                pub runs: Vec<HostRun>,
            }

            /// How a thread of the app wakes the host (`UiApp::set_waker`).
            #[::uniffi::export(callback_interface)]
            pub trait HostWaker: Send + Sync {
                /// Called on any thread: ask the main thread to repaint, do not call `UiApp` from here.
                fn wake(&self);
            }

            /// A plugin call, app to platform (see `rustcanvas::plugin`). `json` holds the arguments; `token` is
            /// non-zero when the app waits for a `reply` / `fail` event carrying it.
            #[derive(Clone, Debug, PartialEq, ::uniffi::Record)]
            pub struct PluginCall {
                pub ns: String,
                pub op: String,
                pub token: u64,
                pub json: String,
                pub bytes: Vec<u8>,
            }

            /// A plugin event, platform to app: an answer to a call or something that happened on its own.
            #[derive(Clone, Debug, PartialEq, ::uniffi::Record)]
            pub struct PluginEvent {
                pub ns: String,
                pub name: String,
                pub json: String,
                pub bytes: Vec<u8>,
            }

            /// A native half the host has linked (`UiApp::register_native`).
            #[derive(Clone, Debug, PartialEq, Eq, ::uniffi::Record)]
            pub struct NativeDecl {
                pub ns: String,
                pub api: u32,
            }

            #[derive(Clone, Copy, Debug, PartialEq, Eq, ::uniffi::Enum)]
            pub enum TextAlign {
                Center,
                Left,
                Right,
            }

            #[derive(Clone, Debug, PartialEq, ::uniffi::Record)]
            pub struct ImageAsset {
                pub name: String,
                pub png: Vec<u8>,
            }

            #[derive(Clone, Debug, PartialEq, ::uniffi::Enum)]
            pub enum DrawCmd {
                RoundRect {
                    x: f32,
                    y: f32,
                    w: f32,
                    h: f32,
                    radius: f32,
                    color: u32,
                },
                Text {
                    text: String,
                    x: f32,
                    y: f32,
                    w: f32,
                    h: f32,
                    size: f32,
                    bold: bool,
                    color: u32,
                    align: TextAlign,
                },
                Image {
                    name: String,
                    x: f32,
                    y: f32,
                    w: f32,
                    h: f32,
                    tint: u32,
                },
                /// An image in its own colors: crop `src` (pixels x, y, w, h; empty = whole image), flip, then
                /// rotate `rot` radians clockwise around (`px`, `py`) (fractions of the rect), `tint` multiplies.
                Sprite {
                    name: String,
                    x: f32,
                    y: f32,
                    w: f32,
                    h: f32,
                    src: Option<Vec<f32>>,
                    rot: f32,
                    px: f32,
                    py: f32,
                    flip_x: bool,
                    flip_y: bool,
                    tint: u32,
                },
                /// A line with round caps, `width` points thick.
                Line {
                    x1: f32,
                    y1: f32,
                    x2: f32,
                    y2: f32,
                    width: f32,
                    color: u32,
                },
                /// A polygon / polyline: `points` is x, y, x, y, ... Fill the inside with `fill` (non-zero winding), then
                /// stroke with `stroke`, round joins and caps; `closed` also strokes last to first. Alpha 0 = skip.
                Path {
                    points: Vec<f32>,
                    closed: bool,
                    fill: u32,
                    stroke: u32,
                    width: f32,
                },
                /// Clip everything up to the matching `PopClip` to this rect (they nest).
                PushClip {
                    x: f32,
                    y: f32,
                    w: f32,
                    h: f32,
                },
                PopClip,
                /// Blur what was painted before this command inside the rounded rect (`blur` = Gaussian sigma,
                /// points), then paint `tint` and a 1 pt `edge` rim (alpha 0 = none) over it. A host that cannot blur paints `fallback` instead.
                Backdrop {
                    x: f32,
                    y: f32,
                    w: f32,
                    h: f32,
                    radius: f32,
                    blur: f32,
                    tint: u32,
                    edge: u32,
                    fallback: u32,
                },
                /// A native view (`Ui::native`): put the real view at this rect, above everything the commands
                /// paint (the commands before it already drew the placeholder). Slots come last in `scene()`, in
                /// z-order. `vx..vh` is the part the user can see (scroll clips intersected; empty = hidden).
                /// Not live = hide the view (an outgoing screen); not interactive = the canvas keeps the touches.
                Native {
                    id: String,
                    ns: String,
                    kind: String,
                    x: f32,
                    y: f32,
                    w: f32,
                    h: f32,
                    vx: f32,
                    vy: f32,
                    vw: f32,
                    vh: f32,
                    radius: f32,
                    alpha: f32,
                    live: bool,
                    interactive: bool,
                },
            }

            /// Non-text keys the host forwards with `UiApp::key`.
            #[derive(Clone, Copy, Debug, PartialEq, Eq, ::uniffi::Enum)]
            pub enum HostKey {
                Backspace,
                Enter,
            }

            /// The Return key the soft keyboard shows (`UIReturnKeyType`).
            #[derive(Clone, Copy, Debug, PartialEq, Eq, ::uniffi::Enum)]
            pub enum HostReturnKey {
                Return,
                Done,
                Search,
            }

            #[derive(Clone, Copy, Debug, PartialEq, Eq, ::uniffi::Enum)]
            pub enum PointerPhase {
                Down,
                Move,
                Up,
                Cancel,
            }

            #[derive(Clone, Copy, Debug, PartialEq, Eq, ::uniffi::Enum)]
            pub enum A11yRole {
                Button,
                Switch,
                Checkbox,
                Text,
                TextField,
                ScrollArea,
                /// A native view (`Ui::native`): the real view speaks for itself, so the host's
                /// accessibility overlay skips this node (it is for agents and tests).
                Native,
            }

            /// How urgently a screen reader speaks a live region.
            #[derive(Clone, Copy, Debug, PartialEq, Eq, ::uniffi::Enum)]
            pub enum A11yLive {
                Polite,
                Assertive,
            }

            /// One accessibility element (see `UiApp::accessibility`). Rect is in view points.
            #[derive(Clone, Debug, PartialEq, ::uniffi::Record)]
            pub struct A11yNode {
                pub role: A11yRole,
                pub label: String,
                pub x: f32,
                pub y: f32,
                pub w: f32,
                pub h: f32,
                pub enabled: bool,
                pub focused: bool,
                pub checked: Option<bool>,
                pub selected: Option<bool>,
                /// Text field content.
                pub value: Option<String>,
                /// Id to `perform` for buttons, switches and fields (`Focus:<field>`).
                pub action: Option<String>,
                /// Scroll areas: id, position and range, for `run_command("scroll <id> by <dy>")`.
                pub id: Option<String>,
                pub offset: Option<f32>,
                pub max_offset: Option<f32>,
                /// Live region: the host marks the element so the screen reader speaks changes of its label
                /// (the runtime also announces them through the `a11y` plugin).
                pub live: Option<A11yLive>,
                /// A selectable text (`Ui::selectable_paragraph`): a host may offer "Select text" / Copy.
                pub selectable: bool,
            }

            /// The app. The host creates one, feeds it size and pointer events, and paints `scene()`.
            #[derive(::uniffi::Object)]
            pub struct UiApp {
                rt: ::std::sync::Mutex<$crate::Runtime<$app>>,
            }

            fn rustcanvas_cmd(c: $crate::DrawCmd) -> DrawCmd {
                match c {
                    $crate::DrawCmd::RoundRect {
                        x,
                        y,
                        w,
                        h,
                        radius,
                        color,
                    } => DrawCmd::RoundRect {
                        x,
                        y,
                        w,
                        h,
                        radius,
                        color,
                    },
                    $crate::DrawCmd::Text {
                        text,
                        x,
                        y,
                        w,
                        h,
                        size,
                        bold,
                        color,
                        align,
                    } => DrawCmd::Text {
                        text,
                        x,
                        y,
                        w,
                        h,
                        size,
                        bold,
                        color,
                        align: match align {
                            $crate::TextAlign::Center => TextAlign::Center,
                            $crate::TextAlign::Left => TextAlign::Left,
                            $crate::TextAlign::Right => TextAlign::Right,
                        },
                    },
                    $crate::DrawCmd::Image {
                        name,
                        x,
                        y,
                        w,
                        h,
                        tint,
                    } => DrawCmd::Image {
                        name,
                        x,
                        y,
                        w,
                        h,
                        tint,
                    },
                    $crate::DrawCmd::Sprite {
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
                    } => DrawCmd::Sprite {
                        name,
                        x,
                        y,
                        w,
                        h,
                        src: src.map(|s| s.to_vec()),
                        rot,
                        px,
                        py,
                        flip_x,
                        flip_y,
                        tint,
                    },
                    $crate::DrawCmd::Line {
                        x1,
                        y1,
                        x2,
                        y2,
                        width,
                        color,
                    } => DrawCmd::Line {
                        x1,
                        y1,
                        x2,
                        y2,
                        width,
                        color,
                    },
                    $crate::DrawCmd::Path {
                        points,
                        closed,
                        fill,
                        stroke,
                        width,
                    } => DrawCmd::Path {
                        points: points.into_iter().flatten().collect(),
                        closed,
                        fill,
                        stroke,
                        width,
                    },
                    $crate::DrawCmd::PushClip { x, y, w, h } => DrawCmd::PushClip { x, y, w, h },
                    $crate::DrawCmd::PopClip => DrawCmd::PopClip,
                    $crate::DrawCmd::Backdrop {
                        x,
                        y,
                        w,
                        h,
                        radius,
                        blur,
                        tint,
                        edge,
                        fallback,
                    } => DrawCmd::Backdrop {
                        x,
                        y,
                        w,
                        h,
                        radius,
                        blur,
                        tint,
                        edge,
                        fallback,
                    },
                }
            }

            fn rustcanvas_slot(s: $crate::NativeSlot) -> DrawCmd {
                DrawCmd::Native {
                    id: s.id,
                    ns: s.ns,
                    kind: s.kind,
                    x: s.x,
                    y: s.y,
                    w: s.w,
                    h: s.h,
                    vx: s.vx,
                    vy: s.vy,
                    vw: s.vw,
                    vh: s.vh,
                    radius: s.radius,
                    alpha: s.alpha,
                    live: s.live,
                    interactive: s.interactive,
                }
            }

            #[::uniffi::export]
            impl UiApp {
                /// `data_dir` is a writable folder for saves ("" = in memory). It also hosts the agent inbox.
                #[uniffi::constructor]
                pub fn new(data_dir: String) -> Self {
                    Self {
                        rt: ::std::sync::Mutex::new($crate::Runtime::new(&data_dir)),
                    }
                }

                /// Call whenever the view's size or safe-area insets change.
                pub fn resize(&self, width: f32, height: f32, insets: Insets) {
                    self.rt.lock().unwrap().resize(
                        width,
                        height,
                        $crate::Insets {
                            top: insets.top,
                            left: insets.left,
                            bottom: insets.bottom,
                            right: insets.right,
                        },
                    );
                }

                /// The height (points) the soft keyboard covers at the bottom, 0 when hidden. Give
                /// `resize` the system insets without the keyboard and report it here instead, so content stays
                /// above the keyboard while a tab bar stays behind it.
                pub fn set_keyboard_height(&self, height: f32) {
                    self.rt.lock().unwrap().set_keyboard_height(height);
                }

                /// Gives Rust the font files the host draws text with (TTF/OTF bytes; `bold` falls back to
                /// `regular`), so wrapping and sizes use real glyph metrics. Call before the first `scene()`;
                /// false (and nothing changes) if the bytes are not a font. Without it, an app that does not
                /// embed a font via `App::fonts` measures text approximately.
                /// The bundled code font (`Ui::code`), when the app has one; without it hosts use the platform's monospace.
                pub fn set_mono_fonts(&self, regular: Vec<u8>, bold: Option<Vec<u8>>) -> bool {
                    self.rt.lock().unwrap().set_mono_fonts(regular, bold)
                }

                /// Images the app made at run time (`Cx::put_image`) since revision `since` (`HostStatus.images_rev`;
                /// 0 = all): decode and keep by name next to `images()`. An empty `png` = drop that name.
                pub fn images_changed(&self, since: u32) -> Vec<ImageAsset> {
                    self.rt
                        .lock()
                        .unwrap()
                        .images_since(since)
                        .into_iter()
                        .map(|(name, png)| ImageAsset { name, png })
                        .collect()
                }

                pub fn set_fonts(&self, regular: Vec<u8>, bold: Option<Vec<u8>>) -> bool {
                    self.rt
                        .lock()
                        .unwrap()
                        .set_fonts($crate::FontSource::from_vecs(regular, bold))
                }

                /// Forward a touch / mouse event in view coordinates. True if `scene()` changed.
                pub fn pointer(&self, phase: PointerPhase, x: f32, y: f32) -> bool {
                    let phase = match phase {
                        PointerPhase::Down => $crate::Phase::Down,
                        PointerPhase::Move => $crate::Phase::Move,
                        PointerPhase::Up => $crate::Phase::Up,
                        PointerPhase::Cancel => $crate::Phase::Cancel,
                    };
                    self.rt.lock().unwrap().pointer(phase, x, y)
                }

                /// Multi-touch: like `pointer`, for one finger of several. `id` is stable for a finger from its
                /// `Down` to its `Up` / `Cancel` (the first finger of a sequence is the one `pointer` would
                /// drive; `pointer` is `touch` with id 0). A second finger can start a pinch on a region the
                /// app registered with `Kinds::PINCH`; otherwise it is ignored. A host that never calls
                /// this keeps working with `pointer` alone.
                pub fn touch(&self, id: u32, phase: PointerPhase, x: f32, y: f32) -> bool {
                    let phase = match phase {
                        PointerPhase::Down => $crate::Phase::Down,
                        PointerPhase::Move => $crate::Phase::Move,
                        PointerPhase::Up => $crate::Phase::Up,
                        PointerPhase::Cancel => $crate::Phase::Cancel,
                    };
                    self.rt.lock().unwrap().touch(id, phase, x, y)
                }

                /// System back (Android back press, iOS edge swipe). True if the app went back; false
                /// when it has nothing to go back to, so the host lets the system handle the gesture.
                pub fn back(&self) -> bool {
                    self.rt.lock().unwrap().back()
                }

                /// Optional: the screen's device pixels per point (`UIScreen.scale`, Android `density`). The touch
                /// slop is then rounded up to whole device pixels; without it, it is 10 points.
                pub fn set_density(&self, pixels_per_point: f32) {
                    self.rt.lock().unwrap().set_density(pixels_per_point);
                }

                /// Mouse wheel / trackpad scroll at a point, in points toward the content's end (positive
                /// `dy` scrolls down, positive `dx` right). True if something scrolled.
                pub fn wheel(&self, x: f32, y: f32, dx: f32, dy: f32) -> bool {
                    self.rt.lock().unwrap().wheel(x, y, dx, dy)
                }

                /// Typed, pasted or IME-committed text for the focused text field. True if anything changed.
                pub fn text_input(&self, text: String) -> bool {
                    self.rt.lock().unwrap().text_input(&text)
                }

                /// Backspace / Enter for the focused text field. True if anything changed.
                pub fn key(&self, key: HostKey) -> bool {
                    self.rt.lock().unwrap().key(match key {
                        HostKey::Backspace => $crate::Key::Backspace,
                        HostKey::Enter => $crate::Key::Enter,
                    })
                }

                /// The focused field's text and selection, for the keyboard to compose in. None without focus.
                pub fn editor(&self) -> Option<HostEditor> {
                    let e = self.rt.lock().unwrap().editor()?;
                    Some(HostEditor {
                        sel_start: $crate::text::utf16_len(&e.text[..e.selection.start]),
                        sel_end: $crate::text::utf16_len(&e.text[..e.selection.end]),
                        field: e.field,
                        text: e.text,
                    })
                }

                /// The input method edited `edit.field`: its text and selection should now be these. True if anything
                /// changed; read `editor` afterwards, since the app may have kept something else.
                pub fn edit_text(&self, edit: HostEditor) -> bool {
                    let at = |utf16| $crate::text::byte_of_utf16(&edit.text, utf16);
                    let selection = at(edit.sel_start)..at(edit.sel_end);
                    self.rt
                        .lock()
                        .unwrap()
                        .edit_text(&edit.field, &edit.text, selection)
                }

                /// Lets the app's own threads (`Env::mailbox`) ask for a repaint. Call it once, at start.
                pub fn set_waker(&self, waker: Box<dyn HostWaker>) {
                    self.rt.lock().unwrap().set_waker(move || waker.wake());
                }

                /// True while a text field has focus: show the soft keyboard (and forward `text_input` / `key`).
                pub fn wants_keyboard(&self) -> bool {
                    self.rt.lock().unwrap().wants_keyboard()
                }

                /// Draw commands for the current frame, back to front. The frame's native views (`Ui::native`)
                /// follow as `DrawCmd::Native` entries, last, in z-order: one call, one frame build.
                pub fn scene(&self) -> Vec<DrawCmd> {
                    let (cmds, slots) = self.rt.lock().unwrap().scene();
                    cmds.into_iter()
                        .map(rustcanvas_cmd)
                        .chain(slots.into_iter().map(rustcanvas_slot))
                        .collect()
                }

                /// The host shows text fields as platform text views (`Runtime::set_native_fields`). Call once, at
                /// start, and read `text_fields` after every `scene()`.
                pub fn set_native_fields(&self, on: bool) {
                    self.rt.lock().unwrap().set_native_fields(on);
                }

                /// True: the focused field has a platform view that holds the keyboard.
                pub fn shows_native_fields(&self) -> bool {
                    self.rt.lock().unwrap().shows_native_fields()
                }

                /// The fields of the last `scene()` to show as platform views.
                pub fn text_fields(&self) -> Vec<HostField> {
                    self.rt
                        .lock()
                        .unwrap()
                        .native_fields()
                        .iter()
                        .map(|f| HostField {
                            id: f.id.clone(),
                            text: f.text.clone(),
                            label: f.label.clone(),
                            x: f.rect.x,
                            y: f.rect.y,
                            w: f.rect.w,
                            h: f.rect.h,
                            vx: f.visible.x,
                            vy: f.visible.y,
                            vw: f.visible.w,
                            vh: f.visible.h,
                            pad_x: f.pad_x,
                            pad_y: f.pad_y,
                            size: f.size,
                            line_h: f.line_h,
                            color: f.color,
                            accent: f.accent,
                            multiline: f.multiline,
                            interactive: f.interactive,
                            autocorrect: f.traits.autocorrect,
                            capitalize: f.traits.capitalize,
                            smart_punctuation: f.traits.smart_punctuation,
                        })
                        .collect()
                }

                /// The host selects in painted text with a platform view (`Runtime::set_native_text`). Call once, at
                /// start, and read `native_text` after every `scene()`.
                pub fn set_native_text(&self, on: bool) {
                    self.rt.lock().unwrap().set_native_text(on);
                }

                /// The block of the last `scene()` to show in a selectable text view.
                pub fn native_text(&self) -> Option<HostText> {
                    self.rt.lock().unwrap().native_text().map(|t| HostText {
                        id: t.id.clone(),
                        x: t.rect.x,
                        y: t.rect.y,
                        w: t.rect.w,
                        h: t.rect.h,
                        vx: t.visible.x,
                        vy: t.visible.y,
                        vw: t.visible.w,
                        vh: t.visible.h,
                        at_x: t.at.0,
                        at_y: t.at.1,
                        accent: t.accent,
                        runs: t
                            .runs
                            .iter()
                            .map(|r| HostRun {
                                text: r.text.clone(),
                                x: r.x,
                                y: r.y,
                                w: r.w,
                                h: r.h,
                                size: r.size,
                                bold: r.bold,
                                mono: r.mono,
                                color: r.color,
                                line: r.line,
                                join: r.join.clone(),
                            })
                            .collect(),
                    })
                }

                /// The selection is over: the canvas paints the block again. False if there was none.
                pub fn end_native_text(&self) -> bool {
                    self.rt.lock().unwrap().end_native_text()
                }

                /// A platform view took the keyboard: the field `id` has the focus. False if it is not on screen.
                pub fn focus_field(&self, id: &str) -> bool {
                    self.rt.lock().unwrap().focus_field(id)
                }

                /// A platform view gave the keyboard up. False if `id` did not have the focus.
                pub fn blur_field(&self, id: &str) -> bool {
                    self.rt.lock().unwrap().blur_field(id)
                }

                /// The accessibility tree of the current frame, in reading order. Overlay it with native
                /// elements; activate one with `perform(action)`, scroll with `run_command`.
                pub fn accessibility(&self) -> Vec<A11yNode> {
                    self.rt
                        .lock()
                        .unwrap()
                        .accessibility_now()
                        .into_iter()
                        .map(|n| A11yNode {
                            role: match n.role {
                                $crate::Role::Button => A11yRole::Button,
                                $crate::Role::Switch => A11yRole::Switch,
                                $crate::Role::Checkbox => A11yRole::Checkbox,
                                $crate::Role::Text => A11yRole::Text,
                                $crate::Role::TextField => A11yRole::TextField,
                                $crate::Role::ScrollArea => A11yRole::ScrollArea,
                                $crate::Role::Native => A11yRole::Native,
                            },
                            label: n.label,
                            x: n.rect.x,
                            y: n.rect.y,
                            w: n.rect.w,
                            h: n.rect.h,
                            enabled: n.enabled,
                            focused: n.focused,
                            checked: n.checked,
                            selected: n.selected,
                            value: n.value,
                            action: n.action,
                            id: n.id,
                            offset: n.offset,
                            max_offset: n.max_offset,
                            live: n.live.map(|l| match l {
                                $crate::Live::Polite => A11yLive::Polite,
                                $crate::Live::Assertive => A11yLive::Assertive,
                            }),
                            selectable: n.selectable,
                        })
                        .collect()
                }

                /// Bundled PNG images and atlases: decode once, keep by name (a sprite naming an atlas frame already
                /// arrives in `scene()` as its atlas's name plus the frame's `src`).
                pub fn images(&self) -> Vec<ImageAsset> {
                    $crate::host_images(
                        <$app as $crate::App>::images(),
                        <$app as $crate::App>::atlases(),
                    )
                    .into_iter()
                    .map(|i| ImageAsset {
                        name: i.name,
                        png: i.png,
                    })
                    .collect()
                }

                /// For the host's system bars.
                pub fn is_dark(&self) -> bool {
                    $crate::App::dark(&self.rt.lock().unwrap().app)
                }

                /// True while something moves: keep requesting frames until it turns false.
                pub fn is_animating(&self) -> bool {
                    self.rt.lock().unwrap().wants_frame()
                }

                /// `is_animating`, `wants_keyboard`, `is_dark` and "can go back" in one call.
                pub fn status(&self) -> HostStatus {
                    let mut rt = self.rt.lock().unwrap();
                    let animating = rt.wants_frame();
                    let keyboard = rt.wants_keyboard();
                    HostStatus {
                        animating,
                        keyboard,
                        images_rev: rt.images_rev(),
                        editor_rev: rt.editor_rev(),
                        return_key: match rt.return_key() {
                            $crate::ReturnKey::Return => HostReturnKey::Return,
                            $crate::ReturnKey::Done => HostReturnKey::Done,
                            $crate::ReturnKey::Search => HostReturnKey::Search,
                        },
                        dark: $crate::App::dark(&rt.app),
                        back: $crate::App::back(&rt.app).is_some(),
                        calls: rt.pending_calls() as u32,
                    }
                }

                /// The startup handshake of the plugin channel: the native halves this host linked. Call it
                /// once, before the first `scene()`. It switches the runtime to the queue transport (calls wait
                /// for `take_calls` instead of a headless fake answering). Returns one sentence per problem
                /// (missing native half, `api` mismatch, rustcanvas too old) for the host log; the error screen for
                /// a required plugin is drawn by Rust. A host that never calls it keeps the fakes.
                pub fn register_native(&self, decls: Vec<NativeDecl>) -> Vec<String> {
                    self.rt.lock().unwrap().register_native(
                        decls
                            .into_iter()
                            .map(|d| $crate::NativeDecl {
                                ns: d.ns,
                                api: d.api,
                            })
                            .collect(),
                    )
                }

                /// Every plugin call made since the last take, oldest first. Call it once per burst, only when
                /// `HostStatus.calls` is non-zero.
                pub fn take_calls(&self) -> Vec<PluginCall> {
                    self.rt
                        .lock()
                        .unwrap()
                        .take_calls()
                        .into_iter()
                        .map(|c| PluginCall {
                            ns: c.ns,
                            op: c.op,
                            token: c.token,
                            json: c.json,
                            bytes: c.bytes,
                        })
                        .collect()
                }

                /// Answers and spontaneous events from the native side, once per burst; any thread may call
                /// it. They reach the app at the next frame, so the host repaints after calling it.
                pub fn deliver(&self, events: Vec<PluginEvent>) {
                    self.rt.lock().unwrap().deliver(
                        events
                            .into_iter()
                            .map(|e| $crate::PluginEvent {
                                ns: e.ns,
                                name: e.name,
                                json: e.json,
                                bytes: e.bytes,
                            })
                            .collect(),
                    );
                }

                /// Debug aid for screenshots (`-autoplay N`).
                pub fn autoplay(&self, n: u32) {
                    self.rt.lock().unwrap().autoplay(n);
                }

                /// JSON: screen, dark, visible texts, available actions (id, label, rect), state.
                pub fn describe(&self) -> String {
                    self.rt.lock().unwrap().describe()
                }

                /// Performs an action by id. JSON: `{"ok":true,..}` or `{"ok":false,"error":..,"available":[..]}`.
                pub fn perform(&self, id: &str) -> String {
                    self.rt.lock().unwrap().perform(id)
                }

                /// One command: `ls`, `do <id>`, `swipe <dir>`, `tap x y`, `drag x1 y1 x2 y2`, `focus <field>`, `type <text>`, `key <name>`, `scroll <area> <offset>`, `a11y`, `wheel x y dx dy`, `back`.
                pub fn run_command(&self, line: String) -> String {
                    self.rt.lock().unwrap().run_command(&line)
                }

                /// Runs the agent inbox of a debug build; true = repaint. Release builds have no inbox (always false), and the reference hosts call this in debug builds only.
                pub fn agent_pump(&self) -> bool {
                    self.rt.lock().unwrap().pump()
                }
            }
        }
    };
}

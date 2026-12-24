//! The one trait an app implements. Everything else (layout helpers, input, animation clock,
//! hit-testing, agent API, host bindings) is the framework's job.
use crate::draw::{AtlasAsset, Dir, Edit, ImageAsset, Input};
use crate::gesture::{BackDrag, GestureEvent};
use crate::plugin::{Mailbox, PluginCall, PluginEvent, Plugins, Token};
use crate::text::FontSource;
use crate::ui::Ui;
use serde_json::Value;

/// Passed to `App::new`.
pub struct Env {
    /// Writable folder for settings and saves ("" = keep in memory). Also hosts the agent inbox.
    pub data_dir: String,
    /// Lets the app's own threads (a socket, a download) send it events: clone it into the thread and `post`.
    /// Each event reaches `App::on_host` at the next frame, and the host is woken to draw that frame.
    pub mailbox: Mailbox,
}

/// Passed to `App::update`: lets an action start an animation.
pub struct Cx {
    pub now: u64,
    pub(crate) busy_until: u64,
    /// Plugin calls made during this callback (see `plugin`), sent when it ends.
    pub(crate) calls: Vec<PluginCall>,
    pub(crate) next_token: Token,
    /// The app asked to drop the text field focus (see `dismiss_keyboard`).
    pub(crate) blur: bool,
    /// The app asked for a line break at the caret (see `insert_newline`).
    pub(crate) newline: bool,
    /// The field the app asked to focus (see `focus_field`).
    pub(crate) focus: Option<String>,
    /// Images put or removed during this callback (`put_image`), in order; empty bytes remove.
    pub(crate) images: Vec<(String, Vec<u8>)>,
    /// Scroll requests made during this callback (`scroll_to_end`, `scroll_by`), in order.
    pub(crate) scrolls: Vec<(String, ScrollRequest)>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum ScrollRequest {
    End,
    By(f32),
}

impl Cx {
    /// A context at time `now`, for calling `App::update` and friends outside a `Runtime`.
    pub fn new(now: u64) -> Self {
        Cx {
            now,
            busy_until: 0,
            calls: Vec::new(),
            scrolls: Vec::new(),
            next_token: 0,
            blur: false,
            newline: false,
            focus: None,
            images: Vec::new(),
        }
    }

    /// An image made while the app runs (a downloaded PNG, a rendered chart), drawn by name with `ui.sprite`
    /// or `ui.image` like a bundled one. Returns its size in pixels, `None` (and nothing changes) if the bytes are
    /// not a PNG. The same name again replaces it. Use names no bundled image has.
    pub fn put_image(&mut self, name: impl Into<String>, png: Vec<u8>) -> Option<(u32, u32)> {
        let size = crate::draw::png_size(&png)?;
        self.images.push((name.into(), png));
        Some(size)
    }

    /// Forgets a `put_image` image, so the host can free it.
    pub fn remove_image(&mut self, name: impl Into<String>) {
        self.images.push((name.into(), Vec::new()));
    }

    /// Something animates for the next `ms`: hosts keep drawing frames until then.
    pub fn animate(&mut self, ms: f32) {
        self.busy_until = self.busy_until.max(self.now + ms.ceil() as u64);
    }

    /// Jumps scroll area `id` to its end as the next frame lays it out (a chat after the user sends).
    pub fn scroll_to_end(&mut self, id: &str) {
        self.scrolls.push((id.to_string(), ScrollRequest::End));
    }

    /// Moves scroll area `id` by `dy` points without stopping a fling: call it with the height of rows just
    /// added above the visible ones (older messages loaded), so what is on screen stays put.
    pub fn scroll_by(&mut self, id: &str, dy: f32) {
        self.scrolls.push((id.to_string(), ScrollRequest::By(dy)));
    }

    /// Takes focus off the text field, which hides the soft keyboard (a single-line `TextField`
    /// does this on Return).
    pub fn dismiss_keyboard(&mut self) {
        self.blur = true;
    }

    /// Puts a line break at the caret of the focused field (a multi-line `TextField` or a
    /// `TextEditor` does this on Return). It arrives as an `App::on_edit`, so it needs `App::caret_editing`;
    /// without it nothing happens.
    pub fn insert_newline(&mut self) {
        self.newline = true;
    }

    /// Gives the text field `id` focus, so the soft keyboard opens (a `TextField` in a SwiftUI
    /// alert does this when the alert appears). The field may be one this very update puts on screen.
    pub fn focus_field(&mut self, id: &str) {
        self.focus = Some(id.to_string());
    }
}

pub trait App: Send + Sized + 'static {
    /// Everything a user can do. Carry data when needed (`Toggle(TaskId)`).
    type Action: Clone + PartialEq + Send + 'static;

    fn new(env: &Env) -> Self;

    /// Draw the whole screen. Called every frame, so keep it cheap and side-effect free.
    /// Register tappable regions with `ui.button(..)` / `ui.hit(..)`.
    fn view(&self, ui: &mut Ui<Self::Action>);

    /// Change state in response to an action (a tap, or an agent's `perform`).
    fn update(&mut self, action: Self::Action, cx: &mut Cx);

    /// Stable string id for an action: the contract with agents, tests and the CLI.
    fn action_id(action: &Self::Action) -> String;

    /// Inverse of `action_id`. Be lenient (case-insensitive) so agents can't trip on casing.
    fn parse_action(id: &str) -> Option<Self::Action>;

    /// Keyboard input for the focused text field `field` (the id given to `ui.text_field`).
    /// The app owns the text: apply it with `input.apply(&mut self.text)`, react to `Input::Submit`.
    /// Return true if anything changed.
    fn on_input(&mut self, _field: &str, _input: Input, _cx: &mut Cx) -> bool {
        false
    }

    /// Does this app edit its text fields at a caret? If true the runtime keeps a caret (or range) in the
    /// focused field: a tap moves it, a long press selects a word and shows Cut / Copy / Paste / Select All,
    /// and typed, deleted or pasted text arrives in `on_edit` with the range it replaces instead of
    /// `on_input`'s "append at the end" (`Input::Submit` still goes to `on_input`). If false (the default)
    /// the caret is always at the end and nothing below changes.
    fn caret_editing() -> bool {
        false
    }

    /// With `caret_editing`: replace `edit.range` of the focused field `field`'s value with `edit.text`
    /// (`edit.apply(&mut self.text)` does it). Return true if the value changed; the caret then moves
    /// after the new text.
    fn on_edit(&mut self, _field: &str, _edit: Edit, _cx: &mut Cx) -> bool {
        false
    }

    /// A swipe that started on empty space (not on a widget). Return true if it did something.
    fn on_swipe(&mut self, _dir: Dir, _cx: &mut Cx) -> bool {
        false
    }

    /// A gesture on a region the app registered with `ui.gesture(id, rect, kinds)`: a long press, its hold
    /// moves and end, or a drag (see `GestureEvent`). Return true if anything changed. A `hit_long`
    /// region does not come here: its long press runs the ordinary action.
    fn on_gesture(&mut self, _id: &str, _event: GestureEvent, _cx: &mut Cx) -> bool {
        false
    }

    /// Does this app react to swipes? If true, `describe()` lists `Swipe:<dir>` actions.
    fn handles_swipes() -> bool {
        false
    }

    /// Minimum finger travel, in points, for a swipe. Make it a user setting if you like.
    fn swipe_min(&self) -> f32 {
        20.0
    }

    /// What the system "back" does: Android's back press, the iOS edge swipe, the CLI's `back`.
    /// Return the action to run (usually a `Back` that pops a `Nav`), or None when there is nothing
    /// to go back to (Android then leaves the app). `do <id>` of this action is always allowed,
    /// even when no button for it is on screen.
    fn back(&self) -> Option<Self::Action> {
        None
    }

    /// The interactive swipe back: a finger that went down within `EDGE_BACK_W` of the left screen edge
    /// (while `back()` is Some) and moved right claims the touch and arrives here as `Update(p)`, then
    /// `Commit` or `Cancel` (see `BackDrag`). An app that draws a `Nav` forwards it, so the top screen
    /// follows the finger: `fn back_drag(&mut self, e: BackDrag, cx: &mut Cx) -> bool { self.nav.back_drag(e, cx) }`.
    /// Return true if something moved. The default changes nothing while dragging and, once the finger
    /// has travelled 60 pt, runs `back()` on release (what the iOS edge swipe always did), so an app
    /// that ignores this keeps working.
    fn back_drag(&mut self, event: BackDrag, cx: &mut Cx) -> bool {
        match (event, self.back()) {
            (BackDrag::Commit { .. }, Some(a)) => {
                self.update(a, cx);
                true
            }
            _ => false,
        }
    }

    /// Name of the current screen, for `describe()`.
    fn screen(&self) -> String {
        "Main".into()
    }

    /// Per-screen facts worth asserting on. This is what agents read instead of pixels.
    fn state(&self) -> Value {
        Value::Null
    }

    /// The Return key the soft keyboard shows while `field` has focus (`UIReturnKeyType`, SwiftUI `submitLabel`).
    fn return_key(&self, _field: &str) -> crate::ReturnKey {
        crate::ReturnKey::Return
    }

    /// What the keyboard may do with field `field`'s text, where the host shows it as a platform view
    /// (`Runtime::set_native_fields`). Say `InputTraits::PLAIN` for a secret, a path or code.
    fn input_traits(&self, _field: &str) -> crate::InputTraits {
        crate::InputTraits::default()
    }

    /// Dark theme? Drives `Theme` and the host's system bar style.
    fn dark(&self) -> bool {
        false
    }

    /// Bundled PNG icons, referenced by name from `ui.image` (a template: only the alpha, painted in one tint,
    /// so white on transparent) or `ui.sprite` (the image's own colors).
    fn images() -> Vec<ImageAsset> {
        Vec::new()
    }

    /// Bundled PNGs that hold many pictures each: every frame (a pixel rect of its atlas) is drawn by name with
    /// `ui.sprite("<frame name>", rect)`. The host decodes each atlas once. Frame names are global and win
    /// over an `images()` entry of the same name.
    fn atlases() -> Vec<AtlasAsset> {
        Vec::new()
    }

    /// The project's font files (TTF/OTF; rustcanvas embeds none), so layout wraps and sizes text with
    /// real glyph metrics instead of the approximate `GLYPH_WIDTH` per character:
    /// `Some(FontSource::new(include_bytes!("../assets/fonts/Inter-Regular.otf"), None))`.
    /// Headless runs (`reflex`, `cargo test`) also pick up `<crate>/assets/fonts` when this is `None`.
    /// The host must draw with the same font for pixels to match; see docs/reference.md "Text".
    fn fonts() -> Option<FontSource> {
        None
    }

    /// The plugins this app uses: `Plugins::builtin().with(my_crate::Battery::new())`. A static hook like
    /// `images()` so headless runs and tests see the same plugins as a device. See `plugin`.
    fn plugins() -> Plugins {
        Plugins::builtin()
    }

    /// An event from a plugin: the answer to a call (`reply` / `fail` with the call's token) or something
    /// the platform reports on its own. Return true if anything changed.
    fn on_host(&mut self, _event: PluginEvent, _cx: &mut Cx) -> bool {
        false
    }

    /// Called at the start of every frame with the app clock. For work that is due at a
    /// time (SwiftUI's `DispatchQueue.main.asyncAfter`): schedule it in an action with `cx.animate(ms)`, so
    /// hosts keep drawing until it is due, and run it here once `now` has passed.
    fn tick(&mut self, _now: u64, _cx: &mut Cx) {}

    /// Debug aid for screenshots: `-autoplay N` on iOS, `--ei autoplay N` on Android.
    fn autoplay(&mut self, _n: u32, _cx: &mut Cx) {}
}

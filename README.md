# RustCanvas

[![CI](https://github.com/trmquang93/rustcanvas/actions/workflows/ci.yml/badge.svg)](https://github.com/trmquang93/rustcanvas/actions/workflows/ci.yml)

**An app framework where AI agents do the development and humans only verify the shipped result.** Write the whole app
in Rust: state, layout, input, animation and drawing. Each platform host is **one canvas view** (about 120 lines of
Swift / Kotlin, no app logic). Think React Native's "write once", but the UI is drawn by Rust, so iOS and Android are
pixel-identical, and an agent can use the real UI through plain text and JSON, with no simulator, no screenshots to
interpret and no flaky waits.

## Goal

Make RustCanvas the best place for an agent to build, test and prove an app, so a human's only job is to look at the result.

- **Fast, exact feedback.** Tests are `cargo test` and run in microseconds, with no simulator.
- **The compiler checks the agent's work.** Types and the `Action` enum turn mistakes into compile errors.
- **The agent can verify itself.** `describe()` is built from the frame being drawn, so it cannot drift from the pixels.
- **The agent can prove it to a human.** `screenshot out.png` renders the frame to a PNG headlessly, to attach to each change (text comes from the same engine that laid the screen out, see Text).
- **Small, consistent API.** Easy for an agent to hold in context and to document in a skill.

Not a goal: matching Flutter's ecosystem (maps, payments, video). Platform features (haptics, clipboard, share) are plugins (see Plugins); a big native view is a plugin that provides a view kind, placed with `ui.native(..)` (see Native widgets).

## Agent-friendly by design

Most UI frameworks make an agent guess: it reads pixels, taps coordinates, sleeps and hopes. RustCanvas makes the UI a
semantic, deterministic API, because the same Rust code that draws the screen also describes it.

| An agent needs to | RustCanvas gives it |
|---|---|
| **See** the screen | `describe()` JSON: `screen`, visible `texts`, `actions` (id, label, rect), `fields`, `scrolls`, `nodes` (accessibility tree), `keyboard`, app `state`. It is built from the frame being drawn, so it cannot disagree with the pixels, and anything clipped or scrolled out of view is left out. |
| **Act** | `do <action id>` (stable string ids), `tap` / `drag` / `swipe` / `longpress` / `hold` through real hit-testing, `focus` / `type` / `key` for text, `scroll`. Asking for something not on screen is refused and the reply lists what *is* available. |
| **Wait** | It never has to. Rust owns the clock, animations are pure functions of time, and `describe` / `perform` fast-forward them. Tests and agents run in microseconds and are fully deterministic. |
| **Run anywhere** | Headless CLI (`cargo run -p <app>-reflex -- -c "..."`) on a laptop or CI; on a device the same commands go through `agent-in.txt` / `agent-out.txt`. |
| **Show** | `screenshot out.png [scale]` rasterizes the exact frame being drawn (shapes, clips, template images, text) to a PNG, pure Rust, no simulator. |
| **Verify** | Flow tests are ordinary `cargo test` against the real app logic and layout (safe areas, small and landscape screens, scrolling, game over). The same `describe()` is compared with screenshots on iOS and Android. |

Because widgets draw and register their tap region in one call, *what is drawn* and *what is tappable* cannot drift
apart, and every action an agent can send is the same one a finger can.

```rust
struct Counter { n: i64 }

impl rustcanvas::App for Counter {
    type Action = Action;                       // everything a user can do
    fn new(env: &Env) -> Self { .. }
    fn view(&self, ui: &mut Ui<Action>) {       // draw the screen; widgets register their own taps
        ui.button(rect, "+", ButtonKind::Primary, Action::Increment);
    }
    fn update(&mut self, a: Action, cx: &mut Cx) { .. }   // react (cx.animate(ms) starts an animation)
    fn action_id(a: &Action) -> String { .. }   // stable ids = the agent/test API
    fn parse_action(id: &str) -> Option<Action> { .. }
}
rustcanvas::host!(Counter);                           // generates the Swift/Kotlin API (UniFFI)
```

## Layout

| Path | What |
|---|---|
| `rustcanvas/` | the framework: `App` trait, `Ui` widgets, flex layout, navigation stack, geometry, pointer + multi-touch + swipe handling, clock/easing, agent API, headless CLI, headless PNG renderer (`render` feature), `host!` macro |
| `examples/counter/` | smallest app (tabs, toggle, a pushed details screen) |
| `examples/todo/` | text field, scrolling list, filters, animated check-off |
| `examples/game2048/` | 2048 ported from `rust-core-demo`: rules unchanged, slide/pop/count-up animation from the Rust clock, swipes, saved best |
| `hosts/` | reference host views (`ContentView.swift`, `MainActivity.kt`): paint, touch (every finger with an id), keyboard; copy into a scaffolded project |
| `tools/rustcanvas-cli/` | the `rustcanvas` command: `new`, `build`, `dev`, `agent` (see [CLI](#cli)) |
| `tools/uniffi-bindgen/` | bindgen runner for the generated Swift/Kotlin |

## Try it (no simulator)

```bash
cargo test                                                        # engine + both apps' flow tests
cargo run -q -p todo --bin todo-reflex -- -c "ls; do Toggle:1; do Filter:Active; ls; tap 100 160"
cargo run -q -p game2048 --bin game2048-reflex -- -c "swipe Left; swipe Up; ls"
cargo run -q -p todo --bin todo-reflex -- -c "do Toggle:1; screenshot /tmp/todo.png"   # a PNG of the screen
```

This is the loop an agent uses: `ls` prints the JSON description (current `screen`, visible `texts`, available
`actions` with id, label, rect, and the app's `state`); `do <id>` performs an action (refused, with the list of what *is*
available, if it isn't on screen); `tap` / `drag` / `swipe` send real pointer events through hit-testing.

## Headless screenshots

`screenshot <out.png> [scale]` (default 2 pixels per point, size from `--size`) rasterizes the settled frame with
`tiny-skia` (anti-aliased round rects, nested clips, tinted template images) and `fontdue`, drawing the glyphs
that RustCanvas's text engine shaped (see Text) with a font the project provides: RustCanvas embeds none. Put a `.ttf`/`.otf` in
`<app crate>/assets/fonts/` (a file named `*Bold*` is the bold face; one file serves for both; the examples ship Inter,
SIL OFL) or pass `--fonts DIR` / set `RUSTCANVAS_FONTS`. The renderer lives in `rustcanvas/src/render.rs` behind the `render` cargo
feature: the reflex binaries have it on by default, device builds pass `--no-default-features` (the scaffolded
build scripts do) so the app does not carry it. `Runtime::screenshot(scale)` returns the pixels to tests.
Shapes, clips and images match the hosts. **Text matches the layout, not a device's glyph pixels**: lines are wrapped,
sized and aligned by the same shaped metrics `describe()` reports, and the reference hosts paint with the same font
file when the app bundle has it (see Text), but a device rasterizes glyphs itself, so edges and sub-point positions
differ slightly, and symbols the font lacks show as a close glyph or an empty square (an app without a bundled font is
drawn in the system font). Read the PNG for layout, wrapping, clipping, colors and what is on screen; do not compare
text pixels with a device screenshot.

## Adopt it in your project

Copy `skills/rustcanvas/` into your agent's skills directory (e.g. `~/.claude/skills/rustcanvas` or your project's `.claude/skills/`): it
teaches the agent the App trait, widgets, action ids, the `describe` / `perform` loop, the reflex CLI and flow tests, and how
to scaffold the iOS + Android project (`skills/rustcanvas/scaffold.md`; the `rustcanvas new` command runs the script). It reads everything
from a RustCanvas checkout (`RUSTCANVAS=<path>`), so there is nothing to keep in sync. Without the CLI:

The host views draw with the project's font, so the font files from `<crate>/assets/fonts/` must also be in each app
(iOS: any folder of the Xcode target, e.g. `ios/<App>/Fonts/`; Android: `app/src/main/assets/fonts/`; the scaffold does
this); without them the hosts use the system font and Rust measures approximately.

```bash
RUSTCANVAS=/path/to/rustcanvas skills/rustcanvas/scripts/scaffold.sh --name MyApp --bundle-id com.acme.myapp --crate my_app --dest ~/MyApp --ui canvas
```

## On a device

`host!` generates `UiApp` (`resize`, `pointer`, `touch`, `wheel`, `set_density`, `text_input`, `key`, `wants_keyboard`, `scene`, `images`,
`is_animating`, `status`, `back`, `describe`, `perform`, `run_command`, `agent_pump`). The host views in `hosts/` (the `rustcanvas` skill ships the same ones) work with any `rustcanvas` app:
copy an example crate, point its `Cargo.toml` at `rustcanvas`, build.

A running app takes commands from `<data dir>/agent-in.txt` and answers in `agent-out.txt`:

```bash
# iOS simulator
D="$(xcrun simctl get_app_container booted <bundle id> data)/Library/Application Support"
echo "do Toggle:1; ls" > "$D/agent-in.txt"; sleep 1; cat "$D/agent-out.txt"
# Android (quote so the redirect runs as the app, not as the shell user)
adb shell "run-as <package> sh -c 'echo \"do Toggle:1; ls\" > files/agent-in.txt'"
adb shell "run-as <package> cat files/agent-out.txt"
```

Verified on an iOS simulator and an Android emulator, each against `describe()`: the `todo` example (typing with the real
keyboards, scrolling, drag and fling) and `game2048` (real swipes, mid-animation frames). Earlier: the `todo` example builds and runs on an iOS simulator and an Android emulator, rendering identically; the JSON
state matched the screenshot on both, and a real touch on Android changed the filter.

## Design

- **Canvas, not native widgets.** Rust emits `RoundRect | Text | Image` commands in points; hosts only scale and paint. The
  one exception is deliberate: a plugin may provide a **view kind**, and `ui.native(..)` then registers a slot the host fills
  with a real view above the canvas (see Native widgets). Rust still decides where it goes, and draws a placeholder there.
  Wrapping is done in Rust from shaped glyph metrics of the project's font (approximate without one), so hosts never measure.
- **Immediate mode.** `view()` rebuilds the frame; a widget draws and registers its hit region in one call, so what is drawn and what is tappable cannot disagree.
- **Rust owns time.** `Cx::animate(ms)` / `Ui::animate_until`; hosts loop frames only while `is_animating()`. Agents' `describe`/`perform` fast-forward the clock, so tests never sleep.
- **Actions are the API.** Every action has a stable string id; `describe()` lists only actions that are really on screen. This is the agent interface, and humans use the same actions with their fingers.

## Plugins

Platform features reach the app through one envelope, so hosts stay free of app logic and a plugin is an ordinary Rust
crate. An app **calls** during an event (`cx.haptic(Haptic::Success)`, `cx.copy(text)`, `cx.paste()`,
`cx.announce(text)`, `cx.open_url(url)`, `cx.share(text)`, or `cx.plugin("ns").call(op, json)`) and **hears back** in
`App::on_host(PluginEvent, cx)`: a `reply` / `fail` carrying the call's token, or an event the platform sends on its own
(`lifecycle`: `Foreground`, `Background`, `Url`). Replies are delivered at the next `frame()`, like a real host's.
Register plugins with the static hook `fn plugins() -> Plugins { Plugins::builtin().with(my_crate::Battery::new()) }`
(headless runs and tests see what a device sees). Built in: `haptics`, `clipboard`, `a11y`, `open_url`, `share`, `lifecycle`.

- **Two transports.** *Headless* (`Runtime::new`: tests, reflex): each plugin's `fake` plays the native half in process.
  *Queue* (`Runtime::set_transport`): calls wait in `take_calls()`, the host runs them and answers with `deliver(events)`.
  The same app and flow work on both (`rustcanvas/tests/plugin_flows.rs`).
- **For agents.** `describe()["plugins"]` lists each plugin's `ns`, `api`, `status` (`fake` or `native`), `state`, pending tokens
  and its last 20 calls. Reflex: `host` (the log, pending calls), `plugin <ns> <op> [json]` (play the platform: `plugin
  lifecycle Background`, `plugin clipboard set {"text":".."}`), `host hold on|off`, `host reply|fail <token>`.
- **Private values.** `Plugin::redact` hides them from `describe()` and logs (the clipboard shows `<10 chars>`);
  `rt.plugin::<Clipboard>()` gives raw access in tests.
- **On a device.** The host view creates a `RustCanvasPluginHost` (about five lines, see `hosts/`): it hands the linked native halves
  to `UiApp::register_native` (version handshake), then runs `take_calls()` once per burst, only when `HostStatus.calls` (in
  the `status()` call the host already makes per frame) is non-zero, and answers with `deliver`. Idle frames cost no extra
  foreign call. The native halves of the built-ins live in `hosts/ios/RustCanvasPluginKit` (Swift package) and
  `hosts/android/rustcanvas-plugin-kit` (Gradle module); the list of linked halves is the generated `RustCanvasPlugins.swift` / `.kt`
  (from `rustcanvas-plugins.toml`, `skills/rustcanvas/scripts/gen-plugins.py`).
- **Missing or mismatched native half.** A required plugin without a matching native half (or with another `api`, or needing a
  newer RustCanvas) replaces the app with one Rust-drawn error screen, readable in `describe()` (`screen: "PluginError"`,
  `plugin_problems`); an optional plugin (`Plugin::requires`) is marked `missing` and its calls are dropped and logged.
- **Status.** Rust core, headless transport, host glue and the built-in native halves are done (iOS simulator and Android
  emulator run the `plugin_demo` app end to end).
- **Third-party plugins.** A plugin is one Rust crate plus an optional Swift package and Gradle module at one version. `rustcanvas plugin new <name>` scaffolds one (with a fake native half), `rustcanvas plugin add <path|crate|git>` wires it into an app (Cargo, SwiftPM, Gradle, permissions after asking, the `.with(..)` line, `rustcanvas-plugins.toml`), `rustcanvas plugin check` fails when the halves disagree, `rustcanvas plugin publish` releases crate, Maven artifact and tag (`--dry-run` lists every step; no rollback, `--resume` finishes). Guide: [docs/plugins.md](docs/plugins.md); example: `examples/plugin-battery`. Native plugin code runs with the app's full rights.

## Native widgets

Some things Rust should not draw: a map, a video surface, a web view. A plugin can also provide a **view kind**, and the app
places it with one call:

```rust
ui.native("m", "maps", "map", rect, json!({ "center": [16.05, 108.2] }), "Da Nang", rustcanvas::Touch::Native);
// typed sugar, from the plugin crate: ui.widget(&Map::new("m").center(16.05, 108.2), rect)
```

Rust draws a **placeholder** there (a round rect plus the label) and registers one slot in the frame; the host puts the real
view at that rectangle, above the canvas. The same call registers the `Role::Native` node and the
`describe()["natives"]` entry, so pixels, accessibility tree and description cannot disagree. `examples/native_widget` is the
headless worked example; `examples/native` puts a real web view (the community plugin `rustcanvas-webview`) on screen.

- **One rectangle, three consumers.** `NativeSlot` carries the layout rect and the visible sub-rect (the scroll clips it
  sits in, intersected), plus `radius`, `alpha`, `live` and `interactive`. Inside a scroll area the slot is clipped like a
  hit and moves with the content; during a navigation push/pop the incoming view slides with its screen and the outgoing one
  goes `live: false` (the placeholder shows).
- **Props and lifecycle are ordinary plugin calls**, never a second channel: `native.props` when a view appears or its props
  change (unchanged props cost nothing), `native.cmd` for an imperative command, and `native.destroy` 500 ms of Rust clock
  after a view stopped being drawn (drawing it again in the window cancels it). The view speaks back with
  `native.event`, which the plugin's Rust half parses into its own type for `App::on_host`.
- **A widget plugin** is a plugin that declares its kinds: `fn widgets(&self) -> &'static [&'static str] { &["map"] }`. Its
  `fake` plays the native half headless (`fx.native_ready`, `fx.emit_native`, `fx.native_failed`), so the flow is testable
  with no device. A view whose plugin or kind is missing is marked `"unknown"` in `describe()`; a required plugin with no
  native half still shows the error screen.
- **Touches.** `Touch::Native` (the default) means the view keeps them, so RustCanvas does not list a hit fully inside a live slot
  (it could never be tapped). `Touch::Pass` leaves the touch to the canvas. RustCanvas drawing inside a live slot is reported in
  `describe()["native_warnings"]` as overdrawn (warned, never auto-hidden).
- **The host puts the view there.** The slots ride at the end of `scene()` (`DrawCmd::Native`, one call, one frame build), and
  the host's `NativeLayer` (iOS: a `UIView` over the SwiftUI canvas; Android: a plain view group over the Compose content)
  creates the platform view from the plugin's `RustCanvasWidgetProvider`, places it at the slot in the same draw pass as the canvas,
  clips it to the visible part, rounds it, and gives it touches only while `interactive`. Scroll, a navigation slide, rotation
  and the keyboard are therefore just new slots. A touch that starts on the view never reaches Rust; one that starts on the
  canvas stays with it (a drag that starts inside a `Native` rect does not scroll the page).
- **Status.** Done: the headless model, the channel, the `NativeLayer` on iOS and Android, and the reference community widget,
  `rustcanvas-webview` (own repo, trmquang93/rustcanvas-webview; the framework ships no first-party widget; `examples/native`: a page's tap becomes an event that changes app state). Tests: `rustcanvas/tests/native.rs`,
  `examples/native_widget/tests/flows.rs`, `examples/native/tests/flows.rs`.

## Text

Wrapping, sizes and caret positions come from a text engine in Rust (`rustcanvas/src/text.rs`), not from the hosts. Given the
project's font it **shapes** (`swash`: kerning, ligatures, Arabic joining), breaks lines at Unicode break opportunities
(UAX #14, so CJK breaks between characters; a word wider than the line breaks between letters), orders mixed-direction
text (`unicode-bidi`, Hebrew/Arabic) and measures in points. `ui.paragraph`, layout `text(..)` nodes and the text field
all use it, so the widget API is unchanged. Where the font comes from: `App::fonts()` (e.g. `include_bytes!`), else
`UiApp::set_fonts(..)` from a host that bundles it, else (headless only) `<crate>/assets/fonts`. An app with none keeps
the old approximation (half the size per character) and `describe()["text_metrics"]` says `"approximate"` instead of
`"font"`: check that first when wrapping looks off. The headless PNG draws exactly the glyphs the engine shaped. Variable-height rows (`ui.list_var`) get their heights from `ui::paragraph_height`, so they follow the same engine; handing over a font (`set_fonts`) re-measures them.

**Hosts.** The reference hosts look for the font files in the app bundle (iOS: any `.ttf`/`.otf` at the bundle root, the
Xcode target's resources; Android: `assets/fonts/`; a file named `*Bold*` is the bold face, one file serves for both, the
same rule as `FontSource::from_dir`), pass the bytes to `UiApp::set_fonts` before the first frame (so `text_metrics` is
`"font"`) and draw every line with that face (iOS: registered with `CTFontManagerRegisterFontsForURL`, `Font.custom`;
Android: `Typeface.createFromAsset`). `skills/rustcanvas/scripts/scaffold.sh` copies the counter's fonts into both
projects. No file, or one Rust cannot read: the system font and approximate metrics.

What still differs from a device: glyph rasterization (hinting, anti-aliasing) and vertical metrics (the baseline inside
the line box, which the host centers) are the platform's, so a line can sit a fraction of a point off the PNG; lines are
never re-wrapped on a device. A host without the font (or an app that never bundled it) draws in SF / Roboto, whose widths can be a few percent off. An agent should trust the
PNG and `describe()` rects for wrapping, line count, heights and what fits, and not for exact glyph shapes or sub-point
positions. The cargo feature `shaping` (default) is the size cost: `todo`'s arm64 iOS release library goes from 1.04 MB to 1.55 MB
(+0.5 MB; 0.99 to 1.44 MB size-optimised, stripped, LTO). `rustcanvas = { default-features = false }` drops it (+4% over the
old library) and every app is then measured approximately.

**Selectable text.** `ui.selectable_paragraph(id, text, rect, size, color)` and `ui.selectable_label(id, text, rect, size, bold)`
are opt-in (a plain `paragraph` / `label` stays untouched) and need a stable id. The runtime keeps ONE selection (per
widget, never across widgets): byte offsets on character (grapheme cluster) boundaries, so an emoji with a skin tone or a
combined accent is never cut. A selection is checked every frame: the widget gone or its text changed clears it, a
rotation or scroll lays the highlight out again. The widget's call draws the highlight (one rounded rect per line and
per direction run, behind the text) and, while a selection exists, a Rust-drawn bubble with **Copy** and **Select All**
(`Selection:Copy`, `Selection:SelectAll`; its hit regions are registered in the same call, so drawn = tappable =
listed). Copy runs `cx.copy(text)` (the `clipboard` plugin), ends the selection and announces "Copied"; a tap anywhere else
ends it (the tap still happens). Agents: `select <id>` (all), `select <id> <start> <end>` (bytes, backwards allowed),
`select <id> "substring"`, `deselect`, `do Select:<id>`, `do Selection:Copy`; `describe()["selection"]` is
`{id, start, end, backwards, text, rects, bubble, visible}` where `rects` are exactly the highlight rects drawn;
nodes get `selectable` and `selected_text`. **Starting with the finger:** a long press (500 ms of Rust clock, medium haptic) on selectable text selects the word under it; holding and moving extends the selection from that word (forward or backward); two handles (a knob below each end, a 44 pt `GRAB` region each, so a list under them cannot take the touch) move one end each, and dragging one past the other swaps sides but never leaves an empty selection. The bubble is hidden while a finger moves the selection and appears when it lifts. These regions are the runtime's own (ids `rustcanvas.sel.*`, listed in `describe()["gestures"]`) and never reach `App::on_gesture`; a long press on selectable text inside a tappable row selects and does not fire the row's tap (a `hit_long` on the same row loses to the text). `describe()["selection"]["handles"]` lists the knobs. Text fields have the same model (see Text input). Not built yet: autoscroll at the edges, double tap.
The engine pieces (`text.rs`): `wrap_ranges`, `spans`, `caret_x`, `index_at`, `boundaries`.

## Text input

`ui.text_field(id, rect, &value, placeholder)`: the app owns the string and edits it in `App::on_input(field, Input, cx)`
(`Input::Text | Backspace | Submit`, `input.apply(&mut s)`); the runtime owns focus. Tapping a field focuses it, tapping empty
space dismisses. The host watches `wants_keyboard()`, shows the system keyboard through one hidden view
(iOS `UIKeyInput`, Android `InputConnection`) and forwards committed text and keys. The keyboard counts as a bottom
inset, so Rust lays out above it. Agents: `focus <field>`, `type <text>`, `key Backspace|Enter`; `describe()` lists `fields`
and `keyboard`. By default the caret is always at the end and its x position is measured from the shown text with the same
engine (the field shows the end of a long value).

**Caret and selection in a field (opt-in).** An app that returns `true` from `App::caret_editing()` and handles
`App::on_edit(field, Edit { range, text }, cx)` (`edit.apply(&mut s)` replaces `range` of the value with `text`; typing is an
empty range, backspace an empty text, typing over a selection or a paste both) gets a caret model; everything else about
`Input` stays as it was (`Input::Submit` still goes to `on_input`, and an app that does not opt in sees no change at all).
The runtime keeps one `Caret` (byte offsets, grapheme boundaries) for the focused field and re-checks it every frame: the field
gone clears it, a shorter value clamps it, a caret at the end follows the end when the app changes the value. A tap puts the
caret where the finger is; the field scrolls sideways to keep the caret in view and keeps its window while the caret moves
inside it. A long press on a word selects it (on an empty spot it puts the caret there and shows the menu), holding extends,
two handles move one end each; the bubble offers **Cut**, **Copy**, **Paste** and **Select All** where they make sense
(`Selection:Cut|Copy|Paste|SelectAll`, same hit-regions-in-the-draw-call rule as selectable text). The code is shared with
selectable text: the field reports a `SelectableInfo` as `FieldInfo::view`, and the bubble, handles, `point_index` /
`caret_point` and `word_at` are the same functions. Paste is owned by the runtime: `cx.paste()` token kept for the field, the
`clipboard` reply edits the field at the caret of that moment (control characters dropped) and never reaches `App::on_host`;
if the field lost focus meanwhile nothing happens. Agents: `select <field> <start> <end>` (equal = just a caret) / `select
<field> "words"` / `do Select:<field>`, `paste` (clipboard into the focused field), `deselect` (range -> caret), `type`,
`key Backspace`; `describe()["fields"][i]["caret"] = {start, end, backwards, menu}` and `describe()["selection"]` (with
`"field": true`) while there is a range or the menu. Limits: no autoscroll while a handle is dragged at the field's edge, one
line only, no marked-text underline (IME composition commits as typed), no drop-handle for a plain caret.

## Scrolling

`ui.scroll_area(id, rect, content_h, |ui, content_rect| ..)` clips (host `PushClip`/`PopClip`), shifts content by the
scroll offset and clips hit regions to the area; `ui.list(id, rect, row_h, count, |ui, i, row_rect| ..)` also builds only the
visible rows. The runtime owns offsets: release flings with exponential decay (a pure function of the Rust clock, so agents
fast-forward it), touching a moving area stops it. Past an end the content follows the finger with rubber-band resistance
and springs back on release (a fling that reaches an end overshoots a little and settles; same clock, no timers).
`ui.hscroll_area(id, rect, content_w, ..)` is the horizontal twin (`scroll_area_axis` takes the `Axis`). Hosts forward
wheel / trackpad events with `UiApp::wheel(x, y, dx, dy)` (points toward the end; it clamps, no bounce): the Android host does for mouse
wheel / touchpad scroll (`PointerEventType.Scroll`), the iOS host for pointer and trackpad scrolling (a scroll-only pan on the window). Agents:
`describe()` lists `scrolls` (axis, offset, max_offset, content/viewport size; vertical areas also keep
content/viewport height) and `texts`/`actions` only include what is inside the clip; `scroll <area> <offset|top|bottom|by dy>`
jumps and `wheel <x> <y> <dx> <dy>` sends a wheel event.

**Variable-height rows.** `ui.list_var(id, rect, count, estimate_h, |i, width| height, |ui, i, row_rect| ..)` (and
`list_var_padded`) is `list` for rows whose height comes from content, e.g. `ui::paragraph_height(text, width, size)`.
Only the rows in view are measured and built; rows never seen count as `estimate_h`, so the range is an estimate until
they are reached (`describe()` adds `"estimated": true` to that area, and `scroll <area> bottom` repeats until the real end is
known). When a row is measured above the viewport's top edge (scrolling up into new rows, or the row cut by the edge
changed height) the offset is corrected by the difference, so what is on screen stays exactly where it was (a drag keeps
following the finger, a fling carries on). Rotation measures again around the row at the top. Heights are kept by row
index, so rows inserted or removed above the viewport are corrected as they come into view. Hit regions, `describe()` and
the accessibility nodes come from the rows that were built, so they match the pixels and the clip as for any area. Cost: heights
are asked for the rows in view every frame, and the offset table is rebuilt (O(rows)) only when a height changed.

**Gesture arena.** One pointer sequence belongs to exactly one recognizer (`rustcanvas/src/runtime.rs`, `Drag`):
0. A touch that lands on a **long press** region (`ui.hit_long(rect, tap, long_action)`, or `ui.gesture(id, rect,
   Kinds::LONG_PRESS)`; the innermost one) and did not catch a coasting list is a long press candidate. If the finger is
   still within the slop when the Rust clock reaches touch-down + 500 ms, the press **claims** the sequence: it fires
   once (the `hit_long` action runs, or `App::on_gesture(id, GestureEvent::LongPress{x, y})`), the tap is cancelled, a medium
   `haptics` call goes out, and later moves and the lift are `HoldMove` / `HoldEnd` (a scroll area cannot take the touch
   any more). If the finger leaves the slop first the candidate is dead for good and rules 1 to 4 decide. No timers:
   `pointer(Down)` keeps the host drawing frames until the press is due, and `frame()` and every pointer event poll the clock
   (an `Up` polls first, so a late lift still gets the press).
1. Within the slop (10 pt of straight-line travel; `UiApp::set_density(px_per_pt)` rounds it up to whole device pixels,
   points being about the same physical size everywhere) nobody wins. Releasing on the widget it began on is a **tap**.
2. At the first move past the slop the dominant axis of the movement from touch-down decides (vertical on a tie): the
   innermost scroll area under the touch that scrolls on that axis (and has room) **claims** the sequence. The tap is
   cancelled (no press look, no action on release) and the area keeps the touch, locked to its axis, even if the finger turns.
   Nested areas on different axes (a chip strip in a page) each get their own direction. A `ui.gesture(id, rect, Kinds::DRAG)`
   region competes in the same way (it can move on either axis; against a scroll area the smaller rect is the inner one, a tie
   goes to the region) and reports `DragStart` / `DragMove{x, y, dx, dy}` / `DragEnd{x, y, vx, vy}` to `on_gesture`;
   `Kinds::GRAB` claims at touch-down instead (handles, sliders).
3. With no such area, a touch that began on empty space of an app that handles swipes is the app's **swipe**
   (`on_swipe`, delivered on release).
4. Otherwise the touch stays open and is decided again on every move; an open touch that ends on its widget is still a tap.

**Two fingers.** `Runtime::touch(id, phase, x, y)` is the multi-touch entry (`pointer` is `touch` with id 0, and `UiApp::touch` is
the additive host call: a host that only calls `pointer` keeps working). The first finger down drives the arena above. A second
finger that goes down while nobody has claimed the touch (still open, within or past the slop on an axis nothing scrolls), with
the midpoint of both fingers inside a `ui.gesture(id, rect, Kinds::PINCH)` region (innermost wins), **claims** it: the tap and the
long press are cancelled and `App::on_gesture(id, GestureEvent::Pinch { phase, scale, rotation, cx, cy })` gets `Begin` (scale 1,
rotation 0), `Change` on every finger move and `End` when either finger lifts or the touch is cancelled. The values are
cumulative since `Begin` (scale = finger distance over its distance at `Begin`; rotation in radians, positive clockwise on screen,
unwrapped, so 200 degrees is 3.49), so the app keeps its own zoom state and a test replays the sequence. A second finger while a
scroll, a drag or a long press owns the touch, a third finger, or a second finger with no `PINCH` region under the midpoint is
ignored, so a scroll in progress is never disturbed. After a pinch ends the remaining finger does nothing until it lifts.
Agents: `pinch <cx> <cy> <scale> [deg]` (two touches 40 pt either side of the centre on the x axis, three moves, then both lift;
the reply has `began`), `describe()["gestures"]` lists the region with kind `"pinch"`. Example: `examples/gestures`.

A touch that lands on a coasting or bouncing area catches it (no tap) and holds it where it is until the finger lifts.
Gesture regions are registered where they are drawn, so inside a scroll area they are clipped to it and move with it. Not built: scroll chaining to an outer area at the inner one's end, a modal sheet.
The reference hosts call `set_density` at start and when the screen scale changes.

## Safe area

`ui.viewport` is the whole view, `ui.safe` is the view minus every system inset, `ui.insets` holds the raw
values. `ui.safe_edges(Edges::TOP | Edges::RIGHT)` respects only the chosen edges (`Edges::VERTICAL`,
`HORIZONTAL`, `ALL`, `NONE`). For edge-to-edge lists give `scroll_area_padded` / `list_padded` the full-bleed
rect plus `pad_top` / `pad_bottom` (the insets): content scrolls under the bars but rests clear of them.

## Accessibility

Every widget registers an accessibility node in the same call that draws and hit-tests it (`Ui.nodes`), and visible
text becomes `text` nodes, so what is drawn = tappable = described = accessible. Roles: `button`, `checkbox`,
`switch`, `text`, `textfield`, `scrollarea`; each node has `label`, `rect`, `enabled`, `focused`, and where it
applies `checked`, `selected`, `value`, `action` (the id to `perform`), `long_action` (what a long press runs: a custom action for VoiceOver / TalkBack; the hosts do not map it yet), `id`, `offset` / `max_offset`, `lines` (paragraphs) and `live` (live regions). Nodes come in reading
order; clipped or scrolled-out content is left out. Raw `ui.hit` takes its label from the text drawn inside it;
`ui.hit_labeled` / `ui.hit_checkbox` say more ("Delete Buy milk"). Agents: `describe()["nodes"]` or `reflex -c a11y`.
**Paragraphs:** `ui.paragraph` draws one text command per wrapped line but registers ONE `text` node: label = the whole
text, rect = the union of the lines, `lines` = how many it wrapped to (so a screen reader reads it as one element, and the
count of nodes does not depend on the width). A paragraph inside a button, switch, check box or field is dropped (its text
stays in that label); `describe()["texts"]` stays per drawn line. **Announcements:** `cx.announce(text)` (polite: waits for
the reader, at most 3 queued, a repeat of a waiting one is ignored) and `cx.announce_assertive(text)` (interrupts) go
through the built-in `a11y` plugin; `ui.live_region(id, rect, text, Live::Polite | Live::Assertive)` draws the text and the
runtime announces it once per change (the first frame it appears, and an empty text, only record it), the same on both
platforms. Hosts speak them only while VoiceOver / TalkBack is on (iOS `AccessibilityNotification.Announcement`, Android
`announceForAccessibility`, and `liveRegion` on the overlay node). Agents: `describe()["announcements"]` (last 20 with the
Rust clock) or `reflex -c announcements`.
Hosts: `UiApp.accessibility()` returns the typed list; the iOS and Android views lay invisible native elements over the
canvas from it, only while VoiceOver / TalkBack is on (debug aid for the simulator and emulator, which have neither: iOS
launch argument `-rustCanvasA11y`, Android `--ez rustCanvasA11y true`). A plain struct, not `accesskit`: it is a large dependency with
no iOS adapter, and hosts only need a flat list. Selectable text is in the Text section; the hosts do not map `selectable` to a native "Select text" action yet.

## Navigation

`rustcanvas::Nav<S>` is a stack of screens (`S` is your own screen type) kept in the app's state: `nav.push(screen, cx)`,
`nav.pop(cx)`, `nav.replace(screen, cx)`, `nav.pop_to_root(cx)`, `nav.top()`, `nav.depth()`. In `view`,
`nav.show(ui, |ui, screen| ..)` draws the top screen, or both screens while a transition runs: push and pop slide
(the lower screen moves 30% and dims), replace cross-fades, 280 ms. A transition is a pure function of the Rust clock
(`describe` / `perform` fast-forward it), and the screen on its way out is drawn but has no taps, accessibility nodes or
fields, while the top screen's move with its pixels, so `describe()` and hit-testing agree with what is drawn at any
instant. The gesture arena sees the same frame: only the top screen's widgets and scroll areas are candidates for a touch,
so a drag during a slide scrolls the incoming list and the outgoing one cannot be grabbed. Give each screen its own
scroll-area and text-field ids.

Back is an ordinary action with a stable id: override `App::back` to return it (`nav.can_pop().then_some(Action::Back)`)
and `do Back` works. `describe()` then lists `"back": "Back"`, `do Back` is allowed even without a button on screen, and
the reflex command `back` is the system back press. Hosts forward the system back through `UiApp::back()` (false = nothing
to go back to; the host lets the system handle it) and `HostStatus.back`: the Android back press (`BackHandler`, enabled
only while Rust can go back) and the swipe from the left edge, which Rust recognizes itself (below), do what the Back button does.
`examples/counter` pushes a Details screen from Settings.

**Swipe back (finger-following).** A touch that goes down within 24 pt of the left screen edge (`EDGE_BACK_W`) while `App::back()` is `Some`
claims the sequence on its first move past the slop that is mostly rightward (a mostly vertical first move leaves the touch to scroll as before;
a tap on an edge button, a long press and a second finger for a pinch work as before). The runtime then calls `App::back_drag(BackDrag::Update(p))`
on every move (`p` = finger travel right of where it began, as a fraction of the view width), then `Commit { v }` or `Cancel { v }` on release
(`v` = release speed in widths per ms). An app that draws a `Nav` forwards it in one line, `fn back_drag(&mut self, e: BackDrag, cx: &mut Cx) -> bool { self.nav.back_drag(e, cx) }`:
`Nav::drag(p, cx)` draws the top screen at `p` of the width with the lower one uncovered under it, `Nav::drag_end(commit, v, cx)` pops (or
springs back) from where it is, as a pure function of the Rust clock, so the end state is the same at 30, 60 or 120 fps. It commits when the
progress projected 150 ms ahead at the release speed reaches half the width. A finger that lands on a spring back still on its way takes it where
it is. `Nav::pop` called while a drag is in progress also continues from the finger. An app that does not override `back_drag` keeps the old
behaviour: nothing follows the finger and a release after more than 60 pt runs `back()`. Android's system back press (`BackHandler`) is still an instant `back()`;
predictive back is not done.

`examples/counter` pushes a Details screen from Settings.

## Performance vs native

RustCanvas and a native SwiftUI / Jetpack Compose build of the same screens (todo, 2048), release builds, 5 runs per cell
after a warm-up, median. Real devices: iPhone 15 (iOS 26.6) and Galaxy A20 (Android 11, a throttling low-end phone,
measured as interleaved rustcanvas/native rounds). Full tables, raw runs and the method: `bench/results/report.md`, `bench/scripts/`.

| Check | Limit | Result | |
|---|---|---|---|
| Rust frame build, p99 | 2 ms | 0.6-2.7 us | pass |
| iPhone 15 hitches (todo idle / fling / typing, 2048) | native + 2 pp | 0 and 0 | pass |
| A20 2048 slides, janky frames | native + 2 pp | 11% vs 24% | pass |
| A20 todo typing, janky frames / p95 | native + 2 pp / 1.25x | 23% vs 28% / 22 vs 36 ms | pass |
| A20 todo fling, janky frames | native + 2 pp | 50% vs 42% (noise-dominated, see below) | not met |
| A20 todo fling, p95 | 1.25x | 21 vs 21 ms (1.00x) | pass |
| CPU while flinging | 1.5x | A20 1.06x; iPhone 1.50x (native fling runs 2x longer, not like-for-like) | pass / borderline |
| Cold start | native + 100 ms | A20 362 vs 481 ms; iPhone 185 vs 188 ms | pass |
| Touch-to-pixel latency, A20 (tap on a todo chip / 2048 New game) | native + 1 frame | RustCanvas 10 / 14 ms earlier than native (95% CI -12..-8 / -17..-12 ms) | pass |
| Touch-to-pixel latency, iOS | native + 1 frame | no real-device number (iPhone not available); simulator, relative only: RustCanvas +10 ms (+0.6 frame) | simulator only |

On the A20 the same build flips between a fast and a slow state, so single rounds disagree widely (RustCanvas 9%-74%, native 5%-54%
janky on the fling); the medians say RustCanvas is close to native there, not better. Rust is never the bottleneck. The gaps
that were real were in the hosts (per-frame recomposition, a `Paint` per text command, a polling inbox, five foreign calls
per frame) and are fixed. Known costs: iPhone memory is 1.4-3.4x native (27-61 MB vs 16-18 MB); on the A20 RustCanvas uses less
(53 vs 101 MB while scrolling).

## Declarative layout

`rustcanvas::layout` is flex-style layout (on [`taffy`](https://crates.io/crates/taffy), flexbox only) that ends in plain
`Rect`s, so agents write structure instead of rect math. Describe the screen with `column()` / `row()` / `spacer()` /
`item(key)` / `text(s, size)`, `.solve(area)` it, and pass `layout["key"]` to the same `Ui` widgets as before. Layout never
draws or registers hits, so a widget still draws and hits one rect and `describe()` still equals the pixels.

```rust
let l = column().pad(16.0).gap(12.0)                       // constraints down ...
    .child(item("title").h(40.0))
    .child(row().h(48.0).gap(8.0).child(item("field").grow(1.0)).child(item("add").w(80.0)))
    .child(item("list").grow(1.0))                         // ... takes what is left
    .child(item("footer").h(52.0))
    .solve(ui.safe);                                       // ... sizes up: rects in points
ui.text_field("new", l["field"], &draft, "What needs doing?");
ui.button(l["add"], "Add", ButtonKind::Primary, Action::Add);
ui.list("rows", l["list"], 64.0, n, |ui, i, r| ..);
```

Fixed `w`/`h`, `grow(n)` (like CSS `flex: n`), `min_*`/`max_*`, `gap`, `pad`/`pad_xy`/`insets`, `align` / `align_self`
(`Stretch` default), `justify` (`Start|Center|End|SpaceBetween|..`); `text(..)` nodes size and wrap with the same text engine
as `ui.paragraph` (see Text). Children never shrink by default: on a small screen the `grow` item (a list) gets 0
and fixed controls keep their tappable size. Solve into `ui.safe` or `ui.safe_edges(..)`, or into `ui.viewport` with
`.insets(ui.insets)` on the root. Rects are not rounded. Keys are unique per tree (`layout["x"]` panics, listing the known keys,
on a typo). `counter` and `todo` use it. Cost: about 130-145 KB on a stripped, LTO, size-optimised arm64 library, and
roughly 13 µs per `todo` frame on a laptop.

## CLI

`cargo install --path tools/rustcanvas-cli` installs `rustcanvas` (or `cargo run -q -p rustcanvas-cli --bin rustcanvas -- <args>`). It is built for
agents: no prompts, `--json` prints exactly one JSON object on stdout (tool output goes to stderr), exit code 0 ok /
1 failed / 2 bad usage; a failed JSON result has `step` and `log_tail`.

```bash
rustcanvas new demo [--bundle-id com.acme.demo] [--dest DIR]   # iOS + Android project around the counter app (runs the skill's scaffold.sh)
cd demo
rustcanvas build ios [--release]        # Rust core + bindings, xcodegen, xcodebuild -> .cache/xcode-dd/.../Demo.app (simulator, arm64)
rustcanvas build android [--release]    # Rust core + bindings, Gradle -> android/app/build/outputs/apk/.../app-debug.apk
rustcanvas dev ios --device <udid|name> --then "do Increment; ls"   # rebuild, reinstall, relaunch, then run agent commands
rustcanvas agent ios "ls" --device <udid>                          # send commands to the running app, print the replies
```

Limits: `rustcanvas dev` is rebuild + reinstall + relaunch, **not hot reload** (the Rust core is linked into the app, so new
code needs a new binary; app state resets, use `--then` to replay a few commands). It never guesses between several
booted simulators / attached devices and says so. `--device` for iOS builds for iPhone and needs a signing team
(not exercised). `new` and the scaffold are macOS-only for now.

## Roadmap (not built yet)

Ordered by how much each helps "agent builds, human verifies the result".

1. **One copy of the font.** The hosts bundle the font file, hand it to `UiApp::set_fonts` and paint with it (see Text), so
   the font is in the app twice if an app also embeds it with `App::fonts()`. Left: a way for the host to take the bytes from
   `App::fonts()` instead of a second bundled copy, and the bench host generator copying the fonts (it copies only `src/`).
2. Selectable text: opt-in selectable paragraphs / labels, highlight, Copy / Select All bubble, agent `select` and copy through the clipboard plugin are done (see Text); long press to start, hold-and-drag and handles are done too; text-field selection (caret, range, Cut / Copy / Paste / Select All, runtime-owned paste) is done (see Text input); left: autoscroll at the edges, a drop handle for the plain caret, marked-text underline. Paragraph-level accessibility elements and
   announcements are done (see Accessibility).
3. Navigation: done for the stack with slide / fade transitions and system back (see Navigation); the finger-following swipe back from the left edge is done too (`App::back_drag`, `Nav::drag`); left: Android predictive back, shared-element transitions, deep links. Gestures: long press and drag / grab regions are done (see Gesture arena); pinch / rotate (`Kinds::PINCH`, `Runtime::touch`, the hosts send every finger) is done (see Gesture arena); left: scroll chaining. System APIs via plugins: the Rust core, headless transport, host glue (`host!` calls, `RustCanvasPluginKit`, `rustcanvas-plugin-kit`), startup handshake with error screen and the built-in native halves are done (see Plugins); the `rustcanvas plugin` CLI and third-party packaging are done (see docs/plugins.md); left: publishing the kit (`RustCanvasPluginKit`, `rustcanvas-plugin-kit`) and the `rustcanvas` crate, whose public URLs and coordinates in the plugin template are placeholders until then.
4. A native-widget escape hatch for things Rust should not draw (maps, video, payments): the headless model (`ui.native`,
   slots in the frame, `Role::Native`, `natives` in `describe`, scroll / navigation / overdraw rules, placeholder PNG) and
   the widget channel (`native.*` calls and events, `Plugin::widgets()`, the destroy timer, the widget fake, the error screen)
   and the host side (`NativeLayer` on iOS and Android, the reference community widget `rustcanvas-webview`, `examples/native`) are done (see
   Native widgets). Left: the `--widget` template for `rustcanvas plugin new` and `plugin add` of a widget into a fresh app, then the
   video, pay and map plugins.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this work, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

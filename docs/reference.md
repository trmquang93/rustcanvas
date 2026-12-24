# Reference

- [Headless screenshots](#headless-screenshots)
- [Plugins](#plugins)
- [Native widgets](#native-widgets)
- [Text](#text)
- [Text input](#text-input)
- [Scrolling](#scrolling)
- [Safe area](#safe-area)
- [Frosted glass](#frosted-glass)
- [Accessibility](#accessibility)
- [Navigation](#navigation)
- [Performance vs native](#performance-vs-native)
- [Declarative layout](#declarative-layout)

## Headless screenshots

`screenshot <out.png> [scale]`: PNG of the settled frame (default 2 px per point; size from `--size`). `tiny-skia` + `fontdue`, drawing the glyphs the [text](#text) engine shaped.

- Font: RustCanvas embeds none. Use `<app crate>/assets/fonts/*.ttf|otf` (a `*Bold*` file is bold; one file serves both; examples ship Inter, SIL OFL), `--fonts DIR`, or `RUSTCANVAS_FONTS`.
- Code: `rustcanvas/src/render.rs`, cargo feature `render`. On in reflex binaries; device builds use `--no-default-features`. Tests: `Runtime::screenshot(scale)`; `Runtime::screenshot_now(scale)` keeps the clock where it is (a real-time app).
- Matches hosts: shapes, clips, images, wrapping, alignment. Differs: glyph pixels; missing symbols show as a stand-in. Never compare text pixels with a device.

## Plugins

| Part | API |
| --- | --- |
| Call | `cx.haptic(Haptic::Success)`, `cx.copy(t)`, `cx.paste()`, `cx.announce(t)`, `cx.open_url(u)`, `cx.share(t)`, `cx.plugin("ns").call(op, json)` |
| Reply | `App::on_host(PluginEvent, cx)`: `reply` / `fail` with the call's token, or a platform event (`lifecycle`: `Foreground`, `Background`, `Url`). Delivered at the next `frame()` |
| Register | `fn plugins() -> Plugins { Plugins::builtin().with(my_crate::Battery::new()) }` |
| Built in | `haptics`, `clipboard`, `a11y`, `open_url`, `share`, `lifecycle` |
| Headless transport | `Runtime::new` (tests, reflex): each plugin's `fake` plays the native half |
| Queue transport | `Runtime::set_transport`: calls wait in `take_calls()`; host answers with `deliver(events)`. Same flow on both (`rustcanvas/tests/plugin_flows.rs`) |
| Agents | `describe()["plugins"]`: `ns`, `api`, `status` (`fake`/`native`), `state`, pending tokens, last 20 calls. Reflex: `host`, `plugin <ns> <op> [json]`, `host hold on\|off`, `host reply\|fail <token>` |
| Private values | `Plugin::redact` hides them from `describe()` and logs (clipboard: `<10 chars>`). Raw: `rt.plugin::<Clipboard>()` |
| Device | `RustCanvasPluginHost` passes native halves to `UiApp::register_native` (version handshake), runs `take_calls()` once per burst when `HostStatus.calls` > 0, answers with `deliver` |
| Native halves | `hosts/ios/RustCanvasPluginKit`, `hosts/android/rustcanvas-plugin-kit`; list = generated `RustCanvasPlugins.swift` / `.kt` |
| Missing or mismatched half | Required plugin: one error screen (`screen: "PluginError"`, `plugin_problems`). Optional (`Plugin::requires`): marked `missing`, calls dropped and logged |

Third-party plugins: [plugins.md](plugins.md). In this repo, ready to add with `rustcanvas plugin add plugins/<name>`: [qr](../plugins/qr) (scan a code), [secure](../plugins/secure) (Keychain / Keystore), [biometric](../plugins/biometric) (Face ID, fingerprint), [push](../plugins/push) (APNs / FCM, sealed notes).

## Images made at run time

`cx.put_image(name, png) -> Option<(width, height)>` (PNG bytes; `None` = not a PNG, ignored) and `cx.remove_image(name)`. Draw with `ui.sprite(name, rect)` or `ui.image(name, rect, tint)`; putting the same name replaces the picture. Hosts fetch changes when `HostStatus.images_rev` moves (`UiApp::images_changed(since)`); `describe()["images"]` lists `{name: [w, h]}` and `screenshot` draws them.

## Native widgets

A plugin can provide a **view kind** (map, video, web view):

```rust
ui.native("m", "maps", "map", rect, json!({ "center": [16.05, 108.2] }), "Da Nang", rustcanvas::Touch::Native);
// typed: ui.widget(&Map::new("m").center(16.05, 108.2), rect)
```

Rust draws a placeholder (round rect + label) and registers one slot. The host puts the real view there, above the canvas. The same call registers the `Role::Native` node and `describe()["natives"]`.

- `NativeSlot`: layout rect, visible sub-rect (scroll clips intersected), `radius`, `alpha`, `live`, `interactive`. Clipped like a hit in scroll areas. In push/pop the outgoing view goes `live: false`.
- Calls: `native.props` (appears or props change), `native.cmd`, `native.destroy` (500 ms of Rust clock after last drawn; drawing again cancels), `native.event` (view to Rust; parsed into the plugin's type for `App::on_host`).
- Widget plugin: `fn widgets(&self) -> &'static [&'static str] { &["map"] }`. Its `fake` uses `fx.native_ready`, `fx.emit_native`, `fx.native_failed`. Unknown plugin or kind: `"unknown"` in `describe()`.
- `Touch::Native` (default): view keeps touches; a hit fully inside a live slot is not listed. `Touch::Pass`: canvas keeps them. Drawing inside a live slot: `describe()["native_warnings"]` (warn only).
- Host: slots ride at the end of `scene()` (`DrawCmd::Native`). `NativeLayer` (iOS `UIView` over SwiftUI; Android view group over Compose) builds the view from `RustCanvasWidgetProvider`, places, clips, rounds it in the same draw pass; touches only while `interactive`. A touch starting on the view never reaches Rust.
- Tests: `rustcanvas/tests/native.rs`, `examples/native_widget/tests/flows.rs`, `examples/native/tests/flows.rs`. No first-party widgets; web view = `rustcanvas-webview` (own repo).

## Text

Rust engine (`rustcanvas/src/text.rs`): wrapping, sizes, caret positions, in points.
- `swash` shaping (kerning, ligatures, Arabic joining); UAX #14 breaks (CJK between characters; an over-wide word breaks between letters); `unicode-bidi`.

Used by `ui.paragraph`, layout `text(..)`, text fields, and `ui.list_var` heights (`ui::paragraph_height`; `set_fonts` re-measures).

**Font order:** `App::fonts()` (e.g. `include_bytes!`), `UiApp::set_fonts(..)`, (headless only) `<crate>/assets/fonts`. None: approximate (half size per character) and `describe()["text_metrics"]` = `"approximate"` (else `"font"`). Check it first when wrapping looks off.

**Hosts** read the bundle (iOS: `.ttf`/`.otf` at root; Android: `assets/fonts/`; `*Bold*` = bold), call `UiApp::set_fonts` before the first frame, draw with that face (iOS `CTFontManagerRegisterFontsForURL` + `Font.custom`; Android `Typeface.createFromAsset`). `scaffold.sh` copies the counter's fonts. No file: system font, approximate metrics.

**Code font.** `ui.code(s, rect, size, bold, color)` (one line, left, tabs = 4 spaces) and `ui.code_paragraph(s, rect, size, color) -> height` (wrapped). Measured with the code font: a bundled file whose name contains `Mono` (or `App`'s `FontSource::with_mono`, `UiApp::set_mono_fonts`), else fixed cells of 0.6 em and the system's monospaced face (iOS draws SF Mono scaled to fit them). In `DrawCmd::Text` code is a string that starts with `U+FDD0` (`draw::MONO_MARK`); hosts strip it. `text::measure_code`, `wrap_code`.

**Emoji** are measured as wide as iOS draws them (CoreText's advances), so a box sized with `text::measure` fits on the phone. The headless PNG draws them as `□`.

**Device differs:** glyph pixels, baseline (a fraction of a point); never re-wraps; SF / Roboto widths can be a few percent off. Trust PNG and `describe()` for wrapping, line count, heights.

**Size:** feature `shaping` (default) takes `todo`'s arm64 iOS release library from 1.04 to 1.55 MB (0.99 to 1.44 MB size-optimised, stripped, LTO). `default-features = false` drops it (+4% over the old library); text is then approximate.

**Selecting painted text with a platform view (iOS).** For text the app already draws in its own way (rich runs, cards, rows). `let m = ui.snapshot(); ... draw ...; ui.selectable_since(m, id, rect, source)`, and the host calls `set_native_text(true)`.
- A long press (500 ms) inside `rect` runs no tap and hands the block to the host: `native_text()` after `scene()`, which then leaves its text out. The host shows the same lines in a read-only `UITextView` (`RustCanvasTextLayer`) with the word pressed selected: system handles, loupe and edit menu.
- A touch outside ends it and is no tap (it may scroll). A sheet over the block, or the block gone, ends it.
- Only painted text is in it. `source` (the text the block was made from; "" for none) makes a wrapped line copy as a space and a real one as a line break.
- Without `set_native_text` nothing changes.

**Selectable text.** `ui.selectable_paragraph(id, text, rect, size, color)`, `ui.selectable_label(id, text, rect, size, bold)`: opt-in, stable id.
- One selection, per widget; byte offsets on grapheme boundaries. Widget gone or text changed clears it (checked every frame).
- The widget call draws the highlight and, while selected, a bubble: **Copy**, **Select All** (`Selection:Copy`, `Selection:SelectAll`). Drawn = tappable = listed.
- Copy: `cx.copy(text)`, ends selection, announces "Copied". A tap elsewhere ends it (the tap still happens).
- Agents: `select <id>`, `select <id> <start> <end>` (bytes, backwards ok), `select <id> "substring"`, `deselect`, `do Select:<id>`, `do Selection:Copy`. `describe()["selection"]` = `{id, start, end, backwards, text, rects, bubble, visible}` (`rects` = drawn highlight); nodes get `selectable`, `selected_text`.
- Finger: long press (500 ms, medium haptic) selects a word; hold and move extends. Two handles (44 pt `GRAB` region each; `describe()["selection"]["handles"]`) move one end; crossing swaps sides. Bubble hides while moving. Regions `rustcanvas.sel.*` never reach `App::on_gesture`. A long press on selectable text in a tappable row selects, no tap.
- Not built: edge autoscroll, double tap.
- Engine: `wrap_ranges`, `spans`, `caret_x`, `index_at`, `boundaries`, `word_at`.

## Text input

`ui.text_field(id, rect, &value, placeholder)`. App owns the string: `App::on_input(field, Input, cx)` (`Text | Backspace | Submit`, `input.apply(&mut s)`). Runtime owns focus (tap focuses; empty space dismisses).

- Host watches `wants_keyboard()`; a hidden view from the plugin kit (iOS `UITextInput`, Android `InputConnection` over an `Editable`) lets the keyboard edit the field: it reads `editor()` when `HostStatus.editor_rev` moves and sends the result to `edit_text`, so composed text (Telex, Pinyin) works anywhere in the value. The host passes `resize` the insets without the keyboard and the keyboard to `set_keyboard_height`: `ui.safe` ends at the keyboard, `ui.bar_inset()` stays the home indicator (a tab bar stays behind the keyboard). A focused field the keyboard covers is scrolled just above it.
- `App::return_key(field)`: `Return | Done | Search` on the keyboard. `cx.dismiss_keyboard()`, `cx.focus_field(id)`, `cx.insert_newline()` (Return in a multi-line field; needs `App::caret_editing`). `ui.scroll_dismisses_keyboard(id)`: dragging that area down onto the keyboard drops focus.
- `ui.text_field_styled(id, rect, &value, placeholder, FieldStyle { size, pad_x, chrome })`; `ui.text_area(id, rect, &value, placeholder, AreaStyle { .. })`: wraps, up to `max_lines`, no box drawn. Device example: `examples/text_input`.
- Agents: `focus <field>`, `type <text>`, `key Backspace|Enter`; `describe()` has `fields`, `keyboard`.
- Default caret: at the end; a long value shows its end.

**Platform text views (opt-in by the host, iOS):** `UiApp::set_native_fields(true)` and, after each `scene()`, `UiApp::text_fields()` (Rust: `Runtime::set_native_fields`, `native_fields`). The plugin kit's `RustCanvasFieldLayer` puts a `UITextView` (`text_area`) or `UITextField` (`text_field`) above the canvas, so QuickType and autocorrect, input methods, the loupe, cursor drag, the space-bar trackpad, selection handles, the edit menu and dictation are the system's. Needs `App::caret_editing`.
- Rust keeps the text and the layout. It draws the box and the placeholder, and leaves out the value, caret, selection and bubble. `describe()` and screenshots are unchanged.
- The view reports through `edit_text`, `focus_field`, `blur_field` and `key(Enter)`. Line breaks survive in a `text_area`.
- `App::input_traits(field) -> InputTraits { autocorrect, capitalize, smart_punctuation }` (all on by default). `InputTraits::PLAIN` for secrets, paths and code.
- A field under a sheet (`inert_since`) or on a screen sliding away is drawn by the canvas and has no view. So is one with something painted over its text, except that the focused field keeps its view, out of sight, to hold the keyboard.
- With platform views, the host's own keyboard view stays unused (`shows_native_fields`).
- An unfocused field inside a scroll area that can scroll passes touches to the canvas (a tap focuses it, a drag scrolls); once focused it is the system's, and a drag on it no longer scrolls the area.

**Caret and selection (opt-in):** `App::caret_editing()` returns `true` and `App::on_edit(field, Edit { range, text }, cx)` (`edit.apply(&mut s)`; typing = empty range, backspace = empty text; typing over a selection or paste = both). `Input::Submit` still goes to `on_input`. No opt-in, no change.
- One `Caret` (bytes, grapheme boundaries), re-checked every frame: field gone clears; shorter value clamps; caret at end follows the end.
- Tap puts the caret; the field scrolls to keep it visible. Long press selects a word (empty spot: caret + menu); hold extends; two handles.
- Bubble: **Cut**, **Copy**, **Paste**, **Select All** (`Selection:Cut|Copy|Paste|SelectAll`). Code shared with selectable text (`FieldInfo::view` = `SelectableInfo`).
- Paste is the runtime's: the `clipboard` reply edits at the caret of that moment (control chars dropped), never reaches `on_host`; nothing if focus was lost.
- Agents: `select <field> <start> <end>` (equal = caret), `select <field> "words"`, `do Select:<field>`, `paste`, `deselect` (range to caret), `type`, `key Backspace`. `describe()["fields"][i]["caret"] = {start, end, backwards, menu}`; `["selection"]` has `"field": true`.
- Limits (canvas-drawn fields, i.e. without platform views): no edge autoscroll while dragging a handle; one line (`text_area` wraps); text being composed is not underlined; no drop handle.

## Scrolling

- `ui.scroll_area(id, rect, content_h, |ui, content_rect| ..)`: clips (`PushClip`/`PopClip`), shifts content, clips hits. `ui.list(id, rect, row_h, count, |ui, i, row_rect| ..)` builds visible rows only. `ui.hscroll_area(id, rect, content_w, ..)`; `scroll_area_axis` takes an `Axis`. `hscroll_area_bare` / `scroll_area_padded_bare` draw no indicator line. `ui.snap_scroll(id, range)` (same frame as the area): a release that would rest inside `(0, range)` settles at 0 or `range`. `ui.follow_end(id)` (same frame): the area opens at its end and stays there while content grows or the keyboard comes up, unless the reader scrolled up. `cx.scroll_to_end(id)` jumps there; `cx.scroll_by(id, dy)` keeps the view still after rows were added above.
- Runtime owns offsets. Fling = exponential decay on the Rust clock at UIScrollView's normal rate (0.998 per ms); touching stops it. Past an end: rubber band, spring back; a fling overshoots and settles.
- `UiApp::wheel(x, y, dx, dy)`: points toward the end, clamps, no bounce. Android mouse/touchpad (`PointerEventType.Scroll`), iOS pointer/trackpad.
- Agents: `describe()["scrolls"]` (axis, offset, max_offset, sizes); `texts`/`actions` only inside the clip. `scroll <area> <offset|top|bottom|by dy>`, `wheel <x> <y> <dx> <dy>`.

**Variable-height rows:** `ui.list_var(id, rect, count, estimate_h, |i, width| height, |ui, i, row_rect| ..)`, `list_var_padded`. Heights e.g. `ui::paragraph_height(text, width, size)`.
- Only rows in view are measured. Unseen rows = `estimate_h`: `describe()` adds `"estimated": true`; `scroll <area> bottom` repeats until the real end.
- A row measured above the top edge corrects the offset by the difference: the screen stays put.
- Rotation re-measures around the top row. Heights kept per index. Hits, `describe()`, a11y come from built rows.
- Cost: visible-row heights per frame; offset table (O(rows)) rebuilt only on a height change.

**Gesture arena** (`rustcanvas/src/runtime.rs`, `Drag`): one sequence, one recognizer.
0. Long press: a touch on `ui.hit_long(rect, tap, long_action)` or `ui.gesture(id, rect, Kinds::LONG_PRESS)` (innermost), not catching a coasting list. Still in slop at touch-down + 500 ms: claims. Fires once (`hit_long` action or `on_gesture(id, GestureEvent::LongPress{x, y})`), cancels the tap, medium haptic; then `HoldMove` / `HoldEnd`. Leaving the slop first kills it. No timers: `frame()` and every pointer event poll the clock (`Up` polls first).
1. Tap: within the slop (10 pt; `UiApp::set_density(px_per_pt)` rounds up to whole pixels). Release on the starting widget.
2. First move past the slop: dominant axis decides (vertical on tie). The innermost scroll area on that axis with room claims it, cancels the tap, stays locked to the axis. `ui.gesture(id, rect, Kinds::DRAG)` competes the same way (either axis; smaller rect is inner; tie: region): `DragStart` / `DragMove{x, y, dx, dy}` / `DragEnd{x, y, vx, vy}`. `Kinds::GRAB` claims at touch-down (handles, sliders, a drawing surface), except where a widget drawn after it lies on top. `Kinds::HORIZONTAL` is a `DRAG` that claims only a mostly horizontal first move (a swipe row in a vertical list).
3. No such area: a touch from empty space is the app's swipe (`on_swipe`, on release).
4. Otherwise decided again every move; an open touch ending on its widget is a tap.

**Two fingers:** `Runtime::touch(id, phase, x, y)` (`pointer` = id 0; `UiApp::touch` is additive). First finger drives the arena. A second finger down while nobody has claimed, midpoint inside a `ui.gesture(id, rect, Kinds::PINCH)` region (innermost): claims, cancels tap and long press. `on_gesture(id, GestureEvent::Pinch { phase, scale, rotation, cx, cy })`: `Begin` (1, 0), `Change` per move, `End` when either finger lifts or on cancel.
- Values are cumulative since `Begin`: scale = distance ratio; rotation in radians, clockwise positive, unwrapped (200 deg = 3.49).
- Ignored: second finger while scroll/drag/long press owns the touch; a third finger; no `PINCH` region under the midpoint. After a pinch the remaining finger does nothing.
- Agents: `pinch <cx> <cy> <scale> [deg]` (two touches 40 pt either side on x, three moves, lift; reply has `began`). `describe()["gestures"]` lists kind `"pinch"`. Example: `examples/gestures`.

A touch on a coasting area catches it (no tap). Gesture regions are clipped by and move with their scroll area. Hosts call `set_density` at start and on scale change. Not built: scroll chaining, modal sheet.

## Safe area

- `ui.viewport` whole view; `ui.safe` minus all insets; `ui.insets` raw.
- `ui.safe_edges(Edges::TOP | Edges::RIGHT)` (`VERTICAL`, `HORIZONTAL`, `ALL`, `NONE`).
- Edge-to-edge lists: `scroll_area_padded` / `list_padded` with the full-bleed rect plus `pad_top` / `pad_bottom`.

## Frosted glass

- `ui.backdrop(rect, radius, blur, tint, edge, fallback)` emits `DrawCmd::Backdrop`. Draw what goes under it first and the bar's content after it.
- What was drawn before it inside the rounded rect is blurred (Gaussian, `blur` pt), saturated, clipped to the shape, then `tint` and a 1 pt `edge` rim (alpha 0 = none) are painted over it.
- Hosts replay the commands before it that reach the rect grown by 3 sigma into an offscreen layer (iOS `GraphicsContext` filter, Android `RenderEffect` on API 31+). Below API 31, or with `blur` 0, they paint `fallback`.
- Headless (`render`): three box passes, a close Gaussian, without the saturation, so a screenshot is a little greyer than a phone.

## Accessibility

Each widget registers a node in the call that draws and hit-tests it (`Ui.nodes`); visible text becomes `text` nodes. Drawn = tappable = described = accessible.

- Roles: `button`, `checkbox`, `switch`, `text`, `textfield`, `scrollarea`.
- Fields: `label`, `rect`, `enabled`, `focused`; where relevant `checked`, `selected`, `value`, `action` (id for `perform`), `long_action` (not mapped by hosts), `id`, `offset`/`max_offset`, `lines`, `live`.
- Reading order; clipped content omitted.
- Raw `ui.hit` takes its label from drawn text; `ui.hit_labeled` / `ui.hit_checkbox` say more ("Delete Buy milk").
- Agents: `describe()["nodes"]`, `reflex -c a11y`.

**Paragraphs:** `ui.paragraph` draws a command per line, registers ONE `text` node (label = whole text, rect = union, `lines` = count). Inside a button, switch, check box or field it is dropped. `describe()["texts"]` stays per line.

**Announcements:**
- `cx.announce(t)` polite (queue max 3; a repeat of a waiting one ignored); `cx.announce_assertive(t)` interrupts. Via the `a11y` plugin.
- `ui.live_region(id, rect, text, Live::Polite | Live::Assertive)`: announced once per change (first appearance and empty text only record).
- Spoken only while VoiceOver / TalkBack is on (iOS `AccessibilityNotification.Announcement`; Android `announceForAccessibility`, `liveRegion`).
- Agents: `describe()["announcements"]` (last 20), `reflex -c announcements`.

**Hosts:** `UiApp.accessibility()` returns a typed list; hosts lay invisible native elements over the canvas only while a screen reader is on. Simulator/emulator have none: launch with `-rustCanvasA11y` (iOS) / `--ez rustCanvasA11y true` (Android). `selectable` is not mapped to a native "Select text" action.

## Navigation

`rustcanvas::Nav<S>`: `push(screen, cx)`, `pop(cx)`, `replace(screen, cx)`, `pop_to_root(cx)`, `top()`, `depth()`. In `view`: `nav.show(ui, |ui, screen| ..)`.

- Transitions, 280 ms, pure functions of the Rust clock: push/pop slide (lower screen moves 30% and dims); replace cross-fades.
- The outgoing screen has no taps, nodes or fields; only the top screen takes touches.
- Give each screen its own scroll-area and text-field ids.

**Back:** override `App::back` (`nav.can_pop().then_some(Action::Back)`). Then `describe()` has `"back": "Back"`, `do Back` works without a button, reflex `back` = system back. Hosts call `UiApp::back()` (false = system handles it) and read `HostStatus.back`: Android `BackHandler` (enabled only while Rust can go back) and the left-edge swipe both act as Back. Example: `examples/counter` (Settings > Details).

**Swipe back:**
- Start: touch within 24 pt of the left edge (`EDGE_BACK_W`), `App::back()` is `Some`; claims at the first rightward-dominant move past the slop. A vertical first move scrolls.
- `App::back_drag(BackDrag::Update(p))` per move (`p` = travel as a fraction of width), then `Commit { v }` / `Cancel { v }` (`v` = widths per ms).
- Forward: `fn back_drag(&mut self, e: BackDrag, cx: &mut Cx) -> bool { self.nav.back_drag(e, cx) }`. `Nav::drag(p, cx)` draws the top screen at `p`; `Nav::drag_end(commit, v, cx)` pops or springs back on the Rust clock (same at 30/60/120 fps).
- Commit when progress projected 150 ms ahead reaches half the width.
- No `back_drag` override: nothing follows the finger; a release after 60+ pt runs `back()`. Android `BackHandler` is an instant `back()`; no predictive back.

## Performance vs native

Native SwiftUI / Compose vs RustCanvas, todo and 2048, release, median of 5 after warm-up. iPhone 15 (iOS 26.6); Galaxy A20 (Android 11, throttles; interleaved rounds). Data: `bench/results/report.md`, `bench/scripts/`.

| Check | Limit | Result | |
|---|---|---|---|
| Rust frame build, p99 | 2 ms | 0.6-2.7 us | pass |
| iPhone 15 hitches (todo idle/fling/typing, 2048) | native + 2 pp | 0 and 0 | pass |
| A20 2048 slides, janky frames | native + 2 pp | 11% vs 24% | pass |
| A20 todo typing, janky / p95 | native + 2 pp / 1.25x | 23% vs 28% / 22 vs 36 ms | pass |
| A20 todo fling, janky | native + 2 pp | 50% vs 42% (noise) | not met |
| A20 todo fling, p95 | 1.25x | 21 vs 21 ms (1.00x) | pass |
| CPU while flinging | 1.5x | A20 1.06x; iPhone 1.50x (native fling 2x longer) | pass / borderline |
| Cold start | native + 100 ms | A20 362 vs 481 ms; iPhone 185 vs 188 ms | pass |
| Touch-to-pixel, A20 (todo chip / 2048 New game) | native + 1 frame | 10 / 14 ms earlier (95% CI -12..-8 / -17..-12) | pass |
| Touch-to-pixel, iOS | native + 1 frame | no device number; simulator: +10 ms (+0.6 frame) | simulator only |

- A20 flips between fast and slow states (fling jank RustCanvas 9-74%, native 5-54%). Medians: close to native, not better.
- Rust is not the bottleneck; host gaps (recomposition, `Paint` per text command, polling inbox, five foreign calls per frame) are fixed.
- Memory: iPhone 1.4-3.4x native (27-61 vs 16-18 MB); A20 less (53 vs 101 MB scrolling).

## Declarative layout

`rustcanvas::layout`: flexbox on [`taffy`](https://crates.io/crates/taffy), ends in plain `Rect`s. It never draws or registers hits, so `describe()` = pixels.

```rust
let l = column().pad(16.0).gap(12.0)
    .child(item("title").h(40.0))
    .child(row().h(48.0).gap(8.0).child(item("field").grow(1.0)).child(item("add").w(80.0)))
    .child(item("list").grow(1.0))
    .child(item("footer").h(52.0))
    .solve(ui.safe);
ui.text_field("new", l["field"], &draft, "What needs doing?");
ui.button(l["add"], "Add", ButtonKind::Primary, Action::Add);
ui.list("rows", l["list"], 64.0, n, |ui, i, r| ..);
```

- Nodes: `column()`, `row()`, `spacer()`, `item(key)`, `text(s, size)` (same engine as `ui.paragraph`).
- Knobs: `w`/`h`, `grow(n)` (CSS `flex: n`), `min_*`/`max_*`, `gap`, `pad`/`pad_xy`/`insets`, `align`/`align_self` (`Stretch` default), `justify` (`Start|Center|End|SpaceBetween|..`).
- Children never shrink: on a small screen `grow` gets 0, fixed controls keep their size.
- Solve into `ui.safe`, `ui.safe_edges(..)`, or `ui.viewport` + `.insets(ui.insets)` on the root.
- Rects are not rounded. A wrong key panics, listing known keys.
- Cost: 130-145 KB (stripped, LTO, size-optimised arm64); about 13 µs per `todo` frame on a laptop. Used by `counter`, `todo`.

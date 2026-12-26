---
name: rustcanvas
description: Write, test and scaffold apps with rustcanvas, a Rust UI framework where the whole UI is Rust and each iOS/Android host is one canvas view. Use when the user wants to write or change a rustcanvas app (App trait, Ui widgets, actions, animations, scroll, text fields), drive or test an app headless (reflex CLI, describe/perform, flow tests, no simulator), or create, scaffold or start a new iOS + Android mobile project with rustcanvas (`rustcanvas new`, scaffold.sh, "UI in Rust", "agent drives the UI").
---

# Build a RustCanvas app

## Start here

1. Install the CLI (it embeds the scaffold: hosts, starter app, plugin kits; this skill is only the guide):
   ```bash
   cargo install rustcanvas-cli
   ```
2. New iOS + Android project: `rustcanvas new <name> [--dest DIR]`.
   To read the hosts, examples or framework source, or to hack on RustCanvas itself, clone `https://github.com/trmquang93/rustcanvas` (then `cargo run -q -p rustcanvas-cli --bin rustcanvas -- new <name>` works from the checkout, and so does `skills/rustcanvas/scripts/scaffold.sh --ui canvas --name MyApp --bundle-id com.acme.myapp --crate my_app --dest DIR` with `RUSTCANVAS=<checkout>`).
   Prerequisites, flags and what it produces: [scaffold.md](scaffold.md).
3. In the new crate: `cargo test` and `cargo run -q --bin reflex -- -c "ls"`; then the sections below.


RustCanvas: state, layout, input, animation and drawing are Rust; hosts only paint. An agent builds and verifies the app through text: `describe()` JSON in, action ids out, flow tests in `cargo test`. No simulator, no screenshots, no sleeps. Design and roadmap: `README.md`. Rules: `CLAUDE.md`.

cargo may not be on PATH (macOS rustup): `export PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH"`.

## 1. The App trait (`rustcanvas/src/app.rs`)

Five required items, the rest have defaults:

| Method | Job |
|---|---|
| `type Action` | everything a user can do (`Clone + PartialEq + Send`); carry data: `Toggle(u32)` |
| `new(&Env) -> Self` | initial state; `env.data_dir` is a writable folder ("" = memory); `env.mailbox.post(event)` from the app's own thread reaches `on_host` and repaints |
| `view(&self, &mut Ui<Action>)` | draw the whole screen, every frame: cheap, no side effects |
| `update(&mut self, Action, &mut Cx)` | change state; `cx.animate(ms)` starts an animation, `cx.now` is the clock |
| `action_id(&Action) -> String` | stable string id (the agent/test API) |
| `parse_action(&str) -> Option<Action>` | inverse; lowercase it so casing never trips agents |

Optional: `on_input(field, Input, cx)` text fields (`caret_editing()` + `on_edit(field, Edit, cx)` for a caret, selection, Cut / Copy / Paste: row "Text input"), `on_swipe(dir, cx)` + `handles_swipes()`, `on_gesture(id, GestureEvent, cx)` (regions from `ui.gesture`, section 3d), `back()` (the action for the system back press, see section 3b), `back_drag(BackDrag, cx)` (the finger-following swipe back: `self.nav.back_drag(e, cx)`), `screen()` (name for `describe`), `state()` (JSON facts to assert on), `dark()`, `images()`, `atlases()`, `plugins()` + `on_host(PluginEvent, cx)` (platform features, section 3c).

A complete minimal app (compiled and tested; copy `examples/counter` for the full crate layout):

```rust
use rustcanvas::{App, ButtonKind, Cx, Env, Stack, Ui};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Add(i64),
    Reset,
}

pub struct Tally {
    n: i64,
}

impl App for Tally {
    type Action = Action;

    fn new(_env: &Env) -> Self {
        Tally { n: 0 }
    }

    fn view(&self, ui: &mut Ui<Action>) {
        let mut col = Stack::new(ui.safe.inset(16.0));
        ui.label(&format!("Total: {}", self.n), col.row(40.0), 28.0, true);
        col.gap(12.0);
        ui.button(col.row(52.0), "+1", ButtonKind::Primary, Action::Add(1));
        col.gap(8.0);
        if self.n != 0 {
            ui.button(col.row(52.0), "Reset", ButtonKind::Secondary, Action::Reset); // offered only when it can do something
        }
    }

    fn update(&mut self, action: Action, _cx: &mut Cx) {
        match action {
            Action::Add(d) => self.n += d,
            Action::Reset => self.n = 0,
        }
    }

    fn action_id(a: &Action) -> String {
        match a {
            Action::Add(d) => format!("Add:{d}"),
            Action::Reset => "Reset".into(),
        }
    }

    fn parse_action(id: &str) -> Option<Action> {
        let id = id.trim().to_lowercase();
        match id.split_once(':') {
            Some(("add", d)) => Some(Action::Add(d.parse().ok()?)),
            None if id == "reset" => Some(Action::Reset),
            _ => None,
        }
    }

    fn state(&self) -> Value {
        json!({ "total": self.n })
    }
}

rustcanvas::host!(Tally);
```

`src/bin/reflex.rs` is `fn main() { rustcanvas::cli::run::<tally::Tally>() }`. `Cargo.toml`: `crate-type = ["staticlib", "cdylib", "lib"]`, a `[[bin]] name = "tally-reflex"`, deps `rustcanvas` (path), `serde_json = "1"`, `uniffi = { version = "0.29", features = ["cli"] }`; in this repo add the crate to the workspace `members` and use `{ workspace = true }`.

## 2. Ui widgets (`rustcanvas/src/ui.rs`)

Coordinates are points. Draw and hit region are registered in the same call.

| Need | Call |
|---|---|
| Screen areas | `ui.viewport` (whole), `ui.safe` (minus insets), `ui.safe_edges(Edges::TOP \| ..)`, `ui.insets` |
| Layout | `Stack::new(rect)` then `.row(h)`, `.gap(g)`, `.y()`, `.remaining()`; `Rect::{inset, columns(n, gap), centered_w, intersect}` |
| Text | `ui.label(s, r, size, bold)`, `ui.muted(..)`, `ui.paragraph(s, r, size, color)` (wraps, returns height), `ui.text(.., TextAlign)`; layout `text(s, size)` nodes wrap too (draw them with `ui.paragraph`). A paragraph is ONE accessibility node (full text, `lines: n`) while `describe()["texts"]` stays per drawn line. Measured with the project's font (`App::fonts()` / `assets/fonts`); `describe()["text_metrics"]` is `font` or `approximate` |
| Status text | `ui.live_region(id, r, text, Live::Polite \| Live::Assertive)` draws the text and the runtime announces it once per change (first appearance and empty text are silent); `cx.announce(text)` / `cx.announce_assertive(text)` for one-offs. Agents read `describe()["announcements"]` / `announcements` |
| Selectable text | `ui.selectable_paragraph(id, s, r, size, color)` (returns height), `ui.selectable_label(id, s, r, size, bold)`: opt-in, stable id. Agent: `select <id>` / `select <id> <start> <end>` / `select <id> "words"`, `deselect`, `do Select:<id>`; while selected the Rust-drawn bubble gives `do Selection:Copy` (-> `cx.copy`, clears, announces "Copied") and `do Selection:SelectAll`; `describe()["selection"]` = `{id,start,end,text,rects,bubble}` (`rects` = the drawn highlight). A changed text or a widget that left the screen clears it; a tap elsewhere ends it. A long press on the text selects the word, holding and moving extends it, two handles (`describe()["selection"]["handles"]`) move one end each; these runtime regions (`rustcanvas.sel.*`) never reach `on_gesture`. Test with `longpress x y` / pointer events and the pinned clock (see testing guide). Text fields: see "Text input" |
| Shapes, icons | `ui.card(r)`, `ui.fill(r, radius, color)`, `ui.image(name, r, tint)` (a **template**: PNG from `App::images`, only its alpha, one tint: white icons), `ui.sprite(name, r)` / `ui.sprite_with(name, r, SpriteOpts { src, rot, pivot, flip_x, flip_y, tint })` (colour art in its own colours; crop `src` in pixels, `rot` radians clockwise around `pivot`, rotation is draw-only so `ui.hit` keeps the unrotated rect), `ui.line(a, b, width, color)` (round caps), `ui.path(&points, PathOpts { closed, fill, stroke, width })` (polygon / polyline of any length, one command, round joins); many pictures in one PNG: `App::atlases()` (`AtlasAsset { name, png, frames }`), then `ui.sprite("<frame>", r)`. Example: `examples/sprites` |
| Tappable | `ui.button(r, label, ButtonKind::{Primary,Secondary,Danger}, action)`, `ui.toggle_row(r, label, on, action)`, `ui.hit(r, action)` on any region, `ui.tab_bar(&[(label, action, selected)])` returns the content rect |
| Long press | `ui.hit_long(r, tap, long_action)` (tap runs one action, a 500 ms hold runs another; both ordinary actions with ids), `ui.hit_checkbox_long(..)`, `ui.gesture(id, r, Kinds::LONG_PRESS \| Kinds::DRAG)` for custom handling in `on_gesture` |
| Not tappable | `ui.disabled_button(r, label)`: not an action, so agents do not see it |
| Text input | `ui.text_field(id, r, &value, placeholder)`; app edits its own string in `on_input` (`input.apply(&mut s)`; `Input::Submit` on Enter); agent: `focus <id>`, `type`, `key Enter`. **Caret, selection, paste (opt-in):** `fn caret_editing() -> bool { true }` and `fn on_edit(&mut self, field, edit: Edit, cx) -> bool { field == "x" && edit.apply(&mut self.s) }` (typing, backspace, typing over a range and paste all arrive as `Edit { range, text }`; `Submit` still goes to `on_input`). Tap = caret, long press = word (or menu on an empty spot), handles, bubble `Selection:Cut/Copy/Paste/SelectAll`; paste is handled by the runtime (never reaches `on_host`). Agent: `select <id> <start> <end>`, `select <id> "words"`, `do Select:<id>`, `paste`, `describe()["fields"][i]["caret"]`. Without the opt-in nothing changes (caret at the end) |
| Scrolling | `ui.scroll_area(id, r, content_h, \|ui, content\| ..)`, `ui.list(id, r, row_h, count, \|ui, i, row\| ..)` (builds only visible rows); `_padded` variants scroll under the bars; `ui.list_var(id, r, count, estimate_h, \|i, width\| height, \|ui, i, row\| ..)` for rows as tall as their content (`ui::paragraph_height`); `ui.hscroll_area` sideways |
| Native view | `ui.native("m", "maps", "map", rect, props, "label", Touch::Native)` (typed: `ui.widget(&Map::new("m"), rect)`) from a plugin that declares the kind (`fn widgets()`). Rust draws a placeholder and registers the slot the host fills with the real view; `describe()["natives"]` = `{id,ns,kind,rect,visible,live,interactive,props,status,drawn}`. Only while visible; clipped by a scroll area; the outgoing screen's slot is `live:false`; a hit fully inside a live slot is not listed (use `Touch::Pass` for a canvas-owned region) |
| Animation | `ui.now`, `rustcanvas::anim::{progress, ease_out, ease_out_back, lerp}`, `ui.animate_until(t)`, `ui.mark()` + `ui.transform_since(mark, dx, dy, alpha)`; theme: `ui.theme.{bg, card, text, muted, accent, danger}`, `rustcanvas::theme::with_alpha` |

Pattern: **offer an action only when it can do something** (Tally hides Reset at zero). `describe()` then lists exactly what is valid, and tests assert it.

## 3. Actions with stable ids

- The id is the contract: `Toggle:1`, `Filter:Active`, `Tab:Settings`, `Reset`. Pick `Name` or `Name:arg`; rename deliberately.
- `describe()` lists an action only if its widget is on screen and not clipped. Each entry is `{id, label, rect}`; `label` is the text drawn inside the rect.
- `do <id>` is refused unless that exact id is listed: `Add:2` fails if only `Add:1` is on screen. The reply `{"ok":false,"error":..,"available":[..]}` names what is valid: read it, do not guess.
- Text fields appear as `Focus:<field>`; apps with `handles_swipes()` get `Swipe:<Dir>`. A `hit_long` action is listed too, with `"via":"long_press"` (`do <id>` runs it; `longpress <id>` presses the real region for 500 ms).
- Put facts worth asserting in `state()` (`{"total": 2}`), not only in drawn text.

## 3b. Screens and navigation (`rustcanvas/src/nav.rs`)

Keep a `rustcanvas::Nav<Screen>` in the app (`Screen` is your own `Copy`/`Clone` enum) and let actions change it:

```rust
Action::Open => self.nav.push(Screen::Details, cx),   // slides in from the right (280 ms, Rust clock)
Action::Back => { self.nav.pop(cx); }                 // slides out; replace(..) cross-fades; pop_to_root(cx)
fn back(&self) -> Option<Action> { self.nav.can_pop().then_some(Action::Back) }   // system back: Android press, `back`; the edge swipe: back_drag
fn view(&self, ui: &mut Ui<Action>) { self.nav.show(ui, |ui, s| match s { Screen::Home => .., Screen::Details => .. }); }
fn screen(&self) -> String { format!("{:?}", self.nav.top()) }                      // and put `nav.depth()` in `state()`
```

- Swipe back: a touch that starts within 24 pt of the left screen edge and moves right is the runtime's, and reaches the app as `back_drag(BackDrag::Update(p) | Commit{v} | Cancel{v}, cx)`. Forward it with `fn back_drag(&mut self, e: BackDrag, cx: &mut Cx) -> bool { self.nav.back_drag(e, cx) }` and the top screen follows the finger, then pops or springs back from where it is (same at any frame rate). Without the override a release after 60 pt just runs `back()`. Test it with `rt.pointer(Down, 10, y)`, `Move`s to `10 + p * width`, `Up` (`examples/counter/tests/flows.rs`, `edge_back_*`); a screen that must not be dragged returns `None` from `back()`.
- Draw a Back button on every pushed screen with the id `Back`; `describe()` then also has `"back": "Back"`, and `do Back` / the `back` command work. Only the top screen's actions are listed: the screens below are not tappable.
- During a transition the screen on its way out is drawn but inert; the top one is tappable where it is drawn. Give each screen distinct scroll-area and text-field ids.
- `describe` / `perform` / `screenshot` settle transitions first. To test mid-transition, pin `rt.clock.set(t)`, dispatch, `rt.clock.skip(140)`, then use `rt.frame()` / `rt.pointer(..)` (never `describe()`, which settles). Example: `examples/counter/tests/flows.rs` (Settings > Details).

## 3d. Long press, drag and pinch (`rustcanvas/src/gesture.rs`, arena in `runtime.rs`)

```rust
ui.hit_long(row, Action::Toggle(id), Action::Pin(id));          // tap = Toggle, hold 500 ms = Pin (medium haptic by itself)
ui.gesture("note", rect, Kinds::LONG_PRESS | Kinds::DRAG);      // handled in on_gesture
fn on_gesture(&mut self, id: &str, ev: GestureEvent, cx: &mut Cx) -> bool {
    match ev { GestureEvent::LongPress { x, y } => .., GestureEvent::HoldMove { .. } | GestureEvent::HoldEnd { .. } => ..,
               GestureEvent::DragStart { .. } | GestureEvent::DragMove { dx, dy, .. } | GestureEvent::DragEnd { vx, vy, .. } => .., }
    true
}
ui.gesture("photo", rect, Kinds::PINCH);                         // two fingers: GestureEvent::Pinch { phase: PinchPhase::Begin|Change|End, scale, rotation, cx, cy }
```
Rules: a long press fires once when the finger stays within 10 pt for 500 ms of the Rust clock; the tap is cancelled; later moves are `HoldMove`, the lift `HoldEnd` (scroll cannot take the touch). Moving past 10 pt first kills it and the scroll area or `DRAG` region under the finger (innermost) wins. Touching a coasting list never starts a long press. `Kinds::GRAB` claims a drag at touch-down, except under a widget drawn after it (a button over a drawing surface still taps). Register regions where you draw them (inside a scroll area they clip and scroll with it); the innermost long press region wins. Give long actions ids like any action (`Pin:1`). Agent: `longpress <x> <y>`, `longpress <action id>`, `hold <x> <y> <dx> <dy>`; `describe()["gestures"]` lists `{id, rect, kinds}`; a node's `long_action` is its long press action. Example: `examples/todo` (long press pins a row), tests `rustcanvas/tests/longpress.rs`.

**Pinch.** A second finger that goes down while nothing owns the first finger's touch, with the midpoint of both inside a `Kinds::PINCH` region, claims it (tap and long press cancelled). `Pinch` values are cumulative since `Begin`: `scale` (1 = unchanged), `rotation` in radians (positive = clockwise on screen, not wrapped), `cx`/`cy` the midpoint. Keep your own zoom state: at `Begin` remember the current value, then `zoom = base * scale`, `angle = base + rotation`. A second finger while a scroll, drag or long press owns the touch, a third finger, or no `PINCH` region under the midpoint is ignored (a scroll in progress is never disturbed); a one-finger app needs nothing. The pinch ends when either finger lifts. Agent: `pinch <cx> <cy> <scale> [deg]` (two touches 40 pt either side of the centre, three moves; the reply has `began`; the app's `state()` shows the result). Example: `examples/gestures` (zoom and turn a card above a scrolling list), tests `examples/gestures/tests/flows.rs`.

## 3c. Plugins: haptics, clipboard, share, ... (`rustcanvas/src/plugin.rs`)

Platform features are calls in `update` and events in `on_host`; the host never gets app logic. Built in: `haptics`, `clipboard`, `a11y`, `open_url`, `share`, `lifecycle`.

```rust
fn update(&mut self, a: Action, cx: &mut Cx) {
    match a {
        Action::Copy => { cx.copy(&self.note); cx.haptic(Haptic::Light); cx.announce("Copied"); }  // polite; cx.announce_assertive(..) interrupts
        Action::Paste => self.waiting = Some(cx.paste()),          // answer arrives in on_host
        Action::Share => cx.share(&self.note),
        _ => {}
    }
}
fn on_host(&mut self, ev: PluginEvent, cx: &mut Cx) -> bool {
    match (ev.ns.as_str(), ev.name.as_str()) {
        ("clipboard", "reply" | "fail") if ev.token() == self.waiting => { self.note = ev.str("text").unwrap_or_default(); true }
        ("lifecycle", "Background") => { /* save */ true }
        _ => false,
    }
}
```
- A call with an answer returns a `Token` (`cx.plugin("ns").call(op, json)`); the `reply` / `fail` event carries it (`ev.token()`). Fire-and-forget calls use `notify`. Replies arrive at the **next frame**, never inside `update`.
- Another crate's plugin: `fn plugins() -> Plugins { Plugins::builtin().with(my_plugin::Battery::new()) }` (static hook, like `images()`).
- Headless runs use each plugin's `fake`, so `cargo test` and `reflex` need no device. Agent view: `describe()["plugins"]` (ns, api, status, state, pending, last 20 calls); reflex `host` (log), `plugin <ns> <op> [json]` (play the platform: `plugin lifecycle Background`, `plugin clipboard set {"text":"x"}`), `host hold on|off`, `host reply|fail <token>`.
- Tests: `rt.plugin::<Clipboard>().unwrap().text`, `rt.host_log()` (redacted: the clipboard shows `<10 chars>`), `rt.frame()` to deliver a reply. Model: `rustcanvas/tests/plugin_flows.rs`, app `examples/plugin_demo/src/app.rs`.
- On a device the host runs the native halves (`RustCanvasPluginKit` / `rustcanvas-plugin-kit`, copied into scaffolded projects; the linked list is the generated `RustCanvasPlugins.swift` / `.kt` from `rustcanvas-plugins.toml`, never hand-edit). Hosts only pump: no app logic. A required plugin without a native half (or another `api`) shows a Rust-drawn "Plugin setup problem" screen (`describe()["screen"] == "PluginError"`, `plugin_problems`); mark a plugin optional with `Plugin::requires()` -> `Requires { rustcanvas_api: 1, required: false }` to drop its calls instead. `register_native` switches the runtime to the queue transport; a host that never calls it keeps the fakes.
- **3D or a game engine.** Not in this crate: `rustcanvas-bevy/` puts a Bevy scene in a native slot (`ui.widget(&BevyView::new("scene").props(json), slot)`, `BevyWorld<S>` as the headless mirror, `ui.hit(slot, Action::Poke)` for taps). Model: `rustcanvas-bevy/example`; recipes: `docs/testing-guide.md` "Bevy". The App trait is unchanged.
- **Third-party plugin (CLI, full guide `docs/plugins.md`).** `rustcanvas plugin new battery` scaffolds a crate + Swift package + Gradle module with a fake (`cargo test` needs no device); `rustcanvas plugin add <path|crate|git>` in an app does every edit (Cargo, `ios/project.yml`, Gradle, permissions after printing and asking: `--yes` / `--no-permissions`, the `.with(..)` line under `// rustcanvas:plugins`, `rustcanvas-plugins.toml`, `RustCanvasPlugins.*`) and is idempotent; `rustcanvas plugin list`; `rustcanvas plugin check` exits 1 naming each unwired piece (run it after any manual edit; inside a plugin folder it compares manifest, Cargo, Swift and Kotlin); `rustcanvas plugin publish --dry-run` then `--bump patch` (credentials only from env vars; no rollback; `--resume`). Never hand-edit `RustCanvasPlugins.*`; `rustcanvas build` regenerates them. Native code of a plugin runs with the app's full rights: read it and the printed permissions before adding. Model: `examples/plugin-battery`. Make the fake label itself (`source: "fake"`) so screenshots are honest.
- A host test of the channel: `examples/plugin_demo/tests/flows.rs` (`UiApp` surface: `status().calls`, `take_calls`, `deliver`).
- **Native widget (a map, a video surface).** A plugin that ships a view declares its kinds (`fn widgets(&self) -> &'static [&'static str] { &["map"] }`) and places it with `ui.native(..)` (above). The runtime sends `native.props` when a view appears or its props change (never otherwise), `native.cmd` for `cx.plugin(ns).notify("native.cmd", json!({"id","name",..}))`, and `native.destroy` 500 ms after the view stopped being drawn (drawing it again first cancels it). The view answers with `native.event`, which the plugin parses into its own type (`Map::moved(&ev, "m")`) for `on_host`. Its `fake` plays the native half headless: `fx.native_ready(call, state)`, `fx.emit_native(id, "moved", data)`, `fx.native_failed(id, why)`. Models: `rustcanvas/tests/native.rs`, `examples/native_widget/` (app + plugin + `tests/flows.rs`). On a device the host's `NativeLayer` puts the real view at the slot (the plugin's native half implements `RustCanvasWidgetProvider`: `makeWidget` -> `RustCanvasWidget{view, update, command, destroy}`); the community plugin `rustcanvas-webview` (github.com/trmquang93/rustcanvas-webview; the framework ships no first-party widget) + `examples/native` are the worked case (`Web::new("w").html(..)`, `WebEvent::parse(&ev)`).

## 4. The loop: describe, perform, verify

`Runtime<A>` (`rustcanvas/src/runtime.rs`, `rustcanvas/src/agent.rs`):

| Call | Returns |
|---|---|
| `rt.describe()` | JSON: `screen`, `dark`, `texts` (visible only), `actions`, `fields`, `scrolls`, `nodes`, `keyboard`, `state`, and `back` (the system back action id, when there is one) |
| `rt.perform("Toggle:1")` | `{"ok":true,"screen":..}` or the refusal with `available` |
| `rt.run_command(line)` | one command line (below) |
| `rt.back()` | the system back press: runs `App::back`; false when there is nothing to go back to |
| `rt.pointer(Phase::Down/Move/Up/Cancel, x, y)` | real hit-testing, scroll, swipe, long press (pin the clock; `rt.clock.set(t + 500)` then `rt.frame()` or `Up` fires it) and drag regions |
| `rt.touch(id, Phase::.., x, y)` | one finger of several (`pointer` is id 0): a second finger on a `Kinds::PINCH` region pinches; see 3d |
| `rt.clock.set(ms)` / `.skip(ms)`, `rt.is_animating()`, `rt.frame()` | test the animation clock |

Commands (`run_command`, the CLI `-c`, the on-device inbox of a debug build): `ls | do <id> | swipe <dir> | tap x y | drag x1 y1 x2 y2 | longpress x y|<action id> | hold x y dx dy | pinch cx cy scale [deg] | focus <field> | type <text> | key <Backspace|Enter> | scroll <area> <offset|top|bottom|by dy> | select <id> [start end|"text"] | deselect | paste | wheel x y dx dy | a11y | announcements | back | host [reply|fail <token> [..] | hold on|off] | plugin <ns> <op> [json] | screenshot <out.png> [scale] | quit`. `;` or newline separates commands (`\;` is a literal `;`). `describe`/`perform` fast-forward animations, so replies are settled states.

Loop: `ls` (read `actions` and `state`), `do <id>`, `ls` again and check `state`/`texts`. A change is done only when the second `ls` shows it.

## 5. Reflex CLI (headless, no simulator)

```bash
cargo run -q -p todo --bin todo-reflex -- -c "ls; do Toggle:1; ls"
cargo run -q -p todo --bin todo-reflex -- -c "focus new_task; type Call mum; key Enter; scroll tasks bottom; tap 100 160"
cargo run -q -p game2048 --bin game2048-reflex -- -c "swipe Left; ls"
cargo run -q --bin tally-reflex -- -c "ls; do Add:1; ls"        # your own app, from its crate dir
```

Options: `--size WxH` (default 393x852), `--insets T,L,B,R` (default 59,0,34,0), `--data-dir DIR`, `-f FILE`; with neither `-c` nor `-f` it reads commands from stdin. `--help` lists commands. State is per process, so chain steps in one `-c` script. Try small and landscape too: `--size 320x568 --insets 20,0,0,0`, `--size 852x393 --insets 0,59,21,59`.

## 6. Flow tests (`tests/flows.rs`, plain `cargo test`)

One test per user flow, through `describe` / `perform` / pointer events. Copy this (compiled and passing):

```rust
use rustcanvas::{Insets, Phase, Runtime};
use serde_json::Value;
use tally::Tally;

fn app() -> Runtime<Tally> {
    let mut rt = Runtime::new(""); // "" = no data dir, nothing saved
    rt.resize(393.0, 852.0, Insets { top: 59.0, left: 0.0, bottom: 34.0, right: 0.0 });
    rt
}

fn ls(rt: &mut Runtime<Tally>) -> Value {
    serde_json::from_str(&rt.describe()).unwrap()
}

fn ok(rt: &mut Runtime<Tally>, id: &str) {
    let r: Value = serde_json::from_str(&rt.perform(id)).unwrap();
    assert_eq!(r["ok"], true, "{id}: {r}");
}

#[test]
fn adding_then_resetting() {
    let mut a = app();
    assert_eq!(ls(&mut a)["actions"].as_array().unwrap().len(), 1, "Reset is not offered at zero");
    ok(&mut a, "Add:1");
    ok(&mut a, "Add:1");
    assert_eq!(ls(&mut a)["state"]["total"], 2);
    assert!(ls(&mut a)["texts"].as_array().unwrap().iter().any(|t| t == "Total: 2"));
    ok(&mut a, "Reset");
    assert_eq!(ls(&mut a)["state"]["total"], 0);
    assert!(a.perform("Reset").contains("\"ok\":false"), "refused again: nothing to reset");
}

#[test]
fn a_real_tap_on_the_listed_rect_does_the_same() {
    let mut a = app();
    let d = ls(&mut a);
    let r = &d["actions"][0]["rect"];
    let (x, y) = (r[0].as_f64().unwrap() as f32 + 5.0, r[1].as_f64().unwrap() as f32 + 5.0);
    a.pointer(Phase::Down, x, y);
    a.pointer(Phase::Up, x, y);
    assert_eq!(ls(&mut a)["state"]["total"], 1);
}

#[test]
fn every_action_fits_on_a_small_screen() {
    let mut a = Runtime::<Tally>::new("");
    a.resize(320.0, 568.0, Insets { top: 20.0, ..Default::default() });
    ok(&mut a, "Add:1");
    for act in ls(&mut a)["actions"].as_array().unwrap() {
        let v: Vec<f64> = act["rect"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
        assert!(v[0] >= 0.0 && v[0] + v[2] <= 320.0 && v[1] + v[3] <= 568.0 && v[3] >= 28.0, "{} {v:?}", act["id"]);
    }
}
```

Always cover: the flow through ids, one real tap on a listed rect (proves what is drawn is tappable), a small screen and a landscape one (`resize(852.0, 393.0, Insets { top: 0.0, left: 59.0, bottom: 21.0, right: 59.0 })`), and for animation pin the clock:

```rust
a.clock.set(5_000);              // never sleep
a.dispatch(todo::Action::Toggle(1));
a.frame();
assert!(a.is_animating());       // mid-animation
a.clock.skip(1_000);
a.frame();
assert!(!a.is_animating());      // settled
```

Text and scroll flows: see `examples/todo/tests/flows.rs`; swipes and animation: `examples/game2048/tests/flows.rs`. Run one app with `cargo test -p todo`, one test with `cargo test -p todo <name>`.

## 7. Common mistakes

| Mistake | Instead |
|---|---|
| Drawing a control with `fill`/`text` and registering `ui.hit` separately, so pixels and taps drift | one widget call (`ui.button`, `toggle_row`, `text_field`); if you must use `ui.hit`, pass the same rect you drew |
| `sleep`, polling or wall-clock time in tests, hosts or `view` | `rt.clock.set/skip`; animate from `ui.now` and `cx.animate(ms)`; `describe`/`perform` already fast-forward |
| Rect math, text wrapping or insets in a Swift/Kotlin host | hosts only paint; layout in `view` from `ui.safe` / `ui.insets`, text via `ui.paragraph` |
| Hard-coded pixel sizes for one phone | derive from `ui.safe`; test `320x568` and landscape |
| Calling `describe()` / `perform` while a test finger is down (it fast-forwards the clock 10 s, so a long press fires) | read rects first, then `rt.clock.set(..)`, `pointer(Down)`, advance the clock, `Up`; assert afterwards |
| `do` an id that is off screen, or with an argument not listed | scroll first (`scroll <area> bottom`); read `available` |
| Asserting on pixels or drawn text only | assert `state()` plus `actions`; text can be clipped |
| Mutating state in `view` | `view` is called every frame; change state only in `update` / `on_input` / `on_swipe` |
| Renaming an action id casually | ids are the API; `parse_action` must accept the old id or tests/agents break |
| Reporting done after a green build | show the second `ls` or the flow test that fails without the change |
| Slow device loops for logic bugs | fix headless first; devices only for host-level issues |
| Expecting a native view's slot while it is scrolled out of view, or wondering why a widget call never fires | a host only creates a view that is at least partly visible: scroll to it (`scroll <area> bottom`) and check `describe()["natives"][i]["drawn"]` |
| Drawing colour art with `ui.image` (it paints a one-colour silhouette: only the alpha is used) | colour art -> `ui.sprite` / `sprite_with`; `ui.image` is for white icons you tint |
| Adding a second place that draws or hit-tests a native view | the one `ui.native` call registers the placeholder, the slot, the node and the `describe` entry together; never register them separately |

## 8. On a device

`rustcanvas::host!(App)` generates `UiApp` for the Swift/Kotlin hosts in `hosts/` (reference host views: copy them into an iOS/Android project). The hosts forward the system back (the Android back press) to `UiApp::back()`; the iOS left-edge swipe is Rust's own (`back_drag`), so an app implements `App::back` and, to follow the finger, `App::back_drag`. A running app reads `<data dir>/agent-in.txt` (same commands) and writes `agent-out.txt`; see `README.md` ("On a device").

## 9. Coming (not on main yet)

The `--widget` template and `plugin add` of a widget into a fresh app, and the video, pay and map plugins, are the next phases (the `NativeLayer` and the reference community widget `rustcanvas-webview`, in its own repo, are done; the framework ships no first-party widget). Check `README.md` roadmap before relying on anything else.

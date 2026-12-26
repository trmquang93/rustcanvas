# RustCanvas

[![CI](https://github.com/trmquang93/rustcanvas/actions/workflows/ci.yml/badge.svg)](https://github.com/trmquang93/rustcanvas/actions/workflows/ci.yml)

**Write a mobile app once, in Rust, and let an AI agent build and test it. A human only checks the result.**

The whole app is Rust: state, layout, input, animation and drawing. Each iOS or Android host is one canvas view
(about 120 lines of Swift or Kotlin, no app logic), so both platforms look pixel-identical. An agent drives the real UI
through plain text and JSON: no simulator, no screenshots to interpret, no flaky waits.

## Contents

- [Why](#why) · [Try it in 1 minute](#try-it-in-1-minute) · [Build your own app](#build-your-own-app)
- [How an agent uses it](#how-an-agent-uses-it) · [Design rules](#design-rules) · [What is in this repo](#what-is-in-this-repo)
- [Run on a device](#run-on-a-device) · [CLI](#cli) · [Reference](#reference) · [Roadmap](#roadmap) · [License](#license)

## Why

A human's only job should be to look at the finished app. So RustCanvas is built for the agent in between:

- **Fast, exact feedback.** Tests are `cargo test` and run in microseconds, with no simulator.
- **The compiler checks the agent's work.** Types and the `Action` enum turn mistakes into compile errors.
- **The agent can verify itself.** `describe()` is built from the frame being drawn, so it cannot drift from the pixels.
- **The agent can prove it to a human.** `screenshot out.png` renders the frame to a PNG headlessly, to attach to each change.
- **Small, consistent API.** Easy for an agent to hold in context and to document in a skill.

Not a goal: matching Flutter's ecosystem (maps, payments, video). Platform features (haptics, clipboard, share) are
[plugins](docs/reference.md#plugins); a big native view is a plugin that provides a view kind, placed with `ui.native(..)`
(see [Native widgets](docs/reference.md#native-widgets)).

## Try it in 1 minute

No simulator needed:

```bash
cargo test                                                        # engine + both apps' flow tests
cargo run -q -p todo --bin todo-reflex -- -c "ls; do Toggle:1; do Filter:Active; ls; tap 100 160"
cargo run -q -p game2048 --bin game2048-reflex -- -c "swipe Left; swipe Up; ls"
cargo run -q -p todo --bin todo-reflex -- -c "do Toggle:1; screenshot /tmp/todo.png"   # a PNG of the screen
```

This is the loop an agent uses:

| Command | What it does |
|---|---|
| `ls` | prints the JSON description: current `screen`, visible `texts`, available `actions` (id, label, rect) and the app's `state` |
| `do <id>` | performs an action; refused, with the list of what *is* available, if it is not on screen |
| `tap` / `drag` / `swipe` | send real pointer events through hit-testing |
| `screenshot <png>` | renders the frame to a PNG (see [Headless screenshots](docs/reference.md#headless-screenshots)) |

## Build your own app

Copy `skills/rustcanvas/` into your agent's skills directory (for example `~/.claude/skills/rustcanvas`, or your project's
`.claude/skills/`). It teaches the agent the `App` trait, widgets, action ids, the `describe` / `perform` loop, the reflex CLI,
flow tests and how to scaffold the iOS + Android project (`skills/rustcanvas/scaffold.md`). It reads everything from a
RustCanvas checkout (`RUSTCANVAS=<path>`), so there is nothing to keep in sync.

With the CLI (see [CLI](#cli)): `rustcanvas new demo`. Without it:

```bash
RUSTCANVAS=/path/to/rustcanvas skills/rustcanvas/scripts/scaffold.sh --name MyApp --bundle-id com.acme.myapp --crate my_app --dest ~/MyApp --ui canvas
```

The host views draw with the project's font, so the font files from `<crate>/assets/fonts/` must also be in each app
(iOS: any folder of the Xcode target, for example `ios/<App>/Fonts/`; Android: `app/src/main/assets/fonts/`; the scaffold
does this). Without them the hosts use the system font and Rust measures approximately.

An app is one `App` impl:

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

## How an agent uses it

Most UI frameworks make an agent guess: it reads pixels, taps coordinates, sleeps and hopes. RustCanvas makes the UI a
semantic, deterministic API, because the same Rust code that draws the screen also describes it.

| An agent needs to | RustCanvas gives it |
|---|---|
| **See** the screen | `describe()` JSON: `screen`, visible `texts`, `actions` (id, label, rect), `fields`, `scrolls`, `nodes` (accessibility tree), `keyboard`, app `state`. It is built from the frame being drawn, so it cannot disagree with the pixels, and anything clipped or scrolled out of view is left out. |
| **Act** | `do <action id>` (stable string ids), `tap` / `drag` / `swipe` / `longpress` / `hold` through real hit-testing, `focus` / `type` / `key` for text, `scroll`. Asking for something not on screen is refused and the reply lists what *is* available. |
| **Wait** | It never has to. Rust owns the clock, animations are pure functions of time, and `describe` / `perform` fast-forward them. Tests and agents run in microseconds and are fully deterministic. |
| **Run anywhere** | Headless CLI (`cargo run -p <app>-reflex -- -c "..."`) on a laptop or CI; on a device a debug build takes the same commands through `agent-in.txt` / `agent-out.txt`. |
| **Show** | `screenshot out.png [scale]` rasterizes the exact frame being drawn (shapes, clips, template images, text) to a PNG, pure Rust, no simulator. |
| **Verify** | Flow tests are ordinary `cargo test` against the real app logic and layout (safe areas, small and landscape screens, scrolling, game over). The same `describe()` is compared with screenshots on iOS and Android. |

Because widgets draw and register their tap region in one call, *what is drawn* and *what is tappable* cannot drift
apart, and every action an agent can send is the same one a finger can.

## Design rules

- **Canvas, not native widgets.** Rust emits `RoundRect | Text | Image` commands in points; hosts only scale and paint. The
  one exception is deliberate: a plugin may provide a **view kind**, and `ui.native(..)` then registers a slot the host fills
  with a real view above the canvas (see [Native widgets](docs/reference.md#native-widgets)). Rust still decides where it goes, and draws a placeholder there.
  Wrapping is done in Rust from shaped glyph metrics of the project's font (approximate without one), so hosts never measure.
- **Immediate mode.** `view()` rebuilds the frame; a widget draws and registers its hit region in one call, so what is drawn and what is tappable cannot disagree.
- **Rust owns time.** `Cx::animate(ms)` / `Ui::animate_until`; hosts loop frames only while `is_animating()`, which stays true until the declared time has been painted. Agents' `describe`/`perform` fast-forward the clock, so tests never sleep.
- **Actions are the API.** Every action has a stable string id; `describe()` lists only actions that are really on screen. This is the agent interface, and humans use the same actions with their fingers.

## What is in this repo

| Path | What |
|---|---|
| `rustcanvas/` | the framework: `App` trait, `Ui` widgets, flex layout, navigation stack, geometry, pointer + multi-touch + swipe handling, clock/easing, agent API, headless CLI, headless PNG renderer (`render` feature), `host!` macro |
| `examples/counter/` | smallest app (tabs, toggle, a pushed details screen) |
| `examples/todo/` | text field, scrolling list, filters, animated check-off |
| `examples/game2048/` | 2048 ported from `rust-core-demo`: rules unchanged, slide/pop/count-up animation from the Rust clock, swipes, saved best |
| `hosts/` | reference host views (`ContentView.swift`, `MainActivity.kt`): paint, touch (every finger with an id), keyboard; copy into a scaffolded project |
| `tools/rustcanvas-cli/` | the `rustcanvas` command: `new`, `build`, `dev`, `agent` (see [CLI](#cli)) |
| `tools/uniffi-bindgen/` | bindgen runner for the generated Swift/Kotlin |

## Run on a device

`host!` generates `UiApp` (`resize`, `pointer`, `touch`, `wheel`, `set_density`, `text_input`, `key`, `editor`, `edit_text`, `set_waker`, `wants_keyboard`, `scene`, `images`,
`is_animating`, `status`, `back`, `describe`, `perform`, `run_command`, `agent_pump`). The host views in `hosts/` (the `rustcanvas` skill ships the same ones) work with any `rustcanvas` app:
copy an example crate, point its `Cargo.toml` at `rustcanvas`, build.

A running **debug** app takes commands from `<data dir>/agent-in.txt` and answers in `agent-out.txt`:

```bash
# iOS simulator
D="$(xcrun simctl get_app_container booted <bundle id> data)/Library/Application Support"
echo "do Toggle:1; ls" > "$D/agent-in.txt"; sleep 1; cat "$D/agent-out.txt"
# Android (quote so the redirect runs as the app, not as the shell user)
adb shell "run-as <package> sh -c 'echo \"do Toggle:1; ls\" > files/agent-in.txt'"
adb shell "run-as <package> cat files/agent-out.txt"
```

Release builds have no inbox: Rust's `pump` does nothing without `debug_assertions`, and the reference hosts watch or poll
only under `BuildConfig.DEBUG` / `#if DEBUG`. The Android app needs `buildFeatures { buildConfig = true }`.

Verified on an iOS simulator and an Android emulator against `describe()`: the `todo` example (real keyboards, scrolling, drag and fling) and `game2048` (real swipes, mid-animation frames).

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

## Reference

Details of how RustCanvas works, one section per topic, in [docs/reference.md](docs/reference.md):

[Headless screenshots](docs/reference.md#headless-screenshots) · [Plugins](docs/reference.md#plugins) · [Native widgets](docs/reference.md#native-widgets) · [Text](docs/reference.md#text) · [Text input](docs/reference.md#text-input) · [Scrolling](docs/reference.md#scrolling) · [Safe area](docs/reference.md#safe-area) · [Accessibility](docs/reference.md#accessibility) · [Navigation](docs/reference.md#navigation) · [Performance vs native](docs/reference.md#performance-vs-native) · [Declarative layout](docs/reference.md#declarative-layout)

## Roadmap

What is left, ordered by how much each helps "agent builds, human verifies the result". Finished items are deleted from this list.

**Text**
- Autoscroll at the edges while selecting
- Drop handle for the plain caret
- Marked-text underline
- One copy of the font: the host takes the bytes from `App::fonts()` instead of a second bundled copy (hosts bundle it for `UiApp::set_fonts` today, so an app that also embeds it ships it twice)
- Bench host generator copies the fonts (it copies only `src/`)

**Navigation and gestures**
- Android predictive back
- Shared-element transitions
- Deep links
- Scroll chaining

**Plugins and distribution**
- Publish the Android kit (`rustcanvas-plugin-kit`) on Maven Central, and replace the placeholder URLs and coordinates in the plugin template
- Prove and declare the minimum supported Rust version (MSRV)

**Native widgets**
- `--widget` template for `rustcanvas plugin new`, and `plugin add` of a widget into a fresh app
- Community plugins (not in this repo): audio, video, pay, map
- Bevy (`rustcanvas-bevy/`, runs on the iOS simulator): fps, thermals and shader compile on a physical iPhone; an Android emulator run (compile-only today); `App::tick` (the Rust clock steps the world instead of a display-link FFI), `ui.entity` and a `native_snapshot` hook (headless screenshot without a test-side blit); the CI job is non-blocking

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this work, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

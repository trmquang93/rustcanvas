# Testing guide

No simulator, emulator or device available? Report **inconclusive**, not done.

## Build output
Everything goes to `.cache/` (gitignored; per checkout and worktree).
- `.cargo/config.toml`: `target-dir = ".cache/target"`.
- Bench hosts: `.cache/bench/<example>/`, `.cache/xcode-dd/`. `rustcanvas build ios` uses the same names inside the app's `.cache/`.
- Never use `/tmp` for builds or set `CARGO_TARGET_DIR` (it overrides the config, brings back multi-GB folders). `mktemp` is for throwaway files.
- Clean: `scripts/clean-cache.sh` (`--worktrees` adds `.claude/worktrees/*/.cache`; `--dry-run` prints sizes; also removes old `target/`).

## Set up
- Rust on `PATH`; on this Mac: `export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"`.
- Headless needs nothing else. Device runs need a project from `skills/rustcanvas/scripts/scaffold.sh --ui canvas` (`skills/rustcanvas/scaffold.md`).

## Drive an app headless
```bash
cargo run -q -p todo --bin todo-reflex -- -c "ls; do Toggle:1; ls"
```
Apps: `counter`, `todo`, `game2048`, `plugin_demo` (binary `<app>-reflex`).

| Want | Use |
| --- | --- |
| commands | `reflex --help` (`HELP` in `rustcanvas/src/agent.rs`); `;` or newline separates; `\;` is literal in `type` |
| options | `--size WxH` (393x852), `--insets T,L,B,R` (59,0,34,0), `--data-dir DIR`, `--fonts DIR`, `-f file`, or stdin |
| small / landscape | `--size 320x568 --insets 20,0,0,0`; `--size 852x393 --insets 0,59,21,59` |
| tap | `do <id>` (no hit-test); `tap x y` (hit-tests; take points from an action's `rect`) |
| text | `focus <field>`, `type <text>`, `key Enter\|Backspace` |
| scroll | `scroll <area> top\|bottom\|by dy\|<offset>` (ids in `scrolls`; `bottom` on a variable-height list repeats to the real end) |
| back | `back` = system back (`ok:false` at root); `do Back` = on-screen button (allowed without one when `ls` shows `"back"`) |
| picture | `screenshot <out.png> [scale]` (default 2 px/pt) replies `{ok, path, width_px, height_px}`; view with Read |

`ls` returns JSON: `screen`, `texts`, `actions` (id, label, rect), `fields`, `scrolls`, `keyboard`, `dark`, `state`. Assert on it, not pictures.

## Automated tests
- `cargo test`; `cargo test -p todo`; add a name for one test. Read the `test result` lines (one ignored doctest in `rustcanvas/src/lib.rs` is expected).
- Flow tests use only `describe` / `perform` / pointer events; copy `app()`, `ls()`, `ok()` from `examples/*/tests/flows.rs`. New widget or behaviour: add one, incl. small and landscape.
- Pixels: `Runtime::screenshot(scale)` has `width()`, `height()`, `pixel(x, y)` (px = pt x scale); see `screenshot_*` and `rustcanvas/src/render.rs`.

### Recipes
**Variable-height list** (`rustcanvas/tests/var_list.rs`, three sizes): assert on row rects in `describe()` across a scroll step, not on `max_offset` (`"estimated": true`).

**Paragraph a11y, announcements** (`rustcanvas/tests/selection.rs`, app `Reader`): `describe()["nodes"]` (one `text` node per paragraph, with `lines`), `describe()["announcements"]`; device queue: `register_native` + `take_calls` (max 3 polite calls wait).

**Selectable text** (`rustcanvas/tests/selectable.rs`, app `Pad`, real font):
- `select <id> "words"`, `select <id> <start> <end>`, `do Select:<id>`, `deselect`.
- `describe()["selection"]["rects"]` = frame `RoundRect`s of radius 3.
- Bubble: tap the rects of `Selection:Copy` / `Selection:SelectAll` in `actions`. Copy: `rt.plugin::<Clipboard>().unwrap().text` (the `host` log shows `<N chars>`).
- Offsets on character boundaries. A widget scrolled out cannot be selected.

**Finger selection** (`rustcanvas/tests/selection_gestures.rs`, app `Pad`):
- Point: `rt.frame().selectables` `caret_point(byte)`. `Down`, `rt.clock.set(t + 500)`, `rt.frame()`, `Move`, `Up`.
- Handles: knob rects in `describe()["selection"]["handles"]`; `Down` on a centre, `Move`, `Up`.
- `describe()` fast-forwards the clock: call it with no finger down, then pin again.

**Field caret** (`rustcanvas/tests/field_caret.rs`, app `Notes`; `Plain` has no `caret_editing`):
- Read `describe()["fields"][i]["caret"]`, `["selection"]` (`"field": true`).
- Points: `f.view.caret_point(byte)` from `rt.frame().fields`, under `let _font = rt.text_scope();` (outside it, text measures with the approximate fallback).
- Long press: pin the clock (+500). Bubble: rects of `Selection:Cut|Copy|Paste|SelectAll`.
- Paste: `plugin clipboard set {"text":".."}` first, then the bubble or `paste`; applied at the next `frame()`. `host hold on` delays the reply (field lost focus).
- Reflex: `select <field> 3 3` (caret), `select <field> "words"`, `paste`.

**Plugins** (`rustcanvas/tests/plugin_flows.rs`, `plugin_*`; app `examples/plugin_demo/src/app.rs`):
- A call in `update` runs the `fake` at once; the reply reaches `App::on_host` at the **next `frame()`**. `describe()` does that; after raw `perform` / `pointer` call `rt.frame()` first.
- Raw state: `rt.plugin::<Clipboard>().unwrap().text`; logs and `describe()` are redacted.
- Queue: `rt.set_transport(Transport::Queue)`, `rt.take_calls()`, `rt.deliver(vec![PluginEvent::reply(..)])`.
- Reflex: `host`, `plugin <ns> <op> [json]`, `host hold on|off`, `host reply|fail <token>`: `cargo run -q -p plugin_demo --bin plugin_demo-reflex -- -c "do Copy; do Paste; host"`.

**`rustcanvas plugin`** (`tools/rustcanvas-cli/tests/plugin.rs`, about 45 s; no Xcode, Gradle, device): scaffolds in a temp dir (crates share `.cache/e2e-plugins`), runs the real binary, publishes nothing, never prints a canary `CARGO_REGISTRY_TOKEN`. Stubs by env var:

| Variable | Replaces |
| --- | --- |
| `RUSTCANVAS_PUBLISH_CARGO`, `RUSTCANVAS_PUBLISH_GRADLE` | `cargo`, `./gradlew` |
| `RUSTCANVAS_CRATES_INDEX` | crates index (`file://` folder) |
| `RUSTCANVAS_MAVEN_LOCAL`, `RUSTCANVAS_MAVEN_CENTRAL_URL` | Maven targets |
| `RUSTCANVAS_PUBLISH_FAIL_AT=cargo\|maven\|tag` | fail one half, then `--resume` |
| `RUSTCANVAS_KIT_TAGS` | kit tags the check sees |

The remote is a local bare git repo.

**Native widgets** (`rustcanvas/tests/native.rs`: three sizes, scroll, push/pop, overdraw, dropped hit, `native.error`; `examples/native_widget/tests/flows.rs`: the `UiApp` surface, `pump` = `take_calls` + `deliver`):
- `ui.native(id, ns, kind, rect, props, label, touch)` / `ui.widget(&w, rect)`. Slot: `rt.slots()` or `describe()["natives"]` (rect, `visible`, `live`, `interactive`, `props`, `status` `"ok"`/`"unknown"`).
- Placeholder = draw commands (in a PNG); the real view exists only on a device.
- `native.props` only on appear or change. `native.destroy` 500 ms after last drawn; redrawing cancels (`rt.clock.set` past it, then `rt.frame()`).
- A view exists only while partly visible: `scroll <area> bottom` first if needed.
- Events: `rt.deliver(vec![PluginEvent { ns, name: "native.event".into(), json: .. }])`.

**Gestures:** `rt.pointer(Phase::Down/Move/Up, x, y)`, pin the clock with `rt.clock.set(ms)` between events; fling speed = distance / ms between first and last move. Start points from `describe()` rects. Arena tests are at the end of `runtime.rs`.

**Long press / drag** (`rustcanvas/tests/longpress.rs`, app `Lab`):
- Pin the clock, `Down`, `rt.clock.set(t + 500)`, then `rt.frame()` or `Up` (polls first).
- Never `describe()` with a finger down: it fast-forwards 10 s and fires the press. Read `["actions"]` / `["gestures"]` first.
- Reflex: `longpress <x> <y>`, `longpress <action id>` (`"via":"long_press"`), `hold <x> <y> <dx> <dy>`; reply `long_press: true|false`.

**Pinch** (`examples/gestures/tests/flows.rs`):
- `rt.touch(id, Phase::.., x, y)` (`pointer` = id 0); reflex `pinch <cx> <cy> <scale> [deg]` (two touches ±40 pt, three moves; reply `began`).
- The midpoint must be inside a `PINCH` region (`describe()["gestures"]`).
- Assert `describe()["state"]` (`scale`, `rotation_deg`, `pinches`, `taps`); scroll: `rt.scroll_offset("page")`.

**Swipe back** (`examples/counter/tests/flows.rs` `edge_back_*`, `rustcanvas/tests/edge_back.rs`):
- `Down` at x = 10 (inside `EDGE_BACK_W`), `Move` to `10 + p * width`, `Up`. Read the dragged screen's x from draw commands (`‹ Back` label: rest + p * width) and the screen under it (`Dark mode`).
- Only the release has a clock: pin it, release, `skip`, `frame()`; `describe()` settles. Never set the clock backwards after a `perform` (it fast-forwards 10 s).
- Frame rate: replay the release at 33 / 16 / 8 ms steps; compare positions at fixed instants.

## On a device
Inbox (debug builds only): `<data dir>/agent-in.txt` in, `agent-out.txt` out (about 250 ms poll; wait 1 s). Commands: root `README.md` "Run on a device".
- Screenshot must match `describe()`. Run flow tests first.
- Units: iOS points; Android pixels = dp x density.
- No labels for UI automation without VoiceOver / TalkBack: tap by `describe()` coordinates or use the a11y overlay.
- Screenshots: `xcrun simctl io <udid> screenshot <file>` (fails into some project folders, `Operation not permitted`: write to `/tmp`), `adb exec-out screencap -p`.
- Android `run-as` needs the Debug APK (`./gradlew :app:assembleDebug --offline`).
- Emulator sim-pool cannot boot: `emulator -avd <name> -no-window -no-audio -gpu swiftshader_indirect`.

**Hosts:** `bench/scripts/make-rustcanvas-host.sh <app>` then `build-rustcanvas-host.sh <app> [ios|android|both]`. App: `todo`, `game2048`, `counter`, `gestures`, `sprites`, `plugin_demo`, `native_widget`, `native`, `text_input`. Output `.cache/bench/<app>/`; bundle `io.github.trmquang93.rustcanvas.bench.<crate, no underscores>`. Debug: `xcodegen generate` + `xcodebuild -configuration Debug -sdk iphonesimulator ...`; `./gradlew :app:assembleDebug --offline`.

**Logs** (every take, call, deliver; idle = silent):
- iOS: `xcrun simctl spawn <udid> log stream --level info --predicate 'subsystem == "io.github.trmquang93.rustcanvas"'`
- Android: `adb -s <serial> logcat -s rustcanvas.plugin`
- Error screen: `xcrun simctl launch --terminate-running-process <udid> <bundle> -rustCanvasOmit clipboard` / `adb shell am start -n <pkg>/.MainActivity --es rustCanvasOmit clipboard`
- `simctl pbcopy` does not change a pool-cloned simulator's pasteboard: type, Copy, Clear, Paste in the app.

**A11y overlay** (no screen reader on simulator/emulator): launch `-rustCanvasA11y 1` / `--ez rustCanvasA11y true`.
- iOS: `axe describe-ui --udid <udid>`; announcements: add `AND category == "a11y"` to the log predicate.
- Android: `adb shell uiautomator dump`, `adb logcat -s rustcanvas.a11y`. Overlay is stale right after launch (built before the first `resize`): tap, then dump.

**Throwaway app on a host** (not in git): `make-rustcanvas-host.sh plugin_demo`, overwrite `.cache/bench/plugin_demo/plugin_demo/src/app.rs`, `build-rustcanvas-host.sh plugin_demo both`.
- Paragraphs / announcements: use `Reader` of `selection.rs` renamed `Notes` / `Action`; expect one `StaticText` (iOS) / `content-desc` (Android) per paragraph.
- Selection: use `Pad` of `selectable.rs` renamed `Notes` / `Action`, drop its `fonts()`; drive by inbox.
  - Android: quotes in `select <id> "words"` do not survive `adb shell`; use `select <id> <start> <end>`.
  - `do Selection:Copy` writes the real clipboard: iOS `xcrun simctl pbpaste <udid>` (clear: `simctl pbcopy <udid> < /dev/null`); Android: clip preview in a screenshot. Logs show `clipboard.copy`.
  - Bubble tap: sim-eyes `tap_at` at its centre / `adb shell input tap`.
  - Finger (`Pad` of `selection_gestures.rs`), iOS (no `simctl` touch; launch `-rustCanvasA11y 1`): sim-eyes `long_press` on the paragraph (selects the centre word), `drag` with `hold_ms` (hold-extend), `swipe` between raw points for a handle (knobs are not elements); `record` start/stop gives a contact sheet.
  - Finger, Android: `adb shell input swipe x y x y 800` = long press. `input draganddrop` moves too early (press dies); use `input motionevent DOWN x y; sleep 0.9; input motionevent MOVE x y ..; input motionevent UP x y`.

**Vietnamese typing** (host `text_input`):
- iOS simulator: `simctl spawn <udid> defaults write -g AppleKeyboards -array "vi_VN-Telex@sw=QWERTY;hw=Automatic" "en_US@sw=QWERTY;hw=Automatic"` and `... -g AppleKeyboardsExpanded -int 1` (without it the list is ignored), relaunch, tap the soft keys (`axe tap`). Injected text skips the input method and proves nothing. VNI: `vi_VN-VNI@sw=QWERTY-Numbers;hw=Automatic`, keys `d9uo7c5 nghie6ng d9uo72ng`.
- Android: Gboard settings, Languages, Add keyboard, "Tiếng Việt"; tap the soft keys (`adb shell input tap`); `input text` skips the input method.
- Pass: `dduwowcj nghieeng dduwowngf` gives "được nghiêng đường"; `select note 8 8` (after "được"), then `s`, gives "đước".

**Plugin channel:** host `plugin_demo`, Debug builds, watch logs. `swift test` in `hosts/ios/RustCanvasPluginKit` runs host tests on macOS.

**Plugin** (`examples/plugin-battery`):
```bash
rustcanvas new demo --bundle-id io.github.trmquang93.rustcanvas.x
rustcanvas plugin add <repo>/examples/plugin-battery
rustcanvas plugin check
rustcanvas build ios        # or android
```
- Android: `adb shell dumpsys battery set level 15` (undo `dumpsys battery reset`).
- iOS simulator has no battery ("unknown"): `rustcanvas agent ios 'plugin battery set {"percent":15,"charging":false}'`.
- Standalone `swift build` / `gradle build` / `cargo publish` of a plugin need the kit and `rustcanvas` published.

**Native widget** (`examples/native_widget`, host `native_widget`): no native half, so the canvas shows the placeholder; the channel runs through `RustCanvasPluginHost`. Log lines: `call maps.native.props token=0` (+ `props` JSON; slot in `describe()["natives"]`); `do Recenter` = one more `native.props`; `do Fit` = one `native.cmd`; `do Hide` = `native.destroy` about 500 ms later; reply = `maps.native.event` and a new center in `describe()["state"]`.

**Real native view** (`examples/native`, crate `native_app`, plugin `rustcanvas-webview`):
```bash
RUSTCANVAS_WEBVIEW_DIR=<checkout of rustcanvas-webview> bench/scripts/make-rustcanvas-host.sh native
bench/scripts/build-rustcanvas-host.sh native both
```
This swaps the in-example `webview` for the plugin and runs `rustcanvas plugin add <checkout>` on the copy.
- Alignment: the view paints a 4 px red frame (`#e00000`). Compare `describe()["natives"][i]["visible"]` (points, via inbox) x pixels per point (iOS width_px / width_pt; Android density / 160) with the red pixels' bounding box: within 1 px.
- Pass: aligned after scroll, push / pop, rotation, keyboard open (it clips the view's bottom edge); "Tap me" raises `Taps` (`describe()["state"]["taps"]`).
- Limits: a page message is not a pointer event; dragging inside the view does not scroll the page.
- `do Web` hides the view (frame-cost baseline); destroyed 500 ms later.
- Android frame cost: `adb shell dumpsys gfxinfo <pkg> reset`, fling, `dumpsys gfxinfo <pkg>` (janky frames, p50 / p90), compare with the view hidden. The emulator shows added cost, not phone feel.
- iOS: slimmed sim-pool clones cannot start WebKit (blank page): use a full device (`xcrun simctl create <name> <iPhone type> <runtime>`), delete after. `axe tap` is too short for the drag: `axe touch --down --up --delay 0.1`.

**Pinch:**
- iOS: XCUITest `pinch(withScale:velocity:)` in `bench/ios-gestures`, launched `-rustCanvasA11y 1`. `make-rustcanvas-host.sh gestures`, `simctl install`, `xcodegen generate` in `bench/ios-gestures`, then `TEST_RUNNER_PINCH_EVIDENCE=<dir> xcodebuild test -project bench/ios-gestures/GestureHarness.xcodeproj -scheme GestureHarness -destination id=<udid>`.
- Android: `bench/scripts/android-gestures-test.sh <adb-serial>` (UiAutomator; adb `input` cannot pinch; first Gradle run needs network for `androidx.test`).

**Long press:** iOS `coordinate.press(forDuration: 0.7)`; Android `adb shell input swipe x y x y 700`.

**Swipe back:**
- iOS: `coordinate(dx: 0.004).press(forDuration:thenDragTo:withVelocity:thenHoldForDuration:)` in `bench/ios-gestures/Tests/EdgeBackTests.swift`; host `counter`; as pinch with `TEST_RUNNER_EDGE_EVIDENCE=<dir>`.
- Android: `adb shell input motionevent DOWN 5 y; MOVE ..; (screenshot); UP`. Gesture navigation owns the left edge: use 3-button navigation or an exclusion rect.

## Bevy (3D in a native slot)
`rustcanvas-bevy/` has its own workspace (root `cargo test` never builds it). Output: `.cache/target-bevy`. Needs rustc 1.97.1 or newer (Bevy 0.20.1, pinned).
```bash
cd rustcanvas-bevy && cargo test      # first build: minutes (about 3 for tests); then seconds
cargo run -q -p bevy_scene --bin bevy_scene-reflex -- -c "ls; do Step; do Faster; do Step; ls"   # headless; state.bevy.entities moves
```
| Layer | Test | Notes |
| --- | --- | --- |
| determinism | `rustcanvas-bevy/tests/determinism.rs` | same steps give the same f32 bits; `Time` is exactly the `dt` passed to `BevyWorld::step`; no GPU |
| flows | `rustcanvas-bevy/example/tests/flows.rs` | three sizes: `describe()["natives"]`, `perform Faster` -> `describe()["plugins"][bevy].state.last_props`, taps in the slot = `Poke`, `Step` moves `state.bevy.entities[0].euler_deg`, `plugin bevy frames {"id":"scene","data":{"n":30}}` advances the mirror |
| pixels | `rustcanvas-bevy/example/tests/offscreen.rs` | Metal offscreen render at slot size x2, readback, test-side blit into `Runtime::screenshot`; prints `SKIPPED` when there is no GPU adapter; `BEVY_EVIDENCE_DIR=<dir>` writes the PNGs |

- Time is a number: `BevyWorld::step(dt_ns)` / `Offscreen::step(dt_ns)` / the host's display-link delta (clamped to 100 ms). Never `Instant`. `FRAME_NS` = one 60 Hz frame.
- The headless screenshot draws the slot as a placeholder; the offscreen image is blitted in by the test (no core hook yet).
- **Trap, no cube and no error:** without winit nobody sends `WindowCreated` / `WindowResized`, the camera gets no size, 0 views are extracted and the slot shows only the clear colour. `surface.rs` sends both; the Swift half logs `cameras=1 sized_cameras=1 extracted_views=1` at frame 60 (`NSLog`, subsystem-less: `log stream --predicate 'eventMessage CONTAINS "rustcanvas-bevy"'`). Feature `diag` logs the same every 240 frames.
- Bevy derive macros (`#[derive(Component)]`) need `bevy` as a direct dependency of the scene's crate.
- One Bevy view per app (the C ABI driver is a singleton). The slot is `Touch::Pass`: Bevy never sees a touch; taps are `ui.hit` actions.

**iOS simulator** (Debug; sim-pool lease, then):
```bash
rustcanvas-bevy/example/make-host.sh                 # host project in .cache/bevy-host (iOS + Android shell, plugin kit, Swift half)
cd .cache/bevy-host/ios && xcodegen generate && xcodebuild -project BevyScene.xcodeproj -scheme BevyScene -configuration Debug -sdk iphonesimulator -destination 'generic/platform=iOS Simulator' ARCHS=arm64 ONLY_ACTIVE_ARCH=YES -derivedDataPath ../dd build -quiet
xcrun simctl install <udid> ../dd/Build/Products/Debug-iphonesimulator/BevyScene.app && xcrun simctl launch <udid> io.github.trmquang93.rustcanvas.bevy.example -rustCanvasA11y 1
```
First build about 10 min (Bevy for macOS for the bindings, and for the simulator). Pass: cube visible in the slot, two screenshots 2 s apart differ, 3 taps in the slot give `taps in slot: 3`, `Faster` spins faster, `bevy frames reported` counts up. Debug build speed on the simulator means nothing; fps, thermals and shader compile need a physical iPhone.
**Android:** compile-only, never run on an emulator. Rust: `cargo check --offline --workspace --lib --target aarch64-linux-android` in `rustcanvas-bevy` with `CC_aarch64_linux_android` / `AR_aarch64_linux_android` pointing into the NDK (`$ANDROID_HOME/ndk/<ver>/toolchains/llvm/prebuilt/darwin-x86_64/bin`). Kotlin half (verified): after `make-host.sh`, copy `rustcanvas-bevy/android/src/main/kotlin/**` into `.cache/bevy-host/android/rustcanvas-plugin-kit/src/main/kotlin/` and run `gradle --offline :rustcanvas-plugin-kit:compileDebugKotlin` there (JDK 21; the standalone `rustcanvas-bevy/android` module has no Gradle wrapper yet).

## Benchmark
`cargo run --release -p rustcanvas-bench` prints frame cost and a pass line and rewrites `bench/results/headless.json`: `git checkout` it unless refreshing results is the task. Device harnesses: `bench/ios-perf`, `bench/native-*`, `bench/scripts`.

## Traps
- `do <id>` for an off-screen action: `ok:false` + `available` list. Read it.
- Clipped or scrolled-out content is absent from `texts` and `actions`: scroll first.
- No sleeps: `describe` / `perform` fast-forward the Rust clock.
- **The PNG is not a device screenshot.** Text uses the same shaped metrics as `describe()`; only glyph rasterization differs. A host without the font uses the system font (widths differ slightly). Missing symbols (emoji) show as a square. No status bar or system chrome. Compare layout, wrapping, colours, not text pixels.
- Font lookup: `App::fonts()`, else `<app crate>/assets/fonts/`, or `--fonts DIR` / `RUSTCANVAS_FONTS`. None: `screenshot` replies `ok:false`, layout is approximate (half size per character). Check `describe()["text_metrics"]`: `"font"` or `"approximate"`.
- Tests needing a font: `App::fonts()` or `FontSource::from_dir(rustcanvas/testdata/fonts)`; example crates find their `assets/fonts` via `CARGO_MANIFEST_DIR`. `Runtime::resize` with a new width re-wraps; wrapped lines are separate `texts` entries.
- `screenshot` needs feature `render` (default in examples and scaffold); `--no-default-features` builds answer `ok:false`.
- `Nav` transitions fast-forward in `describe` / `perform` / `screenshot`. Mid-transition: pin the clock (`rt.clock.set(t)` before the action, then `t + 140`), `rt.frame()`, compare `hits` with `cmds` rects, or use `rt.pointer(..)`; never `describe()` in between (it settles). Models: `examples/counter/tests/flows.rs`.

## The `rustcanvas` CLI
- Run: `cargo run -q -p rustcanvas-cli --bin rustcanvas -- <args>`, or `cargo build -p rustcanvas-cli` then `.cache/target/debug/rustcanvas`. Flags: `rustcanvas <command> --help`.
- `--json`: one JSON object on stdout (tool output on stderr). Exit 0 ok, 1 failed, 2 usage.
- End to end (iOS simulator and Android build verified; Android install / launch / inbox not):
  ```bash
  cd $(mktemp -d) && rustcanvas new demo && cd demo && rustcanvas build ios && rustcanvas build android && cargo test
  ```
  Scaffold outside the repo (inside it Cargo reports a workspace clash).
- `rustcanvas dev ios --device <udid|name> --then "ls"`: rebuild, reinstall, relaunch, return `ls` JSON (about 20 s warm). Always pass `--device` when several are up; without it the CLI takes the only booted one or refuses.
- `rustcanvas build android`: needs `android/gradlew` (scaffold creates it if Gradle is installed), JDK 21 (`JAVA_HOME` or `java_home -v 21`), NDK under `$ANDROID_HOME/ndk`. Missing items are reported together.

# Codebase map

## `rustcanvas/src`
| File | Holds |
| --- | --- |
| `app.rs` | `App` trait (`back`, `plugins()`, `on_host`), `Cx`, `Env` |
| `ui.rs` | `Ui`: draw commands, hit regions, widgets, scroll areas, `list` / `list_var` (`ListMeasure`), safe-area helpers, `native` / `widget`, `snapshot` / `shift_since` / `inert_since` |
| `runtime.rs` | `Runtime<A>`: frame build, gesture arena, multi-touch, scroll motion, keyboard, `back`, clock, `describe` / `perform`, native slots and `native.*` diff |
| `agent.rs` | command parser (`HELP`), JSON replies, inbox pump (`agent-in.txt` / `agent-out.txt`) |
| `cli.rs` | headless `reflex`, `cli::run::<App>()` |
| `nav.rs` | `Nav<S>`: push / pop / replace, transitions, swipe back |
| `gesture.rs` | `Kinds`, `GestureEvent`, `GestureInfo`, `LONG_PRESS_MS` |
| `select.rs` | `Selection`, `SelectableInfo`, `SelOp`, `Caret`; ids `rustcanvas.sel.*` |
| `text.rs` | text engine: shaping, wrap (UAX #14), bidi, selection geometry; `FontSource`, `TextEngine`; feature `shaping` |
| `render.rs` | headless PNG (`render` feature: `tiny-skia`, `fontdue`); `Runtime::screenshot`; test font `rustcanvas/testdata/fonts/` |
| `a11y.rs` | `Role`, `Node`, `A11yNode`, `Live` |
| `plugin.rs` | `Plugin`, registry, `PluginCall` / `PluginEvent`, transports, `register_native` handshake, built-ins, widget channel (`NATIVE_DESTROY_MS`) |
| `native/mod.rs` | `NativeSlot`, `NativeInfo`, `Touch`, `Widget` trait; slots reach hosts as `DrawCmd::Native` |
| `draw.rs`, `geom.rs`, `anim.rs`, `theme.rs` | draw commands and input types; rects and insets; easing; colours |
| `lib.rs` | re-exports; `host!` macro (UniFFI `UiApp`) |

## Elsewhere
| Path | Holds |
| --- | --- |
| `examples/counter`, `todo`, `game2048` | sample apps (`game2048/src/game.rs`: rules) |
| `examples/sprites` | colour sprites, `ui.line`, `ui.path`, atlas frames |
| `examples/gestures` | pinch / rotate card above a list |
| `examples/plugin_demo` | notes app on the built-in plugins; plugin-channel device app |
| `examples/native_widget` | `Maps` widget plugin (Rust + fake) and `ui.native` screen |
| `examples/native` | web view device app (crate `native_app`); `webview` module copies `rustcanvas-webview` |
| `rustcanvas-bevy/` | Bevy in a native slot; own `[workspace]`, own `Cargo.lock`, target `.cache/target-bevy`: `src/widget.rs` (`BevyView`, `BevyPlugin` + fake), `world.rs` (`Scene`, `BevyWorld`: deterministic headless driver), `render.rs` (shared renderer app), `surface.rs` (host surface, `WindowCreated` / `WindowResized`, `Driver`), `ffi.rs` (`ffi!`: `rcb_*` C ABI, Android JNI), `offscreen.rs` (feature `offscreen`: verifier); `ios/` Swift half, `android/` Kotlin half (compile-only) |
| `rustcanvas-bevy/example` | crate `bevy_scene`: cube app (`Faster`, `Reset`, `Step`, taps in the slot), `reflex` bin, `make-host.sh` (iOS host under `.cache/bevy-host`) |
| `examples/plugin-battery` | model plugin: Rust, Swift package, Gradle module |
| `skills/rustcanvas/` | agent skill: `SKILL.md`, `scaffold.md`, `scripts/` (`add-plugin-kit.sh`, `gen-plugins.py`), `templates/` (`plugin/`: `plugin new` template) |
| `tools/rustcanvas-cli` | `rustcanvas`: `new`, `build`, `dev`, `agent`, `plugin`; `embedded/` scaffold copy |
| `tools/rustcanvas-cli/src/plugin/` | `new.rs`, `add.rs`, `edit.rs`, `manifest.rs`, `check.rs`, `list.rs`, `publish.rs` |
| `tools/uniffi-bindgen` | Swift/Kotlin bindgen runner |
| `hosts/ios/RustCanvasPluginKit`, `hosts/android/rustcanvas-plugin-kit` | native plugin + widget side (`RustCanvasPluginHost`, `RustCanvasNativeLayer`) |
| `hosts/ios/ContentView.swift`, `hosts/android/MainActivity.kt` | canvas host views |
| `bench/` | `src/main.rs` headless benchmark; `ios-perf`, `native-*`, `scripts/` device harnesses |
| `scripts/` | `clean-cache.sh`, `mirror-kits.sh`, `test-mirror-kits.sh`, `kit-overlay/` |

## Which test guards what
Three sizes = portrait, small, landscape.

| Area | Test |
| --- | --- |
| widgets, approximate wrap | `rustcanvas/src/ui.rs` |
| text engine, font hand-over | `rustcanvas/src/text.rs`; `rustcanvas/tests/text_flows.rs` |
| pointer, arena, scroll | `rustcanvas/src/runtime.rs` (arena tests at the end) |
| long press, drag regions | `rustcanvas/tests/longpress.rs` (`longpress_*`, `drag_*`); `longpress_*` in `examples/todo/tests/flows.rs` |
| pinch, multi-touch | `examples/gestures/tests/flows.rs` |
| paragraph node, live regions, announcements | `rustcanvas/tests/selection.rs` (`a_paragraph_*`, `*live*`, `*announce*`); `rustcanvas/src/a11y.rs` |
| finger word select, handles | `rustcanvas/tests/selection_gestures.rs`; `word_at_*` in `text.rs` |
| selectable text, highlight = pixels, Copy | `rustcanvas/tests/selectable.rs`; `wrap_ranges_*`, `a_range_is_drawn_*`, `boundaries_*` in `text.rs` |
| field caret, Cut / Copy / Paste | `rustcanvas/tests/field_caret.rs` |
| keyboard composing in a field (Telex) | `rustcanvas/tests/input_method.rs`; kits: `TextInputTests.swift`, `TextInputTest.kt` |
| events from an app's own thread wake the host | `rustcanvas/tests/mailbox.rs` |
| variable-height lists | `rustcanvas/tests/var_list.rs`; `ui.rs` |
| renderer pixels, sprites, lines, paths | `rustcanvas/src/render.rs` (`sprite_*`, `line_*`, `path_*`) |
| sprites, lines in the scene, atlas | `ui.rs` (`sprite_*`, `rotated_sprite_*`), `agent.rs` (`visible_*`), `draw.rs` (`atlas_frames_*`); `examples/sprites/tests/flows.rs` |
| `screenshot` vs `describe()` | `screenshot_*` in `examples/<app>/tests/flows.rs` |
| navigation, swipe back | `rustcanvas/src/nav.rs`; `examples/counter/tests/flows.rs` (`edge_back_*`); `rustcanvas/tests/edge_back.rs` |
| plugins: calls, replies, transports, errors, optional | `rustcanvas/tests/plugin_flows.rs` (`plugin_*`) |
| plugin channel as a host sees it | `examples/plugin_demo/tests/flows.rs` (`host_*`) |
| Swift kit: take per burst, batching, native widget geometry | `swift test` in `hosts/ios/RustCanvasPluginKit` (`RustCanvasGeometryTests`) |
| native widgets headless, widget channel | `rustcanvas/tests/native.rs` (three sizes; app `Widgets`) |
| widget channel via `UiApp`, error screen | `examples/native_widget/tests/flows.rs` |
| a plugin's own flows | `examples/plugin-battery/tests/flows.rs` (`battery_*`) |
| `rustcanvas plugin` end to end | `tools/rustcanvas-cli/tests/plugin.rs` |
| widget plugins end to end | `tools/rustcanvas-cli/tests/widget.rs` |
| CLI usage, scaffold, plugin-kit script | `tools/rustcanvas-cli/tests/cli.rs`, `add_plugin_kit.rs` |
| embedded scaffold = repo | `tools/rustcanvas-cli/tests/embedded.rs` |
| agent command parsing | `rustcanvas/src/agent.rs` |
| CLI args, project detection | `tools/rustcanvas-cli/src/*.rs` (build / dev / agent need Xcode or Gradle: [testing-guide.md](testing-guide.md#the-rustcanvas-cli)) |
| Bevy: determinism (same inputs, same f32 bits; wall clock never leaks in) | `rustcanvas-bevy/tests/determinism.rs` |
| Bevy slot flows (describe, perform, taps in the slot, mirror, three sizes) | `rustcanvas-bevy/example/tests/flows.rs` |
| Bevy pixels (offscreen render, blit into `Runtime::screenshot`) | `rustcanvas-bevy/example/tests/offscreen.rs` |
| each app's flows, sizes, inbox | `examples/<app>/tests/flows.rs` |

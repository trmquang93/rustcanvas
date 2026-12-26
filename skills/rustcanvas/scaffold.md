# Scaffold an iOS + Android project

Part of the `rustcanvas` skill ([SKILL.md](SKILL.md) teaches the app itself). Default `--ui canvas` is the RustCanvas path; `native` keeps SwiftUI/Compose screens over a Rust logic core.

```
SwiftUI UI ──┐                      ┌── Jetpack Compose UI
   Swift bindings (generated)   Kotlin bindings (generated)
             └───── Rust core (UniFFI) ─────┘
```

One Rust crate holds the logic and tests. Swift and Kotlin bindings are generated from it. UI, system APIs (StoreKit, Play Billing, push, camera) stay native.

## 1. Collect inputs (ask only what is missing)

| Input | Rule | Example |
|---|---|---|
| App name | PascalCase letters/digits | `MyApp` |
| Bundle id | lowercase dotted; iOS bundle id = Android package | `com.acme.myapp` |
| Crate name | snake_case; Swift module `<crate>FFI`, Kotlin package `uniffi.<crate>` | `my_core` |
| Destination | missing or empty dir | `~/Projects/MyApp` |
| Platforms | default both (`--no-ios` / `--no-android`) | |
| UI mode | `native` (default) or `canvas`, see below | `--ui canvas` |

If the user names an existing project to extend, do not scaffold over it: copy the pieces you need from `templates/` instead.

## 2. Check prerequisites (try, do not assume)

```bash
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"
cargo --version; rustup target list --installed   # need aarch64-apple-ios, aarch64-apple-ios-sim, aarch64-linux-android
xcodegen --version                                 # iOS
ls "${ANDROID_HOME:-$HOME/Library/Android/sdk}/ndk"; /usr/libexec/java_home -v 21   # Android: NDK + JDK 21
```

Fix what is missing (ask before installing software):
- `brew install rustup xcodegen`, then `rustup default stable` and `rustup target add aarch64-apple-ios aarch64-apple-ios-sim aarch64-linux-android`.
- Do not pipe `curl | sh` to install rustup; use Homebrew.
- Android SDK + NDK: Android Studio, or `sdkmanager "ndk;28.2.13676358" "platforms;android-36"`.

## 3. Scaffold

```bash
skills/rustcanvas/scripts/scaffold.sh \
  --name MyApp --bundle-id com.acme.myapp --crate my_core --dest ~/Projects/MyApp
```

The `rustcanvas` CLI (`cargo install rustcanvas-cli`; source in `tools/rustcanvas-cli` of the RustCanvas repo; 0.1.1 embeds the scaffold, so no clone is needed) wraps this script for canvas projects: `rustcanvas new <name>` runs it with `--ui canvas` and derives the names, and `rustcanvas build|dev|agent` then drive the generated `build-*.sh` / Xcode / Gradle; it reads `CRATE=` / `APP=` from `build-*.sh`, the bundle id from `ios/project.yml` or `android/app/build.gradle.kts`, so keep those lines. The script stays the single source of the scaffold logic and keeps working when copied out (`RUSTCANVAS=<checkout>`).

Add `--ui canvas` when Rust should own the whole UI (layout, input, animation, screens) and each host is a single canvas view; this also gives agents a way to drive and test the app (headless `reflex` CLI, `describe`/`perform`, flow tests). The app is then a RustCanvas app: this skill stores none of the framework. Read the repo's `README.md` (design, agent API, widgets) and `examples/` before writing UI. Default `native` keeps SwiftUI/Compose screens over a Rust logic core.

Pick `canvas` for games, custom-drawn or highly interactive UIs, and anything an agent must test end to end; pick `native` for form/list apps that should feel platform-native (accessibility, text input, system controls).

It copies `templates/`; for `--ui canvas` it also copies the starter app (`examples/counter`), its flow tests, the `reflex` CLI, the host views (`hosts/`) and the project's font files (copied into each app bundle; the host views draw with them) from this repo, plus the plugin channel's native side (`hosts/ios/RustCanvasPluginKit`, `hosts/android/rustcanvas-plugin-kit`, `rustcanvas-plugins.toml`, generated `RustCanvasPlugins.swift` / `.kt`; `scripts/add-plugin-kit.sh`), and points the crate at `rustcanvas` by path (set `RUSTCANVAS=<path to a rustcanvas checkout>` when the skill was copied out of the repo). It substitutes names, creates the Android package directories and (best effort) the Gradle wrapper. New projects carry the `// rustcanvas:plugins` marker in `fn plugins()`; add third-party plugins with `rustcanvas plugin add` (see `docs/plugins.md`). It never runs `git init`, builds, or installs anything.

## 4. Verify before reporting done

Pass condition: the counter screen shows "Hello, <App>, from Rust!" and `7` after launching with the autoplay hook, on every platform generated.

```bash
cd <dest>/<crate> && cargo test                                     # 2 tests pass
cd <dest>/ios && xcodegen generate                                  # builds Rust + bindings, then the project
xcodebuild -project <App>.xcodeproj -scheme <App> -configuration Debug -sdk iphonesimulator \
  -destination 'id=<sim udid>' -derivedDataPath ../.cache/xcode-dd build
xcrun simctl install <udid> ../.cache/xcode-dd/Build/Products/Debug-iphonesimulator/<App>.app
xcrun simctl launch <udid> <bundle id> -autoplay 7                  # then screenshot
cd <dest>/android && ./gradlew :app:assembleDebug                   # JAVA_HOME = JDK 21
adb install -r app/build/outputs/apk/debug/app-debug.apk
adb shell am start -n <bundle id>/<bundle id>.MainActivity --ei autoplay 7   # then screencap
```

For `--ui canvas` also run the headless checks (no simulator needed) and one live agent round trip:

```bash
cd <dest>/<crate> && cargo test                                              # unit + tests/agent_flows.rs
cargo run -q --bin reflex -- -c "ls; do Increment; do Tab:Settings; ls"      # JSON replies
cargo run -q --bin reflex -- -c "do Increment; screenshot /tmp/shot.png"      # PNG to look at / attach
# running debug app (release builds have no inbox): write commands to the inbox, read replies, screenshot, compare picture with JSON
D="$(xcrun simctl get_app_container <udid> <bundle id> data)/Library/Application Support"
echo "do Increment; ls" > "$D/agent-in.txt"; sleep 1; tail -1 "$D/agent-out.txt"   # count is 8 after -autoplay 7
```

Take screenshots as evidence. `simctl io` cannot write to external volumes in some setups; write to `/tmp` then copy. If a simulator, emulator or device is not available, say **inconclusive** instead of done.

## 5. Daily workflow

| Change | Do | Wait |
|---|---|---|
| Logic | `cargo test` (or `cargo watch -x test`) | ~1 s |
| UI | build in Xcode / Android Studio; Rust is not rebuilt if unchanged | normal |
| Rust logic, then run the app | Xcode Run / Gradle build; both call `build-*.sh dev` | ~8–14 s |
| New or changed Rust API | same; bindings regenerate only when they differ | a few s more |
| Release | Xcode Release config / `assembleRelease` (LTO, both iOS slices) | ~1 min |

In `canvas` mode, do UI work in Rust (`cargo test`, `reflex`) and rarely touch the hosts (they come from RustCanvas's `hosts/`; to update one, copy it again together with the plugin kit: host views call `RustCanvasPluginHost` and need `RustCanvasPlugins.*`, see `scripts/add-plugin-kit.sh`); a Rust-only change still needs one iOS/Android rebuild to see it on screen. Host gotchas (insets, keyboard, repaint, text baseline) are already handled there.

Scripts: `build-ios.sh [dev|release]`, `build-android.sh [dev|release]`. Dev = debug profile, one slice. The profile follows the build, not its name: a debuggable Android variant and an Xcode configuration that defines `DEBUG` get dev, everything else release. Output: iOS `build/lib/<sdk>/lib<crate>.a` + `build/headers`; Android `arm64-v8a/lib<crate>.so` in the directory Gradle passes per variant (`build/jniLibs/<mode>` when run by hand). Generated bindings (`ios/<App>/Generated`, `android/.../java/uniffi`) are gitignored and recreated by the scripts.

Extending the API: edit `<crate>/src/lib.rs`. `#[uniffi::export]` functions, `#[derive(uniffi::Object)]` (shared, behind `Mutex`), `uniffi::Record`, `uniffi::Enum`, `uniffi::Error`. Keep the UI-facing API small and stable: every change regenerates bindings. Keep deterministic logic (seeded RNG) so tests and both platforms agree.

## 6. Gotchas already solved in the templates (keep them)

| Symptom | Cause | Template's fix |
|---|---|---|
| App links an old Rust build (one build behind) | Xcode copies XCFramework contents before a pre-build script finishes, and caches it | Rust build is an aggregate target `RustCore` the app depends on; app links `build/lib/<sdk>/lib<crate>.a` directly, no XCFramework |
| `cannot find 'Counter' in scope` on a fresh checkout | `xcodegen` ran before `Generated/<crate>.swift` existed | `preGenCommand: ../build-ios.sh dev` in `project.yml` |
| Host cargo build fails inside Xcode | Xcode exports an iOS `SDKROOT` | script runs host cargo with `env -u SDKROOT ...` |
| Xcode relinks / recompiles every build | files rewritten with identical content | `sync_file` copies only when content differs; bindings compared in a temp dir |
| Gradle: "Inconsistent JVM target (17 vs 21)" | Java and Kotlin default to different targets | `compileOptions` set to 21; no `kotlinOptions` (removed in Kotlin 2.3) |
| `alias` clash in zsh when scripting (`gb`, `gs`) | zsh aliases | use descriptive function names |
| ktlint warning during Kotlin bindgen | ktlint not installed | `--no-format` |
| Exported object named `App` clashes with SwiftUI | `App` is a SwiftUI protocol | name it `UiApp` / `GameApp` |
| iOS dev build fails linking x86_64 | xcodebuild defaults to all archs | `ARCHS=arm64 ONLY_ACTIVE_ARCH=YES` |
| Rust-only API (not `#[uniffi::export]`) is missing in Swift/Kotlin | only exported items are bound | put agent methods in the exported `impl` (the canvas template does) |
| Build scripts sandboxed in Xcode | `ENABLE_USER_SCRIPT_SANDBOXING` | set to `NO` on `RustCore` |

## 7. Device builds, signing, distribution

- iPhone: `xcrun devicectl list devices`, then `xcodebuild ... -destination id=<udid> -allowProvisioningUpdates DEVELOPMENT_TEAM=<team id>`, `xcrun devicectl device install app`, `... process launch --terminate-existing <bundle id> -- -autoplay 7`, `devicectl device capture screenshot --destination /tmp/x.png`. Auto-signing registers an App ID under the user's team: say so. Do not write a team id into a repo that may be public.
- Android phone: enable USB debugging, `adb devices`. Only `arm64-v8a` is built; for x86_64 emulators add the `x86_64-linux-android` target in `build-android.sh` and to `abiFilters`.
- Sharing the library with other apps: pack manually (not part of the scripts):
  `xcodebuild -create-xcframework -library <crate>/target/aarch64-apple-ios/release/lib<crate>.a -headers build/headers -library <crate>/target/aarch64-apple-ios-sim/release/lib<crate>.a -headers build/headers -output build/<Crate>FFI.xcframework`; for Android ship the `.so` in `jniLibs/` or an AAR.

## 8. Version pins in `templates/` (bump when they age)

UniFFI 0.29, AGP 8.13.2, Kotlin / Compose compiler plugin 2.3.21, Compose BOM 2026.02.01, activity-compose 1.12.4, JNA 5.14.0, compileSdk/targetSdk 36, minSdk 24, iOS 17, NDK API 24, Gradle 8.13. If a build fails on a version, update the pin in the template and re-run the verification in section 4.

## 9. Files

`templates/` native starter, `scripts/scaffold.sh`, `scripts/fetch-icons.sh` (Iconify to PNG via `sips`, canvas mode). Canvas mode takes its app, tests and hosts from this repo (`examples/counter`, `hosts/`) and the design from `README.md`.

## 10. Report

End with what only the user can do (physical device, signing, store accounts), as a short numbered list. Skip the list if nothing is needed. Never commit, push or open a PR unless asked.

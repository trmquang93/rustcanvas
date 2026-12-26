# CI

[`.github/workflows/ci.yml`](../.github/workflows/ci.yml) runs on push to `main` and on every pull request. Headless only. A newer run of the same ref cancels the older one. The token is read-only; there are no secrets. (`mirror-kits.yml` is a separate workflow.)

| Job | Runner | Runs | Blocks merge |
| --- | --- | --- | --- |
| `rust` | ubuntu, macos | `cargo test --workspace --no-fail-fast` | yes |
| `fmt-clippy` | ubuntu | `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` | yes |
| `swift-kit` | macos | `swift build`, `swift test` in `hosts/ios/RustCanvasPluginKit` | yes |
| `android-kit` | ubuntu | `./gradlew assembleDebug testDebugUnitTest` on the Android kit, laid out like its mirror | yes |
| `template-profile` | ubuntu | `scripts/test-template-profile.sh`: real Gradle builds of a scaffolded game, fake cargo; which Rust profile each variant packages | yes |
| `bevy` | macos | `cargo test` in `rustcanvas-bevy` (own workspace, Metal offscreen); runs only when `rustcanvas-bevy/**`, `rustcanvas/**` or the workflow changed; a cold build takes minutes | **no** (`continue-on-error`) |

## Run the same checks locally
```bash
cargo test --workspace --no-fail-fast
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
(cd hosts/ios/RustCanvasPluginKit && swift build && swift test)
scripts/test-template-profile.sh   # JDK 21 and the Android SDK with an NDK
(cd rustcanvas-bevy && cargo test)   # not blocking in CI
kit=$(mktemp -d) && cp -R hosts/android/rustcanvas-plugin-kit/. "$kit" && cp -R scripts/kit-overlay/android/{gradle,gradlew,settings.gradle.kts} "$kit" && (cd "$kit" && ./gradlew assembleDebug testDebugUnitTest)
```
The Android build needs JDK 21 and the Android SDK (`ANDROID_HOME`, platform 36).

## Not covered
- Bevy on the iOS simulator or a device, Android (`cargo check --target aarch64-linux-android`, Kotlin compile in the generated host): local only ([testing-guide.md](testing-guide.md) "Bevy").
- iOS simulator or device runs, the reference iOS host, `rustcanvas build ios`.
- Android emulator or device runs, the reference Android host, `rustcanvas build android` (NDK), Android unit tests (the kit has none).
- Benchmarks (`bench/`) and device perf harnesses.
- Kit mirroring (`mirror-kits.yml`, `scripts/test-mirror-kits.sh`).
- Windows.

Device recipes: [testing-guide.md](testing-guide.md).

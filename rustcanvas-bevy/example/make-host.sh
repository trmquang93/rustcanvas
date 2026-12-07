#!/usr/bin/env bash
# Builds the iOS host project (and the Android shell) for the Bevy example app under <repo>/.cache/bevy-host/.
#   rustcanvas-bevy/example/make-host.sh [dest]        then, for the iOS simulator (Debug):
#   cd <dest>/ios && xcodegen generate && xcodebuild -project BevyScene.xcodeproj -scheme BevyScene -configuration Debug \
#     -sdk iphonesimulator -destination 'generic/platform=iOS Simulator' ARCHS=arm64 ONLY_ACTIVE_ARCH=YES -derivedDataPath ../dd build
# Adapted from bench/scripts/make-rustcanvas-host.sh: same template, same ContentView, same plugin kit. Differences: the crate is
# this example (with the path to rustcanvas-bevy), and the plugin's Swift half is copied into the app target and registered by hand
# (a published plugin would be a package added by `rustcanvas plugin add`). Nothing under the repo's hosts/ or bench/ is touched.
# Never needs the network except the first `cargo build` (crates) and `xcodegen`.
# In-place sed that works with both BSD (macOS) and GNU (Linux) sed: `sed -i ''` is BSD-only. Last argument is the file.
sedi() { local f="${!#}" t; t="$(mktemp)" && sed "${@:1:$#-1}" "$f" > "$t" && cat "$t" > "$f"; local rc=$?; rm -f "$t"; return $rc; }
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"          # <repo>/rustcanvas-bevy/example
BEVY="$(cd "$HERE/.." && pwd)"                 # <repo>/rustcanvas-bevy
REPO="$(cd "$BEVY/.." && pwd)"
TEMPLATE="$REPO/skills/rustcanvas/templates"
NAME=BevyScene; CRATE=bevy_scene; BUNDLE=io.github.trmquang93.rustcanvas.bevy.example
DEST="${1:-$REPO/.cache/bevy-host}"
rm -rf "$DEST"; mkdir -p "$DEST"
cp -R "$TEMPLATE/." "$DEST/"; mv "$DEST/gitignore" "$DEST/.gitignore"
rm -rf "$DEST/plugin" "$DEST/plugin-widget"
K="$DEST/android/app/src/main/kotlin"
mkdir -p "$K/${BUNDLE//.//}"; mv "$K/__BUNDLE_PATH__"/* "$K/${BUNDLE//.//}/"; rmdir "$K/__BUNDLE_PATH__"
grep -rIl '__[A-Z_]*__' "$DEST" | while read -r f; do sedi -e "s/__APP_NAME__/$NAME/g" -e "s/__BUNDLE_ID__/$BUNDLE/g" -e "s/__CRATE__/$CRATE/g" "$f"; done
find "$DEST" -depth -name '*__APP_NAME__*' | while read -r f; do mv "$f" "$(dirname "$f")/$(basename "$f" | sed "s/__APP_NAME__/$NAME/g")"; done
rm -rf "$DEST/__CRATE__"
chmod +x "$DEST"/build-*.sh

# The example crate (copied, not linked), pointing at this checkout's rustcanvas and rustcanvas-bevy.
rm -rf "$DEST/$CRATE"; mkdir -p "$DEST/$CRATE/src/bin"
cp -R "$HERE/src/." "$DEST/$CRATE/src/"
rm -f "$DEST/$CRATE/src/bin/reflex.rs"
printf 'fn main() {\n    uniffi::uniffi_bindgen_main()\n}\n' > "$DEST/$CRATE/src/bin/uniffi-bindgen.rs"
cat > "$DEST/$CRATE/Cargo.toml" <<TOML
[package]
name = "$CRATE"
version = "0.1.0"
edition = "2021"

[lib]
name = "$CRATE"
crate-type = ["staticlib", "cdylib", "lib"]

[[bin]]
name = "uniffi-bindgen"
path = "src/bin/uniffi-bindgen.rs"

[dependencies]
rustcanvas = { path = "$REPO/rustcanvas" }
rustcanvas-bevy = { path = "$BEVY" }
# Direct dependency (its features come from rustcanvas-bevy): Bevy's derive macros need it.
bevy = { version = "=0.20.1", default-features = false }
serde_json = "1"
uniffi = { version = "0.29", features = ["cli"] }

[features]
default = []
render = ["rustcanvas/render"]

[workspace]

[profile.release]
opt-level = "s"
lto = true
strip = true

# Debug Bevy is unusably slow on a simulator: optimise dependencies even in dev.
[profile.dev]
opt-level = 1
[profile.dev.package."*"]
opt-level = 2
TOML
cp "$BEVY/Cargo.lock" "$DEST/$CRATE/Cargo.lock"   # the same crate versions the tests ran with
# The copy lives under <repo>/.cache/, so cargo would pick up the repo's .cargo/config.toml (target-dir = .cache/target) and the
# build scripts would not find target/<triple>/...: give the copy its own target/.
mkdir -p "$DEST/$CRATE/.cargo" "$DEST/.cargo"
printf '[build]\ntarget-dir = "target"\n' > "$DEST/$CRATE/.cargo/config.toml"
printf '[build]\ntarget-dir = "target"\n' > "$DEST/.cargo/config.toml"
mkdir -p "$DEST/ios/$NAME/Fonts" "$DEST/android/app/src/main/assets/fonts"
cp "$HERE/assets/fonts/"*.otf "$DEST/ios/$NAME/Fonts/"; cp "$HERE/assets/fonts/"*.otf "$DEST/android/app/src/main/assets/fonts/"

# The repo's reference host views and the plugin kit, as in a scaffolded project.
cp "$REPO/hosts/ios/ContentView.swift" "$DEST/ios/$NAME/ContentView.swift"
K="$DEST/android/app/src/main/kotlin/${BUNDLE//.//}"
sed -e "s/__BUNDLE_ID__/$BUNDLE/g" -e "s/__CRATE__/$CRATE/g" "$REPO/hosts/android/MainActivity.kt" > "$K/MainActivity.kt"
"$REPO/skills/rustcanvas/scripts/add-plugin-kit.sh" "$REPO" "$DEST" "$NAME" "$BUNDLE" "$CRATE"

# The plugin's native halves: Swift into the app target, registered next to the built-ins.
cp "$BEVY/ios/Sources/RustCanvasBevy/BevyPlugin.swift" "$DEST/ios/$NAME/BevyPlugin.swift"
sedi 's#rustCanvasBuiltins()$#rustCanvasBuiltins() + [BevyPlugin()]#' "$DEST/ios/$NAME/RustCanvasPlugins.swift"
grep -n "BevyPlugin" "$DEST/ios/$NAME/RustCanvasPlugins.swift"
echo "$DEST"

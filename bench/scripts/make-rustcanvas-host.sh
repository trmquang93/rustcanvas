#!/usr/bin/env bash
# Builds the rustcanvas host project (iOS + Android) for one example crate, outside the repo.
#   make-rustcanvas-host.sh <todo|game2048|counter|gestures|sprites|plugin_demo|native_widget|native|text_input> [dest-root]   (default: <repo>/.cache/bench)
# The example crate is copied in (not linked), so the host project is self-contained. Reuses the
# repo's reference hosts (hosts/ios, hosts/android) and the native project shell in skills/rustcanvas/templates/ (shared with the scaffold).
# In-place sed that works with both BSD (macOS) and GNU (Linux) sed: `sed -i ''` is BSD-only. Last argument is the file.
sedi() { local f="${!#}" t; t="$(mktemp)" && sed "${@:1:$#-1}" "$f" > "$t" && cat "$t" > "$f"; local rc=$?; rm -f "$t"; return $rc; }
set -euo pipefail
EX="${1:-}"   # the folder under examples/ (the crate is named like it, except `native`, which is the crate `native_app`)
CRATE="${1:?usage: make-rustcanvas-host.sh <todo|game2048|counter|gestures|sprites|plugin_demo|native_widget|native|text_input> [dest-root]}"
ROOT="${2:-$(cd "$(dirname "$0")/../.." && pwd)/.cache/bench}"
REPO="$(cd "$(dirname "$0")/../.." && pwd)"
TEMPLATE="$REPO/skills/rustcanvas/templates"
case "$CRATE" in
  todo) NAME=RustCanvasTodo ;;
  game2048) NAME=RustCanvasGame ;;
  counter) NAME=RustCanvasCounter ;;
  gestures) NAME=RustCanvasGestures ;;
  sprites) NAME=RustCanvasSprites ;;
  plugin_demo) NAME=RustCanvasPluginDemo ;;
  native_widget) NAME=RustCanvasNativeWidget ;;
  native) NAME=RustCanvasNative; CRATE=native_app ;;
  text_input) NAME=RustCanvasTextInput ;;
  *) echo "unknown example: $CRATE" >&2; exit 2 ;;
esac
BUNDLE="io.github.trmquang93.rustcanvas.bench.${CRATE//_/}"
DEST="$ROOT/$CRATE"
rm -rf "$DEST"
# Native project shell (Xcode project.yml, Gradle project, build scripts) with the names filled in.
mkdir -p "$DEST"
cp -R "$TEMPLATE/." "$DEST/"
mv "$DEST/gitignore" "$DEST/.gitignore"
K="$DEST/android/app/src/main/kotlin"
mkdir -p "$K/${BUNDLE//.//}"
mv "$K/__BUNDLE_PATH__"/* "$K/${BUNDLE//.//}/"
rmdir "$K/__BUNDLE_PATH__"
grep -rIl '__[A-Z_]*__' "$DEST" | while read -r f; do
  sedi -e "s/__APP_NAME__/$NAME/g" -e "s/__BUNDLE_ID__/$BUNDLE/g" -e "s/__CRATE__/$CRATE/g" "$f"
done
find "$DEST" -depth -name '*__APP_NAME__*' | while read -r f; do mv "$f" "$(dirname "$f")/$(basename "$f" | sed "s/__APP_NAME__/$NAME/g")"; done
chmod +x "$DEST"/build-*.sh

# Replace the template crate with the example, pointing at this repo's rustcanvas.
rm -rf "$DEST/$CRATE"
mkdir -p "$DEST/$CRATE/src/bin"
cp -R "$REPO/examples/$EX/src/." "$DEST/$CRATE/src/"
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
serde_json = "1"
uniffi = { version = "0.29", features = ["cli"] }

[workspace]

[profile.release]
opt-level = "s"
lto = true
strip = true
TOML
# The host copy lives under <repo>/.cache/bench, so cargo would pick up the repo's .cargo/config.toml (target-dir = .cache/target) and the
# build scripts would not find target/<triple>/...: give the copy its own target/ (a dot-folder of the copy, cleaned with .cache/).
mkdir -p "$DEST/$CRATE/.cargo"
printf '[build]\ntarget-dir = "target"\n' > "$DEST/$CRATE/.cargo/config.toml"
rm -f "$DEST/$CRATE/src/bin/reflex.rs"
sedi '/^\[\[bin\]\]$/{N;N;/reflex/d;}' "$DEST/$CRATE/Cargo.toml"

# The repo's reference host views.
cp "$REPO/hosts/ios/ContentView.swift" "$DEST/ios/$NAME/ContentView.swift"
K="$DEST/android/app/src/main/kotlin/${BUNDLE//.//}"
sed -e "s/__BUNDLE_ID__/$BUNDLE/g" -e "s/__CRATE__/$CRATE/g" "$REPO/hosts/android/MainActivity.kt" > "$K/MainActivity.kt"
# The plugin channel's native side (RustCanvasPluginKit, rustcanvas-plugin-kit, generated RustCanvasPlugins.*), as in a scaffolded project.
"$REPO/skills/rustcanvas/scripts/add-plugin-kit.sh" "$REPO" "$DEST" "$NAME" "$BUNDLE" "$CRATE"
# The native widget example uses the real rustcanvas-webview plugin (Rust + Swift + Kotlin), a community plugin that lives in its own repo
# (github.com/trmquang93/rustcanvas-webview) and is wired by `rustcanvas plugin add` as an app would. Its Rust half is an in-example module
# in the repo (so the headless tests need nothing outside it): swap that for the plugin's crate here. RUSTCANVAS_WEBVIEW_DIR: a checkout of it.
if [ "$EX" = native ]; then
  WEBVIEW_DIR="${RUSTCANVAS_WEBVIEW_DIR:-$REPO/../rustcanvas-webview}"
  [ -f "$WEBVIEW_DIR/rustcanvas-plugin.toml" ] || { echo "native needs a checkout of rustcanvas-webview: set RUSTCANVAS_WEBVIEW_DIR (looked in $WEBVIEW_DIR)" >&2; exit 1; }
  RUSTCANVAS_BIN="$REPO/.cache/target/debug/rustcanvas"
  [ -x "$RUSTCANVAS_BIN" ] || ( cd "$REPO" && cargo build -q -p rustcanvas-cli --bin rustcanvas )
  rm -f "$DEST/$CRATE/src/webview.rs"
  sedi 's#^pub mod webview;#use rustcanvas_webview as webview;#; s#\.with(webview::Webview::new())##' "$DEST/$CRATE/src/lib.rs"
  "$RUSTCANVAS_BIN" plugin add "$WEBVIEW_DIR" --project "$DEST" --yes >&2
  # The plugin depends on rustcanvas from crates.io; the app uses this checkout, so both must be one crate.
  printf '\n[patch.crates-io]\nrustcanvas = { path = "%s/rustcanvas" }\n' "$REPO" >> "$DEST/$CRATE/Cargo.toml"
fi

# Benchmark-only hooks (not in the reference hosts): a `rows` launch argument / intent extra writes
# `bench_rows.txt` into the data dir, which the todo example reads to start with that many tasks.
python3 - "$DEST/ios/$NAME/ContentView.swift" "$K/MainActivity.kt" <<'PY'
import sys
swift, kt = sys.argv[1], sys.argv[2]
s = open(swift).read()
s = s.replace("        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)\n",
"""        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        let rows = UserDefaults.standard.integer(forKey: "rows")
        let rowsFile = url.appendingPathComponent("bench_rows.txt")
        if rows > 0 { try? "\\(rows)".write(to: rowsFile, atomically: true, encoding: .utf8) } else { try? FileManager.default.removeItem(at: rowsFile) }
""", 1)
open(swift, "w").write(s)
k = open(kt).read()
k = k.replace("        setContent { RustView(", """        val rows = intent.getIntExtra("rows", 0)
        val rowsFile = java.io.File(filesDir, "bench_rows.txt")
        if (rows > 0) rowsFile.writeText(rows.toString()) else rowsFile.delete()
        setContent { RustView(""", 1)
open(kt, "w").write(k)
PY

# Benchmark-only touch-latency probe (iOS, see bench/native-ios/Sources/TouchProbe.swift): inert unless the app is
# launched with `-touchprobe 1`. Hooks: install at launch, `changed()` when a touch-up changed Rust's scene,
# `rendered()` inside the canvas draw closure.
cp "$REPO/bench/native-ios/Sources/TouchProbe.swift" "$DEST/ios/$NAME/TouchProbe.swift"
python3 - "$DEST/ios/$NAME/ContentView.swift" <<'PY'
import sys
p = sys.argv[1]
s = open(p).read()
def sub(a, b):
    global s
    if s.count(a) != 1:
        sys.exit(f"touch probe patch: expected exactly one match of {a!r} in {p}")
    s = s.replace(a, b)
sub("                .onAppear {\n", "                .onAppear {\n                    TouchProbe.install()\n")
sub("                        _ = timeline.date\n", "                        _ = timeline.date\n                        TouchProbe.rendered()\n")
sub("        if app.touch(id: id, phase: phase, x: Float(p.x), y: Float(p.y)) { frame += 1 }\n",
    "        if app.touch(id: id, phase: phase, x: Float(p.x), y: Float(p.y)) { frame += 1; if phase == .up { TouchProbe.changed() } }\n")
open(p, "w").write(s)
PY

# Project font (hosts draw with the bundled font; the scaffold copies the same files). Examples without assets/fonts keep the system font.
if ls "$REPO/examples/$EX/assets/fonts/"*.otf >/dev/null 2>&1; then
  mkdir -p "$DEST/ios/$NAME/Fonts" "$DEST/android/app/src/main/assets/fonts"
  cp "$REPO/examples/$EX/assets/fonts/"*.otf "$DEST/ios/$NAME/Fonts/"
  cp "$REPO/examples/$EX/assets/fonts/"*.otf "$DEST/android/app/src/main/assets/fonts/"
fi

# Gradle wrapper (the template has none): needs any Gradle install or cached distribution, like skills/rustcanvas/scripts/scaffold.sh.
GRADLE="$(command -v gradle || ls -d "$HOME"/.gradle/wrapper/dists/gradle-*-bin/*/gradle-*/bin/gradle 2>/dev/null | tail -1 || true)"
if [ -n "$GRADLE" ]; then
  JAVA_HOME="$(/usr/libexec/java_home -v 21)" "$GRADLE" -p "$DEST/android" wrapper --gradle-version 8.13 --quiet >/dev/null 2>&1 || echo "gradle wrapper: failed" >&2
else
  echo "gradle wrapper: no Gradle found; copy android/gradlew from another project" >&2
fi

# Release builds must be installable: sign them with the debug key (benchmark only).
sedi 's|^    buildFeatures { compose = true }|    buildFeatures { compose = true }\n    buildTypes { release { signingConfig = signingConfigs.getByName("debug") } }|' "$DEST/android/app/build.gradle.kts"
echo "$DEST"

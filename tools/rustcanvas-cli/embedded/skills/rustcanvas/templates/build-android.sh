#!/usr/bin/env bash
# Usage: build-android.sh [dev|release] [jniLibs dir]   (default: release, build/jniLibs/<mode>)
#   Gradle passes its own directory for each variant; the path must be absolute.
#   dev      debug profile (fast incremental builds).
#   release  optimized + LTO.
# Bindings are replaced only when the Rust API changed.
# Builds arm64-v8a only (emulators on Apple Silicon and most phones). For x86_64, add the
# target `x86_64-linux-android` here and to `abiFilters` in android/app/build.gradle.kts.
set -euo pipefail
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"
CRATE=__CRATE__
MODE="${1:-release}"
ROOT="$(cd "$(dirname "$0")" && pwd)"
JNI="${2:-$ROOT/build/jniLibs/$MODE}"
SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
NDK="$(ls -d "$SDK"/ndk/* | sort -V | tail -1)"
TC="$(ls -d "$NDK"/toolchains/llvm/prebuilt/*)"
API=24
TARGET=aarch64-linux-android

case "$MODE" in
  release) PROFILE_FLAG="--release"; PROFILE_DIR=release ;;
  dev)     PROFILE_FLAG="";          PROFILE_DIR=debug ;;
  *) echo "usage: $0 [dev|release]" >&2; exit 2 ;;
esac

export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$TC/bin/aarch64-linux-android$API-clang"
export CC_aarch64_linux_android="$TC/bin/aarch64-linux-android$API-clang"
export AR_aarch64_linux_android="$TC/bin/llvm-ar"

cd "$ROOT/$CRATE"
# --no-default-features: the headless renderer (`render` feature, reflex only) stays out of the app.
cargo build --no-default-features $PROFILE_FLAG --target "$TARGET"

APP="$ROOT/android/app/src/main"
# Bindings: always generate to a temp dir, replace the real ones only when they differ.
GEN="$ROOT/build/gen-kt"; TMP="$ROOT/build/gen-kt.new"
cargo build --no-default-features   # host library: bindgen reads the metadata from it
rm -rf "$TMP"; mkdir -p "$TMP"
cargo run --no-default-features --bin uniffi-bindgen -- generate --no-format \
  --library "target/debug/lib$CRATE.dylib" --language kotlin --out-dir "$TMP"
if [ -d "$GEN" ] && diff -rq "$GEN" "$TMP" >/dev/null; then
  rm -rf "$TMP"; echo "bindings: unchanged"
else
  rm -rf "$GEN"; mv "$TMP" "$GEN"
  mkdir -p "$APP/java"; rm -rf "$APP/java/uniffi"; cp -R "$GEN/uniffi" "$APP/java/"
  echo "bindings: regenerated"
fi

mkdir -p "$JNI/arm64-v8a"
cp "target/$TARGET/$PROFILE_DIR/lib$CRATE.so" "$JNI/arm64-v8a/"
echo "OK ($MODE): $TARGET"

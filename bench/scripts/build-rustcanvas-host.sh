#!/usr/bin/env bash
# Builds the release iOS-simulator app and the release Android APK of a rustcanvas host made by make-rustcanvas-host.sh.
#   build-rustcanvas-host.sh <todo|game2048|counter|gestures|sprites|plugin_demo|native_widget|native|text_input> [ios|android|both] [dest-root]
set -euo pipefail
CRATE="${1:?usage: build-rustcanvas-host.sh <todo|game2048|counter|gestures|sprites|plugin_demo|native_widget|native|text_input> [ios|android|both] [dest-root]}"
WHAT="${2:-both}"
ROOT="${3:-$(cd "$(dirname "$0")/../.." && pwd)/.cache/bench}"
export PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH"
case "$CRATE" in todo) NAME=RustCanvasTodo ;; game2048) NAME=RustCanvasGame ;; counter) NAME=RustCanvasCounter ;; gestures) NAME=RustCanvasGestures ;; sprites) NAME=RustCanvasSprites ;; plugin_demo) NAME=RustCanvasPluginDemo ;; native_widget) NAME=RustCanvasNativeWidget ;; native|native_app) NAME=RustCanvasNative; CRATE=native_app ;; text_input) NAME=RustCanvasTextInput ;; *) exit 2 ;; esac
D="$ROOT/$CRATE"
if [ "$WHAT" != android ]; then
  ( cd "$D/ios" && xcodegen generate >/dev/null \
    && xcodebuild -project "$NAME.xcodeproj" -scheme "$NAME" -configuration Release -sdk iphonesimulator \
         -destination 'generic/platform=iOS Simulator' ARCHS=arm64 ONLY_ACTIVE_ARCH=YES -derivedDataPath "$D/dd" build -quiet )
  echo "ios app: $(ls -d "$D"/dd/Build/Products/Release-iphonesimulator/*.app)"
fi
if [ "$WHAT" != ios ]; then
  ( cd "$D/android" && JAVA_HOME="$(/usr/libexec/java_home -v 21)" ./gradlew :app:assembleRelease --offline -q )
  echo "android apk: $(ls "$D"/android/app/build/outputs/apk/release/*.apk)"
fi

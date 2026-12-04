#!/usr/bin/env bash
# Runs the instrumented pinch test (bench/android-gestures/PinchTest.kt) against the `gestures` example host on one
# emulator or phone, and pulls its screenshots.
#   make-rustcanvas-host.sh gestures /tmp/x && android-gestures-test.sh <adb-serial> [host-root=/tmp/x] [evidence-dir]
# Needs network the first time (androidx.test and UiAutomator are not in the host's offline cache).
# In-place sed that works with both BSD (macOS) and GNU (Linux) sed: `sed -i ''` is BSD-only. Last argument is the file.
sedi() { local f="${!#}" t; t="$(mktemp)" && sed "${@:1:$#-1}" "$f" > "$t" && cat "$t" > "$f"; local rc=$?; rm -f "$t"; return $rc; }
set -euo pipefail
SERIAL="${1:?usage: android-gestures-test.sh <adb-serial> [host-root] [evidence-dir]}"
ROOT="${2:-$(cd "$(dirname "$0")/../.." && pwd)/.cache/bench}"
OUT="${3:-/tmp/pinch-evidence-android}"
REPO="$(cd "$(dirname "$0")/../.." && pwd)"
A="$ROOT/gestures/android"
PKG=io.github.trmquang93.rustcanvas.bench.gestures
T="$A/app/src/androidTest/kotlin/${PKG//.//}"
mkdir -p "$T"
cp "$REPO/bench/android-gestures/PinchTest.kt" "$T/"
grep -q androidx.test.runner "$A/app/build.gradle.kts" || {
  sedi 's|^    buildFeatures { compose = true }|    buildFeatures { compose = true }\n    defaultConfig { testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner" }|' "$A/app/build.gradle.kts"
  cat >> "$A/app/build.gradle.kts" <<'GRADLE'

dependencies {
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test.uiautomator:uiautomator:2.3.0")
}
GRADLE
}
adb -s "$SERIAL" shell rm -rf /sdcard/Download/pinch-evidence
( cd "$A" && ANDROID_SERIAL="$SERIAL" JAVA_HOME="$(/usr/libexec/java_home -v 21)" ./gradlew :app:connectedDebugAndroidTest -q )
mkdir -p "$OUT"
adb -s "$SERIAL" pull /sdcard/Download/pinch-evidence/. "$OUT/" >/dev/null
ls "$OUT"

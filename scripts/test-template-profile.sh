#!/usr/bin/env bash
# Which Rust profile does each Android variant of a generated game package? Scaffolds a project and runs its real
# build.gradle.kts and build-android.sh through Gradle, with a fake cargo (its .so says which profile it is) and an
# empty activity, so no Rust or NDK compile is needed. Needs JDK 21 and the Android SDK with an NDK installed.
#   scripts/test-template-profile.sh            (SKILL=<dir> tests another copy of skills/rustcanvas)
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
SKILL="${SKILL:-$repo/skills/rustcanvas}"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
app="$tmp/app"

"$SKILL/scripts/scaffold.sh" --name Probe --bundle-id com.example.probe --crate probe_core --no-ios --dest "$app" >/dev/null
cp -R "$repo/scripts/kit-overlay/android/gradle" "$repo/scripts/kit-overlay/android/gradlew" "$app/android/"
cat > "$app/android/app/src/main/kotlin/com/example/probe/MainActivity.kt" <<'KT'
package com.example.probe

class MainActivity : androidx.activity.ComponentActivity()
KT
# Custom build types: one that ships (not debuggable), one for development, neither named after what it is.
cat >> "$app/android/app/build.gradle.kts" <<'KTS'

android {
    buildTypes {
        create("staging") { initWith(getByName("release")) }
        create("qa") { initWith(getByName("debug")) }
    }
}
KTS
# The script puts the real toolchain first on PATH; the fake one has to win.
grep -v '^export PATH=' "$app/build-android.sh" > "$tmp/build-android.sh"
cat "$tmp/build-android.sh" > "$app/build-android.sh"
mkdir -p "$tmp/bin"
cat > "$tmp/bin/cargo" <<'SH'
#!/usr/bin/env bash
profile=debug; target=""; out=""; cmd="$1"
while [ $# -gt 0 ]; do
  case "$1" in
    --release) profile=release ;;
    --target) target="$2"; shift ;;
    --out-dir) out="$2"; shift ;;
  esac
  shift
done
if [ -n "$target" ]; then mkdir -p "target/$target/$profile" && echo "rust-$profile" > "target/$target/$profile/libprobe_core.so"; fi
if [ "$cmd" = run ]; then mkdir -p "$out/uniffi"; fi
SH
chmod +x "$tmp/bin/cargo"

failed=0
# check <gradle tasks> <apk|bundle> <variant>...
check() {
  local tasks="$1" kind="$2"; shift 2
  local out="$app/android/app/build/outputs"
  rm -rf "$app/android/app/build"
  # shellcheck disable=SC2086
  (cd "$app/android" && PATH="$tmp/bin:$PATH" ./gradlew --no-daemon --console=plain -q $tasks) > "$tmp/gradle.log" 2>&1 \
    || { cat "$tmp/gradle.log"; echo "FAIL gradle $tasks"; exit 1; }
  local v want got file lib
  for v in "$@"; do
    case "$v" in debug | qa) want=rust-debug ;; *) want=rust-release ;; esac
    file="$(find "$out/$kind/$v" -name "*.${kind/bundle/aab}" 2>/dev/null | head -1)"
    case "$kind" in apk) lib=lib/arm64-v8a/libprobe_core.so ;; bundle) lib=base/lib/arm64-v8a/libprobe_core.so ;; esac
    got="$([ -n "$file" ] && unzip -p "$file" "$lib" 2>/dev/null || echo missing)"
    if [ "$got" = "$want" ]; then echo "ok    $tasks: $v $kind has $got"
    else echo "FAIL  $tasks: $v $kind has $got, want $want"; failed=1; fi
  done
}

check assemble apk debug release staging qa
check bundle bundle debug release staging qa
check build apk debug release staging qa
check assembleStaging apk staging
check "assembleDebug bundleRelease" apk debug
exit $failed

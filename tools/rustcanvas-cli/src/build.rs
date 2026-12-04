//! `rustcanvas build ios|android`: the same steps the generated project's scripts and Xcode/Gradle run, in one command.

use crate::args::Args;
use crate::fail::{Done, Fail};
use crate::proc::{capture, cmd, which, Steps};
use crate::project::Project;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const USAGE: &str = "\
rustcanvas build ios|android [--release] [--device] [--team ID] [--project DIR] [--json]

  Builds the Rust core (cargo + UniFFI bindings via the project's build-*.sh) and then the host app.
  ios      simulator .app (arm64) by default; --device builds for iPhone (needs signing: --team or $DEVELOPMENT_TEAM)
  android  arm64-v8a APK via Gradle (JDK 21; android/gradlew must exist)
  --release  optimized + LTO instead of the debug profile
  Prints the artifact path. Exit code 1 on failure (the JSON has `step` and `log_tail`), 2 on bad usage.";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Platform {
    Ios,
    Android,
}

impl Platform {
    pub fn name(self) -> &'static str {
        match self {
            Platform::Ios => "ios",
            Platform::Android => "android",
        }
    }
    pub fn parse(s: &str) -> Result<Platform, Fail> {
        match s {
            "ios" => Ok(Platform::Ios),
            "android" => Ok(Platform::Android),
            _ => Err(Fail::usage(format!(
                "platform must be ios or android (got '{s}')"
            ))),
        }
    }
}

pub struct Opts {
    pub release: bool,
    pub device: bool,
    pub team: Option<String>,
}

pub fn run(tokens: &[String]) -> Result<Done, Fail> {
    let a = Args::parse(tokens, &["project", "team"], &["release", "device"])?;
    let [plat] = a.pos.as_slice() else {
        return Err(Fail::usage("expected: rustcanvas build ios|android"));
    };
    let platform = Platform::parse(plat)?;
    let p = Project::find(a.value("project"))?;
    let o = Opts {
        release: a.flag("release"),
        device: a.flag("device"),
        team: a
            .value("team")
            .map(String::from)
            .or_else(|| std::env::var("DEVELOPMENT_TEAM").ok()),
    };
    if platform == Platform::Android && o.device {
        return Err(Fail::usage(
            "--device is iOS only (Android builds one APK for emulators and phones)",
        ));
    }
    let mut steps = Steps::default();
    let artifact = build(&p, platform, &o, &mut steps)?;
    let profile = if o.release { "release" } else { "debug" };
    Ok(Done {
        human: format!(
            "built {} ({profile}) -> {}",
            platform.name(),
            artifact.display()
        ),
        json: json!({ "platform": platform.name(), "profile": profile, "artifact": artifact, "bundle_id": p.bundle_id, "crate": p.crate_name,
                      "project": p.root, "steps": steps.to_json() }),
    })
}

pub fn build(
    p: &Project,
    platform: Platform,
    o: &Opts,
    steps: &mut Steps,
) -> Result<PathBuf, Fail> {
    // rustcanvas-plugins.toml is the source of the generated RustCanvasPlugins.swift / .kt: bring them up to date first.
    let changed = crate::plugin::regenerate(p, true)?;
    if !changed.is_empty() {
        eprintln!(
            "rustcanvas: regenerated {} RustCanvasPlugins file(s)",
            changed.len()
        );
    }
    match platform {
        Platform::Ios if !p.ios => Err(Fail::new(
            "this project has no iOS host (ios/ and build-ios.sh missing)",
        )),
        Platform::Android if !p.android => Err(Fail::new(
            "this project has no Android host (android/ and build-android.sh missing)",
        )),
        Platform::Ios => ios(p, o, steps),
        Platform::Android => android(p, o, steps),
    }
}

fn installed_targets() -> Option<Vec<String>> {
    let out = capture(cmd("rustup").args(["target", "list", "--installed"])).ok()?;
    Some(out.lines().map(|l| l.trim().to_string()).collect())
}

/// Collects every missing prerequisite so an agent can fix them in one go.
fn preflight(tools: &[&str], targets: &[&str], extra: Vec<String>) -> Result<(), Fail> {
    let mut missing: Vec<String> = extra;
    for t in tools {
        if which(t).is_none() {
            missing.push(format!("`{t}` not found on PATH"));
        }
    }
    if let Some(have) = installed_targets() {
        let need: Vec<&str> = targets
            .iter()
            .copied()
            .filter(|t| !have.iter().any(|h| h == t))
            .collect();
        if !need.is_empty() {
            missing.push(format!(
                "rust target(s) missing: run `rustup target add {}`",
                need.join(" ")
            ));
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(Fail::new(format!("missing prerequisites: {}", missing.join("; "))).step("preflight"))
    }
}

fn ios(p: &Project, o: &Opts, steps: &mut Steps) -> Result<PathBuf, Fail> {
    let app = p
        .app
        .clone()
        .ok_or_else(|| Fail::new("cannot read the app name from build-ios.sh"))?;
    let (config, sdk, target) = match (o.release, o.device) {
        (false, false) => ("Debug", "iphonesimulator", "aarch64-apple-ios-sim"),
        (true, false) => ("Release", "iphonesimulator", "aarch64-apple-ios-sim"),
        (false, true) => ("Debug", "iphoneos", "aarch64-apple-ios"),
        (true, true) => ("Release", "iphoneos", "aarch64-apple-ios"),
    };
    let mut targets = vec![target];
    if o.release {
        targets = vec!["aarch64-apple-ios", "aarch64-apple-ios-sim"]; // release builds both slices
    }
    preflight(&["xcodegen", "xcodebuild", "cargo"], &targets, vec![])?;
    if o.device && o.team.is_none() {
        return Err(Fail::usage(
            "--device needs a signing team: pass --team <id> or set DEVELOPMENT_TEAM",
        ));
    }

    // 1) Rust core + bindings (the build script Xcode's RustCore target also runs; it is incremental).
    let mut c = cmd("bash");
    c.arg(p.root.join("build-ios.sh"))
        .arg(if o.release { "release" } else { "dev" });
    if o.device {
        c.env("PLATFORM_NAME", "iphoneos");
    }
    steps.run("rust core (build-ios.sh)", c)?;

    // 2) Xcode project: generate when missing or older than project.yml.
    let proj = p.root.join("ios").join(format!("{app}.xcodeproj"));
    if !proj.exists() || newer(&p.root.join("ios/project.yml"), &proj) {
        let mut c = cmd("xcodegen");
        c.arg("generate").current_dir(p.root.join("ios"));
        steps.run("xcodegen generate", c)?;
    }

    // 3) Host app.
    let derived = p.root.join(".cache/xcode-dd");
    let mut c = cmd("xcodebuild");
    c.args(["-quiet", "-project"])
        .arg(&proj)
        .args([
            "-scheme",
            &app,
            "-configuration",
            config,
            "-sdk",
            sdk,
            "-derivedDataPath",
        ])
        .arg(&derived);
    c.args(["ARCHS=arm64", "ONLY_ACTIVE_ARCH=YES"]);
    if let Some(team) = o.team.as_ref().filter(|_| o.device) {
        c.args([
            "-allowProvisioningUpdates",
            &format!("DEVELOPMENT_TEAM={team}"),
        ]);
    }
    c.arg("build");
    steps.run("xcodebuild", c)?;
    let out = derived.join(format!("Build/Products/{config}-{sdk}/{app}.app"));
    if !out.is_dir() {
        return Err(Fail::new(format!(
            "xcodebuild succeeded but {} is missing",
            out.display()
        ))
        .step("xcodebuild"));
    }
    Ok(out)
}

fn android(p: &Project, o: &Opts, steps: &mut Steps) -> Result<PathBuf, Fail> {
    let android = p.root.join("android");
    let mut missing = vec![];
    if !android.join("gradlew").is_file() {
        missing.push("android/gradlew missing: run `gradle wrapper --gradle-version 8.13` in android/ (or open it in Android Studio once)".to_string());
    }
    let java = java_home();
    if java.is_none() {
        missing.push(
            "JDK 21 not found: set JAVA_HOME (Android Studio ships one in its jbr)".to_string(),
        );
    }
    if !sdk_dir().join("ndk").is_dir() {
        missing.push(format!(
            "Android NDK not found under {}/ndk (set ANDROID_HOME)",
            sdk_dir().display()
        ));
    }
    preflight(&["cargo"], &["aarch64-linux-android"], missing)?;

    // 1) Rust core + bindings.
    let mut c = cmd("bash");
    c.arg(p.root.join("build-android.sh"))
        .arg(if o.release { "release" } else { "dev" });
    steps.run("rust core (build-android.sh)", c)?;

    // 2) APK (Gradle also runs build-android.sh as its preBuild; incremental).
    let task = if o.release {
        ":app:assembleRelease"
    } else {
        ":app:assembleDebug"
    };
    let mut c = cmd("./gradlew");
    c.current_dir(&android)
        .args([task, "--console=plain", "-q"]);
    if let Some(j) = java {
        c.env("JAVA_HOME", j);
    }
    steps.run("gradle", c)?;
    let dir =
        android
            .join("app/build/outputs/apk")
            .join(if o.release { "release" } else { "debug" });
    let apk = std::fs::read_dir(&dir)
        .ok()
        .and_then(|d| {
            d.filter_map(Result::ok)
                .map(|e| e.path())
                .find(|p| p.extension().is_some_and(|x| x == "apk"))
        })
        .ok_or_else(|| {
            Fail::new(format!("gradle succeeded but no .apk in {}", dir.display())).step("gradle")
        })?;
    Ok(apk)
}

fn sdk_dir() -> PathBuf {
    match std::env::var("ANDROID_HOME") {
        Ok(h) => PathBuf::from(h),
        Err(_) => {
            PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Library/Android/sdk")
        }
    }
}

/// $JAVA_HOME, else macOS `java_home -v 21`.
pub(crate) fn java_home() -> Option<String> {
    if let Ok(j) = std::env::var("JAVA_HOME") {
        if !j.is_empty() {
            return Some(j);
        }
    }
    let out = capture(cmd("/usr/libexec/java_home").args(["-v", "21"])).ok()?;
    Some(out.trim().to_string()).filter(|s| !s.is_empty())
}

fn newer(a: &Path, b: &Path) -> bool {
    let m = |p: &Path| {
        p.metadata()
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH)
    };
    m(a) > m(b)
}

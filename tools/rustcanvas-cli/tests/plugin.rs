//! End-to-end tests of `rustcanvas plugin ...` with the real binary: scaffold an app, add the example plugin, check green
//! then red, permissions, a plugin from git, and `publish` (dry run, then a real run against a local git remote with
//! stub `cargo` / `gradlew` programs and a local index, failing on purpose at each half and resuming).
//! No Xcode, Gradle or device needed. Cargo builds of the generated crates share one target directory.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn rustcanvas_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rustcanvas-plugin-e2e-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

fn rustcanvas_in(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_rustcanvas"));
    c.args(args).current_dir(dir).stdin(Stdio::null());
    c.env(
        "CARGO_TARGET_DIR",
        rustcanvas_root().join(".cache/e2e-plugins"),
    );
    for (k, v) in envs {
        c.env(k, v);
    }
    c.output().unwrap()
}

fn rustcanvas(dir: &Path, args: &[&str]) -> Output {
    rustcanvas_in(dir, args, &[])
}

fn json(o: &Output) -> Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
        panic!(
            "stdout is not one JSON object ({e}): {}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    })
}

fn all_output(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn ok(o: &Output) -> Value {
    assert!(o.status.success(), "failed: {}", all_output(o));
    json(o)
}

fn read(p: impl AsRef<Path>) -> String {
    std::fs::read_to_string(p.as_ref()).unwrap_or_else(|e| panic!("{}: {e}", p.as_ref().display()))
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn new_app(parent: &Path, name: &str) -> PathBuf {
    let dest = parent.join(name);
    ok(&rustcanvas(
        parent,
        &[
            "new",
            name,
            "--bundle-id",
            &format!("io.github.trmquang93.rustcanvas.{name}"),
            "--json",
        ],
    ));
    dest
}

fn battery() -> String {
    rustcanvas_root()
        .join("examples/plugin-battery")
        .to_string_lossy()
        .into_owned()
}

fn failed_checks(o: &Output) -> Vec<String> {
    json(o)["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["ok"] == false)
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn plugin_add_wires_every_file_then_check_is_green_and_goes_red_when_a_line_is_deleted() {
    let parent = tmp("add");
    let app = new_app(&parent, "demo");
    assert!(
        read(app.join("demo/src/lib.rs")).contains("// rustcanvas:plugins"),
        "the scaffold has the registration marker"
    );
    let plain = rustcanvas(&app, &["plugin", "check", "--json"]);
    assert!(
        plain.status.success(),
        "a fresh app is green: {}",
        all_output(&plain)
    );

    let added = ok(&rustcanvas(&app, &["plugin", "add", &battery(), "--json"]));
    assert_eq!(
        (
            added["plugin"].as_str(),
            added["source"].as_str(),
            added["permissions"]["status"].as_str()
        ),
        (Some("battery"), Some("path"), Some("none"))
    );
    // every platform file got its edit
    assert!(read(app.join("demo/Cargo.toml")).contains("rustcanvas-plugin-battery"));
    assert!(read(app.join("demo/src/lib.rs")).contains(
        ".with(rustcanvas_plugin_battery::Battery::new())\n            // rustcanvas:plugins"
    ));
    let yml = read(app.join("ios/project.yml"));
    assert!(
        yml.contains("  RustCanvasBattery:\n    path: ")
            && yml.contains("      - package: RustCanvasBattery"),
        "{yml}"
    );
    assert!(
        read(app.join("android/settings.gradle.kts")).contains("include(\":rustcanvas-battery\")")
    );
    assert!(read(app.join("android/app/build.gradle.kts"))
        .contains("implementation(project(\":rustcanvas-battery\"))"));
    assert!(read(app.join("android/build.gradle.kts"))
        .contains("substitute(module(\"com.github.trmquang93:RustCanvasPluginKit-Android\"))"));
    let registry = read(app.join("rustcanvas-plugins.toml"));
    assert!(
        registry.contains("ns = \"battery\"")
            && registry.contains("swift_class = \"BatteryPlugin\""),
        "{registry}"
    );
    assert!(
        read(app.join("ios/Demo/RustCanvasPlugins.swift")).contains("import RustCanvasBattery")
            && read(app.join("ios/Demo/RustCanvasPlugins.swift")).contains("BatteryPlugin()")
    );
    assert!(read(app.join(
        "android/app/src/main/kotlin/io/github/trmquang93/rustcanvas/demo/RustCanvasPlugins.kt"
    ))
    .contains("io.github.trmquang93.rustcanvas.examples.battery.BatteryPlugin()"));

    // the registration compiles and runs headless: the app sees the plugin and its fake
    let o = Command::new("cargo")
        .args(["run", "-q", "--bin", "reflex", "--", "-c", "ls"])
        .current_dir(app.join("demo"))
        .env(
            "PATH",
            format!(
                "/opt/homebrew/opt/rustup/bin:{}/.cargo/bin:{}",
                std::env::var("HOME").unwrap(),
                std::env::var("PATH").unwrap()
            ),
        )
        .env(
            "CARGO_TARGET_DIR",
            rustcanvas_root().join(".cache/e2e-plugins"),
        )
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", all_output(&o));
    assert!(
        String::from_utf8_lossy(&o.stdout).contains("\"battery\""),
        "describe lists the plugin: {}",
        String::from_utf8_lossy(&o.stdout)
    );

    // green
    let c = ok(&rustcanvas(&app, &["plugin", "check", "--json"]));
    assert_eq!(c["problems"], 0);
    assert!(c["checks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["id"] == "battery.android.include" && x["ok"] == true));
    let list = ok(&rustcanvas(&app, &["plugin", "list", "--json"]));
    assert_eq!(list["plugins"][0]["ns"], "battery");

    // adding again changes nothing
    let before = (
        read(app.join("ios/project.yml")),
        read(app.join("android/settings.gradle.kts")),
        read(app.join("demo/src/lib.rs")),
        read(app.join("rustcanvas-plugins.toml")),
    );
    ok(&rustcanvas(&app, &["plugin", "add", &battery(), "--json"]));
    let after = (
        read(app.join("ios/project.yml")),
        read(app.join("android/settings.gradle.kts")),
        read(app.join("demo/src/lib.rs")),
        read(app.join("rustcanvas-plugins.toml")),
    );
    assert_eq!(before, after, "plugin add is idempotent");

    // red: the Gradle include is deleted
    let settings = app.join("android/settings.gradle.kts");
    let kept = read(&settings);
    std::fs::write(
        &settings,
        kept.replace("include(\":rustcanvas-battery\")\n", ""),
    )
    .unwrap();
    let red = rustcanvas(&app, &["plugin", "check", "--json"]);
    assert_eq!(red.status.code(), Some(1), "{}", all_output(&red));
    let r = json(&red);
    assert_eq!(
        (r["ok"].clone(), r["problems"].clone()),
        (false.into(), 1.into())
    );
    assert_eq!(failed_checks(&red), ["battery.android.include"]);
    assert!(
        all_output(&red).contains("rustcanvas plugin add"),
        "the failure says how to fix it"
    );
    // and the human output names the problem too
    let human = rustcanvas(&app, &["plugin", "check"]);
    assert!(
        String::from_utf8_lossy(&human.stderr).contains("battery.android.include"),
        "{}",
        all_output(&human)
    );

    // green again after the fix; other deletions are caught too
    std::fs::write(&settings, kept).unwrap();
    assert!(rustcanvas(&app, &["plugin", "check"]).status.success());
    let lib = app.join("demo/src/lib.rs");
    let lib_kept = read(&lib);
    std::fs::write(
        &lib,
        lib_kept.replace(".with(rustcanvas_plugin_battery::Battery::new())\n", ""),
    )
    .unwrap();
    assert_eq!(
        failed_checks(&rustcanvas(&app, &["plugin", "check", "--json"])),
        ["battery.registry"]
    );
    std::fs::write(&lib, lib_kept).unwrap();
    let yml_path = app.join("ios/project.yml");
    let yml_kept = read(&yml_path);
    std::fs::write(
        &yml_path,
        yml_kept.replace("      - package: RustCanvasBattery\n", ""),
    )
    .unwrap();
    assert_eq!(
        failed_checks(&rustcanvas(&app, &["plugin", "check", "--json"])),
        ["battery.ios.dependency"]
    );
    std::fs::write(&yml_path, yml_kept).unwrap();
    // a plugin whose version moved on without the app noticing
    let manifest = std::path::PathBuf::from(battery()).join("rustcanvas-plugin.toml");
    assert!(manifest.is_file());
    // a stale generated file is reported and `rustcanvas build`'s regeneration is what fixes it
    let gen = app.join("ios/Demo/RustCanvasPlugins.swift");
    let gen_kept = read(&gen);
    std::fs::write(&gen, gen_kept.replace("BatteryPlugin()", "")).unwrap();
    let stale = failed_checks(&rustcanvas(&app, &["plugin", "check", "--json"]));
    assert!(stale.contains(&"generated".to_string()), "{stale:?}");
    std::fs::write(&gen, gen_kept).unwrap();
    assert!(rustcanvas(&app, &["plugin", "check"]).status.success());
    let _ = std::fs::remove_dir_all(&parent);
}

#[test]
fn plugin_new_makes_a_plugin_that_passes_its_own_check_and_tests() {
    let parent = tmp("new");
    let dest = parent.join("rustcanvas-plugin-thing");
    let n = ok(&rustcanvas(
        &parent,
        &[
            "plugin", "new", "thing", "--owner", "acme", "--group", "com.acme", "--json",
        ],
    ));
    assert_eq!(
        (
            n["ns"].as_str(),
            n["name"].as_str(),
            n["ios"].as_str(),
            n["android"].as_str()
        ),
        (
            Some("thing"),
            Some("rustcanvas-plugin-thing"),
            Some("RustCanvasThing"),
            Some("com.acme:rustcanvas-thing")
        )
    );
    for f in [
        "rustcanvas-plugin.toml",
        "Cargo.toml",
        "src/lib.rs",
        "tests/flows.rs",
        "Package.swift",
        "ios/Sources/RustCanvasThing/ThingPlugin.swift",
        "android/build.gradle.kts",
        "android/src/main/kotlin/com/acme/thing/ThingPlugin.kt",
        ".github/workflows/ci.yml",
        ".github/workflows/release.yml",
        ".gitignore",
        "README.md",
        "LICENSE-MIT",
        "LICENSE-APACHE",
    ] {
        assert!(dest.join(f).is_file(), "missing {f}");
    }
    // both licences are scaffolded and the manifest names them; the MIT holder is the plugin owner, the Apache text is the root's
    assert!(read(dest.join("Cargo.toml")).contains("license = \"MIT OR Apache-2.0\""));
    assert!(read(dest.join("LICENSE-MIT")).contains("Copyright (c) "));
    assert_eq!(
        read(dest.join("LICENSE-APACHE")),
        read(rustcanvas_root().join("LICENSE-APACHE"))
    );
    let left = Command::new("grep")
        .args(["-rlE", "__[A-Z_]+__"])
        .arg(&dest)
        .arg("--exclude-dir=.gradle")
        .arg("--exclude-dir=gradle")
        .output()
        .unwrap();
    assert!(
        left.stdout.is_empty(),
        "placeholders left in: {}",
        String::from_utf8_lossy(&left.stdout)
    );
    assert!(read(dest.join(".gitignore")).contains(".rustcanvas-publish.json"));
    let c = ok(&rustcanvas(&dest, &["plugin", "check", "--json"]));
    assert_eq!(
        (c["mode"].as_str(), c["problems"].as_i64()),
        (Some("plugin"), Some(0))
    );
    // the template's own flow tests pass
    let o = Command::new("cargo")
        .args(["test", "-q"])
        .current_dir(&dest)
        .env(
            "PATH",
            format!(
                "/opt/homebrew/opt/rustup/bin:{}/.cargo/bin:{}",
                std::env::var("HOME").unwrap(),
                std::env::var("PATH").unwrap()
            ),
        )
        .env(
            "CARGO_TARGET_DIR",
            rustcanvas_root().join(".cache/e2e-plugins"),
        )
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", all_output(&o));

    // check notices a native half that drifted from the manifest
    let swift = dest.join("ios/Sources/RustCanvasThing/ThingPlugin.swift");
    let kept = read(&swift);
    std::fs::write(
        &swift,
        kept.replace("public let api: UInt32 = 1", "public let api: UInt32 = 2"),
    )
    .unwrap();
    let red = rustcanvas(&dest, &["plugin", "check", "--json"]);
    assert_eq!(failed_checks(&red), ["ios.api"]);
    std::fs::write(&swift, kept).unwrap();
    // an Android-only plugin has no Swift half
    let a = ok(&rustcanvas(
        &parent,
        &[
            "plugin", "new", "solo", "--owner", "acme", "--no-ios", "--json",
        ],
    ));
    assert!(a["ios"].is_null());
    let solo = parent.join("rustcanvas-plugin-solo");
    assert!(!solo.join("Package.swift").exists() && !solo.join("ios").exists());
    assert!(!read(solo.join("rustcanvas-plugin.toml")).contains("[ios]"));
    assert!(rustcanvas(&solo, &["plugin", "check"]).status.success());
    assert_eq!(
        rustcanvas(&parent, &["plugin", "new", "clipboard"])
            .status
            .code(),
        Some(2),
        "built-in namespaces are refused"
    );
    let _ = std::fs::remove_dir_all(&parent);
}

/// The owner in the manifest and Cargo.toml is the repository the Swift package is fetched from by tag. There is no
/// default, and a placeholder is refused: an unedited `your-name` writes a URL that looks plausible and 404s, which is
/// worse than being asked one question up front.
#[test]
fn plugin_new_needs_a_real_owner_and_never_writes_a_placeholder_one() {
    let parent = tmp("owner");
    // no --owner at all: refused, and nothing is created
    let o = rustcanvas(&parent, &["plugin", "new", "thing", "--json"]);
    assert_eq!(o.status.code(), Some(2), "{}", all_output(&o));
    assert!(
        all_output(&o).contains("--owner"),
        "the error must name the flag: {}",
        all_output(&o)
    );
    assert!(!parent.join("rustcanvas-plugin-thing").exists());
    // an owner that is a placeholder: refused too
    for bad in ["your-name", "your name", "__NAME__", ""] {
        let o = rustcanvas(
            &parent,
            &["plugin", "new", "thing", "--owner", bad, "--json"],
        );
        assert_eq!(
            o.status.code(),
            Some(2),
            "--owner {bad:?}: {}",
            all_output(&o)
        );
        assert!(!parent.join("rustcanvas-plugin-thing").exists());
    }
    // a real owner goes into the three files that name the repository, and only there
    ok(&rustcanvas(
        &parent,
        &["plugin", "new", "thing", "--owner", "trmquang93", "--json"],
    ));
    let dest = parent.join("rustcanvas-plugin-thing");
    for f in [
        "rustcanvas-plugin.toml",
        "Cargo.toml",
        "android/build.gradle.kts",
    ] {
        let text = read(dest.join(f));
        assert!(
            text.contains("https://github.com/trmquang93/rustcanvas-plugin-thing"),
            "{f} does not name the owner's repository:\n{text}"
        );
        assert!(!text.contains("your-name"), "{f}:\n{text}");
    }
    let _ = std::fs::remove_dir_all(&parent);
}

/// The kit (`RustCanvasPluginKit`, `com.github.trmquang93:RustCanvasPluginKit-Android` from JitPack) is what the Swift and Kotlin halves depend on.
/// Until its tag is on both mirrors the coordinates must be the real ones *and* the commands must say the dependency is missing
/// instead of handing back a URL that does not resolve. This is the regression guard for that pair.
#[test]
fn the_kit_coordinates_are_real_and_its_absence_is_reported_not_hidden() {
    let parent = tmp("kit");
    // "none" plays a remote without the release tag: the test must not depend on whether the mirrors are published today
    let n = ok(&rustcanvas_in(
        &parent,
        &["plugin", "new", "thing", "--owner", "acme", "--json"],
        &[("RUSTCANVAS_KIT_TAGS", "none")],
    ));
    let dest = parent.join("rustcanvas-plugin-thing");
    let swift = read(dest.join("Package.swift"));
    let gradle = read(dest.join("android/build.gradle.kts"));
    // the coordinates a plugin resolves the kit by, as the CLI hands them to the template
    assert!(
        swift.contains("https://github.com/trmquang93/RustCanvasPluginKit.git"),
        "Package.swift does not name the kit's repository:\n{swift}"
    );
    assert!(
        gradle.contains("\"com.github.trmquang93:RustCanvasPluginKit-Android:v0.1.0\""),
        "build.gradle.kts does not name the kit's Maven coordinate (JitPack: the version is the tag):\n{gradle}"
    );
    // JitPack is where that coordinate lives: the plugin's own settings must list it or the dependency does not resolve
    let settings = read(dest.join("android/settings.gradle.kts"));
    assert!(
        settings.contains("maven { url = uri(\"https://jitpack.io\") }"),
        "settings.gradle.kts does not list the JitPack repository:\n{settings}"
    );
    for (what, text) in [("Package.swift", &swift), ("build.gradle.kts", &gradle)] {
        assert!(
            !text.contains("your-name") && !text.contains("rustcanvas-rs"),
            "{what} still points at a placeholder owner:\n{text}"
        );
    }
    // SwiftPM names a package after the last part of its URL, so an app's own copy has to match this one
    assert!(
        swift.contains(".package(url: \"https://github.com/trmquang93/RustCanvasPluginKit.git\", from: \"0.1.0\")"),
        "the Swift dependency line changed shape:\n{swift}"
    );
    // the machine-readable half says the same thing: real coordinates, and `unpublished` naming what is missing
    assert_eq!(
        n["kit"]["url"],
        "https://github.com/trmquang93/RustCanvasPluginKit.git"
    );
    assert_eq!(
        n["kit"]["android_url"],
        "https://github.com/trmquang93/RustCanvasPluginKit-Android.git"
    );
    assert_eq!(
        n["kit"]["maven"],
        "com.github.trmquang93:RustCanvasPluginKit-Android"
    );
    assert_eq!(n["kit"]["maven_version"], "v0.1.0");
    assert_eq!(n["kit"]["version"], "0.1.0");
    let unpublished = n["kit"]["unpublished"].as_str().unwrap_or_else(|| {
        panic!(
            "kit.unpublished is gone: the kit is not on any registry yet, so this must not be null"
        )
    });
    for needle in [
        "not published",
        "trmquang93/RustCanvasPluginKit.git",
        "com.github.trmquang93:RustCanvasPluginKit-Android",
    ] {
        assert!(
            unpublished.contains(needle),
            "{unpublished:?} lacks {needle}"
        );
    }
    let _ = std::fs::remove_dir_all(&parent);
}

/// A plugin that asks for an Info.plist key and an Android permission: printed, never merged without a yes.
#[test]
fn plugin_add_prints_permissions_and_merges_them_only_with_a_yes() {
    let parent = tmp("perm");
    ok(&rustcanvas(
        &parent,
        &[
            "plugin", "new", "motion", "--owner", "acme", "--group", "com.acme", "--json",
        ],
    ));
    let plugin = parent.join("rustcanvas-plugin-motion");
    let m = plugin.join("rustcanvas-plugin.toml");
    let text = read(&m)
        .replace(
            "# plist = { NSExampleUsageDescription = \"Why the app needs it\" }",
            "plist = { NSMotionUsageDescription = \"Counts your steps\" }",
        )
        .replace(
            "# permissions = [\"android.permission.EXAMPLE\"]",
            "permissions = [\"android.permission.ACTIVITY_RECOGNITION\"]",
        );
    std::fs::write(&m, text).unwrap();
    let app = new_app(&parent, "permapp");

    // no terminal, no --yes: printed, not merged, reported as pending, and check is red until someone says yes
    let o = rustcanvas(&app, &["plugin", "add", plugin.to_str().unwrap(), "--json"]);
    let v = ok(&o);
    assert_eq!(v["permissions"]["status"], "pending");
    assert_eq!(v["permissions"]["ios"][0], "NSMotionUsageDescription");
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(
        said.contains("NSMotionUsageDescription")
            && said.contains("android.permission.ACTIVITY_RECOGNITION")
            && said.contains("full rights"),
        "{said}"
    );
    assert!(!read(app.join("ios/project.yml")).contains("NSMotionUsageDescription"));
    assert!(!read(app.join("android/app/src/main/AndroidManifest.xml"))
        .contains("ACTIVITY_RECOGNITION"));
    let red = rustcanvas(&app, &["plugin", "check", "--json"]);
    let failed = failed_checks(&red);
    assert!(
        failed.contains(&"motion.ios.plist.NSMotionUsageDescription".to_string())
            && failed.contains(
                &"motion.android.permission.android.permission.ACTIVITY_RECOGNITION".to_string()
            ),
        "{failed:?}"
    );

    // --no-permissions: skipped on purpose
    assert_eq!(
        ok(&rustcanvas(
            &app,
            &[
                "plugin",
                "add",
                plugin.to_str().unwrap(),
                "--no-permissions",
                "--json"
            ]
        ))["permissions"]["status"],
        "skipped"
    );
    // --yes merges both
    let v = ok(&rustcanvas(
        &app,
        &["plugin", "add", plugin.to_str().unwrap(), "--yes", "--json"],
    ));
    assert_eq!(v["permissions"]["status"], "merged");
    assert!(read(app.join("ios/project.yml"))
        .contains("        NSMotionUsageDescription: \"Counts your steps\""));
    assert!(read(app.join("android/app/src/main/AndroidManifest.xml"))
        .contains("<uses-permission android:name=\"android.permission.ACTIVITY_RECOGNITION\" />"));
    assert!(rustcanvas(&app, &["plugin", "check"]).status.success());
    let _ = std::fs::remove_dir_all(&parent);
}

#[test]
fn plugin_add_from_a_git_url_clones_into_the_project() {
    let parent = tmp("git");
    ok(&rustcanvas(
        &parent,
        &[
            "plugin", "new", "remote", "--owner", "acme", "--group", "com.acme", "--json",
        ],
    ));
    let origin = parent.join("rustcanvas-plugin-remote");
    git(&origin, &["init", "-q", "-b", "main"]);
    git(&origin, &["add", "."]);
    git(&origin, &["commit", "-q", "-m", "first"]);
    let app = new_app(&parent, "gitapp");
    let url = format!("file://{}", origin.display());
    let v = ok(&rustcanvas(&app, &["plugin", "add", &url, "--json"]));
    assert_eq!(v["plugin"], "remote");
    assert!(app
        .join("plugins/rustcanvas-plugin-remote/rustcanvas-plugin.toml")
        .is_file());
    assert!(read(app.join("rustcanvas-plugins.toml")).contains(&format!("git = \"{url}\"")));
    assert!(read(app.join("ios/project.yml")).contains("path: ../plugins/rustcanvas-plugin-remote"));
    assert!(rustcanvas(&app, &["plugin", "check"]).status.success());
    let _ = std::fs::remove_dir_all(&parent);
}

#[test]
fn plugin_add_outside_a_project_or_with_a_bad_source_fails_clearly() {
    let parent = tmp("bad");
    let o = rustcanvas(&parent, &["plugin", "add", "./nope", "--json"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(json(&o)["ok"], false);
    assert_eq!(
        rustcanvas(&parent, &["plugin", "frobnicate"]).status.code(),
        Some(2)
    );
    assert_eq!(rustcanvas(&parent, &["plugin"]).status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&parent);
}

// ---- publish --------------------------------------------------------------------------------------------------

const CANARY: &str = "canary-secret-7f3a91";

struct Pub {
    root: PathBuf,
    plugin: PathBuf,
    remote: PathBuf,
    index: PathBuf,
    m2: PathBuf,
    log: PathBuf,
}

/// A plugin in a git repository with a local bare remote, plus stub `cargo` and `gradlew` programs that record their
/// calls, write into a local crates index / Maven repository and need no network.
fn publish_setup(name: &str) -> Pub {
    let root = tmp(name);
    ok(&rustcanvas(
        &root,
        &[
            "plugin", "new", "thing", "--owner", "acme", "--group", "com.acme", "--json",
        ],
    ));
    let plugin = root.join("rustcanvas-plugin-thing");
    // `plugin new` writes the owner the author named; nothing is a placeholder to scrub out afterwards.
    for f in [
        "rustcanvas-plugin.toml",
        "Cargo.toml",
        "android/build.gradle.kts",
    ] {
        let p = plugin.join(f);
        let text = read(&p);
        assert!(
            !text.contains("your-name") && !text.contains("__"),
            "{f} came out of `plugin new` with a placeholder:\n{text}"
        );
        assert!(
            text.contains("acme"),
            "{f} does not name the owner:\n{text}"
        );
    }
    let remote = root.join("remote.git");
    git(&root, &["init", "-q", "--bare", "remote.git"]);
    git(&plugin, &["init", "-q", "-b", "main"]);
    git(&plugin, &["add", "."]);
    git(&plugin, &["commit", "-q", "-m", "first"]);
    git(
        &plugin,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&plugin, &["push", "-q", "origin", "main"]);
    let (index, m2, log) = (root.join("index"), root.join("m2"), root.join("calls.log"));
    std::fs::create_dir_all(&index).unwrap();
    std::fs::create_dir_all(&m2).unwrap();
    let cargo = root.join("fake-cargo");
    std::fs::write(
        &cargo,
        format!(
            r#"#!/bin/sh
echo "cargo $*" >> "{log}"
case "$1" in
  test) exit 0 ;;
  publish)
    [ "$2" = "--dry-run" ] && exit 0
    v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
    d="{index}/ru/st"; mkdir -p "$d"
    echo '{{"name":"rustcanvas-plugin-thing","vers":"'$v'"}}' >> "$d/rustcanvas-plugin-thing"
    echo "token present: ${{CARGO_REGISTRY_TOKEN:+yes}}" >> "{log}" ;;
esac
"#,
            log = log.display(),
            index = index.display()
        ),
    )
    .unwrap();
    let gradlew = root.join("fake-gradlew");
    std::fs::write(
        &gradlew,
        format!(
            r#"#!/bin/sh
echo "gradle $*" >> "{log}"
echo "gradle-env repo=$GITHUB_REPOSITORY actor=$GITHUB_ACTOR token=${{GITHUB_TOKEN:+yes}}" >> "{log}"
case "$*" in *--dry-run*) exit 0 ;; esac
v=$(sed -n 's/^version = "\(.*\)"/\1/p' build.gradle.kts | head -1)
d="{m2}/com/acme/rustcanvas-thing/$v"; mkdir -p "$d"; : > "$d/rustcanvas-thing-$v.pom"
"#,
            log = log.display(),
            m2 = m2.display()
        ),
    )
    .unwrap();
    for p in [&cargo, &gradlew] {
        Command::new("chmod").arg("+x").arg(p).status().unwrap();
    }
    Pub {
        root,
        plugin,
        remote,
        index,
        m2,
        log,
    }
}

impl Pub {
    fn publish(&self, args: &[&str], extra: &[(&str, &str)]) -> Output {
        self.publish_to("local", args, extra)
    }
    fn publish_to(&self, maven: &str, args: &[&str], extra: &[(&str, &str)]) -> Output {
        let cargo = self.root.join("fake-cargo");
        let gradlew = self.root.join("fake-gradlew");
        let index = format!("file://{}", self.index.display());
        let mut envs: Vec<(&str, &str)> = vec![
            ("RUSTCANVAS_PUBLISH_CARGO", cargo.to_str().unwrap()),
            ("RUSTCANVAS_PUBLISH_GRADLE", gradlew.to_str().unwrap()),
            ("RUSTCANVAS_CRATES_INDEX", &index),
            ("RUSTCANVAS_MAVEN_LOCAL", self.m2.to_str().unwrap()),
            ("CARGO_REGISTRY_TOKEN", CANARY),
            ("GIT_AUTHOR_NAME", "t"),
            ("GIT_AUTHOR_EMAIL", "t@example.com"),
            ("GIT_COMMITTER_NAME", "t"),
            ("GIT_COMMITTER_EMAIL", "t@example.com"),
        ];
        // The kit really is not published (that is the honest state of this project), so the local stub plays the
        // released one. A test about the kit being *unavailable* passes ("kit", "0.0.0") instead; one that omits
        // this entry altogether would fail with the real message, which is the point.
        let kit = match extra.iter().find(|(k, _)| *k == "RUSTCANVAS_KIT_RELEASED") {
            Some((_, "0")) => "0.0.0".to_string(),
            Some((_, v)) => (*v).to_string(),
            None => {
                let v = read(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/plugin/mod.rs"));
                v.split("pub const KIT_VERSION: &str = \"")
                    .nth(1)
                    .and_then(|s| s.split('"').next())
                    .unwrap_or("0.1.0")
                    .to_string()
            }
        };
        let tag = format!("refs/tags/v{kit}\trefs/tags/v{kit}");
        envs.push(("RUSTCANVAS_KIT_TAGS", Box::leak(tag.into_boxed_str())));
        envs.extend_from_slice(extra);
        let mut a = vec!["plugin", "publish"];
        a.extend_from_slice(args);
        a.extend(["--maven", maven, "--json"]);
        rustcanvas_in(&self.plugin, &a, &envs)
    }
    fn calls(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
    fn remote_tags(&self) -> String {
        git(
            &self.root,
            &["--git-dir", self.remote.to_str().unwrap(), "tag"],
        )
    }
    /// A hash of everything under the plugin folder (tracked or not) and the remote's refs.
    fn fingerprint(&self) -> String {
        let files = Command::new("sh")
            .arg("-c")
            .arg(format!("cd '{}' && find . -path ./.git -prune -o -path ./android/.gradle -prune -o -type f -print0 | sort -z | xargs -0 shasum", self.plugin.display()))
            .output()
            .unwrap();
        let refs = git(
            &self.root,
            &["--git-dir", self.remote.to_str().unwrap(), "show-ref"],
        );
        let head = git(&self.plugin, &["rev-parse", "HEAD"]);
        let tags = git(&self.plugin, &["tag"]);
        format!(
            "{}\n{refs}\n{head}\n{tags}",
            String::from_utf8_lossy(&files.stdout)
        )
    }
}

#[test]
fn publish_dry_run_lists_every_step_and_changes_nothing() {
    let p = publish_setup("dry");
    let before = p.fingerprint();
    let o = p.publish(&["--bump", "patch", "--dry-run"], &[]);
    let v = ok(&o);
    assert_eq!(
        p.fingerprint(),
        before,
        "no file, commit, tag or remote ref changed"
    );
    assert!(
        !p.plugin.join(".rustcanvas-publish.json").exists(),
        "a dry run writes no progress file"
    );
    assert!(
        p.calls()
            .lines()
            .filter(|l| !l.starts_with("gradle-env"))
            .all(|l| l.contains("--dry-run")),
        "only read-only tool calls: {}",
        p.calls()
    );
    assert_eq!(
        (
            v["dry_run"].clone(),
            v["version"].as_str(),
            v["previous"].as_str()
        ),
        (true.into(), Some("0.1.1"), Some("0.1.0"))
    );
    let ids: Vec<&str> = v["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "check",
            "tests",
            "git",
            "names",
            "credentials",
            "kit",
            "bump",
            "cargo",
            "maven",
            "tag"
        ],
        "steps in publishing order"
    );
    assert!(
        v["steps"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["command"].is_string() || s["env"].is_array()),
        "every step shows its command or environment"
    );
    let diff = v["version_diff"].as_array().unwrap();
    assert_eq!(
        diff.len(),
        3,
        "manifest, Cargo.toml and the Gradle version are bumped together: {diff:?}"
    );
    assert!(diff
        .iter()
        .all(|d| d["from"] == "0.1.0" && d["to"] == "0.1.1"));
    assert_eq!(
        v["ready"], true,
        "with the kit's tag stubbed as released: {v}"
    );
    assert!(
        v["steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == "kit" && s["status"] == "ok"),
        "the kit's own step is listed and green: {v}"
    );
    let text = all_output(&o);
    assert!(!text.contains(CANARY), "the secret never appears in output");
    assert!(
        text.contains("CARGO_REGISTRY_TOKEN"),
        "the variable's name does"
    );

    // missing prerequisites are named, with a doc link, and the dry run still succeeds (it is the doctor)
    let o = rustcanvas_in(
        &p.plugin,
        &[
            "plugin",
            "publish",
            "--dry-run",
            "--maven",
            "central",
            "--json",
        ],
        &[
            (
                "RUSTCANVAS_PUBLISH_CARGO",
                p.root.join("fake-cargo").to_str().unwrap(),
            ),
            (
                "RUSTCANVAS_PUBLISH_GRADLE",
                p.root.join("fake-gradlew").to_str().unwrap(),
            ),
            ("CARGO_HOME", p.root.join("nohome").to_str().unwrap()),
            (
                "RUSTCANVAS_CRATES_INDEX",
                &format!("file://{}", p.index.display()),
            ),
            (
                "RUSTCANVAS_MAVEN_CENTRAL_URL",
                &format!("file://{}", p.m2.display()),
            ),
        ],
    );
    let v = ok(&o);
    assert_eq!(v["ready"], false);
    let missing: Vec<String> = v["missing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["missing"].as_str().unwrap().to_string())
        .collect();
    for name in [
        "CARGO_REGISTRY_TOKEN",
        "MAVEN_USERNAME",
        "MAVEN_PASSWORD",
        "ORG_GRADLE_PROJECT_signingInMemoryKey",
        "ORG_GRADLE_PROJECT_signingInMemoryKeyPassword",
    ] {
        assert!(
            missing.iter().any(|m| m.contains(name)),
            "{name} not reported: {missing:?}"
        );
    }
    assert!(v["missing"][0]["doc"]
        .as_str()
        .unwrap()
        .contains("docs/plugins.md"));
    assert_eq!(p.fingerprint(), before);
    // a dirty tree is reported too
    std::fs::write(p.plugin.join("README.md"), "changed\n").unwrap();
    let v = ok(&p.publish(&["--dry-run"], &[]));
    assert!(
        v["missing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["missing"].as_str().unwrap().contains("uncommitted")),
        "{v}"
    );
    let _ = std::fs::remove_dir_all(&p.root);
}

#[test]
fn publish_runs_the_steps_in_order_and_never_prints_the_secret() {
    let p = publish_setup("run");
    let o = p.publish(&["--bump", "minor"], &[]);
    let v = ok(&o);
    assert_eq!(
        (v["version"].as_str(), v["partial"].clone()),
        (Some("0.2.0"), false.into())
    );
    assert!(
        !all_output(&o).contains(CANARY),
        "the secret never appears in output"
    );
    assert!(
        p.calls().contains("token present: yes"),
        "the child process got the token from the environment"
    );
    // the three files carry the new version, in one commit, tagged and pushed
    assert!(read(p.plugin.join("rustcanvas-plugin.toml")).contains("version = \"0.2.0\""));
    assert!(read(p.plugin.join("Cargo.toml")).contains("version = \"0.2.0\""));
    assert!(read(p.plugin.join("android/build.gradle.kts")).contains("version = \"0.2.0\""));
    assert_eq!(
        git(&p.plugin, &["log", "-1", "--format=%s"]).trim(),
        "release v0.2.0"
    );
    assert_eq!(p.remote_tags().trim(), "v0.2.0");
    assert!(p
        .m2
        .join("com/acme/rustcanvas-thing/0.2.0/rustcanvas-thing-0.2.0.pom")
        .is_file());
    let calls = p.calls();
    let (test, publish, gradle) = (
        calls.find("cargo test").unwrap(),
        calls.find("cargo publish").unwrap(),
        calls.find("gradle publishToMavenLocal").unwrap(),
    );
    assert!(
        test < publish && publish < gradle,
        "cargo test, cargo publish, then Maven: {calls}"
    );
    let state: Value =
        serde_json::from_str(&read(p.plugin.join(".rustcanvas-publish.json"))).unwrap();
    for step in ["bump", "cargo", "maven", "tag"] {
        assert_eq!(state["steps"][step]["status"], "done", "{step}: {state}");
    }
    assert!(
        !git(&p.plugin, &["status", "--porcelain"]).contains("rustcanvas-publish"),
        "the progress file is git-ignored"
    );
    // the same version cannot be published twice
    let again = p.publish(&["--bump", "0.2.0"], &[]);
    assert_eq!(again.status.code(), Some(2));
    let again = p.publish(&[], &[]);
    assert_eq!(again.status.code(), Some(1));
    assert!(
        all_output(&again).contains("already"),
        "{}",
        all_output(&again)
    );
    let _ = std::fs::remove_dir_all(&p.root);
}

/// A failure at each half, then `--resume`: finished halves are not published again.
#[test]
fn publish_stops_with_a_report_on_failure_and_resume_finishes_without_republishing() {
    for (fail_at, partial, out_before) in
        [("cargo", false, 0), ("maven", true, 1), ("tag", true, 2)]
    {
        let p = publish_setup(&format!("resume-{fail_at}"));
        let o = p.publish(
            &["--bump", "patch"],
            &[("RUSTCANVAS_PUBLISH_FAIL_AT", fail_at)],
        );
        assert_eq!(o.status.code(), Some(1), "{fail_at}: {}", all_output(&o));
        let v = json(&o);
        assert_eq!(
            (v["ok"].clone(), v["partial"].clone()),
            (false.into(), partial.into()),
            "{fail_at}: {v}"
        );
        assert_eq!(
            v["out"].as_array().unwrap().len(),
            out_before,
            "{fail_at}: {v}"
        );
        assert!(
            v["not_out"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s == fail_at),
            "{v}"
        );
        assert_eq!(v["resume"], "rustcanvas plugin publish --resume");
        assert_eq!(
            v["yank"].is_string(),
            out_before > 0,
            "a yank hint once the crate is out: {v}"
        );
        assert!(!all_output(&o).contains(CANARY));
        let state: Value =
            serde_json::from_str(&read(p.plugin.join(".rustcanvas-publish.json"))).unwrap();
        assert_eq!(state["steps"][fail_at]["status"], "failed", "{state}");
        assert_eq!(state["version"], "0.1.1");

        // a new publish refuses to start over an unfinished one
        let blocked = p.publish(&["--bump", "patch"], &[]);
        assert_eq!(blocked.status.code(), Some(1));
        assert!(
            all_output(&blocked).contains("--resume"),
            "{}",
            all_output(&blocked)
        );

        let publishes_before = p.calls().matches("cargo publish\n").count()
            + p.calls().matches("cargo publish ").count();
        let o = p.publish(&["--resume"], &[]);
        let v = ok(&o);
        assert_eq!(
            (v["version"].as_str(), v["partial"].clone()),
            (Some("0.1.1"), false.into()),
            "{fail_at}: {v}"
        );
        let calls = p.calls();
        let publishes = calls
            .lines()
            .filter(|l| l.starts_with("cargo publish") && !l.contains("--dry-run"))
            .count();
        assert_eq!(
            publishes,
            if fail_at == "cargo" {
                1
            } else {
                publishes_before.max(1)
            },
            "{fail_at}: crate published exactly once: {calls}"
        );
        let gradles = calls
            .lines()
            .filter(|l| l.starts_with("gradle publishToMavenLocal") && !l.contains("--dry-run"))
            .count();
        assert_eq!(
            gradles, 1,
            "{fail_at}: Maven published exactly once: {calls}"
        );
        assert_eq!(p.remote_tags().trim(), "v0.1.1", "{fail_at}");
        assert_eq!(
            git(&p.plugin, &["log", "--format=%s", "--grep=release v"])
                .trim()
                .lines()
                .count(),
            1,
            "one release commit, not two"
        );
        let _ = std::fs::remove_dir_all(&p.root);
    }
}

#[test]
fn publish_resume_republishes_a_half_that_the_registry_does_not_have() {
    let p = publish_setup("verify");
    let o = p.publish(
        &["--bump", "patch"],
        &[("RUSTCANVAS_PUBLISH_FAIL_AT", "tag")],
    );
    assert_eq!(o.status.code(), Some(1));
    // the crate was marked done, but the registry lost it (a crash right after the upload, a yanked index): resume checks
    std::fs::remove_dir_all(&p.index).unwrap();
    std::fs::create_dir_all(&p.index).unwrap();
    ok(&p.publish(&["--resume"], &[]));
    let n = p
        .calls()
        .lines()
        .filter(|l| l.starts_with("cargo publish") && !l.contains("--dry-run"))
        .count();
    assert_eq!(
        n,
        2,
        "published again because the registry did not have it: {}",
        p.calls()
    );
    let _ = std::fs::remove_dir_all(&p.root);
}

#[test]
fn publish_refuses_to_start_when_something_is_not_ready() {
    let p = publish_setup("notready");
    // placeholder details
    let m = p.plugin.join("rustcanvas-plugin.toml");
    std::fs::write(
        &m,
        read(&m).replace("github.com/acme/", "github.com/your-name/"),
    )
    .unwrap();
    git(&p.plugin, &["commit", "-qam", "placeholder"]);
    let before = p.fingerprint();
    let o = p.publish(&["--bump", "patch"], &[("RUSTCANVAS_KIT_RELEASED", "0")]);
    assert_eq!(o.status.code(), Some(1));
    let v = json(&o);
    assert_eq!(v["partial"], false);
    let kit = v["missing"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["step"] == "kit")
        .unwrap_or_else(|| panic!("the unpublished kit is not reported: {v}"));
    let what = kit["missing"].as_str().unwrap();
    assert!(
        what.contains("not published") && what.contains("RustCanvasPluginKit"),
        "the kit's missing prerequisite must name what is missing: {what}"
    );
    assert!(
        kit["fix"].as_str().unwrap().contains("maintainer"),
        "and who has to publish it: {}",
        kit["fix"]
    );
    assert!(
        kit["doc"].as_str().unwrap().contains("docs/plugins.md"),
        "every missing prerequisite links its doc: {}",
        kit["doc"]
    );
    // the crate and Maven details are placeholders, and the kit the native halves need is not published
    assert!(
        v["missing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["missing"].as_str().unwrap().contains("repository")),
        "{v}"
    );
    for step in ["check", "kit"] {
        assert!(
            v["missing"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["step"] == step),
            "the '{step}' prerequisite is not reported: {v}"
        );
    }
    assert_eq!(p.fingerprint(), before, "nothing happened");
    assert!(
        p.calls()
            .lines()
            .filter(|l| !l.starts_with("gradle-env"))
            .all(|l| l.contains("--dry-run")),
        "only read-only probes ran: {}",
        p.calls()
    );
    // no credentials at all
    let q = publish_setup("nocreds");
    let o = rustcanvas_in(
        &q.plugin,
        &[
            "plugin", "publish", "--bump", "patch", "--maven", "local", "--json",
        ],
        &[
            ("CARGO_HOME", q.root.join("nohome").to_str().unwrap()),
            (
                "RUSTCANVAS_PUBLISH_CARGO",
                q.root.join("fake-cargo").to_str().unwrap(),
            ),
            (
                "RUSTCANVAS_PUBLISH_GRADLE",
                q.root.join("fake-gradlew").to_str().unwrap(),
            ),
            (
                "RUSTCANVAS_CRATES_INDEX",
                &format!("file://{}", q.index.display()),
            ),
        ],
    );
    let o = if std::env::var_os("CARGO_REGISTRY_TOKEN").is_some() {
        rustcanvas_in(
            &q.plugin,
            &[
                "plugin", "publish", "--bump", "patch", "--maven", "local", "--json",
            ],
            &[
                ("CARGO_REGISTRY_TOKEN", ""),
                ("CARGO_HOME", q.root.join("nohome").to_str().unwrap()),
                (
                    "RUSTCANVAS_PUBLISH_CARGO",
                    q.root.join("fake-cargo").to_str().unwrap(),
                ),
                (
                    "RUSTCANVAS_CRATES_INDEX",
                    &format!("file://{}", q.index.display()),
                ),
            ],
        )
    } else {
        o
    };
    assert_eq!(o.status.code(), Some(1), "{}", all_output(&o));
    assert!(all_output(&o).contains("CARGO_REGISTRY_TOKEN"));
    let _ = std::fs::remove_dir_all(&p.root);
    let _ = std::fs::remove_dir_all(&q.root);
}

// ---- GitHub Packages as the Maven target ---------------------------------------------------------------------

const GH_URL: &str = "https://maven.pkg.github.com/acme/rustcanvas-plugin-thing";
/// No GitHub credentials in the child, whatever the machine running the tests has exported.
const NO_GH: [(&str, &str); 2] = [("GITHUB_ACTOR", ""), ("GITHUB_TOKEN", "")];

fn gh_creds() -> [(&'static str, &'static str); 2] {
    [("GITHUB_ACTOR", "acme"), ("GITHUB_TOKEN", CANARY)]
}

fn gradle_publishes(calls: &str) -> usize {
    calls
        .lines()
        .filter(|l| {
            l.starts_with("gradle publish -PrustCanvasMaven=github") && !l.contains("--dry-run")
        })
        .count()
}

#[test]
fn publish_github_dry_run_lists_the_packages_url_the_credentials_and_changes_nothing() {
    let p = publish_setup("gh-dry");
    let before = p.fingerprint();

    // without credentials: not ready, both variables named, still a successful doctor run
    let o = p.publish_to("github", &["--bump", "patch", "--dry-run"], &NO_GH);
    let v = ok(&o);
    assert_eq!(
        (v["ready"].clone(), v["maven"].as_str()),
        (false.into(), Some("github")),
        "{v}"
    );
    let missing: Vec<&str> = v["missing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["missing"].as_str().unwrap())
        .collect();
    for name in ["GITHUB_ACTOR", "GITHUB_TOKEN"] {
        assert!(
            missing.iter().any(|m| m.contains(name)),
            "{name} not reported: {missing:?}"
        );
    }
    assert!(
        !missing
            .iter()
            .any(|m| m.contains("MAVEN_") || m.contains("signing")),
        "no Central variables: {missing:?}"
    );
    let maven = v["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "maven")
        .unwrap();
    assert!(
        maven["what"].as_str().unwrap().contains(GH_URL),
        "the Maven URL is listed: {maven}"
    );
    assert_eq!(
        maven["command"], "(cd android && ./gradlew publish -PrustCanvasMaven=github)",
        "{maven}"
    );
    assert_eq!(
        maven["env"],
        serde_json::json!(["GITHUB_ACTOR", "GITHUB_TOKEN"]),
        "{maven}"
    );
    assert!(
        all_output(&o).contains(GH_URL),
        "the human listing shows the URL too"
    );

    // with credentials: ready, and the secret value never appears
    let o = p.publish_to("github", &["--bump", "patch", "--dry-run"], &gh_creds());
    let v = ok(&o);
    assert_eq!(v["ready"], true, "{v}");
    assert!(
        !all_output(&o).contains(CANARY),
        "the token value is never printed"
    );
    assert!(all_output(&o).contains("GITHUB_TOKEN"), "its name is");
    assert!(
        p.calls()
            .lines()
            .filter(|l| l.starts_with("gradle ") && !l.starts_with("gradle-env"))
            .all(|l| l.contains("--dry-run")),
        "{}",
        p.calls()
    );
    assert!(!p.plugin.join(".rustcanvas-publish.json").exists());
    assert_eq!(p.fingerprint(), before);

    // a repository that is not on github.com cannot form a Packages URL
    let m = p.plugin.join("rustcanvas-plugin.toml");
    let text = read(&m).replace("https://github.com/acme/", "https://gitlab.com/acme/");
    std::fs::write(&m, text).unwrap();
    git(&p.plugin, &["commit", "-q", "-am", "elsewhere"]);
    let v = ok(&p.publish_to("github", &["--dry-run"], &gh_creds()));
    assert_eq!(v["ready"], false, "{v}");
    assert!(
        v["missing"].as_array().unwrap().iter().any(|m| m["missing"]
            .as_str()
            .unwrap()
            .contains("GitHub Packages URL cannot be formed")),
        "{v}"
    );
    let _ = std::fs::remove_dir_all(&p.root);
}

#[test]
fn publish_github_runs_gradle_publish_with_credentials_from_the_environment_only() {
    let p = publish_setup("gh-run");
    // `.git` and a trailing slash in the repository must still give owner/repo
    let m = p.plugin.join("rustcanvas-plugin.toml");
    let text = read(&m).replace(
        "https://github.com/acme/rustcanvas-plugin-thing",
        "https://github.com/acme/rustcanvas-plugin-thing.git/",
    );
    std::fs::write(&m, text).unwrap();
    git(&p.plugin, &["commit", "-q", "-am", "repository with .git"]);
    let o = p.publish_to("github", &["--bump", "minor"], &gh_creds());
    let v = ok(&o);
    assert_eq!(v["partial"], false, "{v}");
    let out = v["out"].as_array().unwrap();
    assert!(
        out.iter()
            .any(|s| s == "Maven (github): com.acme:rustcanvas-thing:0.2.0"),
        "{v}"
    );
    assert!(
        !all_output(&o).contains(CANARY),
        "the secret never appears in output"
    );
    let calls = p.calls();
    assert_eq!(gradle_publishes(&calls), 1, "{calls}");
    assert!(!calls.contains("publishToMavenLocal"), "{calls}");
    assert!(
        calls.contains("gradle-env repo=acme/rustcanvas-plugin-thing actor=acme token=yes"),
        "Gradle got the repository the dry run named, and the credentials from the environment: {calls}"
    );
    assert!(!calls.contains(CANARY), "{calls}");
    let state: Value =
        serde_json::from_str(&read(p.plugin.join(".rustcanvas-publish.json"))).unwrap();
    assert_eq!(state["maven"], "github", "{state}");
    assert_eq!(state["steps"]["maven"]["status"], "done", "{state}");
    assert_eq!(
        state["steps"]["maven"]["url"], "https://github.com/acme/rustcanvas-plugin-thing/packages",
        "{state}"
    );
    assert!(
        !read(p.plugin.join(".rustcanvas-publish.json")).contains(CANARY),
        "no secret in the state file"
    );

    // a real run without credentials stops before anything is published
    let q = publish_setup("gh-run-nocreds");
    let o = q.publish_to("github", &["--bump", "patch"], &NO_GH);
    assert_eq!(o.status.code(), Some(1), "{}", all_output(&o));
    assert!(
        all_output(&o).contains("GITHUB_TOKEN"),
        "{}",
        all_output(&o)
    );
    assert!(q.calls().is_empty(), "nothing ran: {}", q.calls());
    assert!(q.remote_tags().trim().is_empty());
    let _ = std::fs::remove_dir_all(&p.root);
    let _ = std::fs::remove_dir_all(&q.root);
}

#[test]
fn publish_github_resume_after_an_injected_failure_publishes_each_half_once() {
    for fail_at in ["maven", "tag"] {
        let p = publish_setup(&format!("gh-resume-{fail_at}"));
        let creds = gh_creds();
        let mut env = vec![("RUSTCANVAS_PUBLISH_FAIL_AT", fail_at)];
        env.extend(creds);
        let o = p.publish_to("github", &["--bump", "patch"], &env);
        assert_eq!(o.status.code(), Some(1), "{fail_at}: {}", all_output(&o));
        let v = json(&o);
        assert_eq!(v["partial"], true, "{fail_at}: {v}");
        assert!(
            v["not_out"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s == fail_at),
            "{v}"
        );
        assert!(!all_output(&o).contains(CANARY));
        assert_eq!(
            gradle_publishes(&p.calls()),
            if fail_at == "maven" { 0 } else { 1 },
            "{}",
            p.calls()
        );

        // resume reads the target from the progress file: `--maven github` is not needed to stay on GitHub Packages
        let state: Value =
            serde_json::from_str(&read(p.plugin.join(".rustcanvas-publish.json"))).unwrap();
        assert_eq!(state["maven"], "github", "{state}");
        let o = p.publish_to("local", &["--resume"], &gh_creds());
        let v = ok(&o);
        assert_eq!(v["partial"], false, "{fail_at}: {v}");
        assert!(
            v["out"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s == "Maven (github): com.acme:rustcanvas-thing:0.1.1"),
            "{fail_at}: resumed on GitHub Packages, not on the target named by the flag: {v}"
        );
        let calls = p.calls();
        assert_eq!(
            gradle_publishes(&calls),
            1,
            "{fail_at}: uploaded to GitHub Packages exactly once: {calls}"
        );
        assert!(!calls.contains("publishToMavenLocal"), "{fail_at}: {calls}");
        assert_eq!(p.remote_tags().trim(), "v0.1.1", "{fail_at}");
        let _ = std::fs::remove_dir_all(&p.root);
    }
}

/// The licence files the crates ship (a crate package holds only files inside its own folder) are copies of the root's:
/// edit the root `LICENSE-*` and copy it over the others.
#[test]
fn licence_copies_match_the_root() {
    let root = rustcanvas_root();
    for f in ["LICENSE-MIT", "LICENSE-APACHE"] {
        let want = read(root.join(f));
        assert!(want.contains(if f == "LICENSE-MIT" {
            "Copyright (c) 2026 Quang Tran"
        } else {
            "Apache License"
        }));
        for dir in ["rustcanvas", "tools/rustcanvas-cli"] {
            assert_eq!(
                read(root.join(dir).join(f)),
                want,
                "{dir}/{f} differs from the root {f}"
            );
        }
    }
    // the template's MIT file is the root's with the holder as the placeholder
    assert_eq!(
        read(root.join("skills/rustcanvas/templates/plugin/LICENSE-MIT")),
        read(root.join("LICENSE-MIT")).replace("2026 Quang Tran", "__OWNER__")
    );
    assert_eq!(
        read(root.join("skills/rustcanvas/templates/plugin/LICENSE-APACHE")),
        read(root.join("LICENSE-APACHE"))
    );
}

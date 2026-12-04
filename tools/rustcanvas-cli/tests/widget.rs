//! End-to-end test of native-widget plugins with the real binary: scaffold an app (`rustcanvas new`), scaffold two widget
//! plugins (`plugin new --widget`; the framework ships no widget plugin of its own), add both, put both views on a
//! screen, then `plugin check` and `cargo test` in the plugin and in the app. No Xcode, Gradle or device needed
//! (the device half is `docs/plugins.md`, "Plugins with a native widget"; evidence in `.local/qa-evidence/widget-p4/`).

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
        "rustcanvas-widget-e2e-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

fn rustcanvas(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rustcanvas"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .env(
            "CARGO_TARGET_DIR",
            rustcanvas_root().join(".cache/e2e-plugins"),
        )
        .output()
        .unwrap()
}

fn all_output(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn json(o: &Output) -> Value {
    serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("stdout is not one JSON object ({e}): {}", all_output(o)))
}

fn ok(o: &Output) -> Value {
    assert!(o.status.success(), "failed: {}", all_output(o));
    json(o)
}

fn read(p: impl AsRef<Path>) -> String {
    std::fs::read_to_string(p.as_ref()).unwrap_or_else(|e| panic!("{}: {e}", p.as_ref().display()))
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

fn cargo_test(dir: &Path) -> Output {
    Command::new("cargo")
        .args(["test", "-q"])
        .current_dir(dir)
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
        .unwrap()
}

/// The app's pushed screen, with the two views on it (the placeholder screen of the scaffold has none).
const WIDGET_BLOCK: &str = r#"        ui.muted(if self.dark { "Dark mode: on" } else { "Dark mode: off" }, l["theme"], 17.0);
        ui.widget(&rustcanvas_plugin_chart::Plot::new("p").text("Plot"), l["web"]);
        ui.widget(&rustcanvas_plugin_gauge::Dial::new("g").text("Tap me"), l["gauge"]);"#;

const APP_TEST: &str = r#"use demo::Counter;
use rustcanvas::{Insets, Runtime};
use serde_json::Value;

const SIZES: [(f32, f32); 2] = [(393.0, 852.0), (320.0, 568.0)];

#[test]
fn two_widget_plugins_put_two_slots_on_the_details_screen_and_their_events_reach_the_app() {
    for (w, h) in SIZES {
        let mut rt: Runtime<Counter> = Runtime::new("");
        rt.resize(w, h, Insets::default());
        for step in ["Tab:Settings", "Details"] {
            let r: Value = serde_json::from_str(&rt.perform(step)).unwrap();
            assert_eq!(r["ok"], true, "{w}x{h} {step}: {r}");
        }
        let d: Value = serde_json::from_str(&rt.describe()).unwrap();
        let natives = d["natives"].as_array().unwrap();
        let kinds: Vec<(&str, &str, &str)> =
            natives.iter().map(|n| (n["ns"].as_str().unwrap(), n["kind"].as_str().unwrap(), n["status"].as_str().unwrap())).collect();
        assert_eq!(kinds, [("chart", "plot", "ok"), ("gauge", "dial", "ok")], "{w}x{h}: {d}");
        for n in natives {
            let r: Vec<f64> = n["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
            assert!(r[0] >= 0.0 && r[0] + r[2] <= w as f64 && r[1] + r[3] <= h as f64, "{w}x{h}: slot off screen {n}");
        }
        assert_eq!(d["natives"][1]["props"], serde_json::json!({ "text": "Tap me" }));
    }
}
"#;

#[test]
fn a_widget_plugin_scaffolded_with_widget_is_added_to_an_app_next_to_another_widget_plugin_and_everything_passes(
) {
    let parent = tmp("app");

    // 1. the widget plugin: scaffold, own check, own flow tests on its fake native half
    let n = ok(&rustcanvas(
        &parent,
        &[
            "plugin", "new", "gauge", "--widget", "dial", "--owner", "acme", "--group", "com.acme",
            "--json",
        ],
    ));
    assert_eq!(
        (n["widget"]["kind"].as_str(), n["widget"]["type"].as_str()),
        (Some("dial"), Some("Dial"))
    );
    let plugin = parent.join("rustcanvas-plugin-gauge");
    // a second widget plugin, added to the app next to the first
    let n = ok(&rustcanvas(
        &parent,
        &[
            "plugin", "new", "chart", "--widget", "plot", "--owner", "acme", "--group", "com.acme",
            "--json",
        ],
    ));
    assert_eq!(
        (n["widget"]["kind"].as_str(), n["widget"]["type"].as_str()),
        (Some("plot"), Some("Plot"))
    );
    let chart = parent.join("rustcanvas-plugin-chart");
    for f in [
        "src/lib.rs",
        "tests/flows.rs",
        "ios/Sources/RustCanvasGauge/GaugePlugin.swift",
        "android/src/main/kotlin/com/acme/gauge/GaugePlugin.kt",
    ] {
        assert!(plugin.join(f).is_file(), "missing {f}");
    }
    let manifest = read(plugin.join("rustcanvas-plugin.toml"));
    assert!(
        manifest.contains("[[widget]]\nkind = \"dial\""),
        "{manifest}"
    );
    assert!(
        read(plugin.join("src/lib.rs")).contains("fn widgets(&self) -> &'static [&'static str]")
    );
    assert!(
        read(plugin.join("ios/Sources/RustCanvasGauge/GaugePlugin.swift"))
            .contains("RustCanvasWidgetProvider")
    );
    assert!(
        read(plugin.join("android/src/main/kotlin/com/acme/gauge/GaugePlugin.kt"))
            .contains("RustCanvasWidgetProvider")
    );
    let left = Command::new("grep")
        .args(["-rlE", "__[A-Z_]+__"])
        .arg(&plugin)
        .args(["--exclude-dir=.gradle", "--exclude-dir=gradle"])
        .output()
        .unwrap();
    assert!(
        left.stdout.is_empty(),
        "placeholders left in: {}",
        String::from_utf8_lossy(&left.stdout)
    );
    let c = ok(&rustcanvas(&plugin, &["plugin", "check", "--json"]));
    assert_eq!(
        (c["mode"].as_str(), c["problems"].as_i64()),
        (Some("plugin"), Some(0))
    );
    let ids: Vec<&str> = c["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    for id in [
        "widget.manifest",
        "widget.dial.rust",
        "widget.dial.ios",
        "widget.dial.android",
    ] {
        assert!(ids.contains(&id), "check {id} is missing: {ids:?}");
    }
    let t = cargo_test(&plugin);
    assert!(
        t.status.success(),
        "the plugin's own flows fail: {}",
        all_output(&t)
    );

    // `check` goes red when a native half stops answering the kind, or the manifest and the Rust half disagree
    let swift = plugin.join("ios/Sources/RustCanvasGauge/GaugePlugin.swift");
    let kept = read(&swift);
    std::fs::write(
        &swift,
        kept.replace("kind == \"dial\"", "kind == \"other\""),
    )
    .unwrap();
    assert_eq!(
        failed_checks(&rustcanvas(&plugin, &["plugin", "check", "--json"])),
        ["widget.dial.ios"]
    );
    std::fs::write(&swift, kept).unwrap();
    let lib = plugin.join("src/lib.rs");
    let kept = read(&lib);
    std::fs::write(&lib, kept.replace("fn widgets(", "fn widgets_off(")).unwrap();
    let red = failed_checks(&rustcanvas(&plugin, &["plugin", "check", "--json"]));
    assert!(
        red.contains(&"widget.manifest".to_string())
            && red.contains(&"widget.dial.rust".to_string()),
        "{red:?}"
    );
    std::fs::write(&lib, kept).unwrap();

    // 2. a fresh app gets both widget plugins
    ok(&rustcanvas(
        &parent,
        &[
            "new",
            "demo",
            "--bundle-id",
            "io.github.trmquang93.rustcanvas.demo",
            "--json",
        ],
    ));
    let app = parent.join("demo");
    let a = ok(&rustcanvas(
        &app,
        &["plugin", "add", &chart.to_string_lossy(), "--json"],
    ));
    assert_eq!(
        (a["plugin"].as_str(), a["ios"].as_str()),
        (Some("chart"), Some("RustCanvasChart"))
    );
    let b = ok(&rustcanvas(
        &app,
        &["plugin", "add", &plugin.to_string_lossy(), "--json"],
    ));
    assert_eq!(
        (b["plugin"].as_str(), b["ios"].as_str()),
        (Some("gauge"), Some("RustCanvasGauge"))
    );
    let lib = read(app.join("demo/src/lib.rs"));
    assert!(
        lib.contains(".with(rustcanvas_plugin_chart::Chart::new())")
            && lib.contains(".with(rustcanvas_plugin_gauge::Gauge::new())"),
        "{lib}"
    );
    assert!(
        lib.find(".with(rustcanvas_plugin_gauge").unwrap()
            < lib.find("// rustcanvas:plugins").unwrap(),
        "added above the marker"
    );
    let cargo = read(app.join("demo/Cargo.toml"));
    assert!(
        cargo.contains("rustcanvas-plugin-chart") && cargo.contains("rustcanvas-plugin-gauge"),
        "{cargo}"
    );
    let project = read(app.join("ios/project.yml"));
    assert!(
        project.contains("RustCanvasChart") && project.contains("RustCanvasGauge"),
        "{project}"
    );
    assert!(read(app.join("android/settings.gradle.kts")).contains(":rustcanvas-gauge"));
    assert!(read(app.join("android/app/build.gradle.kts"))
        .contains("implementation(project(\":rustcanvas-gauge\"))"));
    let swift = read(app.join("ios/Demo/RustCanvasPlugins.swift"));
    assert!(
        swift.contains("ChartPlugin()")
            && swift.contains("GaugePlugin()")
            && swift.contains("import RustCanvasGauge"),
        "{swift}"
    );
    let kt = read(app.join(
        "android/app/src/main/kotlin/io/github/trmquang93/rustcanvas/demo/RustCanvasPlugins.kt",
    ));
    assert!(
        kt.contains("com.acme.chart.ChartPlugin()") && kt.contains("com.acme.gauge.GaugePlugin()"),
        "{kt}"
    );
    let files = [
        "ios/project.yml",
        "android/settings.gradle.kts",
        "android/app/build.gradle.kts",
        "demo/src/lib.rs",
        "demo/Cargo.toml",
        "rustcanvas-plugins.toml",
    ];
    let before: Vec<String> = files.iter().map(|f| read(app.join(f))).collect();
    ok(&rustcanvas(
        &app,
        &["plugin", "add", &plugin.to_string_lossy(), "--json"],
    ));
    let after: Vec<String> = files.iter().map(|f| read(app.join(f))).collect();
    assert_eq!(before, after, "adding twice changes nothing");
    let listed = ok(&rustcanvas(&app, &["plugin", "list", "--json"]));
    assert!(
        listed.to_string().contains("gauge") && listed.to_string().contains("chart"),
        "{listed}"
    );
    let c = ok(&rustcanvas(&app, &["plugin", "check", "--json"]));
    assert_eq!(
        (c["mode"].as_str(), c["problems"].as_i64()),
        (Some("project"), Some(0)),
        "{c}"
    );

    // 3. the scaffold's own flow tests still pass with both plugins registered (their fakes answer, no native half needed)
    let t = cargo_test(&app.join("demo"));
    assert!(
        t.status.success(),
        "the app's tests fail with the plugins added: {}",
        all_output(&t)
    );
    // then both views go on the Details screen (which the scaffold's own tests describe, so only the new test runs) and
    // a flow test reads the slots
    let src = app.join("demo/src/lib.rs");
    let text = read(&src);
    let anchor = r#"        ui.muted(
            if self.dark {
                "Dark mode: on"
            } else {
                "Dark mode: off"
            },
            l["theme"],
            17.0,
        );"#;
    assert!(
        text.contains(anchor),
        "the scaffold's Details screen changed: update this test"
    );
    let text = text
        .replace(anchor, WIDGET_BLOCK)
        .replace(".child(item(\"theme\").h(32.0))\n            .solve(area);", ".child(item(\"theme\").h(32.0))\n            .child(item(\"web\").h(120.0))\n            .child(item(\"gauge\").h(48.0))\n            .solve(area);");
    assert!(text.contains("item(\"gauge\")"));
    std::fs::write(&src, text).unwrap();
    std::fs::write(app.join("demo/tests/widgets.rs"), APP_TEST).unwrap();
    let t = Command::new("cargo")
        .args(["test", "-q", "--test", "widgets"])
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
    assert!(
        t.status.success(),
        "the app's widget flow fails: {}",
        all_output(&t)
    );
    let _ = std::fs::remove_dir_all(&parent);
}

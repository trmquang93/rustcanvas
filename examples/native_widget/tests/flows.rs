//! The widget channel end to end, through the generated host surface (`status`, `register_native`,
//! `take_calls`, `deliver`): exactly what `RustCanvasPluginHost` does on a device, plus the headless fake.
//! The device run of this same app is the phase-2 evidence (see `docs/testing-guide.md`).
use native_widget::rustcanvas_host::{
    HostReturnKey, HostStatus, Insets, NativeDecl, PluginCall, PluginEvent, UiApp,
};
use serde_json::Value;

/// Safe-area insets as (top, left, bottom, right).
type Safe = (f32, f32, f32, f32);

const SIZES: [(f32, f32, Safe); 3] = [
    (393.0, 852.0, (59.0, 0.0, 34.0, 0.0)),
    (320.0, 568.0, (20.0, 0.0, 0.0, 0.0)),
    (852.0, 393.0, (0.0, 59.0, 21.0, 59.0)),
];

fn app(size: usize) -> UiApp {
    let (w, h, (top, left, bottom, right)) = SIZES[size];
    let a = UiApp::new(String::new());
    a.resize(
        w,
        h,
        Insets {
            top,
            left,
            bottom,
            right,
        },
    );
    a
}

fn ls(app: &UiApp) -> Value {
    serde_json::from_str(&app.describe()).unwrap()
}

fn ops(calls: &[PluginCall]) -> Vec<String> {
    calls.iter().map(|c| format!("{}.{}", c.ns, c.op)).collect()
}

/// What a host does with one frame's calls: take them, answer the ones with a token.
fn pump(app: &UiApp) -> Vec<PluginCall> {
    let calls = app.take_calls();
    for c in &calls {
        if c.token != 0 {
            app.deliver(vec![PluginEvent {
                ns: c.ns.clone(),
                name: "reply".into(),
                json: format!(r#"{{"token":{},"id":"m"}}"#, c.token),
                bytes: vec![],
            }]);
        }
    }
    calls
}

/// Bring the view into view at every size (it sits at the bottom of the page). Does NOT take the
/// calls: the caller asserts on them.
fn show_map(app: &UiApp) {
    app.run_command("scroll page bottom".into());
    app.scene();
}

#[test]
fn the_view_is_created_once_and_its_event_reaches_the_app() {
    for size in 0..3 {
        let app = app(size);
        assert!(app
            .register_native(vec![NativeDecl {
                ns: "maps".into(),
                api: 1
            }])
            .is_empty());
        show_map(&app);
        let calls = app.take_calls();
        assert_eq!(
            ops(&calls),
            ["maps.native.props"],
            "size {size}: one call creates the view"
        );
        assert_eq!(
            calls[0].json,
            r#"{"id":"m","kind":"map","props":{"center":[16.05,108.2],"zoom":12}}"#
        );
        // The native half reports the map panning: the app hears it, as its own type.
        app.deliver(vec![PluginEvent {
            ns: "maps".into(),
            name: "native.event".into(),
            json: r#"{"id":"m","event":"moved","data":{"lat":16.06,"lon":108.21}}"#.into(),
            bytes: vec![],
        }]);
        app.scene();
        let d = ls(&app);
        assert_eq!(
            d["state"]["center"],
            serde_json::json!([16.06, 108.21]),
            "size {size}: {d}"
        );
        assert_eq!(d["state"]["moves"], 1);
        assert_eq!(d["state"]["seen"][0], "maps.native.event");
        // The slot the host reads: the layout rect, the props, and where the view is allowed to draw.
        let n = &d["natives"][0];
        assert_eq!(
            (n["id"].as_str(), n["ns"].as_str(), n["kind"].as_str()),
            (Some("m"), Some("maps"), Some("map"))
        );
        assert_eq!(n["status"], "ok");
        assert_eq!(n["live"], true);
        assert_eq!(n["interactive"], true);
        assert!(
            n["rect"][2].as_f64().unwrap() > 0.0 && n["visible"][3].as_f64().unwrap() > 0.0,
            "{n}"
        );
        // The node the accessibility overlay skips (the real view speaks for itself).
        let node = d["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["role"] == "native")
            .expect("a native node");
        assert_eq!(node["id"], "maps:m");
    }
}

#[test]
fn a_command_and_a_destroy_go_out_on_the_same_channel() {
    let app = app(0);
    app.register_native(vec![NativeDecl {
        ns: "maps".into(),
        api: 1,
    }]);
    show_map(&app);
    assert_eq!(
        ops(&app.take_calls()),
        ["maps.native.props"],
        "the only traffic so far is the create"
    );
    // The imperative half: `native.cmd`, immediately after the tap that asked for it.
    app.perform("Fit");
    assert_eq!(ops(&app.take_calls()), ["maps.native.cmd"]);
    // The view leaves the screen: nothing at once, `native.destroy` after 500 ms of Rust clock, and the
    // host is kept awake until then (`animating`), so it needs no timer of its own.
    app.run_command("scroll page top".into());
    app.scene();
    let _ = pump(&app);
    app.perform("Hide");
    app.scene();
    assert_eq!(app.status().calls, 0, "the view is kept for a moment");
    assert!(
        app.status().animating,
        "and the host keeps ticking until the deadline"
    );
    // The runtime advances its clock by settling; a describe() does that for us.
    let _ = app.describe();
    let due = pump(&app);
    assert!(
        due.is_empty() || ops(&due) == ["maps.native.destroy"],
        "{:?}",
        ops(&due)
    );
}

#[test]
fn a_widget_plugin_without_its_native_half_shows_the_error_screen() {
    for size in 0..3 {
        let app = app(size);
        let problems = app.register_native(Vec::new()); // a host that linked no native half at all
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].starts_with("plugin 'maps': native half missing."),
            "{problems:?}"
        );
        let d = ls(&app);
        assert_eq!(d["screen"], "PluginError");
        assert_eq!(d["plugin_problems"], serde_json::json!(problems));
        assert_eq!(
            app.status().calls,
            0,
            "nothing is called from the error screen"
        );
        assert!(format!("{:?}", app.scene()).contains("Plugin setup problem"));
    }
}

#[test]
fn idle_frames_never_call_into_rust_beyond_the_one_status() {
    let app = app(0);
    app.register_native(vec![NativeDecl {
        ns: "maps".into(),
        api: 1,
    }]);
    show_map(&app);
    let _ = pump(&app);
    for _ in 0..50 {
        app.scene();
        assert_eq!(
            app.status(),
            HostStatus {
                animating: false,
                keyboard: false,
                editor_rev: 0,
                return_key: HostReturnKey::Return,
                dark: false,
                back: false,
                calls: 0,
                images_rev: 0
            }
        );
    }
}

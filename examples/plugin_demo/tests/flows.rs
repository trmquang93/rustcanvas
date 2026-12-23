//! The plugin channel as a real host sees it: through the generated `UiApp` surface (`status`,
//! `register_native`, `take_calls`, `deliver`), the way `RustCanvasPluginHost` in the Swift and Kotlin kits uses it.
//! Logic of the plugins themselves is tested in `rustcanvas/tests/plugin_flows.rs`.
use plugin_demo::rustcanvas_host::{
    HostReturnKey, HostStatus, Insets, NativeDecl, PluginCall, PluginEvent, PointerPhase, UiApp,
};
use serde_json::Value;

/// Safe-area insets as (top, left, bottom, right).
type Safe = (f32, f32, f32, f32);

const SIZES: [(f32, f32, Safe); 3] = [
    (393.0, 852.0, (59.0, 0.0, 34.0, 0.0)),
    (320.0, 480.0, (20.0, 0.0, 0.0, 0.0)),
    (852.0, 393.0, (0.0, 59.0, 21.0, 59.0)),
];

fn app(size: usize) -> UiApp {
    let (w, h, (top, left, bottom, right)) = SIZES[size];
    let app = UiApp::new(String::new());
    app.resize(
        w,
        h,
        Insets {
            top,
            left,
            bottom,
            right,
        },
    );
    app
}

fn ls(app: &UiApp) -> Value {
    serde_json::from_str(&app.describe()).unwrap()
}

/// The six native halves of the reference hosts.
fn natives() -> Vec<NativeDecl> {
    [
        "haptics",
        "clipboard",
        "a11y",
        "open_url",
        "share",
        "lifecycle",
    ]
    .into_iter()
    .map(|ns| NativeDecl {
        ns: ns.into(),
        api: 1,
    })
    .collect()
}

/// A real tap in the middle of an action's rect.
fn tap(app: &UiApp, id: &str) {
    let d = ls(app);
    let a = d["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id)
        .unwrap_or_else(|| panic!("{id} not on screen: {d}"));
    let r: Vec<f32> = a["rect"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap() as f32)
        .collect();
    let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    app.pointer(PointerPhase::Down, x, y);
    app.pointer(PointerPhase::Up, x, y);
}

fn names(calls: &[PluginCall]) -> Vec<String> {
    calls.iter().map(|c| format!("{}.{}", c.ns, c.op)).collect()
}

#[test]
fn host_calls_in_status_is_zero_on_idle_frames_and_counts_a_burst_in_the_same_call() {
    for size in 0..3 {
        let app = app(size);
        assert!(app.register_native(natives()).is_empty());
        // Idle: every frame's one `status()` call says there is nothing to fetch, so the host makes no other call.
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
        // One tap that makes three calls (copy, haptic, announce): the next status says 3, and keeps the host awake.
        tap(&app, "Copy");
        let s = app.status();
        assert_eq!(
            (s.calls, s.animating),
            (3, true),
            "calls wait for the host, which must keep ticking until it takes them"
        );
        let calls = app.take_calls();
        assert_eq!(
            names(&calls),
            ["clipboard.copy", "haptics.play", "a11y.announce"]
        );
        assert_eq!(calls[0].json, r#"{"text":"Hello rust"}"#);
        assert!(calls.iter().all(|c| c.token == 0 && c.bytes.is_empty()));
        assert_eq!(app.status().calls, 0, "taken once, gone");
        assert!(app.take_calls().is_empty());
        assert!(!app.status().animating, "and the host can sleep again");
    }
}

#[test]
fn host_a_reply_delivered_in_one_batch_reaches_the_text_field_at_the_next_frame() {
    for size in 0..3 {
        let app = app(size);
        app.register_native(natives());
        tap(&app, "Clear");
        assert_eq!(ls(&app)["fields"][0]["value"], "");
        tap(&app, "Paste");
        let calls = app.take_calls();
        assert_eq!(names(&calls), ["clipboard.paste"]);
        let token = calls[0].token;
        assert_ne!(token, 0, "a call that wants an answer carries a token");
        // The native half answers (any thread) and spontaneously reports a foreground event: one deliver.
        let reply = format!(r#"{{"token":{token},"text":"from the system clipboard"}}"#);
        app.deliver(vec![
            PluginEvent {
                ns: "clipboard".into(),
                name: "reply".into(),
                json: reply,
                bytes: vec![],
            },
            PluginEvent {
                ns: "lifecycle".into(),
                name: "Foreground".into(),
                json: "{}".into(),
                bytes: vec![],
            },
        ]);
        assert!(
            app.status().animating,
            "delivered events ask the host for a frame"
        );
        app.scene(); // the frame: events reach `App::on_host` here
        let d = ls(&app);
        assert_eq!(
            d["fields"][0]["value"], "from the system clipboard",
            "pasted into the text field"
        );
        assert_eq!(d["state"]["status"], "Pasted");
        assert_eq!(
            d["state"]["seen"],
            serde_json::json!(["clipboard.reply", "lifecycle.Foreground"])
        );
        // The app answered the paste with a selection haptic: that is a new call for the host.
        assert_eq!(names(&app.take_calls()), ["haptics.play"]);
    }
}

#[test]
fn host_deliver_may_come_from_a_native_thread() {
    let app = std::sync::Arc::new(app(0));
    app.register_native(natives());
    let a = app.clone();
    std::thread::spawn(move || {
        a.deliver(vec![PluginEvent {
            ns: "lifecycle".into(),
            name: "Url".into(),
            json: r#"{"url":"rustcanvas://open"}"#.into(),
            bytes: vec![],
        }])
    })
    .join()
    .unwrap();
    assert!(app.status().animating);
    app.scene();
    assert_eq!(ls(&app)["state"]["status"], "Link: rustcanvas://open");
}

#[test]
fn host_register_native_returns_the_problems_and_rust_draws_the_error_screen() {
    for size in 0..3 {
        let app = app(size);
        let mut halves = natives();
        halves.retain(|d| d.ns != "share"); // a host built without the share half
        halves.iter_mut().find(|d| d.ns == "haptics").unwrap().api = 7; // and a haptics half from another wire version
        let problems = app.register_native(halves);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(
            problems
                .iter()
                .any(|p| p.starts_with("plugin 'share': native half missing.")),
            "{problems:?}"
        );
        assert!(
            problems
                .iter()
                .any(|p| p
                    == "plugin 'haptics': api mismatch: rust 1, native 7: update the native half"),
            "{problems:?}"
        );
        let d = ls(&app);
        assert_eq!(d["screen"], "PluginError");
        assert_eq!(d["plugin_problems"].as_array().unwrap().len(), 2);
        // The host just paints what `scene()` returns: the title is in it.
        let drawn = format!("{:?}", app.scene());
        assert!(drawn.contains("Plugin setup problem"), "{drawn}");
        // Nothing is tappable, and no call can be made from the error screen.
        assert_eq!(d["actions"].as_array().unwrap().len(), 0);
        assert_eq!(app.status().calls, 0);
    }
}

#[test]
fn host_without_a_handshake_keeps_the_headless_fakes() {
    // A host that never calls register_native (an older host view): calls are answered in-process, none wait.
    let app = app(0);
    tap(&app, "Copy");
    assert_eq!(app.status().calls, 0);
    assert!(app.take_calls().is_empty());
    tap(&app, "Clear");
    tap(&app, "Paste");
    app.scene();
    assert_eq!(
        ls(&app)["fields"][0]["value"],
        "Hello rust",
        "the fake clipboard round-tripped"
    );
}

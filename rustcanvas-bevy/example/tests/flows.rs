//! Agent-visible behaviour of the Bevy slot app, at three sizes: `describe` lists the slot and the actions, `perform` changes
//! props the fake native half receives, a tap in the slot is an action, the headless mirror (`BevyWorld`) moves by our clock.
//! No GPU, no simulator: the device run of this same app is the evidence in `docs/testing-guide.md` ("Bevy").
use bevy_scene::CubeApp;
use rustcanvas::{Insets, Runtime};
use rustcanvas_bevy::BevyPlugin;
use serde_json::{json, Value};

/// (width, height, safe-area insets top, left, bottom, right).
const SIZES: [(f32, f32, [f32; 4]); 3] = [
    (393.0, 852.0, [59.0, 0.0, 34.0, 0.0]),
    (320.0, 568.0, [20.0, 0.0, 0.0, 0.0]),
    (852.0, 393.0, [0.0, 59.0, 21.0, 59.0]),
];

fn app(size: usize) -> Runtime<CubeApp> {
    let (w, h, [top, left, bottom, right]) = SIZES[size];
    let mut rt = Runtime::new("");
    rt.resize(w, h, Insets { top, left, bottom, right });
    rt
}

fn ls(rt: &mut Runtime<CubeApp>) -> Value {
    serde_json::from_str(&rt.describe()).unwrap()
}

fn ok(rt: &mut Runtime<CubeApp>, id: &str) {
    let r: Value = serde_json::from_str(&rt.perform(id)).unwrap();
    assert_eq!(r["ok"], true, "{id}: {r}");
}

fn rect(v: &Value) -> [f32; 4] {
    let a = v.as_array().unwrap();
    [0, 1, 2, 3].map(|i| a[i].as_f64().unwrap() as f32)
}

fn action_rect(d: &Value, id: &str) -> [f32; 4] {
    let a = d["actions"].as_array().unwrap().iter().find(|a| a["id"] == id).unwrap_or_else(|| panic!("no action {id} in {}", d["actions"]));
    rect(&a["rect"])
}

fn center(r: [f32; 4]) -> (f32, f32) {
    (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
}

fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

fn tap(rt: &mut Runtime<CubeApp>, (x, y): (f32, f32)) {
    let r: Value = serde_json::from_str(&rt.run_command(&format!("tap {x} {y}"))).unwrap();
    assert_eq!(r["ok"], true, "tap {x} {y}: {r}");
}

/// The fake native half's last `native.props`, from `describe()["plugins"]`.
fn bevy_plugin(d: &Value) -> Value {
    d["plugins"].as_array().unwrap().iter().find(|p| p["ns"] == "bevy").unwrap_or_else(|| panic!("no bevy plugin in {}", d["plugins"])).clone()
}

fn yaw(d: &Value) -> f64 {
    d["state"]["bevy"]["entities"][0]["euler_deg"][1].as_f64().unwrap()
}

#[test]
fn describe_lists_the_slot_and_the_actions_at_three_sizes() {
    for size in 0..3 {
        let (w, h, [top, left, bottom, right]) = SIZES[size];
        let mut rt = app(size);
        let d = ls(&mut rt);
        let natives = d["natives"].as_array().unwrap();
        assert_eq!(natives.len(), 1, "size {size}: {natives:?}");
        let n = &natives[0];
        assert_eq!((n["ns"].as_str(), n["kind"].as_str(), n["id"].as_str()), (Some("bevy"), Some("view"), Some("scene")));
        // The placeholder says what it is; the canvas keeps the touches (Touch::Pass).
        assert_eq!(n["interactive"], false, "size {size}");
        let slot = rect(&n["rect"]);
        let vis = rect(&n["visible"]);
        assert_eq!(slot, vis, "size {size}: the whole slot is on screen");
        // Inside the safe area, with room to look at.
        assert!(slot[0] >= left && slot[1] >= top && slot[0] + slot[2] <= w - right && slot[1] + slot[3] <= h - bottom, "size {size}: {slot:?}");
        assert!(slot[2] >= 120.0 && slot[3] >= 120.0, "size {size}: slot too small {slot:?}");
        // Every action is listed, on screen, and does not sit on top of another one or of the slot's body (Poke is the slot).
        for id in ["Poke", "Faster", "Reset", "Step"] {
            let r = action_rect(&d, id);
            assert!(r[0] >= 0.0 && r[1] >= 0.0 && r[0] + r[2] <= w && r[1] + r[3] <= h, "size {size}: {id} {r:?}");
        }
        for id in ["Faster", "Reset", "Step"] {
            assert!(!overlaps(action_rect(&d, id), slot), "size {size}: {id} overlaps the slot");
        }
        assert_eq!(action_rect(&d, "Poke"), slot, "size {size}: Poke is the slot");
        assert_eq!(d["state"]["bevy"]["entities"].as_array().unwrap().len(), 1);
        assert_eq!(d["state"]["bevy"]["entities"][0]["id"], "cube");
        let texts: Vec<&str> = d["texts"].as_array().unwrap().iter().filter_map(|t| t.as_str()).collect();
        assert!(texts.contains(&"taps in slot: 0"), "size {size}: {texts:?}");
    }
}

#[test]
fn the_first_describe_creates_the_view_with_speed_1_and_the_app_hears_ready() {
    let mut rt = app(0);
    let d = ls(&mut rt);
    let p = bevy_plugin(&d);
    assert_eq!(p["state"]["props_calls"], 1, "{p}");
    assert_eq!(p["state"]["last_props"], json!({ "speed": 1.0 }));
    assert_eq!(d["state"]["ready"], true, "the fake native half answered ready: {}", d["state"]);
}

#[test]
fn perform_faster_sends_speed_2_to_the_view_and_to_the_mirror() {
    for size in 0..3 {
        let mut rt = app(size);
        ls(&mut rt);
        ok(&mut rt, "Faster");
        let d = ls(&mut rt);
        assert_eq!(d["state"]["speed"], 2.0, "size {size}");
        let p = bevy_plugin(&d);
        assert_eq!(p["state"]["last_props"], json!({ "speed": 2.0 }), "size {size}: {p}");
        assert_eq!(p["state"]["props_calls"], 2, "size {size}: one call per change, none for unchanged props");
        // Reset sends 1.0 again and zeroes the taps.
        ok(&mut rt, "Reset");
        let d = ls(&mut rt);
        assert_eq!(bevy_plugin(&d)["state"]["last_props"], json!({ "speed": 1.0 }));
        assert_eq!(d["state"]["pokes"], 0);
    }
}

#[test]
fn an_unchanged_view_costs_no_extra_native_call() {
    let mut rt = app(0);
    for _ in 0..5 {
        ls(&mut rt);
    }
    assert_eq!(bevy_plugin(&ls(&mut rt))["state"]["props_calls"], 1);
}

#[test]
fn three_taps_in_the_slot_poke_three_times_and_a_button_still_works() {
    for size in 0..3 {
        let mut rt = app(size);
        let d = ls(&mut rt);
        let slot = rect(&d["natives"][0]["rect"]);
        for _ in 0..3 {
            tap(&mut rt, center(slot));
        }
        let d = ls(&mut rt);
        assert_eq!(d["state"]["pokes"], 3, "size {size}");
        assert!(d["texts"].as_array().unwrap().iter().any(|t| t == "taps in slot: 3"), "size {size}");
        // A real tap on a button next to the slot is the button's action, not a poke.
        tap(&mut rt, center(action_rect(&d, "Faster")));
        let d = ls(&mut rt);
        assert_eq!((d["state"]["speed"].as_f64(), d["state"]["pokes"].as_u64()), (Some(2.0), Some(3)), "size {size}");
    }
}

#[test]
fn step_moves_the_mirror_by_our_clock_and_faster_makes_it_faster() {
    let mut rt = app(0);
    let d0 = ls(&mut rt);
    assert_eq!(d0["state"]["bevy"]["frames"], 0);
    assert_eq!(yaw(&d0), 0.0);
    // 60 frames at speed 1 rad/s: angle = 60 * (1/60 s) = 1 rad = 57.3 deg.
    ok(&mut rt, "Step");
    let d1 = ls(&mut rt);
    assert_eq!(d1["state"]["bevy"]["frames"], 60);
    assert!((yaw(&d1) - 57.3).abs() < 0.2, "yaw after 1 s at speed 1: {}", yaw(&d1));
    // Speed 2: one more second adds 2 rad: 3 rad = 171.9 deg.
    ok(&mut rt, "Faster");
    ok(&mut rt, "Step");
    let d2 = ls(&mut rt);
    assert!((yaw(&d2) - 171.9).abs() < 0.3, "yaw after Faster + 1 s: {}", yaw(&d2));
    // Same actions, same state: a second run lands on the same numbers (rust owns time).
    let mut again = app(0);
    ls(&mut again);
    ok(&mut again, "Step");
    ok(&mut again, "Faster");
    ok(&mut again, "Step");
    assert_eq!(ls(&mut again)["state"]["bevy"], d2["state"]["bevy"]);
}

#[test]
fn device_frames_events_advance_the_mirror_and_never_twice() {
    let mut rt = app(0);
    ls(&mut rt);
    for n in [30, 60, 60] {
        let r: Value = serde_json::from_str(&rt.run_command(&format!(r#"plugin bevy frames {{"id":"scene","data":{{"n":{n}}}}}"#))).unwrap();
        assert_eq!(r["ok"], true, "{r}");
    }
    let d = ls(&mut rt);
    assert_eq!(d["state"]["frames"], 60, "{}", d["state"]);
    assert_eq!(d["state"]["bevy"]["frames"], 60, "30 + 30 stepped, the repeat of 60 adds nothing");
    assert!((yaw(&d) - 57.3).abs() < 0.2);
}

#[test]
fn losing_the_surface_is_reported_and_ready_returns() {
    let mut rt = app(0);
    ls(&mut rt);
    rt.run_command(r#"plugin bevy lost {"id":"scene"}"#);
    assert_eq!(ls(&mut rt)["state"]["ready"], false);
    rt.run_command(r#"plugin bevy ready {"id":"scene"}"#);
    assert_eq!(ls(&mut rt)["state"]["ready"], true);
}

#[test]
fn the_plugin_state_is_reachable_for_tests() {
    let mut rt = app(0);
    ls(&mut rt);
    let p = rt.plugin::<BevyPlugin>().expect("registered");
    assert_eq!(p.props_calls, 1);
    assert_eq!(p.last_props, json!({ "speed": 1.0 }));
}

#[test]
fn the_screenshot_draws_the_placeholder_in_the_slot() {
    let mut rt = app(0);
    let d = ls(&mut rt);
    let slot = rect(&d["natives"][0]["rect"]);
    let shot = rt.screenshot(1.0).expect("screenshot (needs the render feature and a font)");
    assert_eq!((shot.width(), shot.height()), (393, 852));
    let (cx, _) = center(slot);
    // The slot is not the white page: a native slot headless is a filled placeholder.
    let inside = shot.pixel(cx as u32, (slot[1] + 6.0) as u32);
    assert_ne!(inside, [255, 255, 255, 255], "the slot area is painted");
}

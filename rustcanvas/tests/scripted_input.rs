//! Touches the agent scripts (`drag`, `hold`) are timed by the app clock, never by how fast the machine
//! runs them: one millisecond between the finger's move and its lift once turned a drag into a full fling.

use rustcanvas::{App, Cx, Env, GestureEvent, Insets, Kinds, Rect, Runtime, Ui};
use serde_json::Value;
use std::time::Duration;

/// A busy CI runner, on purpose: real time passes in the middle of a touch. Not a wait for anything.
fn stall() {
    std::thread::sleep(Duration::from_millis(3));
}

/// A long list above a drag pad, on a machine that stalls between the events of one touch.
struct Stalls {
    /// The velocity the last drag of the pad ended with.
    release: Option<(f32, f32)>,
}

impl App for Stalls {
    type Action = ();
    fn new(_: &Env) -> Self {
        Stalls { release: None }
    }
    fn view(&self, ui: &mut Ui<()>) {
        ui.list(
            "l",
            Rect::new(0.0, 0.0, 300.0, 400.0),
            50.0,
            100,
            |_, _, _| {},
        );
        ui.gesture("pad", Rect::new(0.0, 400.0, 300.0, 200.0), Kinds::DRAG);
    }
    fn update(&mut self, _: (), _: &mut Cx) {}
    fn action_id(_: &()) -> String {
        String::new()
    }
    fn parse_action(_: &str) -> Option<()> {
        None
    }
    // Asked while a finger goes down at the left edge, after the touch has been timed.
    fn back(&self) -> Option<()> {
        stall();
        None
    }
    fn on_gesture(&mut self, _: &str, event: GestureEvent, _: &mut Cx) -> bool {
        match event {
            GestureEvent::DragMove { .. } => stall(),
            GestureEvent::DragEnd { vx, vy, .. } => self.release = Some((vx, vy)),
            _ => {}
        }
        true
    }
}

fn run(command: &str) -> Runtime<Stalls> {
    let mut rt = Runtime::<Stalls>::new("");
    rt.resize(300.0, 600.0, Insets::default());
    rt.run_command(command);
    rt
}

fn offset(rt: &mut Runtime<Stalls>) -> f64 {
    let d: Value = serde_json::from_str(&rt.describe()).unwrap();
    d["scrolls"][0]["offset"].as_f64().unwrap()
}

#[test]
fn a_scripted_drag_scrolls_by_the_finger_travel_however_slow_the_machine() {
    assert_eq!(offset(&mut run("drag 10 300 10 150")), 150.0);
}

#[test]
fn a_scripted_drag_of_a_region_lifts_at_rest() {
    assert_eq!(run("drag 100 500 200 500").app.release, Some((0.0, 0.0)));
}

#[test]
fn a_scripted_hold_and_move_lifts_at_rest() {
    assert_eq!(run("hold 100 500 100 0").app.release, Some((0.0, 0.0)));
}

#[test]
fn the_clock_runs_again_after_a_scripted_touch() {
    let rt = run("drag 100 500 200 500");
    let after = rt.now();
    stall();
    assert!(rt.now() > after);
}

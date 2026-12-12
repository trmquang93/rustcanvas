//! Flow tests for `Kinds::HORIZONTAL`, `Ui::snap_scroll`, `App::tick`, the iOS fling rate and the scroll areas without
//! an indicator line (`hscroll_area_bare`, `scroll_area_padded_bare`). Test-only app `Shelf`: a scrolling page with a
//! swipe row (HORIZONTAL drag region) and a plain drag pad in it, driven through pointer events on a pinned clock.
use rustcanvas::{App, Cx, DrawCmd, Env, GestureEvent, Insets, Kinds, Phase, Rect, Runtime, Ui};

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Run `Shelf::due` this many ms from now.
    Later(u64),
}

#[derive(Default)]
pub struct Shelf {
    pub events: Vec<String>,
    /// `Some(range)`: the page snaps to 0 or `range`.
    pub snap: Option<f32>,
    /// Draw only a sideways strip: 0 = `hscroll_area`, 1 = `hscroll_area_bare`, 2 = `scroll_area_padded`,
    /// 3 = `scroll_area_padded_bare`.
    pub strip: Option<u8>,
    pub due: Option<u64>,
    pub fired: Vec<u64>,
    pub ticks: u32,
}

const T0: u64 = 1000;

impl App for Shelf {
    type Action = Act;

    fn new(_: &Env) -> Self {
        Shelf::default()
    }

    fn view(&self, ui: &mut Ui<Act>) {
        let card = ui.theme.card;
        let area = Rect::new(0.0, 0.0, 300.0, 600.0);
        if let Some(kind) = self.strip {
            let draw =
                |ui: &mut Ui<Act>, c: Rect| ui.fill(Rect::new(c.x, c.y, 40.0, 40.0), 4.0, card);
            match kind {
                0 => ui.hscroll_area("strip", area, 900.0, draw),
                1 => ui.hscroll_area_bare("strip", area, 900.0, draw),
                2 => ui.scroll_area_padded("strip", area, 10.0, 10.0, 2000.0, draw),
                _ => ui.scroll_area_padded_bare("strip", area, 10.0, 10.0, 2000.0, draw),
            }
            return;
        }
        ui.scroll_area("page", area, 2000.0, |ui, c| {
            let row = Rect::new(c.x, c.y + 100.0, c.w, 60.0);
            ui.fill(row, 8.0, card);
            ui.gesture("row", row, Kinds::HORIZONTAL);
            let pad = Rect::new(c.x, c.y + 300.0, c.w, 60.0);
            ui.fill(pad, 8.0, card);
            ui.gesture("pad", pad, Kinds::DRAG);
        });
        if let Some(range) = self.snap {
            ui.snap_scroll("page", range);
        }
    }

    fn update(&mut self, a: Act, cx: &mut Cx) {
        let Act::Later(ms) = a;
        self.due = Some(cx.now + ms);
        cx.animate(ms as f32);
    }

    fn on_gesture(&mut self, id: &str, event: GestureEvent, _: &mut Cx) -> bool {
        let kind = match event {
            GestureEvent::DragStart { .. } => "start",
            GestureEvent::DragMove { .. } => "move",
            GestureEvent::DragEnd { .. } => "end",
            _ => "other",
        };
        self.events.push(format!("{id}:{kind}"));
        true
    }

    fn tick(&mut self, now: u64, _: &mut Cx) {
        self.ticks += 1;
        if self.due.is_some_and(|d| now >= d) {
            self.due = None;
            self.fired.push(now);
        }
    }

    fn action_id(a: &Act) -> String {
        let Act::Later(ms) = a;
        format!("Later:{ms}")
    }

    fn parse_action(id: &str) -> Option<Act> {
        Some(Act::Later(id.strip_prefix("Later:")?.parse().ok()?))
    }
}

fn shelf(setup: impl FnOnce(&mut Shelf)) -> Runtime<Shelf> {
    let mut rt = Runtime::<Shelf>::new("");
    rt.resize(300.0, 600.0, Insets::default());
    rt.clock.set(T0);
    setup(&mut rt.app);
    rt.frame();
    rt
}

/// A finger drag by (`dx`, `dy`) from (`x`, `y`) in `steps` moves `ms` apart, then lifted.
fn drag(rt: &mut Runtime<Shelf>, (x, y): (f32, f32), (dx, dy): (f32, f32), steps: u32, ms: u64) {
    let t0 = rt.clock.now();
    rt.pointer(Phase::Down, x, y);
    for i in 1..=steps {
        rt.clock.set(t0 + ms * i as u64);
        let f = i as f32 / steps as f32;
        rt.pointer(Phase::Move, x + dx * f, y + dy * f);
        rt.frame();
    }
    rt.pointer(Phase::Up, x + dx, y + dy);
}

fn rest(rt: &mut Runtime<Shelf>) -> f32 {
    rt.settle();
    rt.frame();
    rt.scroll_offset("page")
}

#[test]
fn a_horizontal_region_takes_a_sideways_move_and_leaves_a_vertical_one_to_the_list() {
    let mut rt = shelf(|_| {});
    drag(&mut rt, (250.0, 130.0), (-120.0, 0.0), 8, 16);
    assert!(
        rt.app.events.iter().any(|e| e == "row:move"),
        "{:?}",
        rt.app.events
    );
    assert_eq!(rest(&mut rt), 0.0, "the page did not move");

    let mut rt = shelf(|_| {});
    drag(&mut rt, (150.0, 130.0), (0.0, -100.0), 8, 40);
    assert!(
        rt.app.events.is_empty(),
        "the row stays out of a vertical drag: {:?}",
        rt.app.events
    );
    assert!(rest(&mut rt) > 50.0, "the page scrolled");
}

#[test]
fn a_plain_drag_region_still_takes_a_vertical_move() {
    let mut rt = shelf(|_| {});
    drag(&mut rt, (150.0, 330.0), (0.0, -100.0), 8, 40);
    assert!(
        rt.app.events.iter().any(|e| e == "pad:move"),
        "{:?}",
        rt.app.events
    );
    assert_eq!(rest(&mut rt), 0.0);
}

#[test]
fn describe_names_the_horizontal_kind() {
    let mut rt = shelf(|_| {});
    let d: serde_json::Value = serde_json::from_str(&rt.describe()).unwrap();
    let row = d["gestures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["id"] == "row")
        .unwrap()
        .clone();
    let kinds = row["kinds"].to_string();
    assert!(
        kinds.contains("drag") && kinds.contains("horizontal"),
        "{kinds}"
    );
}

#[test]
fn a_snapping_area_settles_at_the_nearer_end_of_its_range_and_leaves_the_rest_alone() {
    // slow drags (100 ms per step, under the fling speed): no fling, the release rests where the finger left it
    let mut rt = shelf(|s| s.snap = Some(100.0));
    drag(&mut rt, (150.0, 500.0), (0.0, -30.0), 6, 100);
    assert_eq!(
        rest(&mut rt),
        0.0,
        "rest point in the first half: back to 0"
    );

    let mut rt = shelf(|s| s.snap = Some(100.0));
    drag(&mut rt, (150.0, 500.0), (0.0, -70.0), 6, 100);
    assert!(
        (rest(&mut rt) - 100.0).abs() < 0.5,
        "second half: on to the range"
    );

    let mut rt = shelf(|s| s.snap = Some(100.0));
    drag(&mut rt, (150.0, 500.0), (0.0, -250.0), 25, 100);
    let r = rest(&mut rt);
    assert!(r > 200.0, "past the range nothing snaps: {r}");

    let mut rt = shelf(|_| {});
    drag(&mut rt, (150.0, 500.0), (0.0, -30.0), 6, 100);
    assert!(
        (rest(&mut rt) - 30.0).abs() < 1.0,
        "without snap_scroll it rests where it was let go"
    );
}

#[test]
fn a_fast_release_that_would_coast_into_the_range_snaps_by_where_it_would_stop() {
    // 0.5 pt/ms would coast about 0.5 / 0.002 = 250 pt: past the middle of a 400 pt range, so it goes on to 400
    let mut rt = shelf(|s| s.snap = Some(400.0));
    drag(&mut rt, (150.0, 500.0), (0.0, -40.0), 5, 16);
    let r = rest(&mut rt);
    assert!(
        (r - 400.0).abs() < 0.5,
        "the projected rest point is past the middle: {r}"
    );
}

#[test]
fn a_fling_coasts_as_far_as_a_uikit_list() {
    // releasing at v pt/ms coasts v / k with k = -ln(0.998) (UIScrollView's normal deceleration)
    let mut rt = shelf(|_| {});
    drag(&mut rt, (150.0, 500.0), (0.0, -80.0), 10, 16); // 0.5 pt/ms
    let released = rt.scroll_offset("page");
    let coast = rest(&mut rt) - released;
    let expect = 0.5 / -(0.998f32.ln());
    assert!(
        (coast - expect).abs() < expect * 0.1,
        "coasted {coast}, UIKit {expect}"
    );
}

#[test]
fn tick_runs_each_frame_and_work_due_later_runs_once_its_time_has_come() {
    let mut rt = shelf(|_| {});
    let before = rt.app.ticks;
    rt.frame();
    assert_eq!(rt.app.ticks, before + 1, "one tick per frame");
    rt.dispatch(Act::Later(500));
    assert!(rt.is_animating(), "the host keeps drawing until it is due");
    rt.clock.set(T0 + 400);
    rt.frame();
    assert!(rt.app.fired.is_empty(), "not yet");
    rt.clock.set(T0 + 520);
    rt.frame();
    assert_eq!(rt.app.fired, vec![T0 + 520]);
    rt.frame();
    assert_eq!(rt.app.fired.len(), 1, "runs once");
}

fn rects(rt: &mut Runtime<Shelf>) -> usize {
    rt.scene()
        .0
        .iter()
        .filter(|c| matches!(c, DrawCmd::RoundRect { .. }))
        .count()
}

#[test]
fn bare_scroll_areas_draw_the_same_content_without_the_indicator_line() {
    let (mut with, mut bare) = (shelf(|s| s.strip = Some(0)), shelf(|s| s.strip = Some(1)));
    assert_eq!(
        rects(&mut with),
        rects(&mut bare) + 1,
        "hscroll_area_bare drops one line"
    );
    let (mut with, mut bare) = (shelf(|s| s.strip = Some(2)), shelf(|s| s.strip = Some(3)));
    assert_eq!(
        rects(&mut with),
        rects(&mut bare) + 1,
        "scroll_area_padded_bare drops one line"
    );
    // and it still scrolls
    bare.scroll_to("strip", 300.0);
    bare.frame();
    assert_eq!(bare.scroll_offset("strip"), 300.0);
}

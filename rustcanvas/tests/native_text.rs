//! Selecting in painted text with a platform view (`Ui::selectable_since`, `Runtime::set_native_text`).

use rustcanvas::{App, Cx, DrawCmd, Env, Insets, Phase, Rect, Runtime, TextAlign, Ui};

const SOURCE: &str = "Run **cargo test** now\nand report";

#[derive(Default)]
struct Card {
    approved: bool,
    sheet: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Approve,
}

impl App for Card {
    type Action = Act;
    fn new(_: &Env) -> Self {
        Card::default()
    }
    fn update(&mut self, _: Act, _: &mut Cx) {
        self.approved = true;
    }
    fn action_id(_: &Act) -> String {
        "approve".into()
    }
    fn parse_action(_: &str) -> Option<Act> {
        Some(Act::Approve)
    }
    fn view(&self, ui: &mut Ui<Act>) {
        let m = ui.snapshot();
        // the whole card is one button
        ui.hit(Rect::new(0.0, 0.0, 300.0, 80.0), Act::Approve);
        ui.text(
            "Run cargo",
            Rect::new(10.0, 10.0, 200.0, 20.0),
            16.0,
            false,
            0xff000000,
            TextAlign::Left,
        );
        ui.text(
            "test now",
            Rect::new(10.0, 30.0, 200.0, 20.0),
            16.0,
            false,
            0xff000000,
            TextAlign::Left,
        );
        ui.text(
            "and report",
            Rect::new(10.0, 50.0, 200.0, 20.0),
            16.0,
            false,
            0xff000000,
            TextAlign::Left,
        );
        ui.selectable_since(m, "card", Rect::new(0.0, 0.0, 300.0, 80.0), SOURCE);
        if self.sheet {
            ui.inert_since(m);
        }
    }
}

fn app(native: bool) -> Runtime<Card> {
    let mut rt = Runtime::<Card>::new("");
    rt.resize(300.0, 600.0, Insets::default());
    rt.set_native_text(native);
    rt.scene();
    rt
}

fn painted(cmds: &[DrawCmd]) -> Vec<&str> {
    cmds.iter()
        .filter_map(|c| match c {
            DrawCmd::Text { text, .. } if !text.is_empty() => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn hold(rt: &mut Runtime<Card>, x: f32, y: f32) -> Vec<DrawCmd> {
    rt.clock.set(10_000);
    rt.pointer(Phase::Down, x, y);
    rt.clock.set(10_600);
    let cmds = rt.scene().0;
    rt.pointer(Phase::Up, x, y);
    cmds
}

#[test]
fn a_long_press_hands_the_block_over_and_presses_nothing() {
    let mut rt = app(true);
    let cmds = hold(&mut rt, 40.0, 20.0);
    assert!(!rt.app.approved, "the long press approved");
    assert!(painted(&cmds).is_empty(), "the view paints it: {cmds:?}");
    let t = rt.native_text().expect("handed over");
    assert_eq!(t.at, (40.0, 20.0));
    let copied: String = t
        .runs
        .iter()
        .map(|r| format!("{}{}", r.join, r.text))
        .collect();
    // a wrapped line is a space, a line of the source is a line
    assert_eq!(copied, "Run cargo test now\nand report");
}

#[test]
fn a_tap_elsewhere_ends_it_and_does_nothing_else() {
    let mut rt = app(true);
    hold(&mut rt, 40.0, 20.0);
    // nothing is there to press, and the host still has to paint the block again
    assert!(rt.pointer(Phase::Down, 40.0, 300.0), "no repaint asked for");
    rt.pointer(Phase::Up, 40.0, 300.0);
    let cmds = rt.scene().0;
    assert!(rt.native_text().is_none());
    assert_eq!(painted(&cmds).len(), 3, "the canvas paints it again");
    // and the next tap works as ever
    rt.pointer(Phase::Down, 40.0, 20.0);
    rt.pointer(Phase::Up, 40.0, 20.0);
    assert!(rt.app.approved);
}

#[test]
fn a_sheet_over_the_block_ends_it() {
    let mut rt = app(true);
    hold(&mut rt, 40.0, 20.0);
    rt.app.sheet = true;
    rt.scene();
    assert!(rt.native_text().is_none());
}

#[test]
fn a_host_without_text_views_changes_nothing() {
    let mut rt = app(false);
    hold(&mut rt, 40.0, 20.0);
    assert!(rt.native_text().is_none());
    assert!(rt.app.approved, "a held tap is still a tap");
}

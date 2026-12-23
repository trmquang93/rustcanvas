//! `Ui::follow_end`, `Cx::scroll_to_end`, `Cx::scroll_by`: a chat that stays at its end.
use rustcanvas::{App, Cx, Env, Insets, Rect, Runtime, Ui};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Append,
    Prepend,
    Send,
}

struct Chat {
    rows: u32,
}

impl App for Chat {
    type Action = Act;
    fn new(_: &Env) -> Self {
        Chat { rows: 40 }
    }
    fn view(&self, ui: &mut Ui<Act>) {
        let r = Rect::new(0.0, 0.0, 300.0, 400.0 - ui.keyboard);
        ui.follow_end("chat");
        ui.scroll_area("chat", r, self.rows as f32 * 20.0, |_, _| {});
    }
    fn update(&mut self, a: Act, cx: &mut Cx) {
        match a {
            Act::Append => self.rows += 5,
            Act::Prepend => {
                self.rows += 30;
                cx.scroll_by("chat", 600.0);
            }
            Act::Send => {
                self.rows += 1;
                cx.scroll_to_end("chat");
            }
        }
    }
    fn action_id(a: &Act) -> String {
        format!("{a:?}")
    }
    fn parse_action(_: &str) -> Option<Act> {
        None
    }
}

fn rt() -> Runtime<Chat> {
    let mut rt = Runtime::<Chat>::new("");
    rt.resize(300.0, 400.0, Insets::default());
    rt.frame();
    rt
}

fn step(rt: &mut Runtime<Chat>, a: Act) -> f32 {
    rt.dispatch(a);
    rt.frame();
    rt.scroll_offset("chat")
}

#[test]
fn opens_at_the_end_and_stays_there_as_content_grows() {
    let mut rt = rt();
    assert_eq!(rt.scroll_offset("chat"), 400.0);
    assert_eq!(step(&mut rt, Act::Append), 500.0);
}

#[test]
fn a_reader_who_scrolled_up_is_left_alone() {
    let mut rt = rt();
    rt.scroll_to("chat", 100.0);
    rt.frame();
    assert_eq!(step(&mut rt, Act::Append), 100.0);
    assert_eq!(step(&mut rt, Act::Send), 520.0);
}

#[test]
fn rows_added_above_keep_what_is_on_screen() {
    let mut rt = rt();
    rt.scroll_to("chat", 0.0);
    rt.frame();
    // 600 points arrive above; the old end offset (400) is below the new offset, which must not pull it down
    assert_eq!(step(&mut rt, Act::Prepend), 600.0);
}

#[test]
fn a_shrinking_viewport_keeps_the_end_in_view() {
    let mut rt = rt();
    // the keyboard covers 200: the area in this app is fixed, so shrink it by hand through the screen size
    rt.set_keyboard_height(200.0);
    rt.frame();
    assert_eq!(rt.scroll_offset("chat"), 600.0);
}

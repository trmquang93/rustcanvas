//! Flow tests for the soft keyboard and text input: `Runtime::set_keyboard_height` (the keyboard apart from the system
//! insets, `Ui::bar_inset`), scrolling a focused field above the keyboard, `Ui::scroll_dismisses_keyboard`,
//! `Cx::dismiss_keyboard` / `Cx::focus_field` / `Cx::insert_newline`, `App::return_key`, `Ui::text_field_styled` and
//! `Ui::text_area`. Test-only app `Form`: a search bar field without chrome, a multi-line note, and a long scrolling
//! page with a field near its bottom. Driven through pointer events, keys and `perform` with the clock pinned.
use rustcanvas::{
    App, AreaStyle, Cx, DrawCmd, Edit, Env, FieldStyle, Input, Insets, Key, Phase, Rect, ReturnKey,
    Runtime, Ui,
};

const T0: u64 = 1000;
const KEYBOARD: f32 = 300.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    OpenNote,
    Close,
}

#[derive(Default)]
pub struct Form {
    pub search: String,
    pub note: String,
    pub deep: String,
    /// The home-indicator inset the view saw last (`Ui::bar_inset`) and its safe area bottom.
    pub seen: std::cell::Cell<(f32, f32)>,
    pub chrome: bool,
}

const AREA: AreaStyle = AreaStyle {
    size: 17.0,
    line_h: 22.0,
    pad_x: 8.0,
    pad_y: 6.0,
    max_lines: 3,
    color: 0xFF000000,
    placeholder: 0xFF888888,
};

impl App for Form {
    type Action = Act;

    fn new(_: &Env) -> Self {
        Form::default()
    }

    fn view(&self, ui: &mut Ui<Act>) {
        self.seen.set((ui.bar_inset(), ui.safe.bottom()));
        let s = ui.safe;
        let style = FieldStyle {
            size: 15.0,
            pad_x: 6.0,
            chrome: self.chrome,
        };
        ui.text_field_styled(
            "search",
            Rect::new(s.x, s.y, s.w, 36.0),
            &self.search,
            "Search",
            style,
        );
        ui.text_area(
            "note",
            Rect::new(s.x, s.y + 50.0, s.w, 80.0),
            &self.note,
            "Note",
            AREA,
        );
        let page = Rect::new(s.x, s.y + 140.0, s.w, s.bottom() - s.y - 140.0);
        ui.scroll_area("page", page, 1200.0, |ui, c| {
            ui.text_field(
                "deep",
                Rect::new(c.x, c.y + 400.0, c.w, 44.0),
                &self.deep,
                "Deep",
            );
        });
        ui.scroll_dismisses_keyboard("page");
    }

    fn update(&mut self, a: Act, cx: &mut Cx) {
        match a {
            Act::OpenNote => cx.focus_field("note"),
            Act::Close => cx.dismiss_keyboard(),
        }
    }

    fn caret_editing() -> bool {
        true
    }

    fn on_edit(&mut self, field: &str, edit: Edit, _: &mut Cx) -> bool {
        let buf = match field {
            "search" => &mut self.search,
            "note" => &mut self.note,
            _ => &mut self.deep,
        };
        edit.apply(buf)
    }

    fn on_input(&mut self, field: &str, input: Input, cx: &mut Cx) -> bool {
        if input == Input::Submit {
            match field {
                "note" => cx.insert_newline(),
                _ => cx.dismiss_keyboard(),
            }
        }
        false
    }

    fn return_key(&self, field: &str) -> ReturnKey {
        match field {
            "search" => ReturnKey::Search,
            "deep" => ReturnKey::Done,
            _ => ReturnKey::Return,
        }
    }

    fn action_id(a: &Act) -> String {
        format!("{a:?}")
    }

    fn parse_action(id: &str) -> Option<Act> {
        match id {
            "OpenNote" => Some(Act::OpenNote),
            "Close" => Some(Act::Close),
            _ => None,
        }
    }
}

fn form() -> Runtime<Form> {
    let mut rt = Runtime::<Form>::new("");
    rt.resize(
        390.0,
        844.0,
        Insets {
            top: 47.0,
            left: 0.0,
            bottom: 34.0,
            right: 0.0,
        },
    );
    rt.clock.set(T0);
    rt.frame();
    rt
}

fn focus(rt: &mut Runtime<Form>, id: &str) {
    assert!(rt.focus_field(id), "{id}");
    rt.frame();
}

#[test]
fn the_keyboard_grows_the_safe_area_but_not_the_bar_inset() {
    let mut rt = form();
    assert_eq!(rt.app.seen.get(), (34.0, 844.0 - 34.0));
    rt.set_keyboard_height(KEYBOARD);
    rt.frame();
    assert_eq!(
        rt.app.seen.get(),
        (34.0, 844.0 - KEYBOARD),
        "content ends at the keyboard, a tab bar stays at the home indicator"
    );
    rt.set_keyboard_height(f32::NAN);
    rt.frame();
    assert_eq!(
        rt.app.seen.get(),
        (34.0, 844.0 - 34.0),
        "a bad height counts as no keyboard"
    );
}

#[test]
fn a_focused_field_under_the_keyboard_scrolls_just_above_it() {
    let mut rt = form();
    focus(&mut rt, "deep");
    assert_eq!(rt.scroll_offset("page"), 0.0, "no keyboard: nothing moves");
    rt.set_keyboard_height(KEYBOARD);
    rt.frame();
    let off = rt.scroll_offset("page");
    assert!(off > 0.0, "the keyboard came up under the field: {off}");
    // the field's bottom sits 8 pt above the keyboard
    let d: serde_json::Value = serde_json::from_str(&rt.describe()).unwrap();
    let f = d["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "Focus:deep")
        .unwrap()
        .clone();
    let r: Vec<f64> = f["rect"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect();
    let bottom = (r[1] + r[3]) as f32;
    assert!(
        (bottom - (844.0 - KEYBOARD - 8.0)).abs() < 0.5,
        "field bottom {bottom}"
    );
    rt.frame();
    assert_eq!(rt.scroll_offset("page"), off, "only once");
}

#[test]
fn dragging_the_page_down_onto_the_keyboard_drops_focus() {
    let mut rt = form();
    focus(&mut rt, "deep");
    rt.set_keyboard_height(KEYBOARD);
    rt.frame();
    rt.scroll_to("page", 200.0);
    rt.frame();
    let x = 200.0;
    rt.pointer(Phase::Down, x, 300.0);
    for i in 1..=10 {
        rt.clock.set(T0 + 20 * i);
        rt.pointer(Phase::Move, x, 300.0 + 30.0 * i as f32);
        rt.frame();
    }
    rt.pointer(Phase::Up, x, 600.0);
    rt.frame();
    assert_eq!(rt.focus(), None, "the finger reached the keyboard");
    assert!(!rt.wants_keyboard());
}

#[test]
fn an_update_can_focus_a_field_and_dismiss_the_keyboard() {
    let mut rt = form();
    rt.dispatch(Act::OpenNote);
    rt.frame();
    assert_eq!(rt.focus(), Some("note"));
    assert!(rt.wants_keyboard());
    rt.dispatch(Act::Close);
    assert_eq!(rt.focus(), None);
}

#[test]
fn return_puts_a_line_break_in_a_text_area_and_closes_a_single_line_field() {
    let mut rt = form();
    focus(&mut rt, "note");
    rt.text_input("first");
    rt.key(Key::Enter);
    rt.text_input("second");
    assert_eq!(rt.app.note, "first\nsecond");
    assert_eq!(rt.focus(), Some("note"), "Return keeps the area focused");
    focus(&mut rt, "search");
    rt.text_input("rain");
    rt.key(Key::Enter);
    assert_eq!(rt.app.search, "rain");
    assert_eq!(rt.focus(), None, "Return on the search field drops focus");
}

#[test]
fn line_breaks_survive_an_edit_and_other_control_characters_do_not() {
    let mut s = String::from("ab");
    Edit {
        range: 1..1,
        text: "\n\t\u{7}".into(),
    }
    .apply(&mut s);
    assert_eq!(s, "a\nb");
}

#[test]
fn the_keyboard_shows_the_return_key_of_the_focused_field() {
    let mut rt = form();
    assert_eq!(rt.return_key(), ReturnKey::Return, "no focus");
    focus(&mut rt, "search");
    assert_eq!(rt.return_key(), ReturnKey::Search);
    focus(&mut rt, "deep");
    assert_eq!(rt.return_key(), ReturnKey::Done);
}

fn texts(rt: &mut Runtime<Form>) -> Vec<(String, f32)> {
    rt.scene()
        .0
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Text { text, y, .. } => Some((text.clone(), *y)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_text_area_wraps_and_shows_at_most_its_lines() {
    let mut rt = form();
    rt.app.note = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty".into();
    let lines: Vec<_> = texts(&mut rt)
        .into_iter()
        .filter(|(t, _)| t.contains(' ') || t.ends_with("twenty"))
        .collect();
    assert_eq!(lines.len(), 3, "three lines at most: {lines:?}");
    assert!(
        lines.last().unwrap().0.ends_with("twenty"),
        "unfocused it shows the end: {lines:?}"
    );
    assert!(
        (lines[1].1 - lines[0].1 - 22.0).abs() < 0.01,
        "lines are line_h apart"
    );
    rt.app.note.clear();
    assert!(
        texts(&mut rt).iter().any(|(t, _)| t == "Note"),
        "the placeholder when empty"
    );
}

#[test]
fn a_styled_field_without_chrome_draws_no_fill_or_ring() {
    let count = |chrome: bool| {
        let mut rt = form();
        rt.app.chrome = chrome;
        focus(&mut rt, "search");
        rt.scene()
            .0
            .iter()
            .filter(|c| matches!(c, DrawCmd::RoundRect { .. }))
            .count()
    };
    assert!(
        count(true) > count(false) + 1,
        "chrome adds the fill and the focus ring"
    );
    let mut rt = form();
    rt.app.search = "rain".into();
    let t = rt.scene().0.into_iter().find_map(|c| match c {
        DrawCmd::Text { text, size, x, .. } if text == "rain" => Some((size, x)),
        _ => None,
    });
    assert_eq!(t, Some((15.0, 6.0)), "its own size and padding");
}

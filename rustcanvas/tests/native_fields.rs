//! Fields the host shows as platform text views: what the canvas stops painting, and what the view may send.

use rustcanvas::draw::{Edit, Input};
use rustcanvas::{App, AreaStyle, Cx, DrawCmd, Env, InputTraits, Rect, Runtime, Ui};

#[derive(Default)]
struct Form {
    note: String,
    name: String,
    sheet: bool,
    toast: bool,
    scroll: bool,
}

#[derive(Clone, PartialEq)]
enum Action {}

impl App for Form {
    type Action = Action;
    fn new(_: &Env) -> Self {
        Form::default()
    }
    fn view(&self, ui: &mut Ui<Action>) {
        let screen = ui.snapshot();
        if self.scroll {
            ui.scroll_area("list", Rect::new(0.0, 0.0, 390.0, 300.0), 900.0, |ui, r| {
                ui.text_field(
                    "name",
                    Rect::new(20.0, r.y + 40.0, 350.0, 44.0),
                    &self.name,
                    "Name",
                );
            });
        } else {
            ui.text_field(
                "name",
                Rect::new(20.0, 40.0, 350.0, 44.0),
                &self.name,
                "Name",
            );
        }
        let style = AreaStyle {
            size: 16.0,
            line_h: 21.0,
            pad_x: 4.0,
            pad_y: 4.0,
            max_lines: 4,
            color: 0xFF000000,
            placeholder: 0xFF888888,
        };
        ui.text_area(
            "note",
            Rect::new(20.0, 400.0, 350.0, 92.0),
            &self.note,
            "Note",
            style,
        );
        if self.sheet {
            ui.inert_since(screen);
        }
        if self.toast {
            ui.fill(Rect::new(0.0, 420.0, 390.0, 30.0), 0.0, 0xFF222222);
        }
    }
    fn update(&mut self, a: Action, _: &mut Cx) {
        match a {}
    }
    fn action_id(a: &Action) -> String {
        match *a {}
    }
    fn parse_action(_: &str) -> Option<Action> {
        None
    }
    fn caret_editing() -> bool {
        true
    }
    fn on_edit(&mut self, field: &str, edit: Edit, _: &mut Cx) -> bool {
        edit.apply(if field == "note" {
            &mut self.note
        } else {
            &mut self.name
        })
    }
    fn on_input(&mut self, _: &str, _: Input, _: &mut Cx) -> bool {
        false
    }
    fn input_traits(&self, field: &str) -> InputTraits {
        if field == "name" {
            InputTraits::PLAIN
        } else {
            InputTraits::default()
        }
    }
}

fn form(set: impl FnOnce(&mut Form)) -> Runtime<Form> {
    let mut rt = Runtime::<Form>::new("");
    rt.app.note = "hello world".into();
    rt.app.name = "src/lib.rs".into();
    set(&mut rt.app);
    rt.resize(390.0, 800.0, Default::default());
    rt.set_native_fields(true);
    rt
}

fn painted(cmds: &[DrawCmd]) -> Vec<String> {
    cmds.iter()
        .filter_map(|c| match c {
            DrawCmd::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_value_moves_from_the_canvas_to_the_view() {
    let mut rt = form(|_| {});
    rt.focus_field("note");
    let (cmds, _) = rt.scene();
    assert_eq!(
        painted(&cmds),
        Vec::<String>::new(),
        "the views show the text"
    );
    let fields = rt.native_fields();
    assert_eq!(fields.len(), 2);
    assert_eq!(
        (fields[0].id.as_str(), fields[0].multiline),
        ("name", false)
    );
    assert_eq!(fields[0].traits, InputTraits::PLAIN);
    assert_eq!(fields[1].text, "hello world");
    assert_eq!(fields[1].traits, InputTraits::default());
    assert!(fields[1].interactive);
}

#[test]
fn an_empty_field_keeps_its_placeholder_on_the_canvas() {
    let mut rt = form(|f| f.note.clear());
    let (cmds, _) = rt.scene();
    assert_eq!(painted(&cmds), vec!["Note"]);
}

#[test]
fn a_host_without_platform_views_is_painted_in_full() {
    let mut rt = form(|_| {});
    rt.set_native_fields(false);
    let (cmds, _) = rt.scene();
    assert_eq!(painted(&cmds), vec!["src/lib.rs", "hello world"]);
    assert!(rt.native_fields().is_empty());
}

#[test]
fn the_canvas_keeps_a_field_under_a_sheet_or_a_toast() {
    let mut rt = form(|f| f.sheet = true);
    let (cmds, _) = rt.scene();
    assert!(rt.native_fields().is_empty());
    assert_eq!(painted(&cmds), vec!["src/lib.rs", "hello world"]);

    let mut rt = form(|f| f.toast = true);
    let (cmds, _) = rt.scene();
    assert_eq!(rt.native_fields().len(), 1, "only the covered one stays");
    assert_eq!(painted(&cmds), vec!["hello world"]);
}

#[test]
fn a_focused_field_keeps_its_view_under_a_toast() {
    let mut rt = form(|_| {});
    rt.focus_field("note");
    rt.app.toast = true;
    let (cmds, _) = rt.scene();
    assert_eq!(painted(&cmds), vec!["hello world"], "the canvas shows it");
    let note = rt
        .native_fields()
        .iter()
        .find(|f| f.id == "note")
        .expect("its view holds the keyboard");
    assert!(
        note.visible.w == 0.0 && !note.interactive,
        "and is out of sight: {note:?}"
    );
}

#[test]
fn a_selection_made_in_the_view_draws_nothing_on_the_canvas() {
    let mut rt = form(|_| {});
    rt.focus_field("note");
    let before = rt.scene().0;
    assert!(rt.edit_text("note", "hello world", 0..5));
    assert_eq!(
        rt.scene().0,
        before,
        "no highlight, handles or bubble: the view has its own"
    );
    assert_eq!(rt.editor().unwrap().selection, 0..5);
    assert!(!rt.describe().contains("Selection:Copy"));
}

#[test]
fn a_pasted_line_break_stays_in_a_multi_line_field_only() {
    let mut rt = form(|_| {});
    rt.focus_field("note");
    rt.edit_text("note", "a\nb\r\nc", 5..5);
    assert_eq!(rt.editor().unwrap().text, "a\nb\nc");
    rt.focus_field("name");
    rt.edit_text("name", "a\nb", 3..3);
    assert_eq!(rt.editor().unwrap().text, "ab");
}

#[test]
fn an_unfocused_field_in_a_scrolling_area_leaves_drags_to_the_canvas() {
    let mut rt = form(|f| f.scroll = true);
    rt.scene();
    assert!(!rt.native_fields()[0].interactive);
    rt.focus_field("name");
    rt.scene();
    assert!(rt.native_fields()[0].interactive);
}

#[test]
fn only_the_field_that_has_focus_can_give_it_up() {
    let mut rt = form(|_| {});
    rt.focus_field("note");
    assert!(!rt.blur_field("name"));
    assert!(rt.wants_keyboard());
    assert!(rt.blur_field("note"));
    assert!(!rt.wants_keyboard());
}

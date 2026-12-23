//! Headless flows: the Return key per field, a new line in the note, and the low field scrolled above the keyboard.
use rustcanvas::{Key, ReturnKey, Runtime};
use serde_json::Value;
use text_input::TextDemo;

fn app() -> Runtime<TextDemo> {
    Runtime::<TextDemo>::new("")
}

fn state(rt: &mut Runtime<TextDemo>) -> Value {
    serde_json::from_str::<Value>(&rt.describe()).unwrap()["state"].clone()
}

#[test]
fn each_field_asks_for_its_return_key() {
    let mut rt = app();
    for (field, key) in [
        ("search", ReturnKey::Search),
        ("note", ReturnKey::Return),
        ("name", ReturnKey::Done),
    ] {
        assert!(rt.focus_field(field), "{field}");
        assert_eq!(rt.return_key(), key, "{field}");
    }
}

#[test]
fn return_adds_a_line_in_the_note_and_leaves_a_single_line_field() {
    let mut rt = app();
    assert!(rt.focus_field("note"));
    rt.text_input("one");
    rt.key(Key::Enter);
    rt.text_input("two");
    assert_eq!(state(&mut rt)["note"], "one\ntwo");
    assert!(rt.focus_field("search"));
    rt.text_input("rain");
    rt.key(Key::Enter);
    assert_eq!(rt.focus(), None);
    assert_eq!(state(&mut rt)["search"], "rain");
}

#[test]
fn the_low_field_is_scrolled_above_the_keyboard() {
    let mut rt = app();
    assert!(rt.focus_field("name"));
    rt.set_keyboard_height(336.0);
    rt.frame();
    assert!(rt.scroll_offset("page") > 0.0);
}

/// What the hosts do with VoiceOver on: read the accessibility tree at every draw, also while a finger is down.
#[test]
fn a_tap_stays_a_tap_while_the_host_reads_the_accessibility_tree() {
    use text_input::rustcanvas_host::{Insets, PointerPhase, UiApp};
    let app = UiApp::new(String::new());
    let none = Insets {
        top: 0.0,
        left: 0.0,
        bottom: 0.0,
        right: 0.0,
    };
    app.resize(393.0, 852.0, none);
    app.run_command("focus search".into());
    app.run_command("type one two".into());
    let field = app
        .accessibility()
        .into_iter()
        .find(|n| n.value.as_deref() == Some("one two"))
        .expect("the search field");
    let (x, y) = (field.x + 30.0, field.y + field.h / 2.0);
    app.touch(0, PointerPhase::Down, x, y);
    app.scene();
    app.accessibility();
    app.touch(0, PointerPhase::Up, x, y);
    let editor = app.editor().expect("the field keeps the focus");
    assert_eq!(
        editor.sel_start, editor.sel_end,
        "a tap puts the caret, only a long press selects the word"
    );
    assert!(editor.sel_end < 7, "the caret moved to the finger");
}

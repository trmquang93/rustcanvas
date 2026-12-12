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

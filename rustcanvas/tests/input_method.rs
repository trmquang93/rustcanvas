//! Flow tests for what a platform keyboard needs from the runtime: it composes a word by rewriting text that is already in
//! the field (Vietnamese Telex: "duoc" + "w" + "j" is "được"), also in the middle of a value, and it must never touch
//! what it did not compose. `Notes` edits at a caret, `Plain` only takes text at the end (the default).
use rustcanvas::text::{byte_of_utf16, utf16_len};
use rustcanvas::{App, Cx, Edit, Editor, Env, Input, Insets, Rect, Runtime, Ui};
use std::ops::Range;

#[derive(Default)]
struct Notes {
    title: String,
    note: String,
    edits: Vec<Edit>,
    /// Longest value the app accepts (0 = any).
    limit: usize,
}

impl App for Notes {
    type Action = ();
    fn new(_: &Env) -> Self {
        Notes::default()
    }
    fn view(&self, ui: &mut Ui<()>) {
        ui.text_field(
            "title",
            Rect::new(16.0, 80.0, 300.0, 48.0),
            &self.title,
            "Title",
        );
        ui.text_field(
            "note",
            Rect::new(16.0, 160.0, 300.0, 48.0),
            &self.note,
            "Note",
        );
    }
    fn update(&mut self, _: (), _: &mut Cx) {}
    fn action_id(_: &()) -> String {
        "None".into()
    }
    fn parse_action(_: &str) -> Option<()> {
        None
    }
    fn caret_editing() -> bool {
        true
    }
    fn on_edit(&mut self, field: &str, edit: Edit, _: &mut Cx) -> bool {
        let buf = if field == "title" {
            &mut self.title
        } else {
            &mut self.note
        };
        if self.limit > 0 && buf.len() - edit.range.len() + edit.text.len() > self.limit {
            return false;
        }
        self.edits.push(edit.clone());
        edit.apply(buf)
    }
}

#[derive(Default)]
struct Plain(String);

impl App for Plain {
    type Action = ();
    fn new(_: &Env) -> Self {
        Plain::default()
    }
    fn view(&self, ui: &mut Ui<()>) {
        ui.text_field("name", Rect::new(16.0, 80.0, 300.0, 48.0), &self.0, "Name");
    }
    fn update(&mut self, _: (), _: &mut Cx) {}
    fn action_id(_: &()) -> String {
        "None".into()
    }
    fn parse_action(_: &str) -> Option<()> {
        None
    }
    fn on_input(&mut self, _: &str, input: Input, _: &mut Cx) -> bool {
        input.apply(&mut self.0)
    }
}

fn app<A: App>(field: &str) -> Runtime<A> {
    let mut rt = Runtime::<A>::new("");
    rt.resize(393.0, 852.0, Insets::default());
    assert!(rt.focus_field(field));
    rt
}

/// What a keyboard does: rewrite `word` (bytes of the value) and put the caret after it. Returns the new word's range.
fn compose<A: App>(rt: &mut Runtime<A>, word: Range<usize>, now: &str) -> Range<usize> {
    let e = rt.editor().expect("a focused field");
    let mut text = e.text.clone();
    text.replace_range(word.clone(), now);
    let end = word.start + now.len();
    rt.edit_text(&e.field, &text, end..end);
    let after = rt.editor().unwrap();
    assert_eq!(
        (&after.text, after.selection),
        (&text, end..end),
        "the field is what the keyboard asked for"
    );
    word.start..end
}

/// The states of a word while it is typed in Telex.
const TELEX: [&[&str]; 3] = [
    &["d", "du", "duo", "duoc", "đuoc", "đươc", "được"],
    &[
        "n", "ng", "ngh", "nghi", "nghie", "nghiê", "nghiên", "nghiêng",
    ],
    &["d", "đ", "đu", "đuo", "đươ", "đườ", "đườn", "đường"],
];

fn type_words<A: App>(rt: &mut Runtime<A>, mut at: usize) -> usize {
    for (i, steps) in TELEX.iter().enumerate() {
        if i > 0 {
            at = compose(rt, at..at, ", ").end;
        }
        let mut word = at..at;
        for step in *steps {
            word = compose(rt, word, step);
        }
        at = word.end;
    }
    at
}

#[test]
fn telex_words_come_out_right_at_the_end_and_in_the_middle() {
    let mut rt = app::<Notes>("note");
    type_words(&mut rt, 0);
    assert_eq!(rt.app.note, "được, nghiêng, đường");

    let mut rt = app::<Notes>("note");
    rt.text_input("Đi  nhé 👍🏽");
    let at = "Đi ".len();
    assert!(
        rt.edit_text("note", "Đi  nhé 👍🏽", at..at),
        "moving the caret is a change"
    );
    let end = type_words(&mut rt, at);
    assert_eq!(rt.app.note, "Đi được, nghiêng, đường nhé 👍🏽");
    assert_eq!(
        rt.editor().unwrap().selection,
        end..end,
        "the caret stays at the word, not at the end"
    );
}

#[test]
fn an_app_without_a_caret_composes_at_the_end() {
    let mut rt = app::<Plain>("name");
    rt.text_input("Xin ");
    type_words(&mut rt, "Xin ".len());
    assert_eq!(rt.app.0, "Xin được, nghiêng, đường");
}

#[test]
fn the_app_hears_only_what_changed() {
    let mut rt = app::<Notes>("note");
    rt.text_input("Xin duoc nha");
    rt.app.edits.clear();
    compose(&mut rt, 4..8, "duợc");
    assert_eq!(
        rt.app.edits,
        [Edit {
            range: 6..7,
            text: "ợ".into()
        }]
    );
    rt.app.edits.clear();
    let e = rt.editor().unwrap();
    assert!(
        !rt.edit_text("note", &e.text, e.selection),
        "nothing differs"
    );
    assert!(rt.app.edits.is_empty());
}

#[test]
fn an_edit_for_a_field_that_lost_the_focus_changes_nothing() {
    let mut rt = app::<Notes>("note");
    rt.text_input("draft");
    assert!(rt.focus_field("title"));
    assert!(!rt.edit_text("note", "", 0..0));
    assert_eq!((rt.app.note.as_str(), rt.app.title.as_str()), ("draft", ""));
}

#[test]
fn the_app_has_the_last_word_and_the_host_can_read_it() {
    let mut rt = app::<Notes>("note");
    rt.app.limit = 5;
    rt.text_input("abcde");
    assert!(!rt.edit_text("note", "abcdef", 6..6));
    let kept = Editor {
        field: "note".into(),
        text: "abcde".into(),
        selection: 5..5,
    };
    assert_eq!(rt.editor(), Some(kept));
}

#[test]
fn the_host_hears_of_every_change_the_keyboard_did_not_make() {
    let mut rt = app::<Notes>("note");
    rt.frame();
    let mut rev = rt.editor_rev();
    let mut moved = |rt: &mut Runtime<Notes>, what: &str, want: bool| {
        rt.frame();
        assert_eq!(rt.editor_rev() != rev, want, "{what}");
        rev = rt.editor_rev();
    };
    moved(&mut rt, "an idle frame", false);
    rt.app.note = "sent by someone else".into();
    moved(&mut rt, "the app set the text", true);
    rt.app.note.clear();
    moved(
        &mut rt,
        "the app cleared the field (a chat message was sent)",
        true,
    );
    rt.focus_field("title");
    moved(&mut rt, "another field, equally empty", true);
    rt.app.title = "abc".into();
    moved(&mut rt, "text", true);
    rt.run_command("select title 1 1");
    moved(&mut rt, "the caret moved", true);
}

#[test]
fn utf16_offsets_never_split_a_character() {
    let s = "đ👍x";
    assert_eq!(utf16_len(s), 4);
    let at: Vec<usize> = (0..6).map(|i| byte_of_utf16(s, i)).collect();
    assert_eq!(at, [0, 2, 2, 6, 7, 7]);
}

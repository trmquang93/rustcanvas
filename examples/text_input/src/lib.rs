//! Text input on a phone: a search field, a field low enough for the soft keyboard to cover it, and a multi-line
//! note, over a tab bar that stays behind the keyboard. The device example for `set_keyboard_height`,
//! `App::return_key` and `Ui::text_area`.
use rustcanvas::{App, AreaStyle, Cx, Edit, Env, Input, Rect, ReturnKey, Ui};
use serde_json::{json, Value};

const PAGE_H: f32 = 640.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Tab(u8),
}

pub struct TextDemo {
    tab: u8,
    search: String,
    name: String,
    note: String,
}

impl App for TextDemo {
    type Action = Action;

    fn new(_env: &Env) -> Self {
        TextDemo {
            tab: 0,
            search: String::new(),
            name: String::new(),
            note: String::new(),
        }
    }

    fn view(&self, ui: &mut Ui<Action>) {
        let content = ui.tab_bar(&[
            ("Form", Action::Tab(0), self.tab == 0),
            ("About", Action::Tab(1), self.tab == 1),
        ]);
        if self.tab == 1 {
            ui.label("Text input example", content, 22.0, true);
            return;
        }
        let status = format!(
            "keyboard {:.0} pt, bar inset {:.0} pt",
            ui.keyboard,
            ui.bar_inset()
        );
        ui.scroll_area("page", content, PAGE_H, |ui, c| {
            let row = |y: f32, h: f32| Rect::new(c.x, c.y + y, c.w, h);
            ui.label("Text input", row(0.0, 36.0), 28.0, true);
            ui.muted(&status, row(40.0, 20.0), 13.0);
            ui.text_field(
                "search",
                row(72.0, 48.0),
                &self.search,
                "Search (Search key)",
            );
            ui.muted("Note (Return adds a line)", row(140.0, 20.0), 13.0);
            let card = ui.theme.card;
            let note = row(164.0, 100.0);
            ui.fill(note, 12.0, card);
            let (color, placeholder) = (ui.theme.text, ui.theme.muted);
            ui.text_area(
                "note",
                note,
                &self.note,
                "Write something",
                AreaStyle {
                    size: 17.0,
                    line_h: 22.0,
                    pad_x: 14.0,
                    pad_y: 8.0,
                    max_lines: 4,
                    color,
                    placeholder,
                },
            );
            ui.muted(
                "This field starts under the keyboard",
                row(500.0, 20.0),
                13.0,
            );
            ui.text_field("name", row(524.0, 48.0), &self.name, "Name (Done key)");
        });
        ui.scroll_dismisses_keyboard("page");
    }

    fn update(&mut self, action: Action, cx: &mut Cx) {
        let Action::Tab(t) = action;
        self.tab = t;
        cx.dismiss_keyboard();
    }

    /// Caret editing: typed and deleted text arrives in `on_edit`, which `Cx::insert_newline` needs.
    fn caret_editing() -> bool {
        true
    }

    fn on_edit(&mut self, field: &str, edit: Edit, _cx: &mut Cx) -> bool {
        match field {
            "search" => edit.apply(&mut self.search),
            "name" => edit.apply(&mut self.name),
            "note" => edit.apply(&mut self.note),
            _ => false,
        }
    }

    /// The Return key.
    fn on_input(&mut self, field: &str, input: Input, cx: &mut Cx) -> bool {
        if input != Input::Submit {
            return false;
        }
        if field == "note" {
            cx.insert_newline();
        } else {
            cx.dismiss_keyboard();
        }
        true
    }

    fn return_key(&self, field: &str) -> ReturnKey {
        match field {
            "search" => ReturnKey::Search,
            "name" => ReturnKey::Done,
            _ => ReturnKey::Return,
        }
    }

    fn action_id(a: &Action) -> String {
        let Action::Tab(t) = a;
        format!("Tab:{t}")
    }

    fn parse_action(id: &str) -> Option<Action> {
        let t = id.trim().strip_prefix("Tab:")?.parse().ok()?;
        Some(Action::Tab(t))
    }

    fn state(&self) -> Value {
        json!({ "search": self.search, "name": self.name, "note": self.note })
    }
}

rustcanvas::host!(TextDemo);

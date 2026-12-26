//! Agent API, generic over any `App`: inspect and drive the app by meaning instead of by pixels.
//! Everything is derived from the same frame the user sees, so an action is only listed if its
//! widget is really on screen and tappable, and text that is scrolled out of view is not listed.
use crate::app::App;
use crate::draw::{png_size, split_mono, Dir, DrawCmd, Key, Phase};
use crate::geom::Rect;
use crate::gesture::LONG_PRESS_MS;
use crate::runtime::Runtime;
use crate::ui::{Axis, Target};
use serde_json::{json, Value};

/// Commands every host understands.
#[cfg(not(feature = "render"))]
pub const HELP: &str = "commands: ls | do <id> | swipe <dir> | tap <x> <y> | drag <x1> <y1> <x2> <y2> | longpress <x> <y>|<action id> | hold <x> <y> <dx> <dy> | pinch <cx> <cy> <scale> [deg] | focus <field> | type <text> | key <Backspace|Enter> | scroll <area> <offset|top|bottom|by dy> | select <id> [<start> <end>|\"text\"] | deselect | paste | a11y | announcements | wheel <x> <y> <dx> <dy> | back | host [reply|fail <token> [..] | hold on|off] | plugin <ns> <op> [json] | quit";
/// With the `render` feature (the reflex CLI) there is also `screenshot`.
#[cfg(feature = "render")]
pub const HELP: &str = "commands: ls | do <id> | swipe <dir> | tap <x> <y> | drag <x1> <y1> <x2> <y2> | longpress <x> <y>|<action id> | hold <x> <y> <dx> <dy> | pinch <cx> <cy> <scale> [deg] | focus <field> | type <text> | key <Backspace|Enter> | scroll <area> <offset|top|bottom|by dy> | select <id> [<start> <end>|\"text\"] | deselect | paste | a11y | announcements | wheel <x> <y> <dx> <dy> | back | host [reply|fail <token> [..] | hold on|off] | plugin <ns> <op> [json] | screenshot <out.png> [scale] | quit";

fn round1(v: f32) -> f64 {
    (v as f64 * 10.0).round() / 10.0
}

fn rect_json(r: Rect) -> Vec<f64> {
    [r.x, r.y, r.w, r.h].iter().map(|v| round1(*v)).collect()
}

/// One native view as `describe()["natives"]` shows it: where it goes, what it shows, and what an
/// agent may do with it. `props` are the view's own properties, passed through untouched.
fn native_json(
    n: &crate::native::NativeInfo,
    kinds: &[&'static str],
    error: Option<&str>,
) -> Value {
    let mut v = json!({
        "id": n.id,
        "ns": n.ns,
        "kind": n.kind,
        "rect": rect_json(n.rect),
        "visible": rect_json(n.visible),
        "radius": round1(n.radius),
        "alpha": round1(n.alpha),
        "live": n.live,
        "interactive": n.interactive,
        "label": n.label,
        "props": n.props,
        "drawn": n.visible.w > 0.0 && n.visible.h > 0.0,
    });
    // A slot whose plugin (or kind) is not there is a wiring mistake an app can see: the placeholder
    // stays and `status` says what is wrong, instead of a call going nowhere.
    v["status"] = json!(if !kinds.contains(&n.kind.as_str()) {
        "unknown"
    } else {
        "ok"
    });
    if let Some(e) = error {
        v["error"] = json!(e);
    }
    v
}

/// Splits a script into commands at `;` and newlines (`\;` is a literal `;` inside a command).
pub fn split_commands(script: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = script.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&';') => {
                chars.next();
                out.last_mut().unwrap().push(';');
            }
            ';' | '\n' => out.push(String::new()),
            '\r' => {}
            c => out.last_mut().unwrap().push(c),
        }
    }
    out
}

/// The draw commands that can actually be seen: everything outside the active clip is dropped.
pub(crate) fn visible(cmds: &[DrawCmd]) -> Vec<&DrawCmd> {
    let mut clips: Vec<Rect> = Vec::new();
    let mut out = Vec::new();
    for c in cmds {
        let r = match c {
            DrawCmd::PushClip { x, y, w, h } => {
                let r = Rect::new(*x, *y, *w, *h);
                // An empty rect (nothing overlaps) hides everything inside.
                clips.push(match clips.last() {
                    Some(parent) => parent.intersect(&r).unwrap_or_default(),
                    None => r,
                });
                continue;
            }
            DrawCmd::PopClip => {
                clips.pop();
                continue;
            }
            other => match other.bounds() {
                Some(r) => r,
                None => continue,
            },
        };
        match clips.last() {
            Some(clip) if clip.intersect(&r).is_none() => {}
            _ => out.push(c),
        }
    }
    out
}

impl<A: App> Runtime<A> {
    /// JSON: `screen`, `dark`, visible `texts`, available `actions` (id, label, rect), `fields`
    /// (text fields: id, value, focused), `scrolls` (areas: axis, offset, max_offset, content/viewport size),
    /// `nodes` (the accessibility tree, see `a11y`), `announcements` (what Rust asked the screen reader to say), `keyboard`, `text_metrics` (`font` when text is
    /// measured with the project's font, `approximate` otherwise) and `state`.
    pub fn describe(&mut self) -> String {
        self.settle();
        let frame = self.frame();
        let seen = visible(&frame.cmds);
        // Only text the user can actually see (nearly transparent text counts as gone; dimmed text, e.g. a done task, still counts).
        let texts: Vec<&str> = seen
            .iter()
            .filter_map(|c| match c {
                DrawCmd::Text { text, color, .. } if color >> 24 >= 0x30 => {
                    Some(split_mono(text).1)
                }
                _ => None,
            })
            .collect();
        let label_of = |r: Rect, id: &str| {
            seen.iter()
                .find_map(|c| match c {
                    DrawCmd::Text {
                        text, x, y, w, h, ..
                    } if r.contains(x + w / 2.0, y + h / 2.0) => {
                        Some(split_mono(text).1.to_string())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| id.to_string())
        };
        let mut actions: Vec<Value> = frame
            .hits
            .iter()
            .map(|hit| {
                let r = hit.rect;
                let id = match &hit.target {
                    Target::Action(a) => A::action_id(a),
                    Target::Focus(f) => format!("Focus:{f}"),
                    Target::Selection(op) => op.id().to_string(),
                };
                json!({ "id": id, "label": label_of(r, &id), "rect": rect_json(r) })
            })
            .collect();
        // The long press of a `hit_long` region is an action of its own, marked as such.
        for hit in &frame.hits {
            if let Some(long) = &hit.long {
                let id = A::action_id(long);
                actions.push(json!({ "id": id, "label": label_of(hit.rect, &id), "rect": rect_json(hit.rect), "via": "long_press" }));
            }
        }
        // A selectable text on screen is an action of its own: select all of it.
        for s in frame.selectables.iter().filter(|s| s.visible) {
            actions.push(json!({ "id": format!("Select:{}", s.id), "label": "select text", "rect": rect_json(s.rect) }));
        }
        let selection = self.selection_json(&frame);
        let gestures: Vec<Value> = frame
            .gestures
            .iter()
            .map(|g| json!({ "id": g.id, "rect": rect_json(g.rect), "kinds": g.kinds.names() }))
            .collect();
        let focus = self.focus().map(str::to_string);
        let fields: Vec<Value> = frame
            .fields
            .iter()
            .map(|f| {
                let mut v = json!({ "id": f.id, "value": f.value, "focused": focus.as_deref() == Some(f.id.as_str()), "rect": rect_json(f.rect) });
                if let Some(c) = self.caret.as_ref().filter(|c| c.id == f.id) {
                    v["caret"] = json!({ "start": c.range().start, "end": c.range().end, "backwards": c.focus < c.anchor, "menu": c.menu });
                }
                v
            })
            .collect();
        let scrolls: Vec<Value> = frame
            .scrolls
            .iter()
            .map(|s| {
                let mut v = json!({
                    "id": s.id,
                    "axis": s.axis.name(),
                    "offset": round1(s.offset),
                    "max_offset": round1(s.max_offset()),
                    "content_size": round1(s.content_len),
                    "viewport_size": round1(s.viewport_len()),
                    "rect": rect_json(s.rect),
                });
                // A variable-height list that has unmeasured rows: its size is an estimate for now.
                if s.estimated {
                    v["estimated"] = json!(true);
                }
                // Vertical areas keep the original height keys.
                if s.axis == Axis::Vertical {
                    v["content_height"] = json!(round1(s.content_len));
                    v["viewport_height"] = json!(round1(s.rect.h));
                }
                v
            })
            .collect();
        let nodes: Vec<Value> = self.accessibility().iter().map(|n| n.to_json()).collect();
        let natives: Vec<Value> = frame
            .natives
            .iter()
            .map(|n| {
                let kinds = self.host.plugins.widget_kinds(&n.ns);
                native_json(n, kinds, self.native_errors.get(&n.id).map(String::as_str))
            })
            .collect();
        let blocked = !self.host.blocking().is_empty();
        let mut out = json!({
            "screen": if blocked { "PluginError".to_string() } else { self.app.screen() },
            "dark": self.app.dark(),
            "texts": texts,
            "actions": actions,
            "fields": fields,
            "scrolls": scrolls,
            "gestures": gestures,
            "selection": selection,
            "nodes": nodes,
            "natives": natives,
            "plugins": self.describe_plugins(),
            "announcements": self.describe_announcements(),
            "keyboard": focus.is_some(),
            "text_metrics": self.text.metrics_name(),
            "state": self.app.state(),
        });
        if blocked {
            out["plugin_problems"] = json!(self.host.blocking());
        }
        // Images made at run time (`Cx::put_image`), with their pixel sizes.
        let images: serde_json::Map<String, Value> = self
            .images_since(0)
            .into_iter()
            .filter_map(|(name, png)| png_size(&png).map(|(w, h)| (name, json!([w, h]))))
            .collect();
        if !images.is_empty() {
            out["images"] = Value::Object(images);
        }
        if !self.native_warnings.is_empty() {
            out["native_warnings"] = json!(self.native_warnings);
        }
        // The system back action (what a back press does), so agents know `back` / `do <id>` works here.
        if let Some(b) = self.app.back() {
            out["back"] = json!(A::action_id(&b));
        }
        // Swipes work wherever the app reacts to them; list them so agents discover them.
        if A::handles_swipes() {
            let list = out["actions"].as_array_mut().unwrap();
            for d in Dir::ALL {
                list.push(json!({ "id": format!("Swipe:{}", d.name()), "label": format!("swipe {}", d.name().to_lowercase()) }));
            }
        }
        out.to_string()
    }

    /// `describe()["selection"]`: null, or `{id, start, end, backwards, text, rects, bubble, handles}`. `rects` are the
    /// highlight rectangles drawn (one per line and direction run), `bubble` the Copy / Select All bubble
    /// (null while a finger drags the selection), `handles` the two knobs (start, end).
    fn selection_json(&self, frame: &crate::runtime::Frame<A::Action>) -> Value {
        let selectables = &frame.selectables;
        let Some(sel) = &self.selection else {
            // A range (or the menu) in a text field: same shape, `field: true`.
            let Some((c, f)) = self
                .caret
                .as_ref()
                .and_then(|c| frame.fields.iter().find(|f| f.id == c.id).map(|f| (c, f)))
                .filter(|(c, _)| !c.is_collapsed() || c.menu)
            else {
                return Value::Null;
            };
            let r = c.range();
            return json!({
                "id": c.id,
                "field": true,
                "start": r.start,
                "end": r.end,
                "backwards": c.focus < c.anchor,
                "text": f.value.get(r).unwrap_or(""),
                "rects": f.view.sel_rects.iter().map(|r| rect_json(*r)).collect::<Vec<_>>(),
                "bubble": f.view.bubble.map(rect_json),
                "handles": f.view.handles.iter().map(|r| rect_json(*r)).collect::<Vec<_>>(),
                "visible": true,
            });
        };
        let info = selectables.iter().find(|s| s.id == sel.id);
        let r = sel.range();
        json!({
            "id": sel.id,
            "start": r.start,
            "end": r.end,
            "backwards": sel.focus < sel.anchor,
            "text": sel.selected(),
            "rects": info.map(|i| i.sel_rects.iter().map(|r| rect_json(*r)).collect::<Vec<_>>()).unwrap_or_default(),
            "bubble": info.and_then(|i| i.bubble).map(rect_json),
            "handles": info.map(|i| i.handles.iter().map(|r| rect_json(*r)).collect::<Vec<_>>()).unwrap_or_default(),
            "visible": info.is_some_and(|i| i.visible),
        })
    }

    /// JSON: the accessibility tree alone (`nodes`, see `a11y::A11yNode`).
    fn a11y_json(&mut self) -> String {
        let nodes: Vec<Value> = self.accessibility().iter().map(|n| n.to_json()).collect();
        json!({ "screen": self.app.screen(), "nodes": nodes }).to_string()
    }

    fn available_ids(&mut self) -> Vec<String> {
        let frame = self.frame();
        let taps = frame.hits.iter().map(|h| match &h.target {
            Target::Action(a) => A::action_id(a),
            Target::Focus(f) => format!("Focus:{f}"),
            Target::Selection(op) => op.id().to_string(),
        });
        let fields: Vec<String> = if A::caret_editing() {
            frame
                .fields
                .iter()
                .map(|f| format!("Select:{}", f.id))
                .collect()
        } else {
            Vec::new()
        };
        let selects = frame
            .selectables
            .iter()
            .filter(|s| s.visible)
            .map(|s| format!("Select:{}", s.id))
            .chain(fields);
        taps.chain(
            frame
                .hits
                .iter()
                .filter_map(|h| h.long.as_ref().map(A::action_id)),
        )
        .chain(selects)
        .collect()
    }

    fn field_ids(&mut self) -> Vec<String> {
        self.frame().fields.into_iter().map(|f| f.id).collect()
    }

    /// Performs an action by id; refuses actions that are not available right now.
    /// `Focus:<field>` focuses a text field; `Swipe:<dir>` swipes.
    pub fn perform(&mut self, id: &str) -> String {
        self.settle();
        let available = self.available_ids();
        let id = id.trim();
        if let Some(dir) = id
            .strip_prefix("Swipe:")
            .or_else(|| id.strip_prefix("swipe:"))
            .and_then(Dir::parse)
        {
            if !A::handles_swipes() {
                return json!({ "ok": false, "error": format!("swiping does nothing on the {} screen", self.app.screen()), "available": available }).to_string();
            }
            let changed = self.swipe(dir);
            self.settle();
            return json!({ "ok": true, "changed": changed, "screen": self.app.screen() })
                .to_string();
        }
        if let Some(op) = crate::select::SelOp::parse(id) {
            if !available.iter().any(|a| a == op.id()) {
                return json!({ "ok": false, "error": format!("'{}' needs a selection (none now; select a text first: `select <id>`)", op.id()), "available": available }).to_string();
            }
            self.selection_op(op);
            self.settle();
            return json!({ "ok": true, "screen": self.app.screen() }).to_string();
        }
        if id.len() > 7 && id[..7].eq_ignore_ascii_case("select:") {
            return match self.select_all(&id[7..]) {
                Ok(()) => self.select_reply(),
                Err(e) => json!({ "ok": false, "error": e, "available": available }).to_string(),
            };
        }
        if id.len() > 6 && id[..6].eq_ignore_ascii_case("focus:") {
            let wanted = &id[6..];
            return match self.field_ids().into_iter().find(|f| f.eq_ignore_ascii_case(wanted)) {
                Some(f) => {
                    self.focus_field(&f);
                    json!({ "ok": true, "focus": f }).to_string()
                }
                None => json!({ "ok": false, "error": format!("no text field '{wanted}' on the {} screen right now", self.app.screen()), "available": available }).to_string(),
            };
        }
        let Some(action) = A::parse_action(id) else {
            return json!({ "ok": false, "error": format!("unknown action '{id}'"), "available": available }).to_string();
        };
        let wanted = A::action_id(&action);
        // The system back action is always allowed (the host's back press does not need a button).
        if !available.contains(&wanted) && self.app.back().as_ref() != Some(&action) {
            return json!({ "ok": false, "error": format!("'{wanted}' is not available on the {} screen right now", self.app.screen()), "available": available }).to_string();
        }
        self.dispatch(action);
        self.settle();
        json!({ "ok": true, "screen": self.app.screen() }).to_string()
    }

    /// Runs one command line and returns its JSON reply ("" for blank lines and comments).
    pub fn run_command(&mut self, line: &str) -> String {
        let line = line.trim_start();
        if line.trim().is_empty() || line.starts_with('#') {
            return String::new();
        }
        let (cmd, rest) = line.split_once(' ').unwrap_or((line.trim_end(), ""));
        let args: Vec<&str> = rest.split_whitespace().collect();
        match cmd {
            "ls" | "state" => self.describe(),
            "a11y" => self.a11y_json(),
            "do" => self.perform(&args.join(" ")),
            "swipe" => self.perform(&format!("Swipe:{}", args.first().unwrap_or(&""))),
            "tap" | "drag" | "longpress" | "hold" | "pinch" => self.touch_command(cmd, &args),
            "focus" => self.perform(&format!("Focus:{}", args.join(" "))),
            // The text is everything after "type ", spaces and all.
            "type" => self.type_command(rest.trim_end_matches(['\r', '\n'])),
            "key" => self.key_command(args.first().unwrap_or(&"")),
            "scroll" => self.scroll_command(&args),
            "select" => self.select_command(rest),
            // Pastes the (fake or real) clipboard into the focused field of an app that edits at the caret.
            "paste" => {
                let asked = self.paste();
                self.settle();
                self.frame();
                json!({ "ok": asked, "error": if asked { Value::Null } else { json!("no text field of an app with caret_editing is focused") } }).to_string()
            }
            "deselect" => {
                let had = self.deselect();
                json!({ "ok": true, "changed": had }).to_string()
            }
            "wheel" => self.wheel_command(&args),
            "back" => self.back_command(),
            "host" => self.host_command(rest),
            "announcements" => {
                self.frame();
                json!({ "ok": true, "announcements": self.describe_announcements() }).to_string()
            }
            "plugin" => self.plugin_command(rest),
            #[cfg(feature = "render")]
            "screenshot" => self.screenshot_command(&args),
            #[cfg(not(feature = "render"))]
            "screenshot" => json!({ "ok": false, "error": "screenshot is not built into this binary (enable rustcanvas's `render` feature; the reflex CLI has it)" }).to_string(),
            "help" => HELP.to_string(),
            other => json!({ "ok": false, "error": format!("unknown command '{other}'"), "help": HELP }).to_string(),
        }
    }

    fn focused_value(&mut self) -> Value {
        let focus = self.focus().map(str::to_string);
        let value = self
            .frame()
            .fields
            .into_iter()
            .find(|f| Some(&f.id) == focus.as_ref())
            .map(|f| f.value);
        json!({ "field": focus, "value": value })
    }

    fn no_focus(&mut self) -> String {
        let fields = self.field_ids();
        json!({ "ok": false, "error": "no text field is focused (focus one first: `focus <field>`)", "fields": fields }).to_string()
    }

    fn type_command(&mut self, text: &str) -> String {
        self.settle();
        self.frame(); // drops a focus whose field left the screen
        if self.focus().is_none() {
            return self.no_focus();
        }
        let changed = self.text_input(text);
        self.settle();
        let mut out = self.focused_value();
        out["ok"] = json!(true);
        out["changed"] = json!(changed);
        out.to_string()
    }

    fn key_command(&mut self, name: &str) -> String {
        let Some(key) = Key::parse(name) else {
            return json!({ "ok": false, "error": format!("unknown key '{name}' (Backspace, Enter)") }).to_string();
        };
        self.settle();
        self.frame();
        if self.focus().is_none() {
            return self.no_focus();
        }
        let changed = self.key(key);
        self.settle();
        let mut out = self.focused_value();
        out["ok"] = json!(true);
        out["changed"] = json!(changed);
        out.to_string()
    }

    /// `scroll <area> <offset>` | `top` | `bottom` | `by <dy>`: moves a scroll area directly.
    fn scroll_command(&mut self, args: &[&str]) -> String {
        self.settle();
        let frame = self.frame();
        let ids: Vec<&str> = frame.scrolls.iter().map(|s| s.id.as_str()).collect();
        let Some(area) = frame
            .scrolls
            .iter()
            .find(|s| args.first().is_some_and(|a| s.id.eq_ignore_ascii_case(a)))
        else {
            return json!({ "ok": false, "error": "usage: scroll <area> <offset|top|bottom|by dy>", "areas": ids }).to_string();
        };
        let (id, current, max) = (area.id.clone(), area.offset, area.max_offset());
        let target = match &args[1..] {
            ["top"] => Some(0.0),
            ["bottom"] => Some(max),
            ["by", dy] => dy.parse::<f32>().ok().map(|d| current + d),
            [v] => v.parse::<f32>().ok(),
            _ => None,
        };
        let Some(target) = target else {
            return json!({ "ok": false, "error": "usage: scroll <area> <offset|top|bottom|by dy>", "areas": ids }).to_string();
        };
        if matches!(&args[1..], ["bottom"]) {
            self.scroll_to_end(&id);
        } else {
            self.scroll_to(&id, target);
        }
        let max = self
            .frame()
            .scrolls
            .iter()
            .find(|s| s.id == id)
            .map_or(max, |s| s.max_offset());
        json!({ "ok": true, "area": id, "offset": round1(self.scroll_offset(&id)), "max_offset": round1(max) }).to_string()
    }

    /// The reply of a successful selection command: `{ok, selection}` as `describe()` shows it.
    fn select_reply(&mut self) -> String {
        self.settle();
        let frame = self.frame();
        let caret = self.caret.as_ref().map(|c| json!({ "id": c.id, "start": c.range().start, "end": c.range().end, "menu": c.menu }));
        json!({ "ok": true, "selection": self.selection_json(&frame), "caret": caret }).to_string()
    }

    /// `select <id>` (all) | `select <id> <start> <end>` (byte offsets) | `select <id> "substring"` (its first
    /// occurrence): selects text of a selectable widget; `deselect` clears. The reply is the selection.
    fn select_command(&mut self, rest: &str) -> String {
        const USAGE: &str =
            "usage: select <id> | select <id> <start> <end> | select <id> \"substring\"";
        self.settle();
        let (id, tail) = rest
            .trim()
            .split_once(char::is_whitespace)
            .map_or((rest.trim(), ""), |(a, b)| (a, b.trim()));
        if id.is_empty() {
            let ids: Vec<String> = self
                .frame()
                .selectables
                .iter()
                .filter(|s| s.visible)
                .map(|s| s.id.clone())
                .collect();
            return json!({ "ok": false, "error": USAGE, "selectable": ids }).to_string();
        }
        let result = if tail.is_empty() {
            self.select_all(id)
        } else if let Some(quoted) = tail.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
            self.selectable_text(id)
                .and_then(|text| match text.find(quoted) {
                    Some(at) if !quoted.is_empty() => self.select(id, at, at + quoted.len()),
                    _ => Err(format!("'{quoted}' does not occur in the text of '{id}'")),
                })
        } else {
            let n: Vec<usize> = tail
                .split_whitespace()
                .filter_map(|a| a.parse().ok())
                .collect();
            match n.as_slice() {
                [start, end] if tail.split_whitespace().count() == 2 => {
                    self.select(id, *start, *end)
                }
                _ => Err(USAGE.to_string()),
            }
        };
        match result {
            Ok(()) => self.select_reply(),
            Err(e) => json!({ "ok": false, "error": e }).to_string(),
        }
    }

    /// `back`: the system back press (what Android's back button and the iOS edge swipe do).
    fn back_command(&mut self) -> String {
        self.settle();
        let went = self.back();
        self.settle();
        if went {
            json!({ "ok": true, "screen": self.app.screen() }).to_string()
        } else {
            json!({ "ok": false, "error": format!("nothing to go back to on the {} screen (the host would leave the app)", self.app.screen()) }).to_string()
        }
    }

    /// `wheel <x> <y> <dx> <dy>`: a wheel / trackpad event at a point (positive = toward the end).
    fn wheel_command(&mut self, args: &[&str]) -> String {
        let n: Vec<f32> = args.iter().filter_map(|a| a.parse().ok()).collect();
        let [x, y, dx, dy] = n.as_slice() else {
            return json!({ "ok": false, "error": "usage: wheel <x> <y> <dx> <dy>" }).to_string();
        };
        self.settle();
        let changed = self.wheel(*x, *y, *dx, *dy);
        json!({ "ok": true, "changed": changed }).to_string()
    }

    /// The commands that touch the screen. The clock stands still while they do: their events must not be
    /// apart by whatever the machine took between them, or a release flings on a busy one only.
    fn touch_command(&mut self, cmd: &str, args: &[&str]) -> String {
        let paused = self.clock.pause();
        let reply = match cmd {
            "pinch" => self.pinch_command(args),
            "longpress" | "hold" => self.hold_command(cmd, args),
            _ => self.pointer_command(cmd, args),
        };
        self.clock.resume(paused);
        reply
    }

    /// Real pointer events, so hit-testing and gesture recognition are exercised too.
    fn pointer_command(&mut self, cmd: &str, args: &[&str]) -> String {
        let n: Vec<f32> = args.iter().filter_map(|a| a.parse().ok()).collect();
        let (from, to) = match (cmd, n.as_slice()) {
            ("tap", [x, y]) => ((*x, *y), (*x, *y)),
            ("drag", [x1, y1, x2, y2]) => ((*x1, *y1), (*x2, *y2)),
            _ => return json!({ "ok": false, "error": "usage: tap <x> <y> | drag <x1> <y1> <x2> <y2>" }).to_string(),
        };
        let mut changed = self.pointer(Phase::Down, from.0, from.1);
        if from != to {
            changed |= self.pointer(Phase::Move, (from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
            changed |= self.pointer(Phase::Move, to.0, to.1);
        }
        changed |= self.pointer(Phase::Up, to.0, to.1);
        self.settle();
        json!({ "ok": true, "changed": changed }).to_string()
    }

    /// `longpress <x> <y>` | `longpress <action id>` | `hold <x> <y> <dx> <dy>`: a real touch that stays down
    /// for `LONG_PRESS_MS` of Rust clock (skipped, never slept), so the arena decides; `hold` then moves by
    /// (dx, dy) before it lifts. An action id is a `"via":"long_press"` action of `ls`: the press goes to
    /// the middle of its rect. The reply says whether a long press `fired`.
    fn hold_command(&mut self, cmd: &str, args: &[&str]) -> String {
        let n: Vec<f32> = args.iter().filter_map(|a| a.parse().ok()).collect();
        let (at, by) = match (cmd, n.as_slice()) {
            ("longpress", [x, y]) => ((*x, *y), (0.0, 0.0)),
            ("hold", [x, y, dx, dy]) => ((*x, *y), (*dx, *dy)),
            ("longpress", []) if !args.is_empty() => {
                let wanted = args.join(" ");
                self.settle();
                let frame = self.frame();
                let hit = frame.hits.iter().rev().find(|h| h.long.as_ref().is_some_and(|l| A::action_id(l).eq_ignore_ascii_case(&wanted)));
                match hit {
                    Some(h) => (h.rect.center(), (0.0, 0.0)),
                    None => {
                        let longs: Vec<String> = frame.hits.iter().filter_map(|h| h.long.as_ref().map(A::action_id)).collect();
                        return json!({ "ok": false, "error": format!("no long press action '{wanted}' on the {} screen right now", self.app.screen()), "available": longs }).to_string();
                    }
                }
            }
            _ => return json!({ "ok": false, "error": "usage: longpress <x> <y> | longpress <action id> | hold <x> <y> <dx> <dy>" }).to_string(),
        };
        self.settle();
        self.frame();
        let before = self.long_presses;
        let mut changed = self.pointer(Phase::Down, at.0, at.1);
        self.clock.skip(LONG_PRESS_MS);
        let end = (at.0 + by.0, at.1 + by.1);
        if by != (0.0, 0.0) {
            changed |= self.pointer(Phase::Move, at.0 + by.0 / 2.0, at.1 + by.1 / 2.0);
            changed |= self.pointer(Phase::Move, end.0, end.1);
        }
        changed |= self.pointer(Phase::Up, end.0, end.1);
        self.settle();
        json!({ "ok": true, "changed": changed, "long_press": self.long_presses > before })
            .to_string()
    }

    /// `pinch <cx> <cy> <scale> [deg]`: two real touches +-40 pt either side of the centre on the x axis,
    /// moved in three steps until their distance is `scale` times the start and the line between them
    /// has turned by `deg` degrees (clockwise on screen), then lifted. The reply says whether a pinch
    /// `began` (a `PINCH` region claimed it); the app's own state shows the result.
    fn pinch_command(&mut self, args: &[&str]) -> String {
        let n: Vec<f32> = args.iter().filter_map(|a| a.parse().ok()).collect();
        let (cx, cy, scale, deg) = match n.as_slice() {
            [x, y, s] if *s > 0.0 => (*x, *y, *s, 0.0),
            [x, y, s, d] if *s > 0.0 => (*x, *y, *s, *d),
            _ => return json!({ "ok": false, "error": "usage: pinch <cx> <cy> <scale> [deg] (scale > 0)" }).to_string(),
        };
        self.settle();
        self.frame();
        let before = self.pinches;
        let (r0, a1) = (40.0f32, deg.to_radians());
        let finger = |t: f32, sign: f32| {
            let (r, a) = (r0 * (1.0 + (scale - 1.0) * t), a1 * t);
            (cx - sign * r * a.cos(), cy - sign * r * a.sin())
        };
        let mut changed = self.touch(0, Phase::Down, finger(0.0, 1.0).0, finger(0.0, 1.0).1);
        changed |= self.touch(1, Phase::Down, finger(0.0, -1.0).0, finger(0.0, -1.0).1);
        for k in 1..=3 {
            let t = k as f32 / 3.0;
            changed |= self.touch(0, Phase::Move, finger(t, 1.0).0, finger(t, 1.0).1);
            changed |= self.touch(1, Phase::Move, finger(t, -1.0).0, finger(t, -1.0).1);
        }
        changed |= self.touch(1, Phase::Up, finger(1.0, -1.0).0, finger(1.0, -1.0).1);
        changed |= self.touch(0, Phase::Up, finger(1.0, 1.0).0, finger(1.0, 1.0).1);
        self.settle();
        json!({ "ok": true, "changed": changed, "began": self.pinches > before }).to_string()
    }

    /// File inbox for a running debug app: runs `<data_dir>/agent-in.txt` (commands separated by `;` or
    /// newlines), writes the replies to `agent-out.txt`, deletes the input. True = repaint.
    /// Release builds (no `debug_assertions`) have no inbox: nothing is read and this returns false.
    #[cfg(not(debug_assertions))]
    pub fn pump(&mut self) -> bool {
        false
    }

    #[cfg(debug_assertions)]
    pub fn pump(&mut self) -> bool {
        if self.data_dir.is_empty() {
            return false;
        }
        let dir = std::path::Path::new(&self.data_dir);
        let (input, output) = (dir.join("agent-in.txt"), dir.join("agent-out.txt"));
        let Ok(text) = std::fs::read_to_string(&input) else {
            return false;
        };
        let _ = std::fs::remove_file(&input);
        let replies: Vec<String> = split_commands(&text)
            .iter()
            .map(|l| self.run_command(l))
            .filter(|r| !r.is_empty())
            .collect();
        let _ = std::fs::write(&output, replies.join("\n") + "\n");
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_split_on_semicolons_and_newlines_but_not_escaped_ones() {
        assert_eq!(
            split_commands("ls; do A\ntype a\\;b"),
            ["ls", " do A", "type a;b"]
        );
    }

    #[test]
    fn visible_drops_sprites_and_lines_outside_the_clip_but_keeps_rotated_ones() {
        let sprite = |x: f32, w: f32, rot: f32, px: f32| DrawCmd::Sprite {
            name: "a".into(),
            x,
            y: 45.0,
            w,
            h: 10.0,
            src: None,
            rot,
            px,
            py: 0.5,
            flip_x: false,
            flip_y: false,
            tint: 0xFFFF_FFFF,
        };
        let cmds = [
            DrawCmd::PushClip {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 100.0,
            },
            sprite(10.0, 20.0, 0.0, 0.5),  // inside
            sprite(200.0, 20.0, 0.0, 0.5), // outside
            // Unrotated it starts at the clip's right edge (outside); a quarter turn around its left end
            // swings it down across x 95..105, so the rotation brings it into the clip.
            sprite(100.0, 60.0, std::f32::consts::FRAC_PI_2, 0.0),
            DrawCmd::Line {
                x1: 300.0,
                y1: 0.0,
                x2: 310.0,
                y2: 10.0,
                width: 4.0,
                color: 0xFF00_0000,
            },
            DrawCmd::Line {
                x1: 90.0,
                y1: 10.0,
                x2: 150.0,
                y2: 10.0,
                width: 4.0,
                color: 0xFF00_0000,
            },
            DrawCmd::PopClip,
        ];
        let seen = visible(&cmds);
        assert_eq!(seen.len(), 3, "{seen:?}");
        assert_eq!(seen[0], &cmds[1]);
        assert_eq!(seen[1], &cmds[3]);
        assert_eq!(seen[2], &cmds[5]);
    }
}

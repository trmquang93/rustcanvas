//! Text layout end to end: wrapping and sizes come from shaped glyph metrics, `describe()` reports
//! what was laid out, and the headless PNG draws exactly those lines. Uses the Inter font in
//! `testdata/fonts` (rustcanvas embeds none) and an app with no font to check the approximate fallback.
use rustcanvas::layout::{column, item, text};
use rustcanvas::text::{FontSource, TextEngine};
use rustcanvas::{App, ButtonKind, Cx, Env, Input, Insets, Rect, Runtime, TextAlign, Ui};
use serde_json::Value;

const BODY: &str = "Rust paints every pixel from Rust, so the words you read here wrap where the font says they do, not where a character count guesses.";
const SIZE: f32 = 17.0;
const BG: [u8; 4] = [0xFA, 0xF8, 0xEF, 0xFF];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Done,
}

#[derive(Default)]
struct State {
    done: bool,
    draft: String,
}

fn view(s: &State, ui: &mut Ui<Act>) {
    let l = column()
        .pad(16.0)
        .gap(12.0)
        .child(text("Wrapping", 28.0).key("title"))
        .child(text(BODY, SIZE).key("body"))
        .child(item("field").h(48.0))
        .child(item("done").h(48.0))
        .solve(ui.safe);
    let c = ui.theme.text;
    ui.text("Wrapping", l["title"], 28.0, true, c, TextAlign::Left);
    ui.paragraph(BODY, l["body"], SIZE, c);
    ui.text_field("draft", l["field"], &s.draft, "Type here");
    ui.button(
        l["done"],
        if s.done { "Finished" } else { "Done" },
        ButtonKind::Primary,
        Act::Done,
    );
}

fn apply(s: &mut State, field: &str, input: Input) -> bool {
    field == "draft" && input.apply(&mut s.draft)
}

/// Provides the test font: text is measured with real glyph metrics.
#[derive(Default)]
struct Shaped(State);
/// Provides none: text is measured with the approximate glyph width.
#[derive(Default)]
struct Plain(State);

macro_rules! app {
    ($t:ty, $fonts:expr) => {
        impl App for $t {
            type Action = Act;
            fn new(_: &Env) -> Self {
                Self::default()
            }
            fn view(&self, ui: &mut Ui<Act>) {
                view(&self.0, ui)
            }
            fn update(&mut self, _: Act, _: &mut Cx) {
                self.0.done = true;
            }
            fn action_id(_: &Act) -> String {
                "Done".into()
            }
            fn parse_action(id: &str) -> Option<Act> {
                id.eq_ignore_ascii_case("done").then_some(Act::Done)
            }
            fn on_input(&mut self, field: &str, input: Input, _: &mut Cx) -> bool {
                apply(&mut self.0, field, input)
            }
            fn fonts() -> Option<FontSource> {
                $fonts
            }
        }
    };
}
app!(Shaped, Some(test_font()));
app!(Plain, None);

fn test_font() -> FontSource {
    FontSource::from_dir(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/fonts"))
        .unwrap()
}

fn engine() -> TextEngine {
    TextEngine::new(test_font()).unwrap()
}

struct Size(&'static str, f32, f32, Insets);

fn sizes() -> [Size; 3] {
    [
        Size(
            "portrait",
            393.0,
            852.0,
            Insets {
                top: 59.0,
                left: 0.0,
                bottom: 34.0,
                right: 0.0,
            },
        ),
        Size(
            "small",
            320.0,
            568.0,
            Insets {
                top: 20.0,
                left: 0.0,
                bottom: 0.0,
                right: 0.0,
            },
        ),
        Size(
            "landscape",
            852.0,
            393.0,
            Insets {
                top: 0.0,
                left: 59.0,
                bottom: 21.0,
                right: 59.0,
            },
        ),
    ]
}

fn at<A: App>(s: &Size) -> Runtime<A> {
    let mut rt = Runtime::new("");
    rt.resize(s.1, s.2, s.3);
    rt
}

fn ls<A: App>(rt: &mut Runtime<A>) -> Value {
    serde_json::from_str(&rt.describe()).unwrap()
}

fn texts(d: &Value) -> Vec<String> {
    d["texts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap().to_string())
        .collect()
}

/// The lines of the body paragraph as described, in order (everything between the title and the field).
fn body_lines(d: &Value) -> Vec<String> {
    let all = texts(d);
    let from = all.iter().position(|t| t == "Wrapping").unwrap() + 1;
    let to = all.iter().position(|t| t == "Type here").unwrap();
    all[from..to].to_vec()
}

/// The rect of a node; the body paragraph is ONE node labelled with its whole text, its rect starts at the first line.
fn node_rect(d: &Value, role: &str, label: &str) -> Rect {
    let n = d["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["role"] == role && n["label"] == label)
        .unwrap_or_else(|| panic!("no {role} {label}: {}", d["nodes"]));
    let r: Vec<f32> = n["rect"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap() as f32)
        .collect();
    Rect::new(r[0], r[1], r[2], r[3])
}

fn action_rect(d: &Value, id: &str) -> Rect {
    let a = d["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id)
        .unwrap_or_else(|| panic!("no action {id}: {}", d["actions"]));
    let r: Vec<f32> = a["rect"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap() as f32)
        .collect();
    Rect::new(r[0], r[1], r[2], r[3])
}

#[test]
fn describe_says_which_metrics_laid_the_text_out() {
    let s = &sizes()[0];
    assert_eq!(ls(&mut at::<Shaped>(s))["text_metrics"], "font");
    assert_eq!(ls(&mut at::<Plain>(s))["text_metrics"], "approximate");
}

#[test]
fn every_line_fits_its_box_and_no_word_is_lost_at_every_size() {
    let e = engine();
    for s in sizes() {
        let mut rt = at::<Shaped>(&s);
        let d = ls(&mut rt);
        let lines = body_lines(&d);
        let pad_w = s.1 - s.3.left - s.3.right - 32.0;
        assert!(lines.len() > 1, "{}: the body wraps", s.0);
        assert_eq!(lines.join(" "), BODY, "{}: nothing lost", s.0);
        for l in &lines {
            let w = e.measure(l, SIZE, false);
            assert!(w <= pad_w + 0.1, "{}: '{l}' is {w} wide in {pad_w}", s.0);
        }
        // Greedy: the next word would not have fitted on the line before it.
        for pair in lines.windows(2) {
            let next = pair[1].split(' ').next().unwrap();
            assert!(
                e.measure(&format!("{} {next}", pair[0]), SIZE, false) > pad_w + 0.05,
                "{}: '{next}' fitted on the line before",
                s.0
            );
        }
    }
}

#[test]
fn a_wider_screen_wraps_to_fewer_lines() {
    let counts: Vec<usize> = sizes()
        .iter()
        .map(|s| body_lines(&ls(&mut at::<Shaped>(s))).len())
        .collect();
    // portrait (393), small (320), landscape (852 - insets 118 = 734 wide)
    assert!(
        counts[1] >= counts[0] && counts[0] > counts[2],
        "lines per size: {counts:?}"
    );
    // Resizing the same app re-wraps it.
    let mut rt = at::<Shaped>(&sizes()[0]);
    rt.resize(200.0, 600.0, Insets::default());
    assert!(
        body_lines(&ls(&mut rt)).len() > counts[0],
        "narrower is taller"
    );
}

#[test]
fn the_layout_reserves_exactly_the_height_the_paragraph_draws() {
    for s in sizes() {
        let mut rt = at::<Shaped>(&s);
        let d = ls(&mut rt);
        let lines = body_lines(&d).len() as f32;
        let body = node_rect(&d, "text", BODY);
        let done = action_rect(&d, "Done");
        let first_top = body.y;
        let drawn_bottom = first_top + lines * SIZE * 1.35;
        // The field and the button sit below the last drawn line, one gap apart (12 + 48 + 12).
        assert!(
            (done.y - (drawn_bottom + 12.0 + 48.0 + 12.0)).abs() < 0.6,
            "{}: button at {} but the text ends at {drawn_bottom}",
            s.0,
            done.y
        );
    }
}

#[test]
fn the_button_is_described_tappable_and_performs_at_every_size() {
    for s in sizes() {
        let mut rt = at::<Shaped>(&s);
        let r = action_rect(&ls(&mut rt), "Done");
        assert!(
            r.y + r.h <= s.2 - s.3.bottom + 0.5,
            "{}: the button is on screen ({r:?})",
            s.0
        );
        let before = ls(&mut rt)["nodes"].to_string();
        assert!(before.contains("\"Done\""));
        let ok: Value = serde_json::from_str(&rt.perform("Done")).unwrap();
        assert_eq!(ok["ok"], true, "{}: {ok}", s.0);
        assert!(
            texts(&ls(&mut rt)).contains(&"Finished".to_string()),
            "{}",
            s.0
        );
    }
}

#[test]
fn pixels_stay_inside_the_margins_and_below_the_title() {
    for s in sizes() {
        let mut rt = at::<Shaped>(&s);
        let d = ls(&mut rt);
        let img = rt.screenshot(2.0).unwrap();
        let first = node_rect(&d, "text", BODY);
        let last_line = body_lines(&d).len() as f32;
        let (top, bottom) = (first.y, first.y + last_line * SIZE * 1.35);
        let right_limit = s.1 - s.3.right - 16.0;
        let mut ink = 0;
        for y in (top * 2.0) as u32..(bottom * 2.0) as u32 {
            for x in 0..img.width() {
                if img.pixel(x, y) == BG {
                    continue;
                }
                ink += 1;
                let px = x as f32 / 2.0;
                assert!(
                    px >= s.3.left + 16.0 - 1.5 && px <= right_limit + 1.0,
                    "{}: ink at x={px} (margin {}..{right_limit}) y={}",
                    s.0,
                    s.3.left + 16.0,
                    y / 2
                );
            }
        }
        assert!(ink > 500, "{}: the paragraph is drawn ({ink} px)", s.0);
    }
}

#[test]
fn drawn_lines_end_where_the_font_says() {
    // The widest line's ink reaches (nearly) its measured right edge: pixels use the same metrics as layout.
    let e = engine();
    let s = &sizes()[0];
    let mut rt = at::<Shaped>(s);
    let d = ls(&mut rt);
    let lines = body_lines(&d);
    let img = rt.screenshot(2.0).unwrap();
    let first = node_rect(&d, "text", BODY);
    let want = 16.0 + e.measure(&lines[0], SIZE, false);
    let (y0, y1) = (
        (first.y * 2.0) as u32,
        ((first.y + SIZE * 1.35) * 2.0) as u32,
    );
    let right = (0..y1 - y0)
        .flat_map(|dy| (0..img.width()).map(move |x| (x, y0 + dy)))
        .filter(|&(x, y)| img.pixel(x, y) != BG)
        .map(|(x, _)| x)
        .max()
        .unwrap() as f32
        / 2.0;
    assert!(
        (right - want).abs() < 3.0,
        "ink ends at {right}, the font measure says {want}"
    );
}

#[test]
fn the_approximate_fallback_still_wraps_without_a_font() {
    let s = &sizes()[0];
    let mut rt = at::<Plain>(s);
    let lines = body_lines(&ls(&mut rt));
    // 361 pt wide / (17 * 0.5) = 42 characters per line.
    assert!(lines.iter().all(|l| l.chars().count() <= 42), "{lines:?}");
    assert_eq!(lines.join(" "), BODY);
    assert!(
        rt.screenshot(2.0).is_err(),
        "no font: the PNG says so instead of guessing"
    );
}

#[test]
fn a_long_value_shows_its_tail_inside_the_field_with_the_caret_after_it() {
    let e = engine();
    let s = &sizes()[1]; // 320 wide: the field is narrow
    let mut rt = at::<Shaped>(s);
    let r: Value = serde_json::from_str(&rt.run_command("focus draft")).unwrap();
    assert_eq!(r["ok"], true, "{r}");
    let typed = "Remember to buy oat milk, eggs and a very long receipt";
    rt.run_command(&format!("type {typed}"));
    let d = ls(&mut rt);
    let field = d["fields"][0]["rect"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap() as f32)
        .collect::<Vec<_>>();
    let inner_w = field[2] - 28.0;
    let shown = texts(&d)
        .into_iter()
        .find(|t| typed.ends_with(t.as_str()) && t.len() > 4)
        .expect("the tail is drawn");
    assert!(
        shown.len() < typed.len(),
        "the value is wider than the field, so only the tail shows"
    );
    assert!(e.measure(&shown, 17.0, false) <= inner_w + 0.1);
    // One more character on the left would not have fitted.
    let more = &typed[typed.len() - shown.len() - 1..];
    assert!(
        e.measure(more, 17.0, false) > inner_w,
        "'{more}' would have fitted"
    );
    // The caret (a 2 pt wide accent bar) sits at the end of the tail, inside the field.
    let frame = rt.frame();
    let caret = frame.cmds.iter().rev().find_map(|c| match c {
        rustcanvas::DrawCmd::RoundRect { x, w, .. } if *w == 2.0 => Some(*x),
        _ => None,
    });
    let want = field[0] + 14.0 + e.measure(&shown, 17.0, false) + 1.0;
    assert!(
        (caret.expect("a caret is drawn") - want).abs() < 0.5,
        "caret at {caret:?}, want {want}"
    );
}

#[test]
fn a_host_can_hand_over_the_font_after_start_and_the_text_re_wraps() {
    let widths = [200.0, 230.0, 260.0, 290.0, 330.0];
    let lines_at = |rt: &mut Runtime<Plain>, w: f32| {
        rt.resize(w, 700.0, Insets::default());
        body_lines(&ls(rt))
    };
    let mut rt = at::<Plain>(&sizes()[0]);
    assert_eq!(ls(&mut rt)["text_metrics"], "approximate");
    let approx: Vec<Vec<String>> = widths.iter().map(|&w| lines_at(&mut rt, w)).collect();
    assert!(
        !rt.set_fonts(FontSource::from_vecs(b"not a font".to_vec(), None)),
        "garbage is refused"
    );
    assert_eq!(
        ls(&mut rt)["text_metrics"],
        "approximate",
        "and nothing changes"
    );
    assert!(rt.set_fonts(test_font()));
    assert_eq!(ls(&mut rt)["text_metrics"], "font");
    let e = engine();
    let mut differs = 0;
    for (i, &w) in widths.iter().enumerate() {
        let real = lines_at(&mut rt, w);
        assert_eq!(real, e.wrap(BODY, w - 32.0, SIZE, false), "width {w}");
        differs += usize::from(real != approx[i]);
    }
    assert!(
        differs > 0,
        "real metrics wrap differently from the guess at some width"
    );
    rt.clock.set(1000);
    let now = rt.now();
    assert!(rt.screenshot_now(2.0).is_ok());
    assert_eq!(
        rt.now(),
        now,
        "a picture of this very moment leaves the clock alone"
    );
    assert!(rt.screenshot(2.0).is_ok(), "the PNG uses the same font");
}

// ---- variable-height rows: their heights come from the engine's wrapped text ----------------------

#[derive(Default)]
struct Feed;
#[derive(Default)]
struct PlainFeed;

fn note(i: usize) -> String {
    format!(
        "Note {i}: {}",
        "wide MMM and narrow iii words "
            .repeat(i % 5 + 1)
            .trim_end()
    )
}

fn feed_row_h(i: usize, w: f32) -> f32 {
    rustcanvas::ui::paragraph_height(&note(i), w - 24.0, 16.0) + 24.0 + 8.0
}

fn feed_view(ui: &mut Ui<Act>) {
    let c = ui.theme.text;
    let area = ui.safe;
    ui.list_var("notes", area, 40, 80.0, feed_row_h, |ui, i, r| {
        let card = Rect::new(r.x, r.y + 4.0, r.w, r.h - 8.0);
        ui.card(card);
        ui.paragraph(
            &note(i),
            Rect::new(card.x + 12.0, card.y + 12.0, card.w - 24.0, card.h - 24.0),
            16.0,
            c,
        );
    });
}

macro_rules! feed {
    ($t:ty, $fonts:expr) => {
        impl App for $t {
            type Action = Act;
            fn new(_: &Env) -> Self {
                Self::default()
            }
            fn view(&self, ui: &mut Ui<Act>) {
                feed_view(ui)
            }
            fn update(&mut self, _: Act, _: &mut Cx) {}
            fn action_id(_: &Act) -> String {
                "Done".into()
            }
            fn parse_action(_: &str) -> Option<Act> {
                None
            }
            fn fonts() -> Option<FontSource> {
                $fonts
            }
        }
    };
}
feed!(Feed, Some(test_font()));
feed!(PlainFeed, None);

/// (row index, card height) of the cards drawn this frame.
fn cards<A: App>(rt: &mut Runtime<A>) -> Vec<(usize, f32)> {
    let d = ls(rt);
    let texts = texts(&d);
    let mut out = Vec::new();
    for c in rt.frame().cmds {
        if let rustcanvas::DrawCmd::RoundRect { h, radius, .. } = c {
            if radius == 14.0 {
                out.push(h);
            }
        }
    }
    // Rows are drawn top to bottom from the first visible one; its index is in its first text line.
    let first: usize = texts[0]
        .strip_prefix("Note ")
        .unwrap()
        .split(':')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    out.into_iter()
        .enumerate()
        .map(|(k, h)| (first + k, h))
        .collect()
}

#[test]
fn variable_rows_are_as_tall_as_the_engine_wraps_their_text_at_every_size() {
    let e = engine();
    for s in sizes() {
        let mut rt = at::<Feed>(&s);
        let w = s.1 - s.3.left - s.3.right;
        let seen = cards(&mut rt);
        assert!(seen.len() >= 2, "{}: rows are on screen", s.0);
        for (i, h) in seen {
            let lines = e.wrap(&note(i), w - 24.0, 16.0, false).len() as f32;
            let want = lines * 16.0 * 1.35 + 24.0;
            assert!(
                (h - want).abs() < 0.01,
                "{}: row {i} card is {h} tall, its wrapped text needs {want}",
                s.0
            );
        }
    }
}

#[test]
fn handing_over_the_font_re_measures_the_rows() {
    let mut rt = at::<PlainFeed>(&sizes()[1]);
    let before: Vec<f32> = cards(&mut rt).iter().map(|c| c.1).collect();
    assert!(rt.set_fonts(test_font()));
    let after: Vec<f32> = cards(&mut rt).iter().map(|c| c.1).collect();
    let e = engine();
    let w = sizes()[1].1;
    for (i, h) in after.iter().enumerate() {
        let lines = e.wrap(&note(i), w - 24.0, 16.0, false).len() as f32;
        assert!((*h - (lines * 16.0 * 1.35 + 24.0)).abs() < 0.01, "row {i}");
    }
    assert_ne!(
        before, after,
        "the rows were re-measured with real glyph widths"
    );
}

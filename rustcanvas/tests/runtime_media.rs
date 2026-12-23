//! What a chat app adds to the text and image contract: a code font, colour emoji widths and images made at run time.
use rustcanvas::draw::{split_mono, DrawCmd, MONO_MARK};
use rustcanvas::text::emoji_advance;
use rustcanvas::{App, Cx, Env, FontSource, PluginEvent, Rect, Runtime, TextEngine, Ui};
use serde_json::{json, Value};

const TEXT: &str = "Sửa làm tròn: let sum = 1;";

fn engine() -> TextEngine {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/fonts");
    TextEngine::new(FontSource::from_dir(&dir).unwrap()).unwrap()
}

/// A valid 2x3 opaque red PNG.
fn png() -> Vec<u8> {
    let mut map = tiny_skia::Pixmap::new(2, 3).unwrap();
    map.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
    map.encode_png().unwrap()
}

struct Demo {
    size: Option<(u32, u32)>,
}

impl App for Demo {
    type Action = u8;

    fn new(_: &Env) -> Self {
        Demo { size: None }
    }

    fn view(&self, ui: &mut Ui<u8>) {
        ui.code_paragraph("a\tb", Rect::new(0.0, 0.0, 300.0, 40.0), 10.0, 0xFF000000);
        if self.size.is_some() {
            ui.sprite("shot", Rect::new(0.0, 50.0, 20.0, 30.0));
        }
        ui.button(
            Rect::new(0.0, 100.0, 100.0, 40.0),
            "Load",
            rustcanvas::ButtonKind::Primary,
            1,
        );
        ui.button(
            Rect::new(0.0, 150.0, 100.0, 40.0),
            "Drop",
            rustcanvas::ButtonKind::Primary,
            2,
        );
        ui.button(
            Rect::new(0.0, 200.0, 100.0, 40.0),
            "Junk",
            rustcanvas::ButtonKind::Primary,
            3,
        );
    }

    fn update(&mut self, a: u8, cx: &mut Cx) {
        match a {
            1 => self.size = cx.put_image("shot", png()),
            2 => cx.remove_image("shot"),
            _ => assert_eq!(cx.put_image("junk", b"not a png".to_vec()), None),
        }
    }

    fn on_host(&mut self, _: PluginEvent, _: &mut Cx) -> bool {
        false
    }

    fn action_id(a: &u8) -> String {
        format!("A{a}")
    }

    fn parse_action(id: &str) -> Option<u8> {
        id.strip_prefix('A')?.parse().ok()
    }

    fn state(&self) -> Value {
        json!({})
    }
}

fn run() -> Runtime<Demo> {
    let mut rt = Runtime::<Demo>::new("");
    rt.resize(300.0, 600.0, Default::default());
    rt
}

fn describe(rt: &mut Runtime<Demo>) -> Value {
    serde_json::from_str(&rt.describe()).unwrap()
}

#[test]
fn code_text_is_marked_for_the_host_and_read_without_the_mark() {
    let mut rt = run();
    let (cmds, _) = rt.scene();
    let code = cmds
        .iter()
        .find_map(|c| match c {
            DrawCmd::Text { text, .. } if text.starts_with(MONO_MARK) => Some(text.clone()),
            _ => None,
        })
        .expect("a code line");
    assert_eq!(split_mono(&code), (true, "a    b"));
    let d = describe(&mut rt);
    assert!(d["texts"].as_array().unwrap().contains(&json!("a    b")));
    assert!(!d.to_string().contains(MONO_MARK));
}

#[test]
fn code_is_measured_in_the_code_font_or_in_fixed_cells() {
    let mut e = engine();
    // No code font: every character takes the same cell, narrow and wide alike.
    assert_eq!(
        e.measure_code("iiii", 10.0, false),
        e.measure_code("WWWW", 10.0, false)
    );
    assert_eq!(e.measure_code("iiii", 10.0, false), 24.0);
    // With one, the file's own advances are used (here the test font stands in, so it matches the text face).
    let file = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("testdata/fonts")
            .join(
                std::fs::read_dir(
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/fonts"),
                )
                .unwrap()
                .filter_map(Result::ok)
                .map(|f| f.file_name())
                .find(|n| n.to_string_lossy().ends_with("tf"))
                .unwrap(),
            ),
    )
    .unwrap();
    e.set_mono(rustcanvas::text::Bytes::Owned(file.into()), None)
        .unwrap();
    assert!(e.measure_code("iiii", 10.0, false) < e.measure_code("WWWW", 10.0, false));
}

#[test]
fn an_emoji_is_as_wide_as_the_phone_draws_it() {
    let e = engine();
    let base = e.measure("ab", 17.0, false);
    // One emoji each, whatever its code points: plain, ZWJ family, flag, skin tone, keycap-free symbol.
    for emoji in [
        "😀",
        "👨\u{200D}👩\u{200D}👧",
        "🇻🇳",
        "👍🏽",
        "✅",
        "❤\u{FE0F}",
    ] {
        let w = e.measure(&format!("a{emoji}b"), 17.0, false);
        assert!(
            (w - base - emoji_advance(17.0)).abs() < 0.5,
            "{emoji}: {w} vs {base}"
        );
    }
    assert_eq!(emoji_advance(17.0), 23.0);
    // A text symbol stays text.
    assert!(e.measure("✓", 17.0, false) < 20.0);
    // The same without a font.
    let a = TextEngine::approximate();
    assert_eq!(a.measure("a😀", 17.0, false), 17.0 * 0.5 + 23.0);
    // Wrapping counts it: two emoji do not fit where two letters do.
    assert_eq!(e.wrap("😀😀", 30.0, 17.0, false).len(), 2);
    assert!(e.measure(TEXT, 17.0, false) > 0.0);
}

#[test]
fn an_image_made_at_run_time_reaches_the_host_and_is_freed() {
    let mut rt = run();
    assert_eq!(rt.images_rev(), 0);
    let fonts = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/fonts");
    assert!(rt.set_fonts(FontSource::from_dir(&fonts).unwrap()));
    rt.dispatch(3);
    assert_eq!(rt.images_rev(), 0, "not a PNG: nothing changes");
    rt.dispatch(1);
    assert_eq!(rt.app.size, Some((2, 3)));
    let put = rt.images_since(0);
    assert_eq!(
        (put.len(), put[0].0.as_str(), put[0].1.is_empty()),
        (1, "shot", false)
    );
    assert_eq!(describe(&mut rt)["images"]["shot"], json!([2, 3]));
    let shot = rt.screenshot(1.0).unwrap();
    assert_eq!(&shot.pixel(10, 65)[..3], &[255, 0, 0], "drawn headless too");

    let seen = rt.images_rev();
    assert!(rt.images_since(seen).is_empty());
    rt.dispatch(2);
    assert_eq!(
        rt.images_since(seen),
        vec![("shot".to_string(), Vec::new())]
    );
    assert_eq!(describe(&mut rt).get("images"), None);
}

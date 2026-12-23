//! Flow tests: a test-only app pairs with a scanned code, on the same `Runtime` a device runs.
use rustcanvas::{App, ButtonKind, Cx, Env, PluginEvent, Plugins, Rect, Runtime, Ui};
use rustcanvas_plugin_qr::{scan, Qr, QrEvent, Scan};
use serde_json::{json, Value};

struct Probe {
    shown: String,
}

impl App for Probe {
    type Action = ();

    fn new(_: &Env) -> Self {
        Probe {
            shown: "nothing".into(),
        }
    }

    fn plugins() -> Plugins {
        Plugins::builtin().with(Qr::new())
    }

    fn view(&self, ui: &mut Ui<()>) {
        ui.label(&self.shown, Rect::new(0.0, 0.0, 300.0, 24.0), 17.0, false);
        ui.button(
            Rect::new(0.0, 40.0, 100.0, 44.0),
            "Scan",
            ButtonKind::Primary,
            (),
        );
    }

    fn update(&mut self, _: (), cx: &mut Cx) {
        scan(
            cx,
            Scan {
                title: "Pair a Mac",
                hints: &["Point at the code"],
            },
        );
    }

    fn on_host(&mut self, ev: PluginEvent, _: &mut Cx) -> bool {
        match QrEvent::parse(&ev) {
            Some(QrEvent::Scanned { text, .. }) => self.shown = text,
            Some(QrEvent::Refused { why, .. }) => self.shown = format!("{why:?}"),
            None => return false,
        }
        true
    }

    fn action_id(_: &()) -> String {
        "Scan".into()
    }

    fn parse_action(id: &str) -> Option<()> {
        (id == "Scan").then_some(())
    }
}

fn run(rt: &mut Runtime<Probe>) -> Value {
    rt.perform("Scan");
    serde_json::from_str(&rt.describe()).unwrap()
}

#[test]
fn a_scan_reaches_the_app_and_stays_out_of_the_log() {
    let mut rt = Runtime::<Probe>::new("");
    rt.resize(393.0, 852.0, Default::default());
    rt.run_command(r#"plugin qr set {"text":"ma://10.0.0.2:7000/secret-code"}"#);
    let d = run(&mut rt);
    assert_eq!(rt.app.shown, "ma://10.0.0.2:7000/secret-code");
    let log = d["plugins"].to_string();
    assert!(!log.contains("secret-code"), "{log}");
    assert!(log.contains("<30 chars>"), "{log}");
    let call = d["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["ns"] == "qr")
        .unwrap()["calls"][0]
        .clone();
    assert!(
        call.to_string().contains("Pair a Mac"),
        "the screen's title travels with the call: {call}"
    );
}

#[test]
fn every_refusal_reaches_the_app() {
    for (error, shown) in [
        ("cancelled", "Cancelled"),
        ("denied", "Denied"),
        ("no camera", "NoCamera"),
    ] {
        let mut rt = Runtime::<Probe>::new("");
        rt.resize(320.0, 480.0, Default::default());
        rt.run_command(&format!("plugin qr set {}", json!({ "fail": error })));
        run(&mut rt);
        assert_eq!(rt.app.shown, shown);
    }
}

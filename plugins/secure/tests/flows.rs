//! Flow tests: a test-only app stores, reads and deletes a secret on the same `Runtime` a device runs.
use rustcanvas::{App, ButtonKind, Cx, Env, PluginEvent, Plugins, Rect, Runtime, Ui};
use rustcanvas_plugin_secure::{delete, get, set, Scope, Secure, SecureEvent};

const OPS: [&str; 5] = ["Save", "Load", "LoadShared", "Delete", "Nope"];

#[derive(Default)]
struct Probe {
    log: Vec<String>,
}

impl App for Probe {
    type Action = usize;

    fn new(_: &Env) -> Self {
        Probe::default()
    }

    fn plugins() -> Plugins {
        Plugins::builtin().with(Secure::new())
    }

    fn view(&self, ui: &mut Ui<usize>) {
        for (i, op) in OPS.iter().enumerate() {
            ui.button(
                Rect::new(0.0, i as f32 * 50.0, 200.0, 44.0),
                op,
                ButtonKind::Primary,
                i,
            );
        }
    }

    fn update(&mut self, a: usize, cx: &mut Cx) {
        match OPS[a] {
            "Save" => set(cx, "device.key", "s3cret-value", Scope::App),
            "Load" => get(cx, "device.key", Scope::App),
            "LoadShared" => get(cx, "device.key", Scope::Shared),
            "Delete" => delete(cx, "device.key", Scope::App),
            _ => cx
                .plugin("secure")
                .call("nope", serde_json::json!({ "key": "k" })),
        };
    }

    fn on_host(&mut self, ev: PluginEvent, _: &mut Cx) -> bool {
        self.log.push(match SecureEvent::parse(&ev) {
            Some(SecureEvent::Value { value, .. }) => format!("value {value:?}"),
            Some(SecureEvent::Done { key, .. }) => format!("done {key}"),
            Some(SecureEvent::Failed { why, .. }) => why,
            None => return false,
        });
        true
    }

    fn action_id(a: &usize) -> String {
        OPS[*a].into()
    }

    fn parse_action(id: &str) -> Option<usize> {
        OPS.iter().position(|o| *o == id)
    }
}

#[test]
fn a_secret_is_stored_read_and_deleted_and_never_logged() {
    let mut rt = Runtime::<Probe>::new("");
    rt.resize(393.0, 852.0, Default::default());
    let mut logs = String::new();
    for op in [
        "Load",
        "Save",
        "Load",
        "LoadShared",
        "Delete",
        "Load",
        "Nope",
    ] {
        rt.perform(op);
        logs = rt.describe();
    }
    assert_eq!(
        rt.app.log,
        [
            "value None",
            "done device.key",
            "value Some(\"s3cret-value\")",
            // The shared store is a different one.
            "value None",
            "done device.key",
            "value None",
            "unknown op 'nope'",
        ]
    );
    assert!(!logs.contains("s3cret-value"), "{logs}");
    assert!(logs.contains("<12 chars>"), "{logs}");
}

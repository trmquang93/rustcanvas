//! Flow tests: a test-only app registers and opens a notification on the same `Runtime` a device runs.
use rustcanvas::{App, ButtonKind, Cx, Env, PluginEvent, Plugins, Rect, Runtime, Ui};
use rustcanvas_plugin_push::{permission, register, Push, PushEvent};

#[derive(Default)]
struct Probe {
    log: Vec<String>,
}

impl App for Probe {
    type Action = bool;

    fn new(_: &Env) -> Self {
        Probe::default()
    }

    fn plugins() -> Plugins {
        Plugins::builtin().with(Push::new())
    }

    fn view(&self, ui: &mut Ui<bool>) {
        ui.button(
            Rect::new(0.0, 0.0, 200.0, 44.0),
            "Allow",
            ButtonKind::Primary,
            true,
        );
        ui.button(
            Rect::new(0.0, 50.0, 200.0, 44.0),
            "Check",
            ButtonKind::Secondary,
            false,
        );
    }

    fn update(&mut self, allow: bool, cx: &mut Cx) {
        if allow {
            register(cx, false);
        } else {
            permission(cx);
        }
    }

    fn on_host(&mut self, ev: PluginEvent, _: &mut Cx) -> bool {
        self.log.push(match PushEvent::parse(&ev) {
            Some(PushEvent::Permission { permission, .. }) => format!("{permission:?}"),
            Some(PushEvent::Registered { device, .. }) => {
                format!("token {} {}", device.token, device.environment)
            }
            Some(PushEvent::Failed { why, .. }) => why,
            Some(PushEvent::Received(n)) => {
                format!("received {} / {} / {}", n.title, n.body, n.data)
            }
            Some(PushEvent::Opened(n)) => format!("opened {} / {}", n.title, n.data["worker"]),
            Some(PushEvent::TokenChanged(d)) => format!("changed {}", d.token),
            None => return false,
        });
        true
    }

    fn action_id(allow: &bool) -> String {
        if *allow { "Allow" } else { "Check" }.into()
    }

    fn parse_action(id: &str) -> Option<bool> {
        match id {
            "Allow" => Some(true),
            "Check" => Some(false),
            _ => None,
        }
    }
}

fn app() -> Runtime<Probe> {
    let mut rt = Runtime::new("");
    rt.resize(393.0, 852.0, Default::default());
    rt
}

fn run(rt: &mut Runtime<Probe>, command: &str) -> String {
    rt.run_command(command);
    rt.describe()
}

#[test]
fn registering_then_a_tapped_note_reach_the_app_and_stay_out_of_the_log() {
    let mut rt = app();
    run(&mut rt, "do Check");
    run(&mut rt, "do Allow");
    run(&mut rt, "do Check");
    run(
        &mut rt,
        r#"plugin push received {"title":"shop-app needs you","body":"publish-build is waiting","data":1}"#,
    );
    let d = run(
        &mut rt,
        r#"plugin push opened {"title":"api-v2 needs you","data":{"worker":"schema-migrate"}}"#,
    );
    assert_eq!(
        rt.app.log,
        [
            "Undetermined",
            "token f4ke sandbox",
            "Granted",
            "received shop-app needs you / publish-build is waiting / 1",
            "opened api-v2 needs you / \"schema-migrate\"",
        ]
    );
    let log = serde_json::from_str::<serde_json::Value>(&d).unwrap()["plugins"].to_string();
    for private in ["f4ke", "shop-app", "publish-build", "schema-migrate"] {
        assert!(!log.contains(private), "{private} in {log}");
    }
}

#[test]
fn a_person_who_says_no_is_reported() {
    let mut rt = app();
    run(&mut rt, "plugin push deny");
    run(&mut rt, "do Allow");
    run(&mut rt, "do Check");
    assert_eq!(rt.app.log, ["denied", "Denied"]);
}

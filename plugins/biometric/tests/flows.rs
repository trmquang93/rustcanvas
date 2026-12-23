//! Flow tests: a test-only app sends an answer only after the person passes, on the same `Runtime` a device runs.
use rustcanvas::{App, ButtonKind, Cx, Env, PluginEvent, Plugins, Rect, Runtime, Ui};
use rustcanvas_plugin_biometric::{authenticate, status, Biometric, BiometricEvent};

#[derive(Default)]
struct Probe {
    waiting: Option<u64>,
    sent: u32,
    shown: String,
}

impl App for Probe {
    type Action = bool;

    fn new(_: &Env) -> Self {
        Probe::default()
    }

    fn plugins() -> Plugins {
        Plugins::builtin().with(Biometric::new())
    }

    fn view(&self, ui: &mut Ui<bool>) {
        ui.button(
            Rect::new(0.0, 0.0, 200.0, 44.0),
            "Send",
            ButtonKind::Primary,
            true,
        );
        ui.button(
            Rect::new(0.0, 50.0, 200.0, 44.0),
            "Status",
            ButtonKind::Secondary,
            false,
        );
    }

    fn update(&mut self, send: bool, cx: &mut Cx) {
        if send {
            self.waiting = Some(authenticate(cx, "Send the answer", true));
        } else {
            status(cx);
        }
    }

    fn on_host(&mut self, ev: PluginEvent, _: &mut Cx) -> bool {
        match BiometricEvent::parse(&ev) {
            Some(BiometricEvent::Passed { token }) if Some(token) == self.waiting => self.sent += 1,
            Some(BiometricEvent::Refused { why, .. }) => self.shown = format!("{why:?}"),
            Some(BiometricEvent::Status { kind, ready, .. }) => {
                self.shown = format!("{kind} {ready}")
            }
            _ => return false,
        }
        true
    }

    fn action_id(send: &bool) -> String {
        if *send { "Send" } else { "Status" }.into()
    }

    fn parse_action(id: &str) -> Option<bool> {
        match id {
            "Send" => Some(true),
            "Status" => Some(false),
            _ => None,
        }
    }
}

fn tap(rt: &mut Runtime<Probe>, id: &str) {
    rt.perform(id);
    rt.describe();
}

#[test]
fn nothing_is_sent_unless_the_person_passes() {
    let mut rt = Runtime::<Probe>::new("");
    rt.resize(393.0, 852.0, Default::default());
    for (error, shown) in [
        ("cancelled", "Cancelled"),
        ("failed", "Failed"),
        ("lockout", "Lockout"),
        ("unavailable", "Unavailable"),
    ] {
        rt.run_command(&format!(r#"plugin biometric set {{"fail":"{error}"}}"#));
        tap(&mut rt, "Send");
        assert_eq!((rt.app.sent, rt.app.shown.as_str()), (0, shown));
    }
    tap(&mut rt, "Status");
    assert_eq!(rt.app.shown, "faceID false");
    rt.run_command("plugin biometric set {}");
    tap(&mut rt, "Send");
    assert_eq!(rt.app.sent, 1);
}

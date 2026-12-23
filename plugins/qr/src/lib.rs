//! rustcanvas-plugin-qr: `scan(cx, ..)` shows a full-screen camera with the app's title and hints and answers with the
//! first QR code it reads.
use rustcanvas::plugin::{Fake, Token};
use rustcanvas::{Cx, Plugin, PluginCall, PluginEvent, Requires};
use serde_json::{json, Value};
use std::any::Any;

/// Namespace of every call and event. Equal to `ns` in `rustcanvas-plugin.toml` and in the Swift and Kotlin halves.
pub const NS: &str = "qr";
/// Wire version. Equal to `api` in `rustcanvas-plugin.toml` and in both native halves; bump it when ops or json change.
pub const API: u32 = 1;

/// What the scanner screen says. The camera, the close button and the torch are the platform's.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scan<'a> {
    pub title: &'a str,
    /// Short instructions under the camera, numbered in order.
    pub hints: &'a [&'a str],
}

/// Opens the scanner. The answer arrives in `App::on_host`; read it with `QrEvent::parse`.
pub fn scan(cx: &mut Cx, screen: Scan) -> Token {
    cx.plugin(NS).call(
        "scan",
        json!({ "title": screen.title, "hints": screen.hints }),
    )
}

/// Why a scan gave nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The user closed the scanner.
    Cancelled,
    /// No camera permission: point the user to Settings.
    Denied,
    NoCamera,
}

#[derive(Clone, Debug, PartialEq)]
pub enum QrEvent {
    Scanned { token: Token, text: String },
    Refused { token: Token, why: Refusal },
}

impl QrEvent {
    /// `None` for events of other plugins and for events this plugin does not know.
    pub fn parse(ev: &PluginEvent) -> Option<Self> {
        if ev.ns != NS {
            return None;
        }
        let token = ev.token()?;
        if ev.is_fail() {
            let why = match ev.error()?.as_str() {
                "denied" => Refusal::Denied,
                "no camera" => Refusal::NoCamera,
                _ => Refusal::Cancelled,
            };
            return Some(QrEvent::Refused { token, why });
        }
        Some(QrEvent::Scanned {
            token,
            text: ev.str("text")?,
        })
    }
}

/// The plugin. Register it in the app: `Plugins::builtin().with(rustcanvas_plugin_qr::Qr::new())`.
pub struct Qr {
    /// What the headless scanner does: reads this text, or fails with this error.
    fake: Result<String, String>,
}

impl Default for Qr {
    fn default() -> Self {
        Qr {
            fake: Ok("fake://pair".into()),
        }
    }
}

impl Qr {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Plugin for Qr {
    fn ns(&self) -> &'static str {
        NS
    }

    fn api(&self) -> u32 {
        API
    }

    fn requires(&self) -> Requires {
        Requires {
            rustcanvas_api: 1,
            required: true,
        }
    }

    fn fake(&mut self, call: &PluginCall, fx: &mut Fake) {
        match (call.op.as_str(), &self.fake) {
            ("scan", Ok(text)) => fx.reply(call.token, json!({ "text": text })),
            ("scan", Err(why)) => fx.fail(call.token, why),
            (other, _) => fx.fail(call.token, &format!("unknown op '{other}'")),
        }
    }

    /// Reflex `plugin qr set {"text":"..."}` (or `{"fail":"denied"}`): what the next scans give.
    fn agent(&mut self, op: &str, args: &Value, _: &mut Fake) -> Value {
        if op != "set" {
            return json!({ "error": "ops: set {text} | set {fail}" });
        }
        self.fake = match args["fail"].as_str() {
            Some(why) => Err(why.to_string()),
            None => Ok(args["text"].as_str().unwrap_or_default().to_string()),
        };
        json!({ "ok": true })
    }

    /// A pairing code is a secret: logs and `describe()` show its length only.
    fn redact(&self, _: &str, json: &Value) -> Value {
        let mut v = json.clone();
        if let Some(t) = v["text"].as_str() {
            v["text"] = json!(format!("<{} chars>", t.chars().count()));
        }
        v
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

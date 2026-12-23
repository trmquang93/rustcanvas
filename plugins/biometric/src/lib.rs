//! rustcanvas-plugin-biometric: ask the person holding the phone to prove it is them (Face ID, Touch ID,
//! Android's fingerprint or face), with the screen lock as the way in when biometrics cannot.
use rustcanvas::plugin::{Fake, Token};
use rustcanvas::{Cx, Plugin, PluginCall, PluginEvent, Requires};
use serde_json::{json, Value};
use std::any::Any;

pub const NS: &str = "biometric";
pub const API: u32 = 1;

/// What the phone can ask for: the answer is `BiometricEvent::Status`.
pub fn status(cx: &mut Cx) -> Token {
    cx.plugin(NS).call("status", json!({}))
}

/// Shows the system prompt. `reason` says why (iOS shows it under Touch ID and the passcode screen, Android as the
/// title). With `passcode`, the device passcode or PIN also passes, so nobody is locked out by a wet finger.
pub fn authenticate(cx: &mut Cx, reason: &str, passcode: bool) -> Token {
    cx.plugin(NS).call(
        "authenticate",
        json!({ "reason": reason, "passcode": passcode }),
    )
}

/// Why the person did not pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Cancelled,
    /// The face or finger did not match, too many times.
    Failed,
    /// Locked after failed attempts.
    Lockout,
    /// No biometrics enrolled (and no passcode, or `passcode` was false), or no sensor.
    Unavailable,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BiometricEvent {
    /// `kind`: `faceID`, `touchID`, `opticID`, `biometrics` (Android does not say which) or `none`. `ready`: it
    /// can be used now. `passcode`: a screen lock is set.
    Status {
        token: Token,
        kind: String,
        ready: bool,
        passcode: bool,
    },
    Passed {
        token: Token,
    },
    Refused {
        token: Token,
        why: Refusal,
    },
}

impl BiometricEvent {
    pub fn parse(ev: &PluginEvent) -> Option<Self> {
        if ev.ns != NS {
            return None;
        }
        let token = ev.token()?;
        if let Some(error) = ev.error() {
            let why = match error.as_str() {
                "cancelled" => Refusal::Cancelled,
                "lockout" => Refusal::Lockout,
                "unavailable" => Refusal::Unavailable,
                _ => Refusal::Failed,
            };
            return Some(BiometricEvent::Refused { token, why });
        }
        let v = ev.value();
        Some(match v["kind"].as_str() {
            Some(kind) => BiometricEvent::Status {
                token,
                kind: kind.to_string(),
                ready: v["ready"].as_bool()?,
                passcode: v["passcode"].as_bool()?,
            },
            None => BiometricEvent::Passed { token },
        })
    }
}

/// The plugin. Headless the person passes, until a test says otherwise.
#[derive(Default)]
pub struct Biometric {
    /// The error every `authenticate` ends with.
    refuse: Option<String>,
}

impl Biometric {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Plugin for Biometric {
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
        match (call.op.as_str(), &self.refuse) {
            ("status", _) => fx.reply(
                call.token,
                json!({ "kind": "faceID", "ready": self.refuse.as_deref() != Some("unavailable"), "passcode": true }),
            ),
            ("authenticate", Some(why)) => fx.fail(call.token, why),
            ("authenticate", None) => fx.reply(call.token, json!({})),
            (other, _) => fx.fail(call.token, &format!("unknown op '{other}'")),
        }
    }

    /// Reflex `plugin biometric set {"fail":"cancelled"}` (or `{}` to pass again).
    fn agent(&mut self, op: &str, args: &Value, _: &mut Fake) -> Value {
        if op != "set" {
            return json!({ "error": "ops: set {fail?}" });
        }
        self.refuse = args["fail"].as_str().map(str::to_string);
        json!({ "ok": true })
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

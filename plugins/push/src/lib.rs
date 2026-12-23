//! rustcanvas-plugin-push: register for push notifications and hear them (APNs on iOS, FCM on Android).
//!
//! * `register(cx, ..)` asks permission and answers with the device token your server sends to.
//! * `PushEvent::Received` (the app is in front) and `PushEvent::Opened` (the person tapped one, also when that
//!   launched the app) carry the note.
//! * **Sealed notes**: a server that must not read them sends `sealed` = base64 of
//!   `nonce (12) || ChaCha20-Poly1305 ciphertext || tag (16)` over `{"title":..,"body":..,"data":..}`; the phone
//!   opens it with the 32-byte key stored (base64) in the shared secure store under [`SEALED_KEY`]. See the README.
use rustcanvas::plugin::{Fake, Token};
use rustcanvas::{Cx, Plugin, PluginCall, PluginEvent, Requires};
use serde_json::{json, Value};
use std::any::Any;

pub const NS: &str = "push";
pub const API: u32 = 1;
/// `secure::set(cx, SEALED_KEY, base64_32_bytes, Scope::Shared)`: the key that opens sealed notes.
pub const SEALED_KEY: &str = "push.key";

/// Has the person allowed notifications? Never prompts. Answered by `PushEvent::Permission`.
pub fn permission(cx: &mut Cx) -> Token {
    cx.plugin(NS).call("status", json!({}))
}

/// Asks permission (the system prompt, once) and registers. `show_in_front` also shows banners while the app is
/// open; without it the app only hears `Received`. Call it at every start once allowed: tokens change.
pub fn register(cx: &mut Cx, show_in_front: bool) -> Token {
    cx.plugin(NS)
        .call("register", json!({ "show_in_front": show_in_front }))
}

/// Where to send pushes for this install.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub token: String,
    /// iOS: `sandbox` (development builds) or `production` (TestFlight, App Store): which APNs host and key.
    /// Android: `fcm`.
    pub environment: String,
    /// `ios`, `android` or `fake`.
    pub platform: String,
}

/// One notification.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub title: String,
    pub body: String,
    /// What the sender attached (`data` of a sealed note, else the payload's own fields).
    pub data: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Granted,
    Denied,
    /// Not asked yet.
    Undetermined,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PushEvent {
    Permission {
        token: Token,
        permission: Permission,
    },
    Registered {
        token: Token,
        device: Device,
    },
    /// Permission denied or registration failed.
    Failed {
        token: Token,
        why: String,
    },
    /// A new device token, without a call (FCM rotates them).
    TokenChanged(Device),
    Received(Note),
    Opened(Note),
}

fn device(v: &Value) -> Option<Device> {
    let text = |k: &str| v[k].as_str().map(str::to_string);
    Some(Device {
        token: text("device_token")?,
        environment: text("environment")?,
        platform: text("platform")?,
    })
}

fn note(v: &Value) -> Note {
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    Note {
        title: text("title"),
        body: text("body"),
        data: v["data"].clone(),
    }
}

impl PushEvent {
    pub fn parse(ev: &PluginEvent) -> Option<Self> {
        if ev.ns != NS {
            return None;
        }
        let v = ev.value();
        match ev.name.as_str() {
            "fail" => Some(PushEvent::Failed {
                token: ev.token()?,
                why: ev.error()?,
            }),
            "reply" => {
                let token = ev.token()?;
                if let Some(p) = v["permission"].as_str() {
                    let permission = match p {
                        "granted" => Permission::Granted,
                        "denied" => Permission::Denied,
                        _ => Permission::Undetermined,
                    };
                    return Some(PushEvent::Permission { token, permission });
                }
                Some(PushEvent::Registered {
                    token,
                    device: device(&v)?,
                })
            }
            "token" => Some(PushEvent::TokenChanged(device(&v)?)),
            "received" => Some(PushEvent::Received(note(&v))),
            "opened" => Some(PushEvent::Opened(note(&v))),
            _ => None,
        }
    }
}

/// The plugin. Headless, registering succeeds with a fake token; `plugin push opened {"title":..}` (or
/// `received`) plays a notification.
#[derive(Default)]
pub struct Push {
    denied: bool,
    asked: bool,
}

impl Push {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Plugin for Push {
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
        match call.op.as_str() {
            "status" => {
                let p = match (self.asked, self.denied) {
                    (false, _) => "undetermined",
                    (true, true) => "denied",
                    (true, false) => "granted",
                };
                fx.reply(call.token, json!({ "permission": p }));
            }
            "register" => {
                self.asked = true;
                if self.denied {
                    fx.fail(call.token, "denied");
                } else {
                    fx.reply(call.token, json!({ "device_token": "f4ke", "environment": "sandbox", "platform": "fake" }));
                }
            }
            other => fx.fail(call.token, &format!("unknown op '{other}'")),
        }
    }

    /// Also `plugin push deny`: the person says no to the next prompt.
    fn agent(&mut self, op: &str, args: &Value, fx: &mut Fake) -> Value {
        match op {
            "deny" => self.denied = true,
            "received" | "opened" | "token" => fx.emit(op, args.clone()),
            _ => return json!({ "error": "ops: deny | received {..} | opened {..} | token {..}" }),
        }
        json!({ "ok": true })
    }

    /// Tokens and what a note says are private: logs and `describe()` show sizes only.
    fn redact(&self, _: &str, json: &Value) -> Value {
        let mut v = json.clone();
        if let Some(map) = v.as_object_mut() {
            for key in ["device_token", "title", "body", "data"] {
                if let Some(x) = map.get_mut(key) {
                    let len = x
                        .as_str()
                        .map_or_else(|| x.to_string().len(), |s| s.chars().count());
                    *x = json!(format!("<{len} chars>"));
                }
            }
        }
        v
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

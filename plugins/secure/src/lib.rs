//! rustcanvas-plugin-secure: small secrets (a device key, a token) in the iOS Keychain / Android Keystore.
//!
//! Every call answers in `App::on_host`; read it with `SecureEvent::parse`. Items stay on this device (never in a
//! backup restored elsewhere) and can be read once the phone was unlocked after a restart, so a notification
//! that arrives while it is locked can still be opened.
use rustcanvas::plugin::{Fake, Token};
use rustcanvas::{Cx, Plugin, PluginCall, PluginEvent, Requires};
use serde_json::{json, Value};
use std::any::Any;
use std::collections::BTreeMap;

pub const NS: &str = "secure";
pub const API: u32 = 1;

/// Who can read an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// This app only.
    App,
    /// Also the app's notification service extension (iOS keychain access group, see the README).
    Shared,
}

fn call(cx: &mut Cx, op: &str, key: &str, scope: Scope, value: Option<&str>) -> Token {
    let mut args = json!({ "key": key, "shared": scope == Scope::Shared });
    if let Some(v) = value {
        args["value"] = json!(v);
    }
    cx.plugin(NS).call(op, args)
}

/// Stores `value` under `key`, replacing what was there.
pub fn set(cx: &mut Cx, key: &str, value: &str, scope: Scope) -> Token {
    call(cx, "set", key, scope, Some(value))
}

pub fn get(cx: &mut Cx, key: &str, scope: Scope) -> Token {
    call(cx, "get", key, scope, None)
}

/// Removes `key`; done also when there was nothing.
pub fn delete(cx: &mut Cx, key: &str, scope: Scope) -> Token {
    call(cx, "delete", key, scope, None)
}

#[derive(Clone, Debug, PartialEq)]
pub enum SecureEvent {
    /// The answer to `get`; `value` is `None` when nothing is stored.
    Value {
        token: Token,
        key: String,
        value: Option<String>,
    },
    /// `set` or `delete` is done.
    Done {
        token: Token,
        key: String,
    },
    Failed {
        token: Token,
        why: String,
    },
}

impl SecureEvent {
    pub fn parse(ev: &PluginEvent) -> Option<Self> {
        if ev.ns != NS {
            return None;
        }
        let token = ev.token()?;
        if let Some(why) = ev.error() {
            return Some(SecureEvent::Failed { token, why });
        }
        let v = ev.value();
        let key = v["key"].as_str()?.to_string();
        Some(match v.get("value") {
            Some(value) => SecureEvent::Value {
                token,
                key,
                value: value.as_str().map(str::to_string),
            },
            None => SecureEvent::Done { token, key },
        })
    }
}

/// The plugin. Headless it keeps items in memory, for as long as the runtime lives.
#[derive(Default)]
pub struct Secure {
    items: BTreeMap<String, String>,
}

impl Secure {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Plugin for Secure {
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
        let v = call.value();
        let key = v["key"].as_str().unwrap_or_default().to_string();
        let slot = format!("{}:{key}", v["shared"].as_bool().unwrap_or(false));
        match call.op.as_str() {
            "set" => {
                self.items
                    .insert(slot, v["value"].as_str().unwrap_or_default().to_string());
                fx.reply(call.token, json!({ "key": key }));
            }
            "get" => fx.reply(
                call.token,
                json!({ "key": key, "value": self.items.get(&slot) }),
            ),
            "delete" => {
                self.items.remove(&slot);
                fx.reply(call.token, json!({ "key": key }));
            }
            other => fx.fail(call.token, &format!("unknown op '{other}'")),
        }
    }

    /// Values are secrets: logs and `describe()` show their length only.
    fn redact(&self, _: &str, json: &Value) -> Value {
        let mut v = json.clone();
        if let Some(t) = v["value"].as_str() {
            v["value"] = json!(format!("<{} chars>", t.chars().count()));
        }
        v
    }

    fn state(&self) -> Value {
        json!({ "items": self.items.len() })
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

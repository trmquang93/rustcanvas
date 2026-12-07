//! The widget: `ui.widget(&BevyView::new("scene").props(json!({"speed": 2.0})), slot)`.
//!
//! Rust draws a placeholder and registers the slot; the host puts a view with a Metal layer (iOS) or a `SurfaceView`
//! (Android) there and renders Bevy into it. The props are what Bevy renders from (`Scene::sync`); the native half
//! sends back `ready` once the surface exists and `frames` every 30 rendered frames.
//!
//! `fake` plays the native half headless: it "creates" the view, answers `ready`, and keeps the last props so a test
//! can assert what Bevy would have been told (`rt.plugin::<BevyPlugin>()`). Reflex: `plugin bevy frames {"id":"scene","data":{"n":30}}`.
use rustcanvas::native::{Touch, Widget};
use rustcanvas::plugin::{Fake, EV_EVENT, OP_DESTROY, OP_PROPS};
use rustcanvas::{Plugin, PluginCall, PluginEvent, Requires};
use serde_json::{json, Value};
use std::any::Any;

/// Namespace of every call and event. Equal to `ns` in `rustcanvas-plugin.toml` and in the Swift and Kotlin halves.
pub const NS: &str = "bevy";
/// Wire version. Equal to `api` in `rustcanvas-plugin.toml` and in both native halves.
pub const API: u32 = 1;
/// The one view kind this plugin provides.
pub const KIND: &str = "view";

/// A Bevy view the app places. `props` is the state Bevy renders from; it is compared by value, so unchanged props cost nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct BevyView {
    id: String,
    props: Value,
    label: Option<String>,
    touch: Touch,
}

impl BevyView {
    /// `id` must be unique on screen: it is the handle in every call and event.
    pub fn new(id: &str) -> Self {
        BevyView {
            id: id.to_string(),
            props: Value::Null,
            label: None,
            touch: Touch::Pass,
        }
    }

    /// What the scene renders from (`Scene::sync` receives it).
    pub fn props(mut self, props: Value) -> Self {
        self.props = props;
        self
    }

    /// The placeholder text and accessibility label (default `Bevy 3D scene`).
    pub fn named(mut self, label: &str) -> Self {
        self.label = Some(label.to_string());
        self
    }

    /// Who gets a touch inside the rect. Default `Touch::Pass`: the canvas, so a `ui.hit` over the slot turns it into an action.
    pub fn touch_mode(mut self, t: Touch) -> Self {
        self.touch = t;
        self
    }
}

impl Widget for BevyView {
    const NS: &'static str = NS;
    const KIND: &'static str = KIND;
    type Event = BevyEvent;

    fn id(&self) -> &str {
        &self.id
    }

    fn props(&self) -> Value {
        self.props.clone()
    }

    fn label(&self) -> String {
        self.label
            .clone()
            .unwrap_or_else(|| "Bevy 3D scene".to_string())
    }

    fn touch(&self) -> Touch {
        self.touch
    }

    fn event(ev: &PluginEvent) -> Option<BevyEvent> {
        BevyEvent::parse(ev)
    }
}

/// What the native half tells the app (`App::on_host`): `if let Some(e) = BevyView::event(&ev) { .. }`.
#[derive(Clone, Debug, PartialEq)]
pub enum BevyEvent {
    /// The surface exists and Bevy is rendering into it.
    Ready { id: String },
    /// `n` frames rendered so far (every 30).
    Frames { id: String, n: u64 },
    /// The surface is gone (Android destroys it on every background); the host recreates it on return.
    Lost { id: String },
}

impl BevyEvent {
    /// `None` for events of other plugins and for events this plugin does not know.
    pub fn parse(ev: &PluginEvent) -> Option<BevyEvent> {
        if ev.ns != NS || ev.name != EV_EVENT {
            return None;
        }
        let id = ev.native_id();
        match ev.native_name().as_str() {
            "ready" => Some(BevyEvent::Ready { id }),
            "frames" => Some(BevyEvent::Frames {
                id,
                n: ev.data()["n"].as_u64()?,
            }),
            "lost" => Some(BevyEvent::Lost { id }),
            _ => None,
        }
    }

    /// The view this event came from.
    pub fn id(&self) -> &str {
        match self {
            BevyEvent::Ready { id } | BevyEvent::Frames { id, .. } | BevyEvent::Lost { id } => id,
        }
    }
}

/// The plugin. Register it in the app: `Plugins::builtin().with(BevyPlugin::default())`.
#[derive(Default)]
pub struct BevyPlugin {
    /// `native.props` calls the fake native half received (a view's first props create it).
    pub props_calls: usize,
    /// Views it destroyed.
    pub destroyed: usize,
    /// The props of the last call: what the real Bevy world would have been told.
    pub last_props: Value,
}

impl Plugin for BevyPlugin {
    fn ns(&self) -> &'static str {
        NS
    }

    fn api(&self) -> u32 {
        API
    }

    fn widgets(&self) -> &'static [&'static str] {
        &[KIND]
    }

    /// Without a native half the slot just shows its placeholder: not an error.
    fn requires(&self) -> Requires {
        Requires {
            rustcanvas_api: 1,
            required: false,
        }
    }

    /// The native half, headless: the surface "appears" and says so.
    fn fake(&mut self, call: &PluginCall, fx: &mut Fake) {
        match call.op.as_str() {
            OP_PROPS => {
                self.props_calls += 1;
                self.last_props = call.props();
                let id = call.id();
                fx.native_ready(call, json!({ "source": "fake", "props": call.props() }));
                if self.props_calls == 1 {
                    fx.emit_native(&id, "ready", Value::Null);
                }
            }
            OP_DESTROY => self.destroyed += 1,
            _ => {}
        }
    }

    fn state(&self) -> Value {
        json!({ "props_calls": self.props_calls, "destroyed": self.destroyed, "last_props": self.last_props })
    }

    /// Reflex `plugin bevy frames {"id":"scene","data":{"n":30}}`: the native half reports frames (or `ready`, `lost`).
    fn agent(&mut self, op: &str, args: &Value, fx: &mut Fake) -> Value {
        let id = args["id"].as_str().unwrap_or_default().to_string();
        fx.emit_native(&id, op, args["data"].clone());
        json!({ "ok": true, "emitted": op, "id": id })
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

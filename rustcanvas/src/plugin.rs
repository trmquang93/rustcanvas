//! Plugins: how an app reaches the platform (haptics, clipboard, announcements, share sheet, ...)
//! without any app logic in the hosts. One envelope crosses the boundary, JSON text plus optional
//! bytes, so a plugin is an ordinary Rust crate:
//!
//! * The app **calls** a plugin during an event: `cx.haptic(Haptic::Success)`, `cx.paste()`,
//!   `cx.plugin("battery").call("level", json!({}))`. Calls are collected, never run inline.
//! * The platform (or a fake) **answers** with events: `PluginEvent{ns, name, json, bytes}`. A call
//!   that wanted an answer carries a non-zero `Token`; the answer is an event named `reply` or `fail`
//!   whose json holds that `token`. The app sees events in `App::on_host`, at the next `frame()`.
//! * Two transports move the envelope. **Headless** (`Runtime::new`, tests, reflex): each plugin's
//!   `fake` plays the native half in-process. **Queue** (real hosts): calls wait in `take_calls`, the
//!   host runs the native half and hands events back with `deliver`.
//!
//! Everything an agent or a log shows goes through `Plugin::redact`, so a plugin can hide private
//! values (the clipboard shows lengths, not text); typed access (`Runtime::plugin::<T>()`) is raw.
use crate::app::{App, Cx, Env};
use crate::runtime::Runtime;
use crate::ui::Ui;
use serde_json::{json, Map, Value};
use std::any::Any;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Version of the `Plugin` trait and the envelope. A plugin's own `api()` is separate (its wire format).
pub const PLUGIN_API: u32 = 1;
/// Entries kept in the host log.
const LOG_CAP: usize = 200;
/// Entries per plugin shown by `describe()["plugins"]`.
const DESCRIBE_CALLS: usize = 20;
/// Entries shown by the reflex `host` command.
const HOST_SHOWN: usize = 50;
/// How long after a native view stops being drawn the runtime tells the host to destroy it, in ms of
/// the Rust clock. A view that comes back within the window (a re-render, a scroll) is never destroyed,
/// so a fling does not churn views.
pub const NATIVE_DESTROY_MS: u64 = 500;
/// Wire ops of the native-view channel: the same envelope as every other plugin call.
pub const OP_PROPS: &str = "native.props";
pub const OP_CMD: &str = "native.cmd";
pub const OP_DESTROY: &str = "native.destroy";
/// Event names the native half sends back.
pub const EV_EVENT: &str = "native.event";
pub const EV_ERROR: &str = "native.error";
/// Announcements kept for `describe()["announcements"]`.
const ANNOUNCEMENTS_CAP: usize = 20;
/// Polite announcements that may wait for the host at once (queue transport); older ones are dropped.
const POLITE_QUEUE: usize = 3;

/// Appended to a "native half missing" problem.
const ADD_HINT: &str = "Run `rustcanvas plugin add <path|crate|git>` (it wires both halves and regenerates RustCanvasPlugins), then rebuild the app";

/// Pairs a call with its answer. 0 = no answer expected.
pub type Token = u64;

/// App to platform: do `op` in plugin `ns`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginCall {
    pub ns: String,
    pub op: String,
    pub token: Token,
    pub json: String,
    pub bytes: Vec<u8>,
}

impl PluginCall {
    /// The arguments as JSON (`Null` if they are not valid JSON).
    pub fn value(&self) -> Value {
        serde_json::from_str(&self.json).unwrap_or(Value::Null)
    }

    // ---- native views (`native.props` / `native.cmd` / `native.destroy`) --------------------------

    /// The native view this call is about (the `id` of the `ui.native` / `ui.widget` that placed it).
    pub fn id(&self) -> String {
        self.value()["id"].as_str().unwrap_or_default().to_string()
    }

    /// The properties the view should show (`native.props`): a map's center, a video's url.
    pub fn props(&self) -> Value {
        self.value()["props"].clone()
    }

    /// The view kind (`native.props`), e.g. `"map"`; equal to `Widget::KIND`.
    pub fn kind(&self) -> String {
        self.value()["kind"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    /// The command of a `native.cmd`: `"fit"`, `"seek"`, `"play"`.
    pub fn cmd(&self) -> String {
        self.value()["name"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    /// The whole payload of a `native.cmd` (the fields beside `id` and `name`).
    pub fn cmd_args(&self) -> Value {
        self.value()
    }
}

/// Platform to app: something happened in plugin `ns`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginEvent {
    pub ns: String,
    pub name: String,
    pub json: String,
    pub bytes: Vec<u8>,
}

impl PluginEvent {
    pub fn new(ns: &str, name: &str, value: &Value) -> Self {
        PluginEvent {
            ns: ns.into(),
            name: name.into(),
            json: value.to_string(),
            bytes: Vec::new(),
        }
    }

    /// The answer to a call: json is the value's fields plus `token` (a non-object value becomes `value`).
    pub fn reply(ns: &str, token: Token, value: Value) -> Self {
        let mut o = match value {
            Value::Object(o) => o,
            Value::Null => Map::new(),
            other => Map::from_iter([("value".to_string(), other)]),
        };
        o.insert("token".into(), json!(token));
        PluginEvent::new(ns, "reply", &Value::Object(o))
    }

    /// A call that could not be done.
    pub fn fail(ns: &str, token: Token, error: &str) -> Self {
        PluginEvent::new(ns, "fail", &json!({ "token": token, "error": error }))
    }

    pub fn value(&self) -> Value {
        serde_json::from_str(&self.json).unwrap_or(Value::Null)
    }

    /// The token of a `reply` or `fail` event.
    pub fn token(&self) -> Option<Token> {
        matches!(self.name.as_str(), "reply" | "fail")
            .then(|| self.value()["token"].as_u64())
            .flatten()
    }

    pub fn is_reply(&self) -> bool {
        self.name == "reply"
    }

    pub fn is_fail(&self) -> bool {
        self.name == "fail"
    }

    /// The message of a `fail` event.
    pub fn error(&self) -> Option<String> {
        self.is_fail().then(|| {
            self.value()["error"]
                .as_str()
                .unwrap_or("failed")
                .to_string()
        })
    }

    /// A string field of the json (`ev.str("text")` of a clipboard reply).
    pub fn str(&self, key: &str) -> Option<String> {
        self.value()[key].as_str().map(str::to_string)
    }

    // ---- native views -----------------------------------------------------------------------------

    /// The view a `native.event` came from (`""` for any other event).
    pub fn native_id(&self) -> String {
        self.value()["id"].as_str().unwrap_or_default().to_string()
    }

    /// What happened inside the view (`native.event`'s `event`: `"moved"`, `"tap"`, `"ended"`).
    pub fn native_name(&self) -> String {
        self.value()["event"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    /// The event's payload (`native.event`'s `data`); `Null` when there is none.
    pub fn data(&self) -> Value {
        self.value()["data"].clone()
    }

    /// Is this the runtime's own `native.event` from `view`?
    pub fn is_native(&self, view: &str, event: &str) -> bool {
        self.name == EV_EVENT && self.native_id() == view && self.native_name() == event
    }

    /// The message of a `native.error`.
    pub fn native_error(&self) -> Option<String> {
        (self.name == EV_ERROR).then(|| {
            self.value()["error"]
                .as_str()
                .unwrap_or("the view could not be created")
                .to_string()
        })
    }
}

/// A native half the host has linked: its namespace and wire version (`Runtime::register_native`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NativeDecl {
    pub ns: String,
    pub api: u32,
}

/// What a plugin needs from the platform, checked by `Runtime::register_native`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Requires {
    /// The lowest rustcanvas `PLUGIN_API` this plugin works with.
    pub rustcanvas_api: u32,
    /// A required plugin without a matching native half stops the app on an error screen; an optional one
    /// is only marked `missing` (its calls are dropped and logged).
    pub required: bool,
}

impl Default for Requires {
    fn default() -> Self {
        Requires {
            rustcanvas_api: 1,
            required: true,
        }
    }
}

/// What a plugin's `fake` and `agent` hooks produce: answers and events for the app.
pub struct Fake {
    ns: String,
    out: Vec<PluginEvent>,
}

impl Fake {
    fn new(ns: &str) -> Self {
        Fake {
            ns: ns.into(),
            out: Vec::new(),
        }
    }

    /// Answers a call (ignored for token 0).
    pub fn reply(&mut self, token: Token, value: Value) {
        if token != 0 {
            self.out.push(PluginEvent::reply(&self.ns, token, value));
        }
    }

    /// Fails a call (ignored for token 0).
    pub fn fail(&mut self, token: Token, error: &str) {
        if token != 0 {
            self.out.push(PluginEvent::fail(&self.ns, token, error));
        }
    }

    /// An event the platform sends on its own (battery level changed, app went to background).
    pub fn emit(&mut self, name: &str, value: Value) {
        self.out.push(PluginEvent::new(&self.ns, name, &value));
    }

    pub fn emit_bytes(&mut self, name: &str, value: Value, bytes: Vec<u8>) {
        let mut ev = PluginEvent::new(&self.ns, name, &value);
        ev.bytes = bytes;
        self.out.push(ev);
    }

    // ---- native views -----------------------------------------------------------------------------

    /// Answers a `native.props` call: the fake native half "created" the view and reports what it
    /// shows. The default widget fake does this much (`Plugin::fake` for a kind in `widgets()`).
    pub fn native_ready(&mut self, call: &PluginCall, state: Value) {
        let id = call.id();
        self.reply(call.token, json!({ "id": id, "state": state }));
    }

    /// A `native.event` from the view `view` (a fake map panning, a fake video reporting progress).
    pub fn emit_native(&mut self, view: &str, event: &str, data: Value) {
        self.push_native(view, event, data, Vec::new());
    }

    /// A `native.error`: the view could not be created or updated (the placeholder stays on screen).
    /// The error rides in the event's own fields, next to `id`, so `PluginEvent::native_error` reads it
    /// without unwrapping `data`.
    pub fn native_failed(&mut self, view: &str, error: &str) {
        self.out.push(PluginEvent::new(
            &self.ns,
            EV_ERROR,
            &json!({ "id": view, "event": "error", "error": error }),
        ));
    }

    fn push_native(&mut self, view: &str, event: &str, data: Value, bytes: Vec<u8>) {
        let mut ev = PluginEvent::new(
            &self.ns,
            EV_EVENT,
            &json!({ "id": view, "event": event, "data": data }),
        );
        ev.bytes = bytes;
        self.out.push(ev);
    }
}

/// Runs a plugin's `fake` for a native-view call, filling in the default answer for a view kind the
/// plugin declares: a plugin that lists a kind in `widgets()` but does not match on `native.props`
/// still gets a created view (its state is the props it was given) instead of a hanging call.
fn run_fake(p: &mut Box<dyn Plugin>, call: &PluginCall, fx: &mut Fake) {
    p.fake(call, fx);
    if call.op == OP_PROPS && fx.out.is_empty() {
        // Nothing answered it: the view is "created" with the props as its state.
        let (id, props) = (call.id(), call.props());
        fx.reply(call.token, json!({ "id": id, "state": props }));
    }
}

/// One plugin's Rust half. The native half (Swift / Kotlin) lives in the hosts; `fake` stands in for
/// it wherever there is no host (tests, the reflex CLI).
pub trait Plugin: Send + 'static {
    /// Namespace, the first word of every call and event ("clipboard").
    fn ns(&self) -> &'static str;

    /// Wire version, equal on the Rust and the native half. Bump it when ops or json change.
    fn api(&self) -> u32 {
        1
    }

    /// Version and presence rules, checked at the host's startup handshake. Default: any rustcanvas, required.
    fn requires(&self) -> Requires {
        Requires::default()
    }

    /// Runs once when the runtime is created.
    fn start(&mut self, _env: &Env) {}

    /// Runs when the runtime is dropped.
    fn stop(&mut self) {}

    /// The view kinds this plugin provides a native half for ("map", "video"). Empty (the default) for
    /// a plugin that has no view. The runtime sends `native.*` calls for a slot of one of these kinds
    /// only, and `describe()["natives"]` marks a slot of any other kind `"unknown"`.
    fn widgets(&self) -> &'static [&'static str] {
        &[]
    }

    /// The headless native half: look at the call and `fx.reply` / `fx.fail` / `fx.emit`. Never answering
    /// leaves the call pending (answer it from the reflex CLI with `host reply <token>`).
    fn fake(&mut self, _call: &PluginCall, _fx: &mut Fake) {}

    /// Sees every event of this namespace just before the app does (keep plugin state here).
    fn on_event(&mut self, _ev: &PluginEvent) {}

    /// Shows in `describe()["plugins"]`.
    fn state(&self) -> Value {
        Value::Null
    }

    /// Reflex `plugin <ns> <op> [json]`: simulate the platform. The default sends an event named `op`
    /// carrying `args`; override it to inspect or to do something smarter.
    fn agent(&mut self, op: &str, args: &Value, fx: &mut Fake) -> Value {
        fx.emit(op, args.clone());
        json!({ "emitted": op })
    }

    /// Hides private values from `describe()` and the host log. `name` is the call's op or the event's
    /// name, `json` its arguments; return what may be shown.
    fn redact(&self, _name: &str, json: &Value) -> Value {
        json.clone()
    }

    /// `fn as_any(&mut self) -> &mut dyn Any { self }`
    fn as_any(&mut self) -> &mut dyn Any;
}

/// The plugins an app uses. Return it from `App::plugins()`:
/// `Plugins::builtin().with(rustcanvas_battery::Battery::new())`.
pub struct Plugins {
    list: Vec<Box<dyn Plugin>>,
}

impl Default for Plugins {
    fn default() -> Self {
        Plugins::builtin()
    }
}

impl Plugins {
    /// No plugins at all (calls to any namespace are dropped).
    pub fn none() -> Self {
        Plugins { list: Vec::new() }
    }

    /// `haptics`, `clipboard`, `a11y`, `open_url`, `share`, `lifecycle`.
    pub fn builtin() -> Self {
        Plugins::none()
            .with(Haptics::default())
            .with(Clipboard::default())
            .with(A11y::default())
            .with(OpenUrl::default())
            .with(Share::default())
            .with(Lifecycle::new())
    }

    /// Adds a plugin; one with the same namespace is replaced (an app can swap a built-in).
    pub fn with(mut self, plugin: impl Plugin) -> Self {
        self.list.retain(|p| p.ns() != plugin.ns());
        self.list.push(Box::new(plugin));
        self
    }

    fn find(&mut self, ns: &str) -> Option<&mut Box<dyn Plugin>> {
        self.list.iter_mut().find(|p| p.ns() == ns)
    }

    fn get(&self, ns: &str) -> Option<&dyn Plugin> {
        self.list.iter().find(|p| p.ns() == ns).map(|p| p.as_ref())
    }

    fn names(&self) -> Vec<&'static str> {
        self.list.iter().map(|p| p.ns()).collect()
    }

    /// Does a plugin `ns` exist and declare `kind` as one of its view kinds? Used before a
    /// `native.props` call is queued: a slot whose namespace or kind is not provided is a wiring
    /// mistake (reported by `describe()["natives"]`), not something to ask a host about.
    pub(crate) fn provides(&self, ns: &str, kind: &str) -> bool {
        self.get(ns).is_some_and(|p| p.widgets().contains(&kind))
    }

    /// The view kinds of the plugin `ns` (empty when there is no such plugin).
    pub(crate) fn widget_kinds(&self, ns: &str) -> &'static [&'static str] {
        self.get(ns).map(|p| p.widgets()).unwrap_or(&[])
    }
}

// ---- Cx: how an app makes calls -------------------------------------------------------------------

/// A plugin as seen from `Cx`: `cx.plugin("battery").call("level", json!({}))`.
pub struct PluginHandle<'a> {
    cx: &'a mut Cx,
    ns: &'a str,
}

impl PluginHandle<'_> {
    /// A call that wants an answer: returns its token; the answer arrives in `App::on_host` as a `reply`
    /// (or `fail`) event carrying it.
    pub fn call(self, op: &str, args: Value) -> Token {
        self.call_bytes(op, args, Vec::new())
    }

    pub fn call_bytes(self, op: &str, args: Value, bytes: Vec<u8>) -> Token {
        self.cx.next_token += 1;
        let token = self.cx.next_token;
        self.push(op, args, token, bytes);
        token
    }

    /// A call that wants no answer (a haptic, a copy).
    pub fn notify(self, op: &str, args: Value) {
        self.push(op, args, 0, Vec::new());
    }

    fn push(self, op: &str, args: Value, token: Token, bytes: Vec<u8>) {
        self.cx.calls.push(PluginCall {
            ns: self.ns.into(),
            op: op.into(),
            token,
            json: args.to_string(),
            bytes,
        });
    }
}

impl Cx {
    pub fn plugin<'a>(&'a mut self, ns: &'a str) -> PluginHandle<'a> {
        PluginHandle { cx: self, ns }
    }

    /// A short physical tap.
    pub fn haptic(&mut self, kind: Haptic) {
        self.plugin("haptics")
            .notify("play", json!({ "kind": kind.name() }));
    }

    /// Puts text on the system clipboard.
    pub fn copy(&mut self, text: &str) {
        self.plugin("clipboard")
            .notify("copy", json!({ "text": text }));
    }

    /// Asks for the clipboard text. The answer is a `clipboard` `reply` event with `text` (null when empty).
    pub fn paste(&mut self) -> Token {
        self.plugin("clipboard").call("paste", json!({}))
    }

    /// Has the screen reader say `text` (VoiceOver / TalkBack) once it is done with what it is saying.
    /// At most 3 polite announcements wait for the host; the oldest are dropped, and a repeat of one that
    /// still waits is ignored. Hosts say nothing when no screen reader runs.
    pub fn announce(&mut self, text: &str) {
        self.plugin("a11y")
            .notify("announce", json!({ "text": text, "priority": "polite" }));
    }

    /// `announce` that interrupts the screen reader (an error, something time-critical).
    pub fn announce_assertive(&mut self, text: &str) {
        self.plugin("a11y")
            .notify("announce", json!({ "text": text, "priority": "assertive" }));
    }

    /// Opens a link in the system handler.
    pub fn open_url(&mut self, url: &str) {
        self.plugin("open_url")
            .notify("open", json!({ "url": url }));
    }

    /// Opens the system share sheet with some text.
    pub fn share(&mut self, text: &str) {
        self.plugin("share")
            .notify("share", json!({ "text": text }));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Haptic {
    Selection,
    Light,
    Medium,
    Heavy,
    Success,
    Warning,
    Error,
}

impl Haptic {
    pub const ALL: [Haptic; 7] = [
        Haptic::Selection,
        Haptic::Light,
        Haptic::Medium,
        Haptic::Heavy,
        Haptic::Success,
        Haptic::Warning,
        Haptic::Error,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Haptic::Selection => "Selection",
            Haptic::Light => "Light",
            Haptic::Medium => "Medium",
            Haptic::Heavy => "Heavy",
            Haptic::Success => "Success",
            Haptic::Warning => "Warning",
            Haptic::Error => "Error",
        }
    }

    pub fn parse(s: &str) -> Option<Haptic> {
        Haptic::ALL
            .into_iter()
            .find(|h| h.name().eq_ignore_ascii_case(s))
    }
}

// ---- Transport and log ----------------------------------------------------------------------------

/// How the envelope moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    /// Each plugin's `fake` answers in-process (`Runtime::new`, tests, reflex).
    Headless,
    /// Calls wait for `Runtime::take_calls`; the host answers with `Runtime::deliver`.
    Queue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogDir {
    /// App to platform.
    Call,
    /// Platform to app.
    Event,
}

/// One line of the host log.
#[derive(Clone, Debug, PartialEq)]
pub struct LogEntry {
    pub seq: u64,
    /// Rust clock, ms.
    pub at: u64,
    pub dir: LogDir,
    pub ns: String,
    /// The call's op or the event's name.
    pub name: String,
    pub token: Token,
    pub json: Value,
    /// A call nobody could take (no such plugin).
    pub dropped: bool,
}

type Waker = Arc<dyn Fn() + Send + Sync>;

/// The way in for the app's own threads (`Env::mailbox`): `post` works from any thread, never waits for a
/// frame, and wakes the host so the screen is redrawn even when nothing else happens. Cloning is cheap and every
/// clone posts to the same app.
#[derive(Clone, Default)]
pub struct Mailbox(Arc<MailboxInner>);

#[derive(Default)]
struct MailboxInner {
    events: Mutex<Vec<PluginEvent>>,
    waker: Mutex<Option<Waker>>,
}

impl Mailbox {
    /// Sends `event` to `App::on_host` (pick an `ns` no plugin uses). A burst posted before the next frame wakes the host once.
    pub fn post(&self, event: PluginEvent) {
        let first = {
            let mut events = self.0.events.lock().unwrap();
            events.push(event);
            events.len() == 1
        };
        if first {
            self.wake();
        }
    }

    /// What wakes the host. It runs on the posting thread, so it must only hand over to the host's main thread.
    pub(crate) fn set_waker(&self, waker: Waker) {
        *self.0.waker.lock().unwrap() = Some(waker);
        // Posted before the host was listening.
        if !self.is_empty() {
            self.wake();
        }
    }

    /// Runs the waker with no lock held: it may call back into the runtime.
    fn wake(&self) {
        let waker = self.0.waker.lock().unwrap().clone();
        if let Some(wake) = waker {
            wake();
        }
    }

    fn is_empty(&self) -> bool {
        self.0.events.lock().unwrap().is_empty()
    }

    fn take(&self) -> Vec<PluginEvent> {
        std::mem::take(&mut *self.0.events.lock().unwrap())
    }
}

pub(crate) struct Host {
    pub(crate) plugins: Plugins,
    /// Events the app's own threads posted, moved to `inbox` at the next `frame()`.
    mailbox: Mailbox,
    transport: Transport,
    log: Vec<LogEntry>,
    seq: u64,
    /// Events waiting for the next `frame()`.
    inbox: Vec<PluginEvent>,
    /// Calls waiting for the host (queue transport).
    outbox: Vec<PluginCall>,
    /// Calls with a token that has not been answered yet.
    pending: BTreeMap<Token, (String, String)>,
    /// Headless calls the agent holds back (`host hold on`).
    held: Vec<PluginCall>,
    hold: bool,
    pub(crate) next_token: Token,
    /// The native halves the host declared (`register_native`); `None` until it does.
    native: Option<BTreeMap<String, u32>>,
    /// Plugins whose native half is unusable (missing, wrong `api`, rustcanvas too old), with the reason.
    disabled: BTreeMap<String, String>,
    /// Problems with required plugins: when any, the runtime draws the error screen instead of the app.
    blocking: Vec<String>,
    /// Announcements made so far (last `ANNOUNCEMENTS_CAP`): Rust-clock time, text, priority.
    announcements: Vec<(u64, String, String)>,
}

impl Host {
    pub(crate) fn new<A: App>(env: &Env) -> Self {
        let mut plugins = A::plugins();
        for p in plugins.list.iter_mut() {
            p.start(env);
        }
        Host {
            plugins,
            mailbox: env.mailbox.clone(),
            transport: Transport::Headless,
            log: Vec::new(),
            seq: 0,
            inbox: Vec::new(),
            outbox: Vec::new(),
            pending: BTreeMap::new(),
            held: Vec::new(),
            hold: false,
            next_token: 0,
            native: None,
            disabled: BTreeMap::new(),
            blocking: Vec::new(),
            announcements: Vec::new(),
        }
    }

    /// The host has work: events wait for the next frame, or (queue transport) calls wait for `take_calls`.
    pub(crate) fn has_events(&self) -> bool {
        !self.inbox.is_empty()
            || !self.mailbox.is_empty()
            || (self.transport == Transport::Queue && !self.outbox.is_empty())
    }

    /// The problems that replace the app with the error screen (empty = run the app).
    pub(crate) fn blocking(&self) -> &[String] {
        &self.blocking
    }

    // Private log helper: its 8 fields are the log entry itself; a params struct would only restate LogEntry.
    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        at: u64,
        dir: LogDir,
        ns: &str,
        name: &str,
        token: Token,
        json: Value,
        dropped: bool,
    ) {
        self.seq += 1;
        self.log.push(LogEntry {
            seq: self.seq,
            at,
            dir,
            ns: ns.into(),
            name: name.into(),
            token,
            json,
            dropped,
        });
        if self.log.len() > LOG_CAP {
            self.log.remove(0);
        }
    }

    /// The entry as an agent may see it.
    fn shown(&self, e: &LogEntry) -> LogEntry {
        let json = match self.plugins.get(&e.ns) {
            Some(p) => p.redact(&e.name, &e.json),
            None => e.json.clone(),
        };
        LogEntry { json, ..e.clone() }
    }

    fn entry_json(&self, e: &LogEntry, with_ns: bool) -> Value {
        let s = self.shown(e);
        let mut v = json!({ "seq": s.seq, "t": s.at, "dir": if s.dir == LogDir::Call { "call" } else { "event" }, "name": s.name, "json": s.json });
        if with_ns {
            v["ns"] = json!(s.ns);
        }
        if s.token != 0 {
            v["token"] = json!(s.token);
        }
        if s.dropped {
            v["dropped"] = json!(true);
        }
        v
    }

    /// Remembers an announcement for `describe()["announcements"]`.
    fn note_announcement(&mut self, at: u64, call: &PluginCall) {
        let v = call.value();
        let (text, priority) = (
            v["text"].as_str().unwrap_or_default().to_string(),
            v["priority"].as_str().unwrap_or("polite").to_string(),
        );
        self.announcements.push((at, text, priority));
        if self.announcements.len() > ANNOUNCEMENTS_CAP {
            self.announcements.remove(0);
        }
    }

    fn announcements_json(&self) -> Value {
        Value::Array(
            self.announcements
                .iter()
                .map(|(t, text, priority)| json!({ "t": t, "text": text, "priority": priority }))
                .collect(),
        )
    }

    /// Puts a call in the outbox. Polite announcements wait in a queue of at most `POLITE_QUEUE`: a repeat
    /// of one that is already waiting is ignored, and the oldest goes when the queue is full.
    fn queue(&mut self, call: PluginCall) {
        let polite = |c: &PluginCall| {
            c.ns == "a11y"
                && c.op == "announce"
                && c.value()["priority"].as_str().unwrap_or("polite") == "polite"
        };
        if polite(&call) {
            let text = call.value()["text"].clone();
            if self
                .outbox
                .iter()
                .any(|c| polite(c) && c.value()["text"] == text)
            {
                return;
            }
            let waiting: Vec<usize> = (0..self.outbox.len())
                .filter(|&i| polite(&self.outbox[i]))
                .collect();
            if waiting.len() >= POLITE_QUEUE {
                self.outbox.remove(waiting[0]);
            }
        }
        self.outbox.push(call);
    }

    fn tail(&self, n: usize) -> Vec<&LogEntry> {
        self.log.iter().rev().take(n).rev().collect()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        for p in self.plugins.list.iter_mut() {
            p.stop();
        }
    }
}

impl<A: App> Runtime<A> {
    /// Ends an app callback: keeps its animation request and sends the plugin calls it made.
    pub(crate) fn end_cx(&mut self, cx: Cx) {
        self.busy_until = cx.busy_until;
        self.host.next_token = cx.next_token;
        // `Cx::focus_field`, then `Cx::dismiss_keyboard`.
        if let Some(id) = cx.focus {
            self.focus = Some(id);
        }
        if cx.blur {
            self.focus = None;
        }
        for (name, png) in cx.images {
            self.store_image(name, png);
        }
        for (id, req) in cx.scrolls {
            self.request_scroll(&id, req);
        }
        for call in cx.calls {
            self.route_call(call);
        }
    }

    pub(crate) fn route_call(&mut self, call: PluginCall) {
        let (now, value) = (self.now(), call.value());
        let known = self.host.plugins.get(&call.ns).is_some();
        self.host.record(
            now,
            LogDir::Call,
            &call.ns,
            &call.op,
            call.token,
            value,
            !known,
        );
        if known && call.ns == "a11y" && call.op == "announce" {
            self.host.note_announcement(now, &call);
        }
        if !known {
            if call.token != 0 {
                let error = format!(
                    "no plugin '{}' (registered: {})",
                    call.ns,
                    self.host.plugins.names().join(", ")
                );
                self.host
                    .inbox
                    .push(PluginEvent::fail(&call.ns, call.token, &error));
            }
            return;
        }
        if let Some(why) = self.host.disabled.get(&call.ns) {
            // The native half is unusable: log the call as dropped and fail it, so an app that waits is not left hanging.
            if let Some(last) = self.host.log.last_mut() {
                last.dropped = true;
            }
            if call.token != 0 {
                let error = format!("plugin '{}' is unavailable: {why}", call.ns);
                self.host
                    .inbox
                    .push(PluginEvent::fail(&call.ns, call.token, &error));
            }
            return;
        }
        if call.token != 0 {
            self.host
                .pending
                .insert(call.token, (call.ns.clone(), call.op.clone()));
        }
        match self.host.transport {
            Transport::Queue => self.host.queue(call),
            Transport::Headless if self.host.hold => self.host.held.push(call),
            Transport::Headless => self.run_fake(&call),
        }
    }

    fn run_fake(&mut self, call: &PluginCall) {
        let mut fx = Fake::new(&call.ns);
        if let Some(p) = self.host.plugins.find(&call.ns) {
            run_fake(p, call, &mut fx);
        }
        self.host.inbox.extend(fx.out);
    }

    /// Hands the events that arrived since the last frame to the plugins and the app. Events they
    /// cause wait for the next frame (like a real host, where the answer comes later).
    pub(crate) fn deliver_events(&mut self) {
        let posted = self.host.mailbox.take();
        self.host.inbox.extend(posted);
        if self.host.inbox.is_empty() {
            return;
        }
        for ev in std::mem::take(&mut self.host.inbox) {
            let (now, value) = (self.now(), ev.value());
            let token = ev.token().unwrap_or(0);
            self.host
                .record(now, LogDir::Event, &ev.ns, &ev.name, token, value, false);
            self.host.pending.remove(&token);
            if let Some(p) = self.host.plugins.find(&ev.ns) {
                p.on_event(&ev);
            }
            // The answer to a paste the runtime asked for on behalf of a field: it edits the field, the app never sees it.
            if let Some((_, field)) = self.paste_for.clone().filter(|(t, _)| {
                ev.ns == "clipboard"
                    && matches!(ev.name.as_str(), "reply" | "fail")
                    && ev.token() == Some(*t)
            }) {
                self.paste_for = None;
                if let Some(text) = ev.str("text") {
                    self.paste_arrived(&field, &text);
                }
                continue;
            }
            // A view the host could not create: the placeholder stays, `describe()` shows why, and no
            // `native.destroy` is owed for a view that never existed.
            if !ev.ns.is_empty() && ev.name == EV_ERROR {
                let id = ev.native_id().to_string();
                if !id.is_empty() {
                    self.native_dying.remove(&id);
                    let error = ev.value()["error"]
                        .as_str()
                        .unwrap_or("the view could not be created")
                        .to_string();
                    self.native_errors.insert(id.clone(), error);
                    if let Some(v) = self.native_live.get_mut(&id) {
                        v.ok = false;
                    }
                }
            }
            let mut cx = self.cx();
            self.app.on_host(ev, &mut cx);
            self.end_cx(cx);
        }
    }

    // ---- for hosts and tests ----------------------------------------------------------------------

    pub fn transport(&self) -> Transport {
        self.host.transport
    }

    /// Switches how calls move (see `Transport`). A real host sets `Queue` once, at start.
    pub fn set_transport(&mut self, transport: Transport) {
        self.host.transport = transport;
    }

    /// The startup handshake of a real host: the native halves it linked. Switches to the queue transport (a
    /// host is present), then checks each registered plugin: rustcanvas's `PLUGIN_API` against its `requires`,
    /// the native `api` against its own, and that a required one has a native half at all. Returns one
    /// sentence per problem. A problem with a required plugin makes `frame()` draw the error screen
    /// instead of the app (same pixels on every host, text in `describe()["plugin_problems"]`); an
    /// optional plugin is only marked `missing`, and its calls are dropped and logged. Call it before the
    /// first `frame()`; calling it again replaces the previous answer.
    pub fn register_native(&mut self, decls: Vec<NativeDecl>) -> Vec<String> {
        self.host.transport = Transport::Queue;
        let native: BTreeMap<String, u32> = decls.into_iter().map(|d| (d.ns, d.api)).collect();
        let (mut problems, mut blocking, mut disabled) = (Vec::new(), Vec::new(), BTreeMap::new());
        for p in self.host.plugins.list.iter() {
            let (ns, req) = (p.ns(), p.requires());
            let why = if req.rustcanvas_api > PLUGIN_API {
                Some(format!("needs rustcanvas plugin api {}, this rustcanvas has {PLUGIN_API}: upgrade rustcanvas", req.rustcanvas_api))
            } else {
                match native.get(ns) {
                    None => Some(format!("native half missing. {ADD_HINT}")),
                    Some(&n) if n != p.api() => Some(format!(
                        "api mismatch: rust {}, native {n}: update the native half",
                        p.api()
                    )),
                    Some(_) => None,
                }
            };
            if let Some(why) = why {
                let line = format!("plugin '{ns}': {why}");
                if req.required {
                    blocking.push(line.clone());
                    problems.push(line);
                } else {
                    problems.push(format!("{line} (optional: its calls are dropped)"));
                }
                disabled.insert(ns.to_string(), why);
            }
        }
        self.host.native = Some(native);
        self.host.disabled = disabled;
        self.host.blocking = blocking;
        problems
    }

    /// Calls waiting for the host (queue transport): how many `take_calls` would return.
    pub fn pending_calls(&self) -> usize {
        self.host.outbox.len()
    }

    /// Queue transport: every call made since the last take, oldest first. The host runs each one
    /// and answers with `deliver`; one take per burst.
    pub fn take_calls(&mut self) -> Vec<PluginCall> {
        std::mem::take(&mut self.host.outbox)
    }

    /// Events from the native side (answers and spontaneous ones). They reach the app at the next `frame()`.
    pub fn deliver(&mut self, events: Vec<PluginEvent>) {
        self.host.inbox.extend(events);
    }

    /// How `Env::mailbox` wakes this host: `wake` runs on whatever thread posted, and must only ask the host's main
    /// thread to draw a frame (never call the runtime itself). Headless there is none: the next `frame()` picks the events up.
    pub fn set_waker(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        self.host.mailbox.set_waker(Arc::new(wake));
    }

    /// The host log, oldest first, redacted by each plugin (what `describe()` and the reflex `host` show).
    pub fn host_log(&self) -> Vec<LogEntry> {
        self.host.log.iter().map(|e| self.host.shown(e)).collect()
    }

    /// A registered plugin by type, for raw access in tests: `rt.plugin::<Clipboard>().unwrap().text`.
    pub fn plugin<T: Plugin>(&mut self) -> Option<&mut T> {
        self.host
            .plugins
            .list
            .iter_mut()
            .find_map(|p| p.as_any().downcast_mut::<T>())
    }

    /// `describe()["announcements"]`: what Rust asked the screen reader to say, last 20, oldest first
    /// (`t` is the Rust clock in ms).
    pub(crate) fn describe_announcements(&self) -> Value {
        self.host.announcements_json()
    }

    /// `describe()["plugins"]`: one entry per registered plugin.
    pub(crate) fn describe_plugins(&self) -> Value {
        let live = if self.host.transport == Transport::Queue {
            "native"
        } else {
            "fake"
        };
        let list: Vec<Value> = self
            .host
            .plugins
            .list
            .iter()
            .map(|p| {
                let calls: Vec<Value> = self.host.log.iter().filter(|e| e.ns == p.ns()).map(|e| self.host.entry_json(e, false)).collect();
                let calls = calls[calls.len().saturating_sub(DESCRIBE_CALLS)..].to_vec();
                let pending: Vec<Token> = self.host.pending.iter().filter(|(_, (ns, _))| ns == p.ns()).map(|(t, _)| *t).collect();
                let mut v = json!({ "ns": p.ns(), "api": p.api(), "status": live, "state": p.state(), "pending": pending, "calls": calls });
                if let Some(why) = self.host.disabled.get(p.ns()) {
                    v["status"] = json!("missing");
                    v["problem"] = json!(why);
                    v["required"] = json!(p.requires().required);
                }
                v
            })
            .collect();
        Value::Array(list)
    }

    // ---- reflex commands --------------------------------------------------------------------------

    /// `host` | `host reply <token> [json]` | `host fail <token> [message]` | `host hold on|off`.
    pub(crate) fn host_command(&mut self, rest: &str) -> String {
        const USAGE: &str = "usage: host | host reply <token> [json] | host fail <token> [message] | host hold on|off";
        let (sub, tail) = rest
            .trim()
            .split_once(char::is_whitespace)
            .map_or((rest.trim(), ""), |(a, b)| (a, b.trim()));
        match sub {
            "" => {
                self.frame();
                let log: Vec<Value> = self
                    .host
                    .tail(HOST_SHOWN)
                    .into_iter()
                    .map(|e| self.host.entry_json(e, true))
                    .collect();
                let pending: Vec<Value> = self
                    .host
                    .pending
                    .iter()
                    .map(|(t, (ns, op))| json!({ "token": t, "ns": ns, "op": op }))
                    .collect();
                let transport = if self.host.transport == Transport::Queue {
                    "queue"
                } else {
                    "headless"
                };
                json!({ "ok": true, "transport": transport, "hold": self.host.hold, "queued": self.host.outbox.len(), "pending": pending, "log": log, "problems": self.host.blocking }).to_string()
            }
            "reply" | "fail" => {
                let (tok, arg) = tail
                    .split_once(char::is_whitespace)
                    .map_or((tail, ""), |(a, b)| (a, b.trim()));
                let Some(token) = tok.parse::<Token>().ok() else {
                    return json!({ "ok": false, "error": USAGE }).to_string();
                };
                let Some((ns, _)) = self.host.pending.get(&token).cloned() else {
                    let open: Vec<Token> = self.host.pending.keys().copied().collect();
                    return json!({ "ok": false, "error": format!("no pending call with token {token}"), "pending": open }).to_string();
                };
                let ev = if sub == "reply" {
                    let value = if arg.is_empty() {
                        Value::Null
                    } else {
                        match serde_json::from_str(arg) {
                            Ok(v) => v,
                            Err(e) => {
                                return json!({ "ok": false, "error": format!("json: {e}") })
                                    .to_string()
                            }
                        }
                    };
                    PluginEvent::reply(&ns, token, value)
                } else {
                    PluginEvent::fail(&ns, token, if arg.is_empty() { "failed" } else { arg })
                };
                self.host.held.retain(|c| c.token != token);
                self.host.inbox.push(ev);
                self.frame();
                json!({ "ok": true, "token": token, "state": self.app.state() }).to_string()
            }
            "hold" => match tail {
                "on" | "off" => {
                    self.host.hold = tail == "on";
                    if !self.host.hold {
                        for call in std::mem::take(&mut self.host.held) {
                            self.run_fake(&call);
                        }
                        self.frame();
                    }
                    json!({ "ok": true, "hold": self.host.hold, "held": self.host.held.len() })
                        .to_string()
                }
                _ => json!({ "ok": false, "error": USAGE }).to_string(),
            },
            _ => json!({ "ok": false, "error": USAGE }).to_string(),
        }
    }

    /// `plugin <ns> <op> [json]`: plays the platform's part (see `Plugin::agent`).
    pub(crate) fn plugin_command(&mut self, rest: &str) -> String {
        let mut words = rest.trim().splitn(3, char::is_whitespace);
        let (ns, op, args) = (
            words.next().unwrap_or(""),
            words.next().unwrap_or(""),
            words.next().unwrap_or("").trim(),
        );
        if ns.is_empty() || op.is_empty() {
            return json!({ "ok": false, "error": "usage: plugin <ns> <op> [json]", "plugins": self.host.plugins.names() }).to_string();
        }
        let args = if args.is_empty() {
            Value::Null
        } else {
            match serde_json::from_str(args) {
                Ok(v) => v,
                Err(e) => return json!({ "ok": false, "error": format!("json: {e}") }).to_string(),
            }
        };
        let names = self.host.plugins.names();
        let Some(p) = self.host.plugins.find(ns) else {
            return json!({ "ok": false, "error": format!("no plugin '{ns}'"), "plugins": names })
                .to_string();
        };
        let mut fx = Fake::new(ns);
        let result = p.agent(op, &args, &mut fx);
        self.host.inbox.extend(fx.out);
        self.frame();
        let state = self
            .host
            .plugins
            .find(ns)
            .map_or(Value::Null, |p| p.state());
        json!({ "ok": result["ok"] != json!(false), "ns": ns, "op": op, "result": result, "state": state }).to_string()
    }
}

// ---- built-in plugins -----------------------------------------------------------------------------

fn text_of(call: &PluginCall, key: &str) -> Option<String> {
    call.value()[key].as_str().map(str::to_string)
}

/// Unknown op: fail it so an app that waits for an answer is not left hanging.
fn unknown(call: &PluginCall, fx: &mut Fake) {
    fx.fail(call.token, &format!("unknown op '{}'", call.op));
}

/// `haptics`: `play {kind}` (see `Haptic`).
#[derive(Default)]
pub struct Haptics {
    pub played: Vec<Haptic>,
}

impl Plugin for Haptics {
    fn ns(&self) -> &'static str {
        "haptics"
    }
    fn fake(&mut self, call: &PluginCall, fx: &mut Fake) {
        match (
            call.op.as_str(),
            text_of(call, "kind").and_then(|k| Haptic::parse(&k)),
        ) {
            ("play", Some(kind)) => self.played.push(kind),
            ("play", None) => fx.fail(call.token, "unknown haptic kind"),
            _ => unknown(call, fx),
        }
    }
    fn state(&self) -> Value {
        json!({ "last": self.played.last().map(|h| h.name()), "count": self.played.len() })
    }
    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

/// `clipboard`: `copy {text}`, `paste` (reply `{text}`, null when empty). Text is redacted in logs.
#[derive(Default)]
pub struct Clipboard {
    pub text: Option<String>,
}

impl Plugin for Clipboard {
    fn ns(&self) -> &'static str {
        "clipboard"
    }
    fn fake(&mut self, call: &PluginCall, fx: &mut Fake) {
        match call.op.as_str() {
            "copy" => self.text = text_of(call, "text"),
            "paste" => fx.reply(call.token, json!({ "text": self.text })),
            _ => unknown(call, fx),
        }
    }
    fn state(&self) -> Value {
        json!({ "chars": self.text.as_ref().map(|t| t.chars().count()) })
    }
    /// `plugin clipboard set {"text": ".."}`: the user copied something in another app.
    fn agent(&mut self, op: &str, args: &Value, fx: &mut Fake) -> Value {
        match op {
            "set" => {
                self.text = args["text"].as_str().map(str::to_string);
                json!({ "ok": true })
            }
            _ => {
                fx.emit(op, args.clone());
                json!({ "emitted": op })
            }
        }
    }
    fn redact(&self, _name: &str, json: &Value) -> Value {
        hide_text(json)
    }
    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

/// Replaces a `text` field by its length.
fn hide_text(json: &Value) -> Value {
    let mut v = json.clone();
    if let Some(t) = v.get("text").and_then(Value::as_str) {
        v["text"] = json!(format!("<{} chars>", t.chars().count()));
    }
    v
}

/// `a11y`: `announce {text, priority}` (`priority`: `polite` (default) or `assertive`).
#[derive(Default)]
pub struct A11y {
    pub announced: Vec<String>,
    /// The priority of each entry of `announced`.
    pub priorities: Vec<String>,
}

impl Plugin for A11y {
    fn ns(&self) -> &'static str {
        "a11y"
    }
    fn fake(&mut self, call: &PluginCall, fx: &mut Fake) {
        let priority = text_of(call, "priority").unwrap_or_else(|| "polite".into());
        match (call.op.as_str(), text_of(call, "text")) {
            ("announce", Some(_)) if priority != "polite" && priority != "assertive" => {
                fx.fail(call.token, "priority is polite or assertive")
            }
            ("announce", Some(t)) => {
                self.announced.push(t);
                self.priorities.push(priority);
            }
            ("announce", None) => fx.fail(call.token, "announce needs text"),
            _ => unknown(call, fx),
        }
    }
    fn state(&self) -> Value {
        json!({ "last": self.announced.last(), "priority": self.priorities.last(), "count": self.announced.len() })
    }
    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

/// `open_url`: `open {url}`.
#[derive(Default)]
pub struct OpenUrl {
    pub opened: Vec<String>,
}

impl Plugin for OpenUrl {
    fn ns(&self) -> &'static str {
        "open_url"
    }
    fn fake(&mut self, call: &PluginCall, fx: &mut Fake) {
        match (call.op.as_str(), text_of(call, "url")) {
            ("open", Some(u)) => self.opened.push(u),
            ("open", None) => fx.fail(call.token, "open needs url"),
            _ => unknown(call, fx),
        }
    }
    fn state(&self) -> Value {
        json!({ "last": self.opened.last(), "count": self.opened.len() })
    }
    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

/// `share`: `share {text}`. Text is redacted in logs.
#[derive(Default)]
pub struct Share {
    pub shared: Vec<String>,
}

impl Plugin for Share {
    fn ns(&self) -> &'static str {
        "share"
    }
    fn fake(&mut self, call: &PluginCall, fx: &mut Fake) {
        match (call.op.as_str(), text_of(call, "text")) {
            ("share", Some(t)) => self.shared.push(t),
            ("share", None) => fx.fail(call.token, "share needs text"),
            _ => unknown(call, fx),
        }
    }
    fn state(&self) -> Value {
        json!({ "count": self.shared.len() })
    }
    fn redact(&self, _name: &str, json: &Value) -> Value {
        hide_text(json)
    }
    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

/// `lifecycle`: events `Foreground`, `Background` and `Url {url}` (a deep link). Nothing to call.
/// Try them headless with `plugin lifecycle Background`.
pub struct Lifecycle {
    pub foreground: bool,
    /// The last deep link.
    pub url: Option<String>,
}

impl Lifecycle {
    pub fn new() -> Self {
        Lifecycle {
            foreground: true,
            url: None,
        }
    }
}

impl Default for Lifecycle {
    fn default() -> Self {
        Lifecycle::new()
    }
}

impl Plugin for Lifecycle {
    fn ns(&self) -> &'static str {
        "lifecycle"
    }
    fn fake(&mut self, call: &PluginCall, fx: &mut Fake) {
        unknown(call, fx);
    }
    fn on_event(&mut self, ev: &PluginEvent) {
        match ev.name.as_str() {
            "Foreground" => self.foreground = true,
            "Background" => self.foreground = false,
            "Url" => self.url = ev.str("url"),
            _ => {}
        }
    }
    fn state(&self) -> Value {
        json!({ "foreground": self.foreground, "url": self.url })
    }
    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

// ---- the error screen -------------------------------------------------------------------------------

/// Drawn instead of the app while a required plugin has no usable native half (see `register_native`).
pub(crate) fn draw_error_screen<A: Clone + PartialEq>(ui: &mut Ui<A>, problems: &[String]) {
    let (text, muted, danger) = (ui.theme.text, ui.theme.muted, ui.theme.danger);
    let area = ui.safe.inset(20.0);
    let mut y = area.y + 16.0;
    ui.text(
        "Plugin setup problem",
        crate::geom::Rect::new(area.x, y, area.w, 32.0),
        24.0,
        true,
        danger,
        crate::draw::TextAlign::Left,
    );
    y += 40.0;
    for p in problems {
        y += ui.paragraph(
            p,
            crate::geom::Rect::new(area.x, y, area.w, 400.0),
            16.0,
            text,
        ) + 12.0;
    }
    ui.paragraph(
        "The app cannot run until each native half is linked in the host.",
        crate::geom::Rect::new(area.x, y + 4.0, area.w, 120.0),
        14.0,
        muted,
    );
}

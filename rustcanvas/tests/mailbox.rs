//! `Env::mailbox`: a thread of the app (a socket) sends events, the host is woken, the app sees them at the next frame.
use rustcanvas::{App, Cx, Env, Insets, Mailbox, PluginEvent, Rect, Runtime, Ui};
use serde_json::json;
use std::sync::mpsc;
use std::time::Duration;

struct Feed {
    mailbox: Mailbox,
    seen: Vec<String>,
}

impl App for Feed {
    type Action = ();
    fn new(env: &Env) -> Self {
        Feed {
            mailbox: env.mailbox.clone(),
            seen: Vec::new(),
        }
    }
    fn view(&self, ui: &mut Ui<()>) {
        ui.label(
            &self.seen.join(","),
            Rect::new(16.0, 80.0, 300.0, 24.0),
            16.0,
            false,
        );
    }
    fn update(&mut self, _: (), _: &mut Cx) {}
    fn action_id(_: &()) -> String {
        "None".into()
    }
    fn parse_action(_: &str) -> Option<()> {
        None
    }
    fn on_host(&mut self, ev: PluginEvent, _: &mut Cx) -> bool {
        self.seen.push(ev.str("text").unwrap_or_default());
        true
    }
}

fn message(text: &str) -> PluginEvent {
    PluginEvent::new("socket", "message", &json!({ "text": text }))
}

fn app() -> Runtime<Feed> {
    let mut rt = Runtime::<Feed>::new("");
    rt.resize(393.0, 852.0, Insets::default());
    rt.frame();
    rt
}

#[test]
fn a_message_from_a_thread_wakes_the_host_and_is_on_screen_in_the_next_frame() {
    let mut rt = app();
    let (woken, wakes) = mpsc::channel();
    rt.set_waker(move || woken.send(std::thread::current().id()).unwrap());
    assert!(!rt.wants_frame(), "at rest");

    let mailbox = rt.app.mailbox.clone();
    let socket = std::thread::spawn(move || {
        mailbox.post(message("one"));
        mailbox.post(message("two"));
    });
    let id = socket.thread().id();
    socket.join().unwrap();

    assert_eq!(wakes.recv_timeout(Duration::from_secs(5)), Ok(id));
    assert!(wakes.try_recv().is_err(), "one wake for a burst");
    assert!(
        rt.wants_frame(),
        "a host that asks instead of listening hears it too"
    );
    let texts = rt.describe();
    assert!(texts.contains("one,two"), "{texts}");
    assert!(!rt.wants_frame());

    rt.app.mailbox.post(message("three"));
    assert!(
        wakes.try_recv().is_ok(),
        "awake again after a frame took the burst"
    );
}

#[test]
fn what_was_posted_before_the_host_listened_wakes_it_as_soon_as_it_does() {
    let mut rt = app();
    rt.app.mailbox.post(message("early"));
    let (woken, wakes) = mpsc::channel();
    rt.set_waker(move || woken.send(()).unwrap());
    assert!(wakes.try_recv().is_ok());
    rt.frame();
    assert_eq!(rt.app.seen, ["early"]);
}

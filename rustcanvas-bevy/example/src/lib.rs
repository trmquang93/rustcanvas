//! A rustcanvas app with one Bevy slot: a spinning cube with the UI around it (title, counters, buttons).
//!
//! * The slot is `BevyView` (`Touch::Pass`), with a `ui.hit` over it: a tap inside it is `Action::Poke`.
//! * `Faster` / `Reset` change the spin speed: a prop of the view (device) and of the headless mirror (`BevyWorld`).
//! * `Step` advances the mirror one second of OUR clock (60 frames), so an agent sees `state.bevy.entities` move without a device.
//! * On a device the native half reports `frames` every 30 rendered frames; the app advances the mirror by the same count.
//!
//! Headless: `cargo run -q -p bevy_scene --bin bevy_scene-reflex -- -c "ls; do Step; ls"`.
use rustcanvas::{App, ButtonKind, Cx, Env, Plugins, PluginEvent, Rect, Stack, Ui};
use rustcanvas_bevy::{BevyEvent, BevyPlugin, BevyView, BevyWorld, FRAME_NS};
use serde_json::{json, Value};

pub mod scene;
pub use scene::CubeScene;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// A tap inside the slot (arrives through the canvas because the slot is `Touch::Pass`).
    Poke,
    Faster,
    Reset,
    /// One second of the mirror's clock (60 frames).
    Step,
}

pub struct CubeApp {
    pub speed: f32,
    pub pokes: u32,
    /// Frames the native half says Bevy rendered (event native -> Rust).
    pub frames: u64,
    /// Did the native half say the surface exists?
    pub ready: bool,
    /// Headless mirror: what `describe()` shows of the scene.
    pub world: BevyWorld<CubeScene>,
    /// Device frames already applied to the mirror.
    synced: u64,
}

impl CubeApp {
    fn props(&self) -> Value {
        json!({ "speed": self.speed })
    }

    fn resync(&mut self) {
        let p = self.props();
        self.world.sync(&p);
    }
}

impl App for CubeApp {
    type Action = Action;

    fn new(_: &Env) -> Self {
        let mut a = CubeApp {
            speed: 1.0,
            pokes: 0,
            frames: 0,
            ready: false,
            world: BevyWorld::new(),
            synced: 0,
        };
        a.resync();
        a
    }

    fn view(&self, ui: &mut Ui<Action>) {
        let area = ui.safe.inset(16.0);
        let landscape = area.w > area.h;
        // Slot and panel: side by side in landscape, stacked in portrait.
        let (slot, panel) = if landscape {
            let w = (area.w * 0.55).floor();
            (Rect::new(area.x, area.y, w, area.h), Rect::new(area.x + w + 16.0, area.y, area.w - w - 16.0, area.h))
        } else {
            let h = (area.h * 0.5).floor().min(area.w + 40.0);
            (Rect::new(area.x, area.y + 40.0, area.w, h), Rect::new(area.x, area.y + 40.0 + h + 12.0, area.w, area.h - 52.0 - h))
        };
        if !landscape {
            ui.label("Bevy in a rustcanvas slot", Rect::new(area.x, area.y, area.w, 32.0), 22.0, true);
        }
        ui.widget(&BevyView::new("scene").props(self.props()).named("Bevy cube"), slot);
        // A tap anywhere inside the slot reaches Rust (Touch::Pass).
        ui.hit(slot, Action::Poke);

        let mut rows = Stack::new(panel);
        if landscape {
            ui.label("Bevy in a rustcanvas slot", rows.row(56.0), 20.0, true);
        }
        ui.label(&format!("speed {:.1} rad/s", self.speed), rows.row(24.0), 16.0, false);
        ui.label(&format!("taps in slot: {}", self.pokes), rows.row(26.0), 18.0, true);
        ui.label(&format!("bevy frames reported: {}", self.frames), rows.row(24.0), 16.0, false);
        rows.gap(8.0);
        if landscape {
            ui.button(rows.row(44.0), "Faster", ButtonKind::Primary, Action::Faster);
            rows.gap(8.0);
            ui.button(rows.row(44.0), "Reset", ButtonKind::Secondary, Action::Reset);
            rows.gap(8.0);
            ui.button(rows.row(44.0), "Step", ButtonKind::Secondary, Action::Step);
        } else {
            let row = rows.row(44.0);
            let cols = row.columns(3, 8.0);
            ui.button(cols[0], "Faster", ButtonKind::Primary, Action::Faster);
            ui.button(cols[1], "Reset", ButtonKind::Secondary, Action::Reset);
            ui.button(cols[2], "Step", ButtonKind::Secondary, Action::Step);
        }
    }

    fn update(&mut self, a: Action, _cx: &mut Cx) {
        match a {
            Action::Poke => self.pokes += 1,
            Action::Faster => {
                self.speed += 1.0;
                self.resync();
            }
            Action::Reset => {
                self.speed = 1.0;
                self.pokes = 0;
                self.resync();
            }
            Action::Step => self.world.step_frames(60, FRAME_NS),
        }
    }

    fn on_host(&mut self, ev: PluginEvent, _cx: &mut Cx) -> bool {
        match BevyEvent::parse(&ev) {
            Some(BevyEvent::Frames { n, .. }) => {
                // The device clock's frames, applied to the mirror as fixed steps (a late event steps at most 10 s).
                let behind = n.saturating_sub(self.synced).min(600);
                self.world.step_frames(behind as u32, FRAME_NS);
                self.synced = n;
                self.frames = n;
                true
            }
            Some(BevyEvent::Ready { .. }) => {
                self.ready = true;
                true
            }
            Some(BevyEvent::Lost { .. }) => {
                self.ready = false;
                true
            }
            None => false,
        }
    }

    fn plugins() -> Plugins {
        Plugins::builtin().with(BevyPlugin::default())
        // rustcanvas:plugins
    }

    fn action_id(a: &Action) -> String {
        format!("{a:?}")
    }

    fn parse_action(id: &str) -> Option<Action> {
        Some(match id.trim().to_lowercase().as_str() {
            "poke" => Action::Poke,
            "faster" => Action::Faster,
            "reset" => Action::Reset,
            "step" => Action::Step,
            _ => return None,
        })
    }

    fn state(&self) -> Value {
        json!({
            "speed": self.speed,
            "pokes": self.pokes,
            "frames": self.frames,
            "ready": self.ready,
            "bevy": self.world.to_json(),
        })
    }
}

rustcanvas::host!(CubeApp);
rustcanvas_bevy::ffi!(CubeScene);

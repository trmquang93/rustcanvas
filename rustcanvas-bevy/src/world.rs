//! The scene contract and the deterministic headless driver.
//!
//! A [`Scene`] is the one place a game writes Bevy code: components, systems, the entities to spawn, how `props` from the
//! rustcanvas app land in the world, and what the agent may see of it. The same scene runs three ways:
//!
//! | Driver | Plugins | Where |
//! | --- | --- | --- |
//! | [`BevyWorld`] | `MinimalPlugins` minus the runner: no GPU, no window | the App (describe, tests, reflex) |
//! | `offscreen::Offscreen` | `DefaultPlugins`, render into an image | the verifier |
//! | `surface::Surface` | `DefaultPlugins`, render into the host's view | the device |
//!
//! Time is a number the caller passes (`step(dt_ns)`): `TimeUpdateStrategy::ManualDuration`, no wall clock, no `ScheduleRunnerPlugin`.
use bevy::app::{App as BevyApp, ScheduleRunnerPlugin};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use serde_json::{json, Value};
use std::marker::PhantomData;
use std::time::Duration;

/// One display frame at 60 Hz in nanoseconds: the fixed step tests and the headless mirror use.
pub const FRAME_NS: u64 = 16_666_667;

/// What the agent sees of one entity in `describe()["state"]["bevy"]["entities"]`.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityInfo {
    /// Stable name the scene gives it (`"cube"`).
    pub id: String,
    /// What it is (`"mesh"`, `"light"`, `"camera"`).
    pub kind: String,
    pub pos: [f32; 3],
    /// Rotation as Euler angles in degrees (YXZ order, as Bevy's `EulerRot::YXZ`).
    pub euler_deg: [f32; 3],
}

impl EntityInfo {
    pub fn new(id: &str, kind: &str, t: &Transform) -> Self {
        let (y, x, z) = t.rotation.to_euler(EulerRot::YXZ);
        let r = |v: f32| (v.to_degrees() * 10.0).round() / 10.0;
        EntityInfo {
            id: id.into(),
            kind: kind.into(),
            pos: t.translation.to_array().map(|v| (v * 1000.0).round() / 1000.0),
            euler_deg: [r(x), r(y), r(z)],
        }
    }

    pub fn to_json(&self) -> Value {
        json!({ "id": self.id, "kind": self.kind, "pos": self.pos, "euler_deg": self.euler_deg })
    }
}

/// Your Bevy scene. All functions are associated (no instance): the scene lives in the world.
pub trait Scene: 'static {
    /// Logic: components, resources, systems, the entities to spawn at `Startup`. Must work with no render plugins
    /// (it also runs in [`BevyWorld`]): no `Assets<Mesh>` here, and no non-send resources (`BevyWorld` is `Send`).
    /// Your crate needs `bevy` as a direct dependency (same version) for `#[derive(Component)]` to work.
    fn build(app: &mut BevyApp);

    /// Visuals, only when a renderer exists (device, offscreen): meshes, materials, lights, the camera. Runs after
    /// `build`. Every `Camera` the scene spawns is pointed at the host's surface by the glue; keep it to one.
    fn build_render(_app: &mut BevyApp) {}

    /// How `props` (the rustcanvas app's `BevyView::props`) land in the world: write resources, set components.
    /// Called for every props change, in all drivers. Must be a pure function of the world and `props`.
    fn sync(world: &mut World, props: &Value);

    /// What the agent can see: the interesting entities, in a stable order.
    fn entities(world: &mut World) -> Vec<EntityInfo>;
}

/// The headless world of scene `S`: no GPU, no window. Owned by the rustcanvas `App` as a mirror it can step and describe.
pub struct BevyWorld<S: Scene> {
    app: BevyApp,
    frames: u64,
    snapshot: Vec<EntityInfo>,
    _scene: PhantomData<S>,
}

// SAFETY: `rustcanvas::App` must be `Send` (the UniFFI surface keeps the runtime in a `Mutex`), but Bevy's `App` is not only because it
// stores the runner as `Box<dyn FnOnce(App) -> AppExit>`, which this driver never sets or calls (`MinimalPlugins` minus
// `ScheduleRunnerPlugin`; the world is stepped with `update()`). The world holds no non-send resources: `MinimalPlugins` adds none, and
// `Scene::build` must not add any (documented there). The mutex serialises every access, so moving it between threads is sound.
unsafe impl<S: Scene> Send for BevyWorld<S> {}

impl<S: Scene> BevyWorld<S> {
    pub fn new() -> Self {
        let mut app = BevyApp::new();
        // MinimalPlugins minus the runner: we never call `app.run()`.
        app.add_plugins(
            MinimalPlugins
                .build()
                .disable::<ScheduleRunnerPlugin>()
                .add(TransformPlugin),
        );
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        S::build(&mut app);
        // No runner: finish and clean up by hand (what `app.run()` would have done).
        app.finish();
        app.cleanup();
        let mut w = BevyWorld {
            app,
            frames: 0,
            snapshot: Vec::new(),
            _scene: PhantomData,
        };
        // The first update runs `Startup` and only latches the clock: time stays 0.
        w.app.update();
        w.refresh();
        w
    }

    /// One frame of `dt_ns` nanoseconds of OUR clock. `Time` in the world advances by exactly that.
    pub fn step(&mut self, dt_ns: u64) {
        self.app
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_nanos(
                dt_ns,
            )));
        self.app.update();
        self.frames += 1;
        self.refresh();
    }

    /// `n` frames of `dt_ns` each.
    pub fn step_frames(&mut self, n: u32, dt_ns: u64) {
        for _ in 0..n {
            self.step(dt_ns);
        }
    }

    /// Hands the scene the app's props (see [`Scene::sync`]).
    pub fn sync(&mut self, props: &Value) {
        S::sync(self.app.world_mut(), props);
        self.refresh();
    }

    /// Frames stepped so far.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// The entities the scene exposes, as of the last step or sync.
    pub fn entities(&self) -> &[EntityInfo] {
        &self.snapshot
    }

    /// The same, as the json `describe()["state"]["bevy"]` carries.
    pub fn to_json(&self) -> Value {
        json!({ "frames": self.frames, "entities": self.snapshot.iter().map(EntityInfo::to_json).collect::<Vec<_>>() })
    }

    /// Bevy `Time` as the world sees it: proves it is our clock, not the wall clock.
    pub fn elapsed(&self) -> Duration {
        self.app.world().resource::<Time>().elapsed()
    }

    /// Raw access for tests and scenes' own inspection (transforms as f32 bits, resources).
    pub fn world_mut(&mut self) -> &mut World {
        self.app.world_mut()
    }

    fn refresh(&mut self) {
        self.snapshot = S::entities(self.app.world_mut());
    }
}

impl<S: Scene> Default for BevyWorld<S> {
    fn default() -> Self {
        Self::new()
    }
}

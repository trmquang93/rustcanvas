//! The headless verifier (feature `offscreen`): Bevy renders the scene into an image (no window, no winit) and the
//! pixels are read back. Mirrors Bevy's `externally_driven_headless_renderer` example.
//!
//! Not a runtime path: the readback costs about 7 ms per 780x1688 frame on an M4. It exists so an agent (and `cargo test`)
//! can check what Bevy draws without a simulator: pixels at the slot centre, two clock values give two pictures.
use crate::render::{build_app, retarget};
use crate::world::Scene;
use bevy::{
    app::SubApps,
    asset::RenderAssetUsages,
    prelude::*,
    render::{
        render_resource::{PollType, TextureFormat},
        renderer::RenderDevice,
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    time::TimeUpdateStrategy,
};
use serde_json::Value;
use std::marker::PhantomData;
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

pub struct Offscreen<S: Scene> {
    subs: SubApps,
    target: Handle<Image>,
    rx: mpsc::Receiver<Image>,
    tx: mpsc::Sender<Image>,
    pub width: u32,
    pub height: u32,
    _scene: PhantomData<S>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Timings {
    /// `update()` + wait for the GPU to finish the frame
    pub render: Duration,
    /// extra time to get the pixels into a CPU `Vec<u8>` (copy to buffer, map, extra updates)
    pub readback: Duration,
}

impl<S: Scene> Offscreen<S> {
    /// Panics when there is no GPU adapter (tests catch it and skip: see `tests/offscreen.rs`).
    pub fn new(width: u32, height: u32) -> Self {
        let mut app = build_app::<S>();
        let mut subs = std::mem::take(app.sub_apps_mut());
        let mut img = Image::new_target_texture(width, height, TextureFormat::Rgba8UnormSrgb, None);
        img.asset_usage = RenderAssetUsages::RENDER_WORLD;
        let target = subs
            .main
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .add(img);
        let (tx, rx) = mpsc::channel();
        let mut o = Offscreen {
            subs,
            target,
            rx,
            tx,
            width,
            height,
            _scene: PhantomData,
        };
        o.update(); // runs Startup, spawns the camera
        let rt = o.target.clone().into();
        retarget(o.subs.main.world_mut(), rt).expect("scene has a camera");
        o
    }

    fn update(&mut self) {
        self.subs.update();
        self.subs
            .main
            .world()
            .resource::<RenderDevice>()
            .wgpu_device()
            .poll(PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .unwrap();
    }

    /// Hands the scene the app's props (`Scene::sync`).
    pub fn sync(&mut self, props: &Value) {
        S::sync(self.subs.main.world_mut(), props);
    }

    /// Advances the scene by `dt_ns` of OUR clock (and draws, GPU wait). Returns the time it took.
    pub fn step(&mut self, dt_ns: u64) -> Duration {
        self.set_dt(dt_ns);
        let t0 = Instant::now();
        self.update();
        t0.elapsed()
    }

    /// Steps `n` frames of `dt_ns` (a fixed-step run to a point in time, like the headless mirror).
    pub fn step_frames(&mut self, n: u32, dt_ns: u64) {
        for _ in 0..n {
            self.step(dt_ns);
        }
    }

    fn set_dt(&mut self, dt_ns: u64) {
        self.subs
            .main
            .world_mut()
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_nanos(
                dt_ns,
            )));
    }

    /// Draws the current state (no time passes) and returns RGBA8 pixels, `width*height*4` bytes.
    pub fn render(&mut self) -> (Vec<u8>, Timings) {
        self.set_dt(0);
        let t0 = Instant::now();
        self.update(); // draw, GPU wait
        let render = t0.elapsed();
        // Ask for the readback of what was just drawn, then pump until the pixels arrive.
        let t1 = Instant::now();
        let tx = Mutex::new(self.tx.clone());
        self.subs
            .main
            .world_mut()
            .spawn(Screenshot::image(self.target.clone()))
            .observe(move |c: On<ScreenshotCaptured>| {
                let _ = tx.lock().unwrap().send(c.image.clone());
            });
        let img = loop {
            self.update();
            if let Ok(i) = self.rx.try_recv() {
                break i;
            }
        };
        let readback = t1.elapsed();
        let data = img.data.expect("screenshot has data");
        assert_eq!(data.len(), (self.width * self.height * 4) as usize);
        (data, Timings { render, readback })
    }
}

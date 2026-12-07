//! `BevyWorld` is a pure function of (props, the clock we pass): same inputs give the same f32 bits, the wall clock never leaks in.
//! No GPU. The scene is a swarm of 200 entities from a seeded LCG, so layout is a function of the seed only.
use bevy::app::App as BevyApp;
use bevy::prelude::*;
use rustcanvas_bevy::{BevyWorld, EntityInfo, Scene, FRAME_NS};
use serde_json::{json, Value};
use std::time::Duration;

const DT: u64 = FRAME_NS;

#[derive(Component)]
struct Spin {
    axis: Vec3,
    rate: f32,
}

#[derive(Resource)]
struct Params {
    seed: u64,
    scale: f32,
}

fn lcg(s: &mut u64) -> f32 {
    *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    ((*s >> 40) as f32) / ((1u64 << 24) as f32)
}

fn spawn(mut commands: Commands, p: Res<Params>) {
    let mut s = p.seed;
    for _ in 0..200 {
        let axis = Vec3::new(lcg(&mut s) - 0.5, lcg(&mut s) - 0.5, lcg(&mut s) - 0.5).normalize_or(Vec3::Y);
        let pos = Vec3::new(lcg(&mut s), lcg(&mut s), lcg(&mut s)) * 10.0;
        commands.spawn((Transform::from_translation(pos), Spin { axis, rate: 0.5 + lcg(&mut s) * 3.0 }));
    }
}

fn spin(time: Res<Time>, p: Res<Params>, mut q: Query<(&mut Transform, &Spin)>) {
    let dt = time.delta_secs() * p.scale;
    for (mut t, s) in &mut q {
        t.rotate(Quat::from_axis_angle(s.axis, s.rate * dt));
        t.translation.y += (s.rate * dt).sin() * 0.01;
    }
}

/// The seed is read from the environment of the test, not a prop: a world is built once per seed.
struct Swarm;
static SEED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(42);

impl Scene for Swarm {
    fn build(app: &mut BevyApp) {
        app.insert_resource(Params { seed: SEED.load(std::sync::atomic::Ordering::SeqCst), scale: 1.0 })
            .add_systems(Startup, spawn)
            .add_systems(Update, spin);
    }
    fn sync(world: &mut World, props: &Value) {
        if let Some(s) = props["scale"].as_f64() {
            world.resource_mut::<Params>().scale = s as f32;
        }
    }
    fn entities(world: &mut World) -> Vec<EntityInfo> {
        world.query::<&Transform>().iter(world).take(3).map(|t| EntityInfo::new("e", "mesh", t)).collect()
    }
}

/// Every transform as raw f32 bits, ordered by entity: exact comparison, no epsilon.
fn snapshot(w: &mut BevyWorld<Swarm>) -> Vec<[u32; 7]> {
    let world = w.world_mut();
    let mut q = world.query::<(Entity, &Transform)>();
    let mut v: Vec<(Entity, [u32; 7])> = q
        .iter(world)
        .map(|(e, t)| {
            let r = t.rotation;
            (e, [t.translation.x, t.translation.y, t.translation.z, r.x, r.y, r.z, r.w].map(f32::to_bits))
        })
        .collect();
    v.sort_by_key(|(e, _)| e.to_bits());
    v.into_iter().map(|(_, b)| b).collect()
}

// The seed is process-global: tests that set it run under one lock.
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn run(seed: u64, steps: usize, sleep_us: u64) -> (Vec<[u32; 7]>, Duration) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    SEED.store(seed, std::sync::atomic::Ordering::SeqCst);
    let mut w = BevyWorld::<Swarm>::new();
    for i in 0..steps {
        if i == 100 {
            w.sync(&json!({ "scale": 2.5 })); // an "action" from the Rust App, applied at a fixed step index
        }
        if i == 400 {
            w.sync(&json!({ "scale": 0.0 }));
        }
        if sleep_us > 0 {
            std::thread::sleep(Duration::from_micros(sleep_us)); // wall clock disturbance
        }
        w.step(DT);
    }
    (snapshot(&mut w), w.elapsed())
}

#[test]
fn same_inputs_same_transforms_after_600_steps() {
    let (a, ea) = run(42, 600, 0);
    let (b, eb) = run(42, 600, 0);
    assert_eq!(a.len(), 200);
    assert_eq!(a, b, "transforms differ between two identical runs");
    assert_eq!(ea, eb);
}

#[test]
fn wall_clock_does_not_leak_in() {
    let (a, _) = run(42, 600, 0);
    let (b, _) = run(42, 600, 300); // 300 us sleep per step: very different real time
    assert_eq!(a, b);
}

#[test]
fn time_is_the_injected_clock() {
    let (_, e) = run(7, 600, 0);
    // The constructor's first update runs Startup and only latches the clock; each of the 600 steps adds exactly DT.
    assert_eq!(e, Duration::from_nanos(DT) * 600, "Bevy Time must equal our clock, got {e:?}");
}

#[test]
fn different_seed_differs() {
    let (a, _) = run(1, 50, 0);
    let (b, _) = run(2, 50, 0);
    assert_ne!(a, b);
}

#[test]
fn props_are_inputs_the_scene_obeys() {
    // scale 0 from the start: nothing moves, however long we step.
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    SEED.store(5, std::sync::atomic::Ordering::SeqCst);
    let mut w = BevyWorld::<Swarm>::new();
    let t0 = snapshot(&mut w);
    w.sync(&json!({ "scale": 0.0 }));
    w.step_frames(120, DT);
    assert_eq!(snapshot(&mut w), t0);
    assert_eq!(w.frames(), 120);
    w.sync(&json!({ "scale": 1.0 }));
    w.step_frames(10, DT);
    assert_ne!(snapshot(&mut w), t0);
}

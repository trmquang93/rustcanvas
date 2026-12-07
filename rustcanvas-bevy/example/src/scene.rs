//! The sample Bevy scene: one lit cube that spins around two axes. Props: `{"speed": rad/s}`.
//!
//! The angle is a pure function of the clock the driver passes (`angle += speed * dt`), so the headless mirror
//! (`BevyWorld`), the offscreen verifier and the device surface agree for the same steps.
use bevy::prelude::*;
use bevy::app::App as BevyApp;
use rustcanvas_bevy::{EntityInfo, Scene};
use serde_json::Value;

#[derive(Component)]
pub struct Cube;

/// Spin speed in rad/s: the one prop.
#[derive(Resource)]
pub struct Speed(pub f32);

/// Accumulated spin in radians.
#[derive(Resource, Default)]
pub struct Angle(pub f32);

pub struct CubeScene;

fn spawn_logic(mut commands: Commands) {
    commands.spawn((Cube, Transform::IDENTITY));
}

fn spin(time: Res<Time>, speed: Res<Speed>, mut angle: ResMut<Angle>, mut q: Query<&mut Transform, With<Cube>>) {
    angle.0 += speed.0 * time.delta_secs();
    for mut t in &mut q {
        t.rotation = Quat::from_euler(EulerRot::YXZ, angle.0, angle.0 * 0.5, 0.0);
    }
}

/// Visuals, only when a renderer exists: PostStartup so the cube entity from `Startup` is there.
fn spawn_visuals(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    cube: Query<Entity, With<Cube>>,
) {
    for e in &cube {
        commands.entity(e).insert((
            Mesh3d(meshes.add(Cuboid::new(2.0, 2.0, 2.0))),
            MeshMaterial3d(materials.add(Color::srgb_u8(124, 144, 255))),
        ));
    }
    commands.spawn((PointLight { intensity: 2_000_000.0, ..default() }, Transform::from_xyz(4.0, 6.0, 4.0)));
    commands.spawn((Camera3d::default(), Transform::from_xyz(0.0, 3.0, 8.0).looking_at(Vec3::ZERO, Vec3::Y)));
}

impl Scene for CubeScene {
    fn build(app: &mut BevyApp) {
        app.insert_resource(Speed(1.0))
            .init_resource::<Angle>()
            .add_systems(Startup, spawn_logic)
            .add_systems(Update, spin);
    }

    fn build_render(app: &mut BevyApp) {
        app.add_systems(PostStartup, spawn_visuals);
    }

    fn sync(world: &mut World, props: &Value) {
        if let Some(s) = props["speed"].as_f64() {
            world.insert_resource(Speed(s as f32));
        }
    }

    fn entities(world: &mut World) -> Vec<EntityInfo> {
        let mut q = world.query_filtered::<&Transform, With<Cube>>();
        q.iter(world).map(|t| EntityInfo::new("cube", "mesh", t)).collect()
    }
}

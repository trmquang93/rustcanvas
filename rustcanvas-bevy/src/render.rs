//! The Bevy app with a renderer but no window system: shared by the surface (device) and the offscreen verifier.
use crate::world::Scene;
use bevy::{
    app::App as BevyApp,
    camera::RenderTarget,
    prelude::*,
    render::RenderPlugin,
    time::TimeUpdateStrategy,
    window::ExitCondition,
};
use std::time::Duration;

/// `DefaultPlugins` with no primary window (nobody owns a winit window: the host owns the surface), the scene built
/// with its visuals, and the clock under our control.
pub(crate) fn build_app<S: Scene>() -> BevyApp {
    let mut app = BevyApp::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            // Pipelines compile before the first frame draws: no frames without a cube while a shader builds.
            .set(RenderPlugin {
                synchronous_pipeline_compilation: true,
                ..default()
            }),
    );
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    S::build(&mut app);
    S::build_render(&mut app);
    app.finish();
    app.cleanup();
    app
}

/// Every camera the scene spawned.
pub(crate) fn cameras(world: &mut World) -> Vec<Entity> {
    world
        .query_filtered::<Entity, With<Camera>>()
        .iter(world)
        .collect()
}

/// Points every camera at `target` (the host's window entity or an offscreen image).
pub(crate) fn retarget(world: &mut World, target: RenderTarget) -> Result<(), String> {
    let cams = cameras(world);
    if cams.is_empty() {
        return Err("the scene spawned no Camera (Scene::build_render must)".into());
    }
    for cam in cams {
        world.entity_mut(cam).insert(target.clone());
    }
    Ok(())
}

//! Headless driver: `cargo run -q -p bevy_scene --bin bevy_scene-reflex -- -c "ls; do Step; ls"`
fn main() {
    rustcanvas::cli::run::<bevy_scene::CubeApp>()
}

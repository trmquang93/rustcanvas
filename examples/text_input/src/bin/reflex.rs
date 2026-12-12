//! Headless driver: `cargo run -q -p text_input --bin text_input-reflex -- -c "ls; focus note; type hi; ls"`
fn main() {
    rustcanvas::cli::run::<text_input::TextDemo>()
}

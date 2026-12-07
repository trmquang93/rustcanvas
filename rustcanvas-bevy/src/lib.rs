//! Bevy inside a rustcanvas native slot.
//!
//! ```text
//! App (state of record, rules)            host (Swift / Kotlin)
//!   view():  ui.widget(&BevyView::new("scene").props(json), slot)   --native.props-->  MetalView / SurfaceView in the slot
//!   on_host: BevyView::event(&ev)           <--native.event (ready, frames)--          display link, dt from the host clock
//!   world:   BevyWorld<S> (headless mirror: describe/perform and tests, no GPU)
//! ```
//!
//! * [`BevyView`] / [`BevyPlugin`]: the widget (`widget`), with the headless fake.
//! * [`Scene`] / [`BevyWorld`]: your Bevy scene and the deterministic driver that steps it with a clock *you* pass (`world`).
//! * `surface` (iOS, Android): Bevy renders into the host's view; `ffi!` generates the C ABI the Swift / Kotlin half calls.
//! * [`offscreen::Offscreen`] (feature `offscreen`): headless render and pixel readback, the verifier.
//!
//! Bevy gets state from `props` and time from the host; it never sees a raw touch (the slot is `Touch::Pass`:
//! taps reach the canvas as `Action`s, so `describe` / `perform` stay the one input path).
pub mod widget;
pub mod world;

#[cfg(any(feature = "offscreen", target_os = "ios", target_os = "android"))]
mod render;

#[cfg(feature = "offscreen")]
pub mod offscreen;

#[cfg(any(target_os = "ios", target_os = "android"))]
pub mod surface;

mod ffi;

pub use widget::{BevyEvent, BevyPlugin, BevyView, API, KIND, NS};
pub use world::{BevyWorld, EntityInfo, Scene, FRAME_NS};

#[cfg(target_os = "android")]
#[doc(hidden)]
pub use jni_sys as jni;

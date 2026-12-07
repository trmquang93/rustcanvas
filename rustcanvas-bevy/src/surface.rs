//! Bevy renders into a surface the HOST owns (iOS, Android). No winit: the host hands us a raw window handle and calls `tick`.
//!
//! The route (all public Bevy API, no fork): `WindowPlugin { primary_window: None }`, no `WinitPlugin`, then spawn a
//! `Window` entity carrying a `RawHandleWrapper` built from the host's view, and point every camera at it with
//! `RenderTarget::Window(WindowRef::Entity(e))`. `bevy_render::create_surfaces` then does `create_surface_unsafe(RawHandle)`.
//!
//! **The trap** (cost most of the spike): without winit nobody sends `WindowCreated` / `WindowResized`. Bevy's
//! `camera_system` computes a camera's target size only on those messages, so the camera had no size, 0 views were
//! extracted, and the slot showed only the clear colour, with no error anywhere. `Surface::new` sends `WindowCreated`
//! after retargeting and `resize` sends `WindowResized`. `Surface::diag` counts cameras with a size and extracted views.
use crate::render::{build_app, retarget};
use crate::world::Scene;
use bevy::{
    app::SubApps,
    camera::RenderTarget,
    prelude::*,
    time::TimeUpdateStrategy,
    window::{RawHandleWrapper, WindowRef, WindowResolution, WindowWrapper},
};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    WindowHandle,
};
use serde_json::Value;
use std::{ffi::c_void, marker::PhantomData, ptr::NonNull, time::Duration};

/// The host's native surface: a `UIView` (iOS, backed by a `CAMetalLayer`) or an `ANativeWindow*` (Android).
struct HostSurface(NonNull<c_void>);
// SAFETY: only ever used on the host's main thread (Bevy's `create_surfaces` is a main-thread system on Apple targets).
unsafe impl Send for HostSurface {}
unsafe impl Sync for HostSurface {}

impl HasWindowHandle for HostSurface {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        #[cfg(target_os = "ios")]
        let raw = RawWindowHandle::UiKit(raw_window_handle::UiKitWindowHandle::new(self.0));
        #[cfg(target_os = "android")]
        let raw = RawWindowHandle::AndroidNdk(raw_window_handle::AndroidNdkWindowHandle::new(self.0));
        // SAFETY: the host guarantees the view / window outlives this value (it calls `stop` first).
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}
impl HasDisplayHandle for HostSurface {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        #[cfg(target_os = "ios")]
        let raw = RawDisplayHandle::UiKit(raw_window_handle::UiKitDisplayHandle::new());
        #[cfg(target_os = "android")]
        let raw = RawDisplayHandle::Android(raw_window_handle::AndroidDisplayHandle::new());
        Ok(unsafe { DisplayHandle::borrow_raw(raw) })
    }
}

/// Camera and view counts: the `WindowCreated` trap shows as `sized_cameras: 0` / `extracted_views: 0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Diag {
    pub cameras: usize,
    pub sized_cameras: usize,
    pub extracted_views: usize,
}

pub struct Surface<S: Scene> {
    subs: SubApps,
    window: Entity,
    pub frames: u64,
    _scene: PhantomData<S>,
}

impl<S: Scene> Surface<S> {
    /// # Safety
    /// `view` must be a valid `UIView*` (iOS) / `ANativeWindow*` (Android) that outlives the returned value.
    pub unsafe fn new(view: *mut c_void, w_px: u32, h_px: u32, scale: f32) -> Result<Self, String> {
        let ptr = NonNull::new(view).ok_or("null view")?;
        let mut app = build_app::<S>();
        let mut subs = std::mem::take(app.sub_apps_mut());

        let wrapper = WindowWrapper::new(HostSurface(ptr));
        let raw = RawHandleWrapper::new(&wrapper).map_err(|e| format!("{e:?}"))?;
        let window = subs
            .main
            .world_mut()
            .spawn((
                Window {
                    resolution: WindowResolution::new(w_px, h_px).with_scale_factor_override(scale),
                    ..default()
                },
                raw,
            ))
            .id();
        subs.update(); // Startup: spawns the scene and its camera
        let world = subs.main.world_mut();
        retarget(world, RenderTarget::Window(WindowRef::Entity(window)))?;
        // The trap: nobody else sends this (see the module docs).
        world.write_message(bevy::window::WindowCreated { window });
        // MSAA needs a multisampled target the simulator's Metal does not give every pipeline: off.
        for cam in crate::render::cameras(world) {
            world.entity_mut(cam).insert(Msaa::Off);
        }
        Ok(Surface {
            subs,
            window,
            frames: 0,
            _scene: PhantomData,
        })
    }

    /// The scene's props (`Scene::sync`).
    pub fn set_props(&mut self, props: &Value) {
        S::sync(self.subs.main.world_mut(), props);
    }

    /// One frame. `dt_ns` is the host clock's delta; Bevy's `Time` advances by exactly that.
    pub fn tick(&mut self, dt_ns: u64) {
        self.subs
            .main
            .world_mut()
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_nanos(
                dt_ns,
            )));
        self.subs.update();
        self.frames += 1;
        #[cfg(feature = "diag")]
        if self.frames % 240 == 1 {
            bevy::log::warn!("rustcanvas-bevy diag frame {}: {:?}", self.frames, self.diag());
        }
    }

    pub fn diag(&mut self) -> Diag {
        use bevy::{app::AppLabel, render::{view::ExtractedView, RenderApp}};
        let w = self.subs.main.world_mut();
        let sizes: Vec<bool> = w
            .query::<&Camera>()
            .iter(w)
            .map(|c| c.physical_target_size().is_some())
            .collect();
        let extracted_views = match self.subs.sub_apps.get_mut(&RenderApp.intern()) {
            Some(r) => {
                let rw = r.world_mut();
                rw.query::<&ExtractedView>().iter(rw).count()
            }
            None => 0,
        };
        Diag {
            cameras: sizes.len(),
            sized_cameras: sizes.iter().filter(|s| **s).count(),
            extracted_views,
        }
    }

    pub fn resize(&mut self, w_px: u32, h_px: u32) {
        let window = self.window;
        let world = self.subs.main.world_mut();
        if let Some(mut win) = world.get_mut::<Window>(window) {
            win.resolution.set_physical_resolution(w_px, h_px);
            let (width, height) = (win.resolution.width(), win.resolution.height());
            world.write_message(bevy::window::WindowResized { window, width, height });
        }
    }
}

/// What the C ABI drives (one per process, main thread): the surface, plus the props that arrived before it existed.
pub struct Driver<S: Scene> {
    surface: Option<Surface<S>>,
    props: Value,
}

/// A host frame can be late (backgrounded, a breakpoint): never hand Bevy more than this.
pub const MAX_DT_NS: u64 = 100_000_000;

impl<S: Scene> Driver<S> {
    pub fn new() -> Self {
        Driver {
            surface: None,
            props: Value::Null,
        }
    }

    /// # Safety
    /// See [`Surface::new`].
    pub unsafe fn start(&mut self, view: *mut c_void, w_px: u32, h_px: u32, scale: f32) -> Result<(), String> {
        let mut s = Surface::<S>::new(view, w_px, h_px, scale)?;
        if !self.props.is_null() {
            s.set_props(&self.props);
        }
        self.surface = Some(s);
        Ok(())
    }

    /// `json` is `BevyView::props`; kept for a surface that does not exist yet.
    pub fn set_props(&mut self, json: &str) {
        self.props = serde_json::from_str(json).unwrap_or(Value::Null);
        if let Some(s) = self.surface.as_mut() {
            s.set_props(&self.props);
        }
    }

    /// One frame; returns the frames rendered so far (0 without a surface).
    pub fn tick(&mut self, dt_ns: u64) -> u64 {
        match self.surface.as_mut() {
            Some(s) => {
                s.tick(dt_ns.min(MAX_DT_NS));
                s.frames
            }
            None => 0,
        }
    }

    pub fn resize(&mut self, w_px: u32, h_px: u32) {
        if let Some(s) = self.surface.as_mut() {
            s.resize(w_px, h_px);
        }
    }

    pub fn stop(&mut self) {
        self.surface = None;
    }

    pub fn diag(&mut self) -> Option<Diag> {
        self.surface.as_mut().map(Surface::diag)
    }
}

impl<S: Scene> Default for Driver<S> {
    fn default() -> Self {
        Self::new()
    }
}

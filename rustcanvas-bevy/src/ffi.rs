//! The C ABI (iOS) and JNI functions (Android) the native half calls, generated into the app's own crate:
//!
//! ```ignore
//! rustcanvas_bevy::ffi!(CubeScene);   // once, next to `rustcanvas::host!(App)`
//! ```
//!
//! Why a macro and not plain `#[no_mangle]` functions here: the app's `staticlib` is what the host links, and a
//! generic over your `Scene` has to be instantiated in a crate that knows it.
//!
//! | iOS (`rcb_*`, main thread only) | does |
//! | --- | --- |
//! | `rcb_start(view, w_px, h_px, scale) -> i32` | Bevy renders into `view`'s `CAMetalLayer`; 1 = ok |
//! | `rcb_props(json)` | `BevyView::props` of the slot (`Scene::sync`); kept until the surface exists |
//! | `rcb_tick(dt_ns) -> u64` | one frame with the host clock's delta (clamped to 100 ms); frames so far |
//! | `rcb_resize(w_px, h_px)` | `WindowResized` |
//! | `rcb_diag(out: *mut u32)` | `[cameras, sized_cameras, extracted_views]` |
//! | `rcb_stop()` | drop the surface |
//!
//! Android: the same, as JNI functions of `io.github.trmquang93.rustcanvas.bevy.BevyNative` (`start(Surface, w, h, scale)`,
//! `props(String)`, `tick(long)`, `resize`, `stop`). **Compile-only: never run on an emulator or device.**

/// See the module docs. `$scene` is your [`Scene`](crate::Scene) type.
#[macro_export]
macro_rules! ffi {
    ($scene:ty) => {
        #[cfg(target_os = "ios")]
        #[doc(hidden)]
        pub mod rcb_ffi {
            use super::*;
            use ::std::cell::RefCell;
            use ::std::ffi::{c_char, c_void, CStr};

            ::std::thread_local! {
                static DRIVER: RefCell<$crate::surface::Driver<$scene>> = RefCell::new($crate::surface::Driver::new());
            }

            /// # Safety
            /// `view` is a valid `UIView*` whose layer is a `CAMetalLayer`; it outlives the surface (`rcb_stop` first).
            #[no_mangle]
            pub unsafe extern "C" fn rcb_start(view: *mut c_void, w_px: u32, h_px: u32, scale: f32) -> i32 {
                DRIVER.with(|d| match d.borrow_mut().start(view, w_px, h_px, scale) {
                    Ok(()) => 1,
                    Err(e) => {
                        eprintln!("rcb_start failed: {e}");
                        0
                    }
                })
            }

            /// # Safety
            /// `json` is a NUL-terminated UTF-8 string.
            #[no_mangle]
            pub unsafe extern "C" fn rcb_props(json: *const c_char) {
                if json.is_null() {
                    return;
                }
                let s = CStr::from_ptr(json).to_string_lossy().into_owned();
                DRIVER.with(|d| d.borrow_mut().set_props(&s));
            }

            #[no_mangle]
            pub extern "C" fn rcb_tick(dt_ns: u64) -> u64 {
                DRIVER.with(|d| d.borrow_mut().tick(dt_ns))
            }

            #[no_mangle]
            pub extern "C" fn rcb_resize(w_px: u32, h_px: u32) {
                DRIVER.with(|d| d.borrow_mut().resize(w_px, h_px));
            }

            /// # Safety
            /// `out` points at three `u32`.
            #[no_mangle]
            pub unsafe extern "C" fn rcb_diag(out: *mut u32) {
                if let (Some(d), false) = (DRIVER.with(|d| d.borrow_mut().diag()), out.is_null()) {
                    *out = d.cameras as u32;
                    *out.add(1) = d.sized_cameras as u32;
                    *out.add(2) = d.extracted_views as u32;
                }
            }

            #[no_mangle]
            pub extern "C" fn rcb_stop() {
                DRIVER.with(|d| d.borrow_mut().stop());
            }
        }

        #[cfg(target_os = "android")]
        #[doc(hidden)]
        pub mod rcb_ffi {
            use super::*;
            use ::std::cell::{Cell, RefCell};
            use ::std::ffi::{c_char, c_void, CStr};

            ::std::thread_local! {
                static DRIVER: RefCell<$crate::surface::Driver<$scene>> = RefCell::new($crate::surface::Driver::new());
                static WINDOW: Cell<*mut c_void> = const { Cell::new(::std::ptr::null_mut()) };
            }

            #[link(name = "android")]
            extern "C" {
                fn ANativeWindow_fromSurface(env: *mut c_void, surface: *mut c_void) -> *mut c_void;
                fn ANativeWindow_release(window: *mut c_void);
            }

            #[no_mangle]
            pub unsafe extern "system" fn Java_io_github_trmquang93_rustcanvas_bevy_BevyNative_start(
                env: *mut c_void,
                _class: *mut c_void,
                surface: *mut c_void,
                w_px: i32,
                h_px: i32,
                scale: f32,
            ) -> i32 {
                let window = ANativeWindow_fromSurface(env, surface);
                WINDOW.with(|w| w.set(window));
                DRIVER.with(|d| match d.borrow_mut().start(window, w_px.max(0) as u32, h_px.max(0) as u32, scale) {
                    Ok(()) => 1,
                    Err(e) => {
                        eprintln!("BevyNative.start failed: {e}");
                        0
                    }
                })
            }

            #[no_mangle]
            pub unsafe extern "system" fn Java_io_github_trmquang93_rustcanvas_bevy_BevyNative_props(
                env: *mut $crate::jni::JNIEnv,
                _class: *mut c_void,
                json: $crate::jni::jstring,
            ) {
                let p: *const c_char = ((**env).v1_1.GetStringUTFChars)(env, json, ::std::ptr::null_mut());
                if p.is_null() {
                    return;
                }
                let s = CStr::from_ptr(p).to_string_lossy().into_owned();
                ((**env).v1_1.ReleaseStringUTFChars)(env, json, p);
                DRIVER.with(|d| d.borrow_mut().set_props(&s));
            }

            #[no_mangle]
            pub extern "system" fn Java_io_github_trmquang93_rustcanvas_bevy_BevyNative_tick(
                _env: *mut c_void,
                _class: *mut c_void,
                dt_ns: i64,
            ) -> i64 {
                DRIVER.with(|d| d.borrow_mut().tick(dt_ns.max(0) as u64)) as i64
            }

            #[no_mangle]
            pub extern "system" fn Java_io_github_trmquang93_rustcanvas_bevy_BevyNative_resize(
                _env: *mut c_void,
                _class: *mut c_void,
                w_px: i32,
                h_px: i32,
            ) {
                DRIVER.with(|d| d.borrow_mut().resize(w_px.max(0) as u32, h_px.max(0) as u32));
            }

            #[no_mangle]
            pub unsafe extern "system" fn Java_io_github_trmquang93_rustcanvas_bevy_BevyNative_stop(
                _env: *mut c_void,
                _class: *mut c_void,
            ) {
                DRIVER.with(|d| d.borrow_mut().stop());
                WINDOW.with(|w| {
                    let p = w.replace(::std::ptr::null_mut());
                    if !p.is_null() {
                        ANativeWindow_release(p);
                    }
                });
            }
        }
    };
}

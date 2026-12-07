package io.github.trmquang93.rustcanvas.bevy

import android.view.Surface

/**
 * The JNI functions `rustcanvas_bevy::ffi!(MyScene)` generates into the app's `.so` (the library the app loads).
 * Android only (compile-only so far: never run on an emulator or device). One Bevy view per process.
 */
object BevyNative {
    /** `ANativeWindow_fromSurface` + Bevy renders into it. 1 = ok. */
    @JvmStatic external fun start(surface: Surface, wPx: Int, hPx: Int, scale: Float): Int

    /** `BevyView::props` as JSON (goes to `Scene::sync`; kept until the surface exists). */
    @JvmStatic external fun props(json: String)

    /** One frame with the Choreographer's delta; returns frames rendered so far (Rust clamps a late frame to 100 ms). */
    @JvmStatic external fun tick(dtNs: Long): Long

    @JvmStatic external fun resize(wPx: Int, hPx: Int)

    /** Drops the Bevy surface and releases the `ANativeWindow`. Android destroys the surface on every background. */
    @JvmStatic external fun stop()
}

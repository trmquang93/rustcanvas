package io.github.trmquang93.rustcanvas.bevy

import android.app.Activity
import android.view.Choreographer
import android.view.SurfaceHolder
import android.view.SurfaceView
import io.github.trmquang93.rustcanvas.plugin.RustCanvasCall
import io.github.trmquang93.rustcanvas.plugin.RustCanvasEnv
import io.github.trmquang93.rustcanvas.plugin.RustCanvasPlugin
import io.github.trmquang93.rustcanvas.plugin.RustCanvasWidget
import io.github.trmquang93.rustcanvas.plugin.RustCanvasWidgetEmit
import io.github.trmquang93.rustcanvas.plugin.RustCanvasWidgetProvider
import org.json.JSONObject

/**
 * Kotlin half of the `bevy` plugin. `ns` and `api` equal the Rust half's (`rustcanvas-plugin.toml`, `src/widget.rs`).
 * One view kind, `view`. Compile-only: written to the same contract as the Swift half, never run (see FINDINGS in the plan:
 * Android needs an emulator run, `ANativeWindow_fromSurface` and Vulkan are untested).
 */
class BevyPlugin : RustCanvasPlugin, RustCanvasWidgetProvider {
    override val ns = "bevy"
    override val api = 1
    private var active: BevyWidget? = null

    override fun start(env: RustCanvasEnv) {}
    override fun call(call: RustCanvasCall) {}

    override fun makeWidget(activity: Activity, kind: String, id: String, emit: RustCanvasWidgetEmit): RustCanvasWidget? {
        if (kind != "view" || active != null) return null
        return BevyWidget(activity, emit) { active = null }.also { active = it }
    }
}

private class BevyWidget(activity: Activity, private val emit: RustCanvasWidgetEmit, private val onDestroy: () -> Unit) :
    RustCanvasWidget, SurfaceHolder.Callback, Choreographer.FrameCallback {
    private val surfaceView = SurfaceView(activity)
    private var started = false
    private var running = false
    private var last = 0L
    override val view get() = surfaceView

    init {
        surfaceView.holder.addCallback(this)
    }

    override fun update(props: JSONObject) {
        BevyNative.props(props.toString())
    }

    // Android destroys the surface on every background and creates it again on return: stop Bevy on destroy, start on create.
    override fun surfaceCreated(holder: SurfaceHolder) {}

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, w: Int, h: Int) {
        if (w <= 0 || h <= 0) return
        if (!started) {
            started = BevyNative.start(holder.surface, w, h, surfaceView.resources.displayMetrics.density) == 1
            if (started) {
                emit("ready", JSONObject())
                last = 0
                running = true
                Choreographer.getInstance().postFrameCallback(this)
            }
        } else {
            BevyNative.resize(w, h)
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        stopBevy()
        emit("lost", JSONObject())
    }

    override fun doFrame(frameTimeNanos: Long) {
        if (!running) return
        val dt = if (last == 0L) 16_666_667L else frameTimeNanos - last
        last = frameTimeNanos
        val n = BevyNative.tick(dt)
        if (n % 30L == 0L) emit("frames", JSONObject().put("n", n))
        Choreographer.getInstance().postFrameCallback(this)
    }

    private fun stopBevy() {
        running = false
        if (started) {
            BevyNative.stop()
            started = false
        }
    }

    override fun destroy() {
        stopBevy()
        surfaceView.holder.removeCallback(this)
        onDestroy()
    }
}

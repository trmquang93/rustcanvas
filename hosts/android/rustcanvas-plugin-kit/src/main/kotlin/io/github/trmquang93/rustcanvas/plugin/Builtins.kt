package io.github.trmquang93.rustcanvas.plugin

import android.app.Activity
import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.view.HapticFeedbackConstants
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner

/**
 * The native halves of the built-in plugins (`haptics`, `clipboard`, `a11y`, `open_url`, `share`, `lifecycle`).
 * Ops and json are defined by the Rust halves in `rustcanvas/src/plugin.rs`.
 */
fun rustCanvasBuiltins(): List<RustCanvasPlugin> = listOf(HapticsPlugin(), ClipboardPlugin(), A11yPlugin(), OpenUrlPlugin(), SharePlugin(), LifecyclePlugin())

/** `play {kind}`: Selection, Light, Medium, Heavy, Success, Warning, Error. */
class HapticsPlugin : RustCanvasPlugin {
    override val ns = "haptics"
    private lateinit var env: RustCanvasEnv

    override fun start(env: RustCanvasEnv) { this.env = env }

    override fun call(call: RustCanvasCall) {
        val kind = call.args.optString("kind")
        val api30 = Build.VERSION.SDK_INT >= 30
        val constant = when (kind) {
            "Selection" -> if (Build.VERSION.SDK_INT >= 34) HapticFeedbackConstants.SEGMENT_TICK else HapticFeedbackConstants.CLOCK_TICK
            "Light" -> HapticFeedbackConstants.KEYBOARD_TAP
            "Medium" -> HapticFeedbackConstants.CONTEXT_CLICK
            "Heavy" -> HapticFeedbackConstants.LONG_PRESS
            "Success" -> if (api30) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.CONTEXT_CLICK
            "Warning" -> if (api30) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS
            "Error" -> if (api30) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS
            else -> return env.ctx.fail(call.token, "unknown haptic kind")
        }
        env.activity.window.decorView.performHapticFeedback(constant)
    }
}

/** `copy {text}`, `paste` (reply `{text}`, null when empty). */
class ClipboardPlugin : RustCanvasPlugin {
    override val ns = "clipboard"
    private lateinit var env: RustCanvasEnv

    override fun start(env: RustCanvasEnv) { this.env = env }

    override fun call(call: RustCanvasCall) {
        val cm = env.activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        when (call.op) {
            "copy" -> cm.setPrimaryClip(ClipData.newPlainText("rustcanvas", call.args.optString("text")))
            "paste" -> {
                val clip = cm.primaryClip
                val text = if (clip != null && clip.itemCount > 0) clip.getItemAt(0).coerceToText(env.activity)?.toString() else null
                env.ctx.reply(call.token, mapOf("text" to text))
            }
            else -> env.ctx.fail(call.token, "unknown op '${call.op}'")
        }
    }
}

/**
 * `announce {text, priority}`: TalkBack speaks it (`priority` is `polite` or `assertive`). Dropped when no
 * screen reader runs. Debug aid: `--ez rustCanvasA11y true` treats it as on; every call is logged under tag `rustcanvas.a11y`.
 */
class A11yPlugin : RustCanvasPlugin {
    override val ns = "a11y"
    private lateinit var env: RustCanvasEnv

    override fun start(env: RustCanvasEnv) { this.env = env }

    @Suppress("DEPRECATION")
    override fun call(call: RustCanvasCall) {
        if (call.op != "announce") return env.ctx.fail(call.token, "unknown op '${call.op}'")
        val text = call.args.optString("text")
        val priority = call.args.optString("priority", "polite")
        val am = env.activity.getSystemService(Context.ACCESSIBILITY_SERVICE) as android.view.accessibility.AccessibilityManager
        if (!am.isEnabled && !env.activity.intent.getBooleanExtra("rustCanvasA11y", false)) {
            Log.i(TAG, "announce dropped (screen reader off) $priority: $text")
            return
        }
        Log.i(TAG, "announce $priority: $text")
        env.activity.window.decorView.announceForAccessibility(text)
    }

    private companion object { const val TAG = "rustcanvas.a11y" }
}

/** `open {url}`. */
class OpenUrlPlugin : RustCanvasPlugin {
    override val ns = "open_url"
    private lateinit var env: RustCanvasEnv

    override fun start(env: RustCanvasEnv) { this.env = env }

    override fun call(call: RustCanvasCall) {
        val url = call.args.optString("url")
        if (call.op != "open" || url.isEmpty()) return env.ctx.fail(call.token, "bad open_url call")
        try {
            env.activity.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
        } catch (e: Exception) {
            env.ctx.fail(call.token, "no app opens $url")
        }
    }
}

/** `share {text}`: the system share sheet. */
class SharePlugin : RustCanvasPlugin {
    override val ns = "share"
    private lateinit var env: RustCanvasEnv

    override fun start(env: RustCanvasEnv) { this.env = env }

    override fun call(call: RustCanvasCall) {
        if (call.op != "share") return env.ctx.fail(call.token, "unknown op '${call.op}'")
        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, call.args.optString("text"))
        env.activity.startActivity(Intent.createChooser(send, null))
    }
}

/**
 * Events `Foreground` and `Background` (and `Url`, sent by [RustCanvasPluginHost.deepLink]). Nothing to call.
 * `Foreground` is also sent once when the plugin starts with the activity already resumed (cold start), like iOS's didBecomeActive.
 */
class LifecyclePlugin : RustCanvasPlugin {
    override val ns = "lifecycle"
    private var callbacks: Application.ActivityLifecycleCallbacks? = null
    private lateinit var env: RustCanvasEnv

    override fun start(env: RustCanvasEnv) {
        this.env = env
        val cb = object : Application.ActivityLifecycleCallbacks {
            override fun onActivityResumed(a: Activity) { if (a === env.activity) emit("Foreground") }
            override fun onActivityStopped(a: Activity) { if (a === env.activity) emit("Background") }
            override fun onActivityCreated(a: Activity, b: Bundle?) {}
            override fun onActivityStarted(a: Activity) {}
            override fun onActivityPaused(a: Activity) {}
            override fun onActivitySaveInstanceState(a: Activity, b: Bundle) {}
            override fun onActivityDestroyed(a: Activity) {}
        }
        callbacks = cb
        env.activity.application.registerActivityLifecycleCallbacks(cb)
        // The host is created when the first frame composes, which is after the activity's first onResume on a cold start:
        // that Foreground was missed, so send it now. If the activity is not resumed yet, onActivityResumed sends it (never both).
        val owner = env.activity as? LifecycleOwner
        if (owner != null && owner.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) emit("Foreground")
    }

    private fun emit(name: String) {
        Log.i("RustCanvasPlugin", "lifecycle.$name")
        env.ctx.emit(name)
    }

    override fun call(call: RustCanvasCall) {}

    override fun stop() {
        callbacks?.let { env.activity.application.unregisterActivityLifecycleCallbacks(it) }
    }
}

package io.github.trmquang93.push

import android.Manifest
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import com.google.firebase.messaging.FirebaseMessaging
import io.github.trmquang93.rustcanvas.plugin.RustCanvasCall
import io.github.trmquang93.rustcanvas.plugin.RustCanvasEnv
import io.github.trmquang93.rustcanvas.plugin.RustCanvasPlugin

/**
 * Kotlin half of the `push` plugin on Firebase Cloud Messaging: `status` and `register {show_in_front}`; events
 * `received`, `opened`, `token`. The app needs `google-services.json` and the `com.google.gms.google-services` plugin.
 */
class PushPlugin : RustCanvasPlugin {
    override val ns = "push"
    override val api = 1
    private lateinit var env: RustCanvasEnv

    override fun start(env: RustCanvasEnv) {
        this.env = env
        PushHub.listen { name, json -> env.ctx.emit(name, json) }
    }

    override fun stop() = PushHub.listen(null)

    override fun call(call: RustCanvasCall) {
        when (call.op) {
            "status" -> env.ctx.reply(call.token, mapOf("permission" to permission()))
            "register" -> {
                PushHub.prefs(env.activity).edit().putBoolean("show_in_front", call.args.optBoolean("show_in_front")).apply()
                if (permission() == "granted") return token(call.token)
                if (Build.VERSION.SDK_INT < 33) return env.ctx.fail(call.token, "denied")
                PushPermissionActivity.done = { granted ->
                    PushHub.prefs(env.activity).edit().putBoolean("asked", true).apply()
                    if (granted) token(call.token) else env.ctx.fail(call.token, "denied")
                }
                env.activity.startActivity(Intent(env.activity, PushPermissionActivity::class.java))
            }
            else -> env.ctx.fail(call.token, "unknown op '${call.op}'")
        }
    }

    private fun permission(): String {
        val manager = env.activity.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (manager.areNotificationsEnabled()) return "granted"
        val asked = PushHub.prefs(env.activity).getBoolean("asked", false)
        return if (Build.VERSION.SDK_INT >= 33 && !asked && env.activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) "undetermined" else "denied"
    }

    private fun token(call: Long) {
        try {
            FirebaseMessaging.getInstance().token.addOnCompleteListener { task ->
                if (task.isSuccessful) env.ctx.reply(call, mapOf("device_token" to task.result, "environment" to "fcm", "platform" to "android"))
                else env.ctx.fail(call, task.exception?.message ?: "registration failed")
            }
        } catch (e: IllegalStateException) {
            env.ctx.fail(call, "no Firebase config: add google-services.json and the google-services plugin")
        }
    }
}

/** Asks for POST_NOTIFICATIONS (Android 13 and later), which only an activity can. */
class PushPermissionActivity : ComponentActivity() {
    private val ask = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        done?.invoke(granted)
        done = null
        finish()
    }

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        if (state == null && Build.VERSION.SDK_INT >= 33) ask.launch(Manifest.permission.POST_NOTIFICATIONS) else if (state == null) finish()
    }

    companion object { var done: ((Boolean) -> Unit)? = null }
}

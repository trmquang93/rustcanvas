package io.github.trmquang93.push

import android.app.Activity
import android.app.ActivityManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import org.json.JSONObject

/** Between the service / tap activity and the plugin: what arrives before the app runs waits here. Main thread. */
object PushHub {
    private var sink: ((String, Map<String, Any?>) -> Unit)? = null
    private val early = ArrayList<Pair<String, Map<String, Any?>>>()

    fun prefs(context: Context) = context.getSharedPreferences("rustcanvas.push", Context.MODE_PRIVATE)

    fun listen(to: ((String, Map<String, Any?>) -> Unit)?) {
        sink = to
        if (to != null) {
            early.forEach { to(it.first, it.second) }
            early.clear()
        }
    }

    fun emit(name: String, json: Map<String, Any?>) {
        Handler(Looper.getMainLooper()).post { sink?.invoke(name, json) ?: run { early.add(name to json) } }
    }

    fun note(json: JSONObject): Map<String, Any?> = mapOf("title" to json.optString("title"), "body" to json.optString("body"), "data" to (json.opt("data") ?: JSONObject.NULL))
}

/**
 * Receives data messages, also with the app closed, and shows them. A sender puts `sealed` (see the README) and a
 * plain `title` / `body` to fall back on in the message's `data`, with no `notification` block.
 */
class PushService : FirebaseMessagingService() {
    override fun onNewToken(token: String) = PushHub.emit("token", mapOf("device_token" to token, "environment" to "fcm", "platform" to "android"))

    override fun onMessageReceived(message: RemoteMessage) {
        val data = message.data
        val note = data["sealed"]?.let { sealed -> Sealed.key(this)?.let { Sealed.open(sealed, it) } } ?: JSONObject().apply {
            put("title", data["title"] ?: message.notification?.title ?: "")
            put("body", data["body"] ?: message.notification?.body ?: "")
            put("data", JSONObject(data.filterKeys { it !in setOf("sealed", "title", "body") }))
        }
        val front = ActivityManager.RunningAppProcessInfo().also { ActivityManager.getMyMemoryState(it) }.importance == ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND
        if (front) {
            PushHub.emit("received", PushHub.note(note))
            if (!PushHub.prefs(this).getBoolean("show_in_front", false)) return
        }
        show(note)
    }

    private fun show(note: JSONObject) {
        val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (Build.VERSION.SDK_INT >= 26) manager.createNotificationChannel(NotificationChannel(CHANNEL, "Notifications", NotificationManager.IMPORTANCE_HIGH))
        val id = note.toString().hashCode()
        val tap = PendingIntent.getActivity(
            this, id, Intent(this, PushOpenActivity::class.java).putExtra(EXTRA, note.toString()),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        @Suppress("DEPRECATION")
        val builder = if (Build.VERSION.SDK_INT >= 26) Notification.Builder(this, CHANNEL) else Notification.Builder(this).setPriority(Notification.PRIORITY_HIGH)
        val icon = applicationInfo.icon.takeIf { it != 0 } ?: android.R.drawable.ic_dialog_info
        manager.notify(
            id,
            builder.setSmallIcon(icon).setContentTitle(note.optString("title")).setContentText(note.optString("body"))
                .setStyle(Notification.BigTextStyle().bigText(note.optString("body"))).setContentIntent(tap).setAutoCancel(true)
                // The text can be private: hidden on a secure lock screen unless the person shows all content.
                .setVisibility(Notification.VISIBILITY_PRIVATE).build(),
        )
    }

    private companion object { const val CHANNEL = "rustcanvas.push" }
}

/** Takes the tap on a notification: hands the note to the app and brings it forward as its launcher icon would. */
class PushOpenActivity : Activity() {
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        intent.getStringExtra(EXTRA)?.let { PushHub.emit("opened", PushHub.note(JSONObject(it))) }
        // The running app is brought forward as it is (CLEAR_TOP + SINGLE_TOP): without them a second main activity, with a
        // fresh state, can be stacked on it, and the note would go to the one underneath.
        packageManager.getLaunchIntentForPackage(packageName)?.let {
            startActivity(it.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP))
        }
        finish()
    }
}

private const val EXTRA = "rustcanvas.push.note"

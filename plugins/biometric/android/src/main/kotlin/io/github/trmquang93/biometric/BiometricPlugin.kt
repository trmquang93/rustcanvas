package io.github.trmquang93.biometric

import android.app.KeyguardManager
import android.content.Context
import android.content.DialogInterface
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import io.github.trmquang93.rustcanvas.plugin.RustCanvasCall
import io.github.trmquang93.rustcanvas.plugin.RustCanvasEnv
import io.github.trmquang93.rustcanvas.plugin.RustCanvasPlugin

/** Kotlin half of the `biometric` plugin, on the platform's own `BiometricPrompt` (Android 9 and later; older phones answer `unavailable`). */
class BiometricPlugin : RustCanvasPlugin {
    override val ns = "biometric"
    override val api = 1
    private lateinit var env: RustCanvasEnv

    override fun start(env: RustCanvasEnv) { this.env = env }

    override fun call(call: RustCanvasCall) {
        val secure = (env.activity.getSystemService(Context.KEYGUARD_SERVICE) as KeyguardManager).isDeviceSecure
        when (call.op) {
            "status" -> {
                val ready = biometricReady()
                env.ctx.reply(call.token, mapOf("kind" to if (ready) "biometrics" else "none", "ready" to ready, "passcode" to secure))
            }
            "authenticate" -> {
                if (Build.VERSION.SDK_INT < 28) return env.ctx.fail(call.token, "unavailable")
                authenticate(call, call.args.optBoolean("passcode", true) && secure)
            }
            else -> env.ctx.fail(call.token, "unknown op '${call.op}'")
        }
    }

    @Suppress("DEPRECATION")
    private fun biometricReady(): Boolean {
        if (Build.VERSION.SDK_INT < 29) return false
        val manager = env.activity.getSystemService(BiometricManager::class.java) ?: return false
        val answer = if (Build.VERSION.SDK_INT >= 30) manager.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_WEAK) else manager.canAuthenticate()
        return answer == BiometricManager.BIOMETRIC_SUCCESS
    }

    @Suppress("DEPRECATION")
    private fun authenticate(call: RustCanvasCall, passcode: Boolean) {
        if (Build.VERSION.SDK_INT < 28) return
        val main = env.activity.mainExecutor
        val reason = call.args.optString("reason").ifEmpty { "Confirm it is you" }
        val builder = BiometricPrompt.Builder(env.activity).setTitle(reason)
        when {
            Build.VERSION.SDK_INT >= 30 && passcode -> builder.setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_WEAK or BiometricManager.Authenticators.DEVICE_CREDENTIAL)
            Build.VERSION.SDK_INT == 29 && passcode -> builder.setDeviceCredentialAllowed(true)
            else -> builder.setNegativeButton("Cancel", main, DialogInterface.OnClickListener { _, _ -> env.ctx.fail(call.token, "cancelled") })
        }
        builder.build().authenticate(CancellationSignal(), main, object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = env.ctx.reply(call.token)
            override fun onAuthenticationError(code: Int, message: CharSequence) = env.ctx.fail(
                call.token,
                when (code) {
                    BiometricPrompt.BIOMETRIC_ERROR_CANCELED, BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED -> "cancelled"
                    BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT, BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT_PERMANENT -> "lockout"
                    BiometricPrompt.BIOMETRIC_ERROR_NO_BIOMETRICS, BiometricPrompt.BIOMETRIC_ERROR_HW_NOT_PRESENT,
                    BiometricPrompt.BIOMETRIC_ERROR_HW_UNAVAILABLE, BiometricPrompt.BIOMETRIC_ERROR_NO_DEVICE_CREDENTIAL -> "unavailable"
                    else -> "failed"
                },
            )
        })
    }
}

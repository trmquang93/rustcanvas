package io.github.trmquang93.secure

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import io.github.trmquang93.rustcanvas.plugin.RustCanvasCall
import io.github.trmquang93.rustcanvas.plugin.RustCanvasEnv
import io.github.trmquang93.rustcanvas.plugin.RustCanvasPlugin
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Kotlin half of the `secure` plugin: values are sealed with an AES-GCM key that never leaves the Android Keystore and
 * kept in private preferences. The push plugin's messaging service reads shared items the same way.
 */
class SecurePlugin : RustCanvasPlugin {
    override val ns = "secure"
    override val api = 1
    private lateinit var env: RustCanvasEnv

    override fun start(env: RustCanvasEnv) { this.env = env }

    override fun call(call: RustCanvasCall) {
        val args = call.args
        val key = args.optString("key")
        if (key.isEmpty()) return env.ctx.fail(call.token, "no key")
        val slot = (if (args.optBoolean("shared")) "shared:" else "app:") + key
        val prefs = env.activity.getSharedPreferences("rustcanvas.secure", Context.MODE_PRIVATE)
        try {
            when (call.op) {
                "set" -> {
                    val cipher = Cipher.getInstance(TRANSFORM).apply { init(Cipher.ENCRYPT_MODE, secret()) }
                    cipher.updateAAD(slot.toByteArray())
                    val sealed = cipher.iv + cipher.doFinal(args.optString("value").toByteArray())
                    prefs.edit().putString(slot, Base64.encodeToString(sealed, Base64.NO_WRAP)).apply()
                    env.ctx.reply(call.token, mapOf("key" to key))
                }
                "get" -> {
                    val value = prefs.getString(slot, null)?.let { stored ->
                        val sealed = Base64.decode(stored, Base64.NO_WRAP)
                        val cipher = Cipher.getInstance(TRANSFORM).apply { init(Cipher.DECRYPT_MODE, secret(), GCMParameterSpec(128, sealed, 0, 12)) }
                        cipher.updateAAD(slot.toByteArray())
                        String(cipher.doFinal(sealed, 12, sealed.size - 12))
                    }
                    env.ctx.reply(call.token, mapOf("key" to key, "value" to value))
                }
                "delete" -> {
                    prefs.edit().remove(slot).apply()
                    env.ctx.reply(call.token, mapOf("key" to key))
                }
                else -> env.ctx.fail(call.token, "unknown op '${call.op}'")
            }
        } catch (e: Exception) {
            env.ctx.fail(call.token, "keystore: ${e.javaClass.simpleName}")
        }
    }

    private fun secret(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(
                KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .build(),
            )
            generateKey()
        }
    }

    private companion object {
        const val ALIAS = "rustcanvas.secure"
        const val TRANSFORM = "AES/GCM/NoPadding"
    }
}

package io.github.trmquang93.push

import android.content.Context
import android.util.Base64
import org.json.JSONObject
import java.security.KeyStore
import java.security.NoSuchAlgorithmException
import javax.crypto.Cipher
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

/** Opens a sealed note: base64(nonce 12 || ChaCha20-Poly1305 ciphertext || tag 16) over `{"title","body","data"}`. */
object Sealed {
    fun open(sealed: String, key: ByteArray): JSONObject? = try {
        val bytes = Base64.decode(sealed, Base64.DEFAULT)
        // Android (9 and later) calls the cipher by the first name, a plain JVM (the unit tests) by the second.
        val cipher = try { Cipher.getInstance("ChaCha20/Poly1305/NoPadding") } catch (e: NoSuchAlgorithmException) { Cipher.getInstance("ChaCha20-Poly1305") }
        cipher.init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "ChaCha20"), IvParameterSpec(bytes, 0, 12))
        JSONObject(String(cipher.doFinal(bytes, 12, bytes.size - 12), Charsets.UTF_8))
    } catch (e: Exception) {
        null
    }

    /** `push.key` as the `secure` plugin stored it (shared scope): AES-GCM under the Keystore key, base64 inside. */
    fun key(context: Context): ByteArray? = try {
        val slot = "shared:push.key"
        context.getSharedPreferences("rustcanvas.secure", Context.MODE_PRIVATE).getString(slot, null)?.let { stored ->
            val bytes = Base64.decode(stored, Base64.NO_WRAP)
            val secret = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }.getKey("rustcanvas.secure", null) as SecretKey
            val cipher = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.DECRYPT_MODE, secret, GCMParameterSpec(128, bytes, 0, 12)) }
            cipher.updateAAD(slot.toByteArray())
            Base64.decode(String(cipher.doFinal(bytes, 12, bytes.size - 12)), Base64.DEFAULT)
        }
    } catch (e: Exception) {
        null
    }
}

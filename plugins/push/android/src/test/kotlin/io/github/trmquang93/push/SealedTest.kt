package io.github.trmquang93.push

import android.util.Base64
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The vector was sealed with Node's `chacha20-poly1305`, and is the same as the Swift test's. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class SealedTest {
    private val sealed = "CQkJCQkJCQkJCQkJh1uPvpBi4IfnSn1Qr5eJsA5+auNdYinrfNVR4z9yI7n2tUQ7opM8yX8ab0UJsw0XufPVeEt7t/49mIGdwIhOAOzpsZ4DeYkZn90GeL8ODHz+chzxKTYApavZUZ1tSnjJwb0XFmGH5nJ4Q3a1stVO/Su5H+7gR+cN"
    private val key = Base64.decode("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=", Base64.DEFAULT)

    @Test
    fun opensWhatAServerSealed() {
        val note = Sealed.open(sealed, key)!!
        assertEquals("shop-app needs you", note.getString("title"))
        assertEquals("publish-build đang chờ 👋", note.getString("body"))
        assertEquals("publish-build", note.getJSONObject("data").getString("worker"))
    }

    @Test
    fun refusesAWrongKeyAndATamperedNote() {
        assertNull(Sealed.open(sealed, ByteArray(32) { 8 }))
        val bytes = Base64.decode(sealed, Base64.DEFAULT)
        bytes[20] = (bytes[20].toInt() xor 1).toByte()
        assertNull(Sealed.open(Base64.encodeToString(bytes, Base64.NO_WRAP), key))
    }
}

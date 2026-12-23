package io.github.trmquang93.rustcanvas.plugin

import android.view.KeyEvent
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** What Android keyboards do to a field, replayed on Android's own input connection (Robolectric runs the real framework code). [rust] stands for the field in Rust. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class TextInputTest {
    private var rust = RustCanvasEditor("note", "", 0, 0)
    private var edits = 0
    private var enters = 0
    private lateinit var view: RustCanvasTextInput
    private lateinit var ime: InputConnection

    @Before fun setUp() {
        view = RustCanvasTextInput(RuntimeEnvironment.getApplication())
        view.onEdit = { edits++; rust = it; rust }
        view.onEnter = { enters++ }
        start("", 0)
    }

    private fun start(text: String, caret: Int) {
        rust = RustCanvasEditor("note", text, caret, caret)
        view.adopt(rust)
        ime = view.onCreateInputConnection(EditorInfo())
        edits = 0
    }

    private fun compose(vararg states: String) = states.forEach { ime.setComposingText(it, 1) }

    @Test fun telexWordsAtTheEndAndInTheMiddle() {
        compose("d", "du", "duo", "duoc", "đuoc", "đươc", "được")
        ime.commitText("được", 1)
        ime.commitText(", ", 1)
        compose("n", "ng", "ngh", "nghi", "nghie", "nghiê", "nghiên", "nghiêng")
        ime.finishComposingText()
        assertEquals("được, nghiêng", rust.text)

        start("Đi  nhé 👍🏽", 3)
        compose("d", "đ", "đu", "đuo", "đươ", "đườ", "đườn", "đường")
        ime.finishComposingText()
        assertEquals("Đi đường nhé 👍🏽", rust.text)
        assertEquals(8, rust.selStart)
    }

    /** A keyboard takes up a finished word again: it must be replaced, not doubled, and nothing around it touched. */
    @Test fun aFinishedWordIsComposedAgainInPlace() {
        start("Đi duong nhé", 8)
        assertEquals("duong", ime.getTextBeforeCursor(5, 0).toString())
        ime.setComposingRegion(3, 8)
        compose("dương", "đương", "đường")
        assertEquals("Đi đường nhé", rust.text)
    }

    /** Lengths are UTF-16 units and count around the composed text: this is where text got lost before. */
    @Test fun deletingTakesNoMoreThanAsked() {
        start("a👍 duoc xin", 8)
        ime.deleteSurroundingText(4, 0)
        ime.commitText("được", 1)
        assertEquals("a👍 được xin", rust.text)
        ime.deleteSurroundingText(0, 4)
        assertEquals("a👍 được", rust.text)
        start("a👍", 3)
        ime.deleteSurroundingTextInCodePoints(1, 0)
        assertEquals("a", rust.text)
    }

    @Test fun aBatchIsOneEdit() {
        start("duoc", 4)
        ime.beginBatchEdit()
        ime.deleteSurroundingText(4, 0)
        ime.commitText("được", 1)
        ime.endBatchEdit()
        assertEquals("được" to 1, rust.text to edits)
    }

    @Test fun aChangeFromTheAppEndsTheComposition() {
        compose("d", "du", "duo")
        rust = RustCanvasEditor("note", "", 0, 0) // the message was sent
        view.adopt(rust)
        ime.commitText("c", 1)
        assertEquals("nothing of the old word comes back", "c", rust.text)
    }

    @Test fun theAppHasTheLastWord() {
        view.onEdit = { rust = it.copy(text = it.text.take(3), selStart = minOf(3, it.selStart), selEnd = minOf(3, it.selEnd)); rust }
        "abcd".forEach { ime.commitText(it.toString(), 1) }
        ime.deleteSurroundingText(1, 0)
        assertEquals("ab", rust.text)
    }

    @Test fun enterIsAKeyAndHardwareKeysType() {
        ime.commitText("\n", 1)
        assertEquals("" to 1, rust.text to enters)
        ime.sendKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A))
        assertEquals("a", rust.text)
    }
}

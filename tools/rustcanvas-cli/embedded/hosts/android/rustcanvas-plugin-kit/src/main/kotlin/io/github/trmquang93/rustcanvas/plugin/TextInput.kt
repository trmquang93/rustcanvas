package io.github.trmquang93.rustcanvas.plugin

import android.content.Context
import android.os.Build
import android.text.Editable
import android.text.InputType
import android.text.Selection
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager

/** The focused Rust text field as the keyboard sees it. The selection counts UTF-16 units; equal ends are a caret. */
data class RustCanvasEditor(val field: String, val text: String, val selStart: Int, val selEnd: Int)

/**
 * A 1-dp invisible view that takes keyboard focus while Rust wants the keyboard. An input method rewrites text it has
 * already put in the field (Telex: "duoc" + "w" + "j" is "được"), so it gets a real [Editable] with the field's text,
 * selection and composing part, and Android's own [BaseInputConnection] does the editing. Rust owns the text: every
 * change goes to [onEdit], which answers with what the field holds now.
 */
class RustCanvasTextInput(context: Context) : View(context) {
    /** Sends an edit to Rust and returns the field afterwards (null: it lost the focus). */
    var onEdit: (RustCanvasEditor) -> RustCanvasEditor? = { it }
    /** Backspace from a key event, then Rust's field afterwards: Rust knows what one character is. */
    var onBackspace: () -> RustCanvasEditor? = { null }
    var onEnter: () -> Unit = {}
    private val buffer: Editable = Editable.Factory.getInstance().newEditable("")
    /** What Rust and the buffer last agreed on. */
    private var agreed = EMPTY
    private var action = EditorInfo.IME_ACTION_UNSPECIFIED
    private val imm get() = context.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager

    init {
        isFocusable = true
        isFocusableInTouchMode = true
    }

    fun setActive(active: Boolean) {
        if (active) {
            if (!hasFocus()) requestFocus()
            imm.showSoftInput(this, 0)
        } else {
            BaseInputConnection.removeComposingSpans(buffer)
            imm.hideSoftInputFromWindow(windowToken, 0)
            clearFocus()
        }
    }

    /** The `EditorInfo.IME_ACTION_*` of the Return key: a change restarts the input so a keyboard that is already up shows it. */
    fun setReturnAction(next: Int) {
        if (next == action) return
        action = next
        // Also without focus: after `clearFocus` the input method can still serve this view, and focusing it again
        // then reuses the old connection, with the old key. A no-op when the view is not served.
        imm.restartInput(this)
    }

    /** What the field holds now, from Rust. A change the keyboard did not make (a tap moved the caret, the app cleared the field) ends the composition. */
    fun adopt(now: RustCanvasEditor?) {
        val next = now ?: EMPTY
        if (next == agreed) return
        val sameText = next.field == agreed.field && next.text == agreed.text
        agreed = next
        BaseInputConnection.removeComposingSpans(buffer)
        if (!sameText) buffer.replace(0, buffer.length, next.text)
        Selection.setSelection(buffer, next.selStart, next.selEnd)
        // New text: the keyboard must forget what it composed. A moved caret is news it handles by itself.
        if (sameText) tellSelection() else imm.restartInput(this)
    }

    /** The keyboard changed the buffer: hand it to Rust, then report the selection as every Android editor does. */
    private fun send() {
        val mine = RustCanvasEditor(agreed.field, buffer.toString(), Selection.getSelectionStart(buffer), Selection.getSelectionEnd(buffer))
        if (mine != agreed) {
            agreed = mine
            adopt(onEdit(mine)) // nothing to do unless the app kept something else
        }
        tellSelection()
    }

    private fun tellSelection() = imm.updateSelection(
        this, Selection.getSelectionStart(buffer), Selection.getSelectionEnd(buffer),
        BaseInputConnection.getComposingSpanStart(buffer), BaseInputConnection.getComposingSpanEnd(buffer),
    )

    override fun onCheckIsTextEditor() = true

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection {
        outAttrs.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        outAttrs.imeOptions = action or EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
        outAttrs.initialSelStart = Selection.getSelectionStart(buffer)
        outAttrs.initialSelEnd = Selection.getSelectionEnd(buffer)
        if (Build.VERSION.SDK_INT >= 30) outAttrs.setInitialSurroundingText(buffer)
        return Connection()
    }

    private inner class Connection : BaseInputConnection(this, true) {
        /** Open `beginBatchEdit` calls: Rust hears about a batch once, at its end (the edit in between is not a state to show). */
        private var batch = 0

        override fun getEditable() = buffer

        override fun beginBatchEdit(): Boolean {
            batch++
            return true
        }

        override fun endBatchEdit(): Boolean {
            if (batch > 0) batch--
            if (batch == 0) send()
            return batch > 0
        }

        private inline fun edit(change: () -> Boolean): Boolean {
            beginBatchEdit()
            return try { change() } finally { endBatchEdit() }
        }

        override fun setComposingText(text: CharSequence, newCursorPosition: Int) = edit { super.setComposingText(text, newCursorPosition) }
        override fun setComposingRegion(start: Int, end: Int) = edit { super.setComposingRegion(start, end) }
        override fun finishComposingText() = edit { super.finishComposingText() }
        override fun setSelection(start: Int, end: Int) = edit { super.setSelection(start, end) }
        override fun deleteSurroundingText(before: Int, after: Int) = edit { super.deleteSurroundingText(before, after) }
        override fun deleteSurroundingTextInCodePoints(before: Int, after: Int) = edit { super.deleteSurroundingTextInCodePoints(before, after) }

        override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
            if (text.toString() == "\n") {
                finishComposingText()
                onEnter()
                return true
            }
            return edit { super.commitText(text, newCursorPosition) }
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean {
            if (event.action == KeyEvent.ACTION_DOWN) handleKey(event)
            return true
        }

        override fun performEditorAction(actionCode: Int): Boolean {
            finishComposingText()
            onEnter()
            return true
        }
    }

    private fun handleKey(event: KeyEvent): Boolean = when (event.keyCode) {
        KeyEvent.KEYCODE_DEL -> { adopt(onBackspace()); true }
        KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> { onEnter(); true }
        else -> {
            val c = event.unicodeChar
            if (c != 0 && !event.isCtrlPressed) { type(String(Character.toChars(c))); true } else false
        }
    }

    private fun type(text: String) {
        BaseInputConnection.removeComposingSpans(buffer)
        val (a, b) = Selection.getSelectionStart(buffer) to Selection.getSelectionEnd(buffer)
        val (start, end) = minOf(a, b).coerceAtLeast(0) to maxOf(a, b).coerceAtLeast(0)
        buffer.replace(start, end, text)
        Selection.setSelection(buffer, start + text.length)
        send()
    }

    // Hardware keyboards and `adb shell input` arrive as plain key events.
    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean = handleKey(event) || super.onKeyDown(keyCode, event)

    private companion object {
        val EMPTY = RustCanvasEditor("", "", 0, 0)
    }
}

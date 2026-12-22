package __BUNDLE_ID__

import android.app.Activity
import android.content.Context
import android.graphics.BitmapFactory
import android.graphics.Typeface
import android.os.Build
import android.os.Bundle
import android.os.FileObserver
import android.os.Handler
import android.os.Looper
import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowManager
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.ui.semantics.*
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.BlurEffect
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ColorMatrix
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.platform.LocalGraphicsContext
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import android.view.accessibility.AccessibilityManager
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import kotlin.math.roundToInt
import io.github.trmquang93.rustcanvas.plugin.RustCanvasPluginHost
import io.github.trmquang93.rustcanvas.plugin.RustCanvasSlot
import uniffi.__CRATE__.A11yLive
import uniffi.__CRATE__.A11yRole
import uniffi.__CRATE__.HostKey
import uniffi.__CRATE__.HostReturnKey
import uniffi.__CRATE__.UiApp
import uniffi.__CRATE__.DrawCmd
import uniffi.__CRATE__.Insets
import uniffi.__CRATE__.PointerPhase
import uniffi.__CRATE__.TextAlign

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // Rust lays out against the insets and the keyboard height it is given: the system must not pan the window as well.
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING)
        // Debug aid for screenshots: `am start ... --ei autoplay N` presses "+" N times.
        val autoplay = intent.getIntExtra("autoplay", 0)
        setContent { RustView(filesDir.absolutePath, autoplay, intent.getStringExtra("rustCanvasOmit")) }
    }
}

/**
 * The only view in the app. It reports its size, forwards touches to the Rust `UiApp`,
 * and paints the draw commands Rust returns. No layout, rules or state live here.
 * Rust works in dp, so every coordinate is divided / multiplied by the screen density.
 */
@Composable
fun RustView(dataDir: String, autoplay: Int, rustCanvasOmit: String? = null) {
    val app = remember { UiApp(dataDir).also { if (autoplay > 0) it.autoplay(autoplay.toUInt()) } }
    // Runs plugin calls (haptics, clipboard, ...) on the native side; see RustCanvasPlugins.kt (generated). Before the first scene().
    val context = LocalContext.current
    val plugins = remember { RustCanvasPluginHost(context as Activity, rustCanvasApp(app), rustCanvasPlugins, rustCanvasOmit) }
    // Rust's bundled PNG icons, decoded once.
    val images = remember {
        app.images().associate { it.name to BitmapFactory.decodeByteArray(it.png, 0, it.png.size).asImageBitmap() }
    }
    // The project's font (assets/fonts), shared with Rust so it measures what is drawn here.
    val fonts = remember { loadFonts(context, app) }
    // One paint for all text: allocating one per text command per frame is what made frames slow.
    val textPaint = remember { android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG) }
    // The native widgets of this frame (the `Native` entries at the end of `scene()`): reused, so a frame allocates nothing for them.
    val natives = remember { ArrayList<RustCanvasSlot>() }
    // One GPU layer per `DrawCmd.Backdrop` of a frame: the commands under it are replayed into it and blurred by RenderEffect.
    val graphicsContext = LocalGraphicsContext.current
    val glass = remember { ArrayList<GraphicsLayer>() }
    DisposableEffect(Unit) { onDispose { glass.forEach { graphicsContext.releaseGraphicsLayer(it) }; glass.clear() } }
    // The size and insets Rust was last told (not state: only the draw pass reads it).
    val lastLayout = remember { object { var value = FloatArray(0) } }
    // Bumped when Rust says the scene changed, so the canvas repaints.
    var frame by remember { mutableIntStateOf(0) }
    val density = LocalDensity.current
    // The system insets WITHOUT the keyboard (`Ui::bar_inset` keeps a tab bar behind it); the keyboard goes to Rust separately.
    val insets = WindowInsets.systemBars.union(WindowInsets.displayCutout)
    val ime = WindowInsets.ime
    val layoutDir = LocalLayoutDirection.current

    val d = density.density
    // Rust rounds its touch slop up to whole device pixels with this (runs at start and when it changes).
    remember(d) { app.setDensity(d) }
    // dp scrolled per mouse-wheel / trackpad notch (Compose reports those deltas in notches).
    val wheelDp = remember(d) {
        (if (Build.VERSION.SDK_INT >= 26) ViewConfiguration.get(context).scaledVerticalScrollFactor else 64f * d) / d
    }

    // True while a Rust text field has focus: the keyboard is up.
    var keyboard by remember { mutableStateOf(false) }
    // The key where Return is on that keyboard (`App::return_key`).
    var returnKey by remember { mutableStateOf(HostReturnKey.RETURN) }

    // True while the Rust app can go back: the system back press is then Rust's `back`, not "leave".
    var canGoBack by remember { mutableStateOf(false) }
    BackHandler(enabled = canGoBack) { if (app.back()) frame++ }

    // True when Rust picked the dark theme (read in composition, so it only recomposes on change).
    var dark by remember { mutableStateOf(false) }

    // Plugin events arrived: repaint. A deep link the activity was opened with is the lifecycle plugin's `Url`.
    DisposableEffect(Unit) {
        plugins.onWake = { frame++ }
        plugins.mountNative()  // the real views of native widgets, above the canvas
        (context as Activity).intent?.data?.let { plugins.deepLink(it) }
        onDispose { plugins.stop() }
    }

    // Set while the loop below has another frame coming; a draw made at rest asks Rust again (see the Canvas).
    val ticking = remember { booleanArrayOf(false) }

    // While Rust animates, ask for a frame, repaint, and ask again; it stops by itself.
    // `frame` is read inside snapshotFlow, not in composition: a new frame only repaints the canvas
    // instead of recomposing the whole view and restarting an effect every frame.
    LaunchedEffect(Unit) {
        snapshotFlow { frame }.collect {
            val status = app.status() // one JNA call: each one costs ~0.5 ms on a low-end phone
            if (status.keyboard != keyboard) keyboard = status.keyboard
            if (status.returnKey != returnKey) returnKey = status.returnKey
            if (status.dark != dark) dark = status.dark
            if (status.back != canGoBack) canGoBack = status.back
            plugins.pump(status.calls) // zero on idle frames: no extra call into Rust
            ticking[0] = status.animating
            if (status.animating) {
                withFrameNanos { }
                frame++
            }
        }
    }

    // Agent inbox: Rust runs commands an agent dropped in `agent-in.txt` (see README). The data dir
    // is watched instead of polled: each poll call through JNA cost ~3 ms on a low-end phone.
    DisposableEffect(Unit) {
        val main = Handler(Looper.getMainLooper())
        val pump = Runnable { if (app.agentPump()) frame++ }
        @Suppress("DEPRECATION")
        val watcher = object : FileObserver(dataDir, CLOSE_WRITE or MOVED_TO) {
            override fun onEvent(event: Int, path: String?) {
                if (path == "agent-in.txt") main.post(pump)
            }
        }
        watcher.startWatching()
        main.post(pump) // a command may already be waiting
        onDispose { watcher.stopWatching() }
    }

    // Match the system bar icons to the theme Rust picked.
    val view = LocalView.current
    SideEffect {
        val controls = WindowCompat.getInsetsController((view.context as Activity).window, view)
        controls.isAppearanceLightStatusBars = !dark
        controls.isAppearanceLightNavigationBars = !dark
    }
    Box(Modifier.fillMaxSize()) {
    // Hidden view that owns the keyboard: Rust decides when it is needed.
    AndroidView(
        modifier = Modifier.size(1.dp),
        factory = { ctx ->
            KeyCatcher(ctx).also {
                it.onText = { text -> if (app.textInput(text)) frame++ }
                it.onKey = { key -> if (app.key(key)) frame++ }
            }
        },
        update = { it.setReturnKey(returnKey); it.setActive(keyboard) },
    )
    Canvas(
        Modifier
            .fillMaxSize()
            .pointerInput(Unit) {
                awaitPointerEventScope {
                    while (true) {
                        val event = awaitPointerEvent()
                        val change = event.changes.first()
                        if (event.type == PointerEventType.Scroll) {
                            val s = change.scrollDelta
                            if (app.wheel(change.position.x / d, change.position.y / d, s.x * wheelDp, s.y * wheelDp)) frame++
                            change.consume()
                            continue
                        }
                        // Every finger goes to Rust with its pointer id; Rust decides what they mean (tap, scroll, pinch).
                        for (c in event.changes) {
                            val phase = when {
                                c.pressed && !c.previousPressed -> PointerPhase.DOWN
                                c.pressed && (event.changes.size == 1 || c.position != c.previousPosition) -> PointerPhase.MOVE
                                !c.pressed && c.previousPressed -> PointerPhase.UP
                                else -> continue
                            }
                            val id = (c.id.value and 0x7fffffff).toUInt()
                            // Every sample the panel took since the last event, so a fast stroke stays a curve.
                            if (phase == PointerPhase.MOVE) for (h in c.historical) {
                                if (app.touch(id, phase, h.position.x / d, h.position.y / d)) frame++
                            }
                            if (app.touch(id, phase, c.position.x / d, c.position.y / d)) frame++
                            c.consume()
                        }
                    }
                }
            }
    ) {
        frame // read so Compose repaints when it changes
        // Rust only needs to hear about a change, not every frame (each call costs ~1 ms on a low-end phone).
        val w = size.width / d
        val h = size.height / d
        val top = insets.getTop(density) / d
        val left = insets.getLeft(density, layoutDir) / d
        val bottom = insets.getBottom(density) / d
        val right = insets.getRight(density, layoutDir) / d
        val keyboardHeight = ime.getBottom(density) / d  // from the screen bottom, like iOS's keyboard frame
        val layout = floatArrayOf(w, h, top, left, bottom, right, keyboardHeight)
        if (!layout.contentEquals(lastLayout.value)) {
            lastLayout.value = layout
            app.setKeyboardHeight(keyboardHeight)
            app.resize(w, h, Insets(top = top, left = left, bottom = bottom, right = right))
        }
        natives.clear()
        val cmds = app.scene()
        var backdrops = 0
        for ((i, cmd) in cmds.withIndex()) {
            if (cmd is DrawCmd.Backdrop) {
                if (glass.size <= backdrops) glass.add(graphicsContext.createGraphicsLayer())
                drawBackdrop(cmd, cmds, i, d, images, textPaint, fonts, glass[backdrops++])
            } else draw(cmd, d, images, textPaint, fonts, natives)
        }
        plugins.place(natives, d)  // the views move with this very frame
        // `view()` declares its animation (`animate_until`) only while it is drawn, after the change that caused this draw
        // was already asked about. While at rest, ask again once the draw is done: tied to the draw itself, not to a count
        // of frames, so a slow first paint or a stalled main thread cannot slip in between.
        if (!ticking[0]) view.post {
            val status = app.status()
            plugins.pump(status.calls)
            if (status.animating) frame++
        }
    }
    // TalkBack: Rust's accessibility nodes as invisible semantic boxes over the canvas (Rust works in dp).
    // `--ez rustCanvasA11y true` forces it for screenshots and dumps (debug aid).
    val touchExploration = (context.getSystemService(Context.ACCESSIBILITY_SERVICE) as AccessibilityManager).isTouchExplorationEnabled ||
        (context as Activity).intent.getBooleanExtra("rustCanvasA11y", false)
    if (touchExploration) {
        for (n in remember(frame) { app.accessibility() }) {
            Box(Modifier.offset(n.x.dp, n.y.dp).size(n.w.dp, n.h.dp).semantics(mergeDescendants = true) {
                contentDescription = n.label  // a paragraph is one node: the whole text
                n.live?.let { liveRegion = if (it == A11yLive.ASSERTIVE) LiveRegionMode.Assertive else LiveRegionMode.Polite }
                n.value?.let { stateDescription = it }
                n.checked?.let { toggleableState = if (it) ToggleableState.On else ToggleableState.Off }
                n.selected?.let { selected = it }
                if (n.role == A11yRole.SWITCH) role = Role.Switch
                else if (n.role == A11yRole.CHECKBOX) role = Role.Checkbox
                else if (n.role == A11yRole.BUTTON || n.role == A11yRole.TEXT_FIELD) role = Role.Button
                if (!n.enabled) disabled()
                n.action?.let { id -> if (n.enabled) onClick { app.perform(id); frame++; true } }
                n.id?.let { id -> if (n.role == A11yRole.SCROLL_AREA) scrollBy { _, y -> app.runCommand("scroll $id by ${y / d}"); frame++; true } }
            })
        }
    }
    }
}

/**
 * A 1-dp invisible view that takes keyboard focus while Rust wants the keyboard. It only forwards:
 * committed or composing text becomes `textInput` (a composing word is replaced as it changes),
 * delete and enter become keys. Rust owns the text.
 */
class KeyCatcher(context: Context) : View(context) {
    var onText: (String) -> Unit = {}
    var onKey: (HostKey) -> Unit = {}
    private var composing = 0
    private var action = EditorInfo.IME_ACTION_UNSPECIFIED

    init {
        isFocusable = true
        isFocusableInTouchMode = true
    }

    fun setActive(active: Boolean) {
        val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
        if (active) {
            if (!hasFocus()) requestFocus()
            imm.showSoftInput(this, 0)
        } else {
            composing = 0
            imm.hideSoftInputFromWindow(windowToken, 0)
            clearFocus()
        }
    }

    /** The label of the Return key: a change restarts the input so a keyboard that is already up shows it. */
    fun setReturnKey(key: HostReturnKey) {
        val next = when (key) {
            HostReturnKey.RETURN -> EditorInfo.IME_ACTION_UNSPECIFIED
            HostReturnKey.DONE -> EditorInfo.IME_ACTION_DONE
            HostReturnKey.SEARCH -> EditorInfo.IME_ACTION_SEARCH
        }
        if (next == action) return
        action = next
        // Also without focus: after `clearFocus` the input method can still serve this view, and focusing it again
        // then reuses the old connection, with the old key. A no-op when the view is not served.
        (context.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager).restartInput(this)
    }

    override fun onCheckIsTextEditor() = true

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection {
        outAttrs.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        outAttrs.imeOptions = action or EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
        composing = 0
        return object : BaseInputConnection(this, false) {
            // A composing word is shown live: replace what the last call inserted.
            private fun replaceComposing(text: CharSequence) {
                repeat(composing) { onKey(HostKey.BACKSPACE) }
                composing = 0
                if (text.isNotEmpty()) onText(text.toString())
            }
            override fun setComposingText(text: CharSequence, newCursorPosition: Int): Boolean {
                replaceComposing(text)
                composing = text.length
                return true
            }
            override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
                replaceComposing(text)
                return true
            }
            override fun finishComposingText(): Boolean {
                composing = 0
                return true
            }
            override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
                repeat(beforeLength) { onKey(HostKey.BACKSPACE) }
                composing = 0
                return true
            }
            override fun sendKeyEvent(event: KeyEvent): Boolean {
                if (event.action == KeyEvent.ACTION_DOWN) handleKey(event)
                return true
            }
            override fun performEditorAction(actionCode: Int): Boolean {
                onKey(HostKey.ENTER)
                return true
            }
        }
    }

    private fun handleKey(event: KeyEvent): Boolean = when (event.keyCode) {
        KeyEvent.KEYCODE_DEL -> { onKey(HostKey.BACKSPACE); true }
        KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> { onKey(HostKey.ENTER); true }
        else -> {
            val c = event.unicodeChar
            if (c != 0 && !event.isCtrlPressed) { onText(String(Character.toChars(c))); true } else false
        }
    }

    // Hardware keyboards and `adb shell input` arrive as plain key events.
    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean = handleKey(event) || super.onKeyDown(keyCode, event)
}

/** The project's regular and bold faces; the same pair Rust measures with. */
class HostFonts(val regular: Typeface, val bold: Typeface)

/**
 * Loads the font files in `assets/fonts` (a file named `*Bold*` is the bold face, one file serves for both:
 * the rule in `rustcanvas/src/text.rs`), hands their bytes to Rust and returns the faces to paint with. Null (system
 * font, Rust measures approximately) when there is no font or Rust cannot read it.
 */
fun loadFonts(context: Context, app: UiApp): HostFonts? = try {
    val files = (context.assets.list("fonts") ?: emptyArray()).filter { it.endsWith(".ttf", true) || it.endsWith(".otf", true) }.sorted()
    val boldFile = files.firstOrNull { it.contains("bold", true) }
    val regularFile = files.firstOrNull { !it.contains("bold", true) } ?: files.firstOrNull()
    if (regularFile == null) null else {
        fun bytes(name: String) = context.assets.open("fonts/$name").use { it.readBytes() }
        if (!app.setFonts(bytes(regularFile), boldFile?.let { bytes(it) })) null else {
            val regular = Typeface.createFromAsset(context.assets, "fonts/$regularFile")
            HostFonts(regular, boldFile?.let { Typeface.createFromAsset(context.assets, "fonts/$it") } ?: regular)
        }
    }
} catch (e: Exception) {
    null
}

private fun DrawScope.draw(cmd: DrawCmd, d: Float, images: Map<String, ImageBitmap>, paint: android.graphics.Paint, fonts: HostFonts?, natives: MutableList<RustCanvasSlot>) {
    when (cmd) {
        // A real view, placed by `plugins.place`; the placeholder was drawn by the commands before it.
        is DrawCmd.Native -> natives.add(RustCanvasSlot(cmd.id, cmd.ns, cmd.kind, cmd.x, cmd.y, cmd.w, cmd.h, cmd.vx, cmd.vy, cmd.vw, cmd.vh, cmd.radius, cmd.alpha, cmd.live, cmd.interactive))
        is DrawCmd.PushClip -> drawIntoCanvas { canvas ->
            canvas.save()
            canvas.clipRect(cmd.x * d, cmd.y * d, (cmd.x + cmd.w) * d, (cmd.y + cmd.h) * d)
        }
        is DrawCmd.PopClip -> drawIntoCanvas { it.restore() }
        is DrawCmd.Backdrop -> {}  // drawn by `drawBackdrop` (it needs the commands before it)
        is DrawCmd.RoundRect -> drawRoundRect(
            color = Color(cmd.color.toLong() and 0xFFFFFFFFL),
            topLeft = Offset(cmd.x * d, cmd.y * d),
            size = Size(cmd.w * d, cmd.h * d),
            cornerRadius = CornerRadius(cmd.radius * d),
        )
        is DrawCmd.Image -> images[cmd.name]?.let { image ->
            // Template image: only its alpha is used, painted with the tint.
            withTransform({
                translate(cmd.x * d, cmd.y * d)
                scale(cmd.w * d / image.width, cmd.h * d / image.height, pivot = Offset.Zero)
            }) {
                drawImage(
                    image,
                    colorFilter = ColorFilter.tint(Color(cmd.tint.toLong() and 0xFFFFFFFFL)),
                    filterQuality = FilterQuality.High,
                )
            }
        }
        is DrawCmd.Sprite -> images[cmd.name]?.let { image ->
            // Own colors: crop (src, pixels), scale into the box, flip around its center, rotate around the pivot, tint.
            val src = cmd.src
            val sx = src?.get(0)?.roundToInt() ?: 0
            val sy = src?.get(1)?.roundToInt() ?: 0
            val sw = src?.get(2)?.roundToInt() ?: image.width
            val sh = src?.get(3)?.roundToInt() ?: image.height
            if (sw <= 0 || sh <= 0 || cmd.w <= 0f || cmd.h <= 0f) return@let
            withTransform({
                rotate(Math.toDegrees(cmd.rot.toDouble()).toFloat(), pivot = Offset((cmd.x + cmd.px * cmd.w) * d, (cmd.y + cmd.py * cmd.h) * d))
                scale(if (cmd.flipX) -1f else 1f, if (cmd.flipY) -1f else 1f, pivot = Offset((cmd.x + cmd.w / 2) * d, (cmd.y + cmd.h / 2) * d))
                translate(cmd.x * d, cmd.y * d)
                scale(cmd.w * d / sw, cmd.h * d / sh, pivot = Offset.Zero)
            }) {
                drawImage(
                    image,
                    srcOffset = IntOffset(sx, sy),
                    srcSize = IntSize(sw, sh),
                    dstOffset = IntOffset.Zero,
                    dstSize = IntSize(sw, sh),
                    colorFilter = if (cmd.tint == 0xFFFFFFFFu) null else ColorFilter.tint(Color(cmd.tint.toLong() and 0xFFFFFFFFL), BlendMode.Modulate),
                    filterQuality = FilterQuality.High,
                )
            }
        }
        is DrawCmd.Line -> drawLine(
            color = Color(cmd.color.toLong() and 0xFFFFFFFFL),
            start = Offset(cmd.x1 * d, cmd.y1 * d),
            end = Offset(cmd.x2 * d, cmd.y2 * d),
            strokeWidth = cmd.width * d,
            cap = StrokeCap.Round,
        )
        is DrawCmd.Path -> {
            val path = Path()
            for (i in 0 until cmd.points.size - 1 step 2) {
                val x = cmd.points[i] * d
                val y = cmd.points[i + 1] * d
                if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
            }
            if (cmd.closed) path.close()
            if (cmd.fill shr 24 != 0u) drawPath(path, Color(cmd.fill.toLong() and 0xFFFFFFFFL))
            if (cmd.stroke shr 24 != 0u && cmd.width > 0f) {
                drawPath(path, Color(cmd.stroke.toLong() and 0xFFFFFFFFL), style = Stroke(cmd.width * d, cap = StrokeCap.Round, join = StrokeJoin.Round))
            }
        }
        is DrawCmd.Text -> drawIntoCanvas { canvas ->
            paint.apply {
                color = cmd.color.toInt()
                textSize = cmd.size * d
                textAlign = when (cmd.align) {
                    TextAlign.CENTER -> android.graphics.Paint.Align.CENTER
                    TextAlign.LEFT -> android.graphics.Paint.Align.LEFT
                    TextAlign.RIGHT -> android.graphics.Paint.Align.RIGHT
                }
                typeface = if (fonts != null) (if (cmd.bold) fonts.bold else fonts.regular)
                    else if (cmd.bold) Typeface.DEFAULT_BOLD else Typeface.DEFAULT
            }
            // Center the glyphs vertically in the box.
            val baseline = (cmd.y + cmd.h / 2) * d - (paint.ascent() + paint.descent()) / 2
            val anchorX = when (cmd.align) {
                TextAlign.CENTER -> cmd.x + cmd.w / 2
                TextAlign.LEFT -> cmd.x
                TextAlign.RIGHT -> cmd.x + cmd.w
            }
            canvas.nativeCanvas.drawText(cmd.text, anchorX * d, baseline, paint)
        }
    }
}

/** The box (px) a command can paint into, generously for rotated sprites; null for clips and native slots. */
private fun bounds(cmd: DrawCmd, d: Float): Rect? = when (cmd) {
    is DrawCmd.RoundRect -> Rect(cmd.x * d, cmd.y * d, (cmd.x + cmd.w) * d, (cmd.y + cmd.h) * d)
    is DrawCmd.Text -> Rect(cmd.x * d, cmd.y * d, (cmd.x + cmd.w) * d, (cmd.y + cmd.h) * d)
    is DrawCmd.Image -> Rect(cmd.x * d, cmd.y * d, (cmd.x + cmd.w) * d, (cmd.y + cmd.h) * d)
    is DrawCmd.Sprite -> { val m = maxOf(cmd.w, cmd.h); Rect((cmd.x - m) * d, (cmd.y - m) * d, (cmd.x + cmd.w + m) * d, (cmd.y + cmd.h + m) * d) }
    is DrawCmd.Line -> { val r = cmd.width / 2; Rect((minOf(cmd.x1, cmd.x2) - r) * d, (minOf(cmd.y1, cmd.y2) - r) * d, (maxOf(cmd.x1, cmd.x2) + r) * d, (maxOf(cmd.y1, cmd.y2) + r) * d) }
    is DrawCmd.Path -> {
        val r = cmd.width / 2
        val xs = cmd.points.filterIndexed { i, _ -> i % 2 == 0 }
        val ys = cmd.points.filterIndexed { i, _ -> i % 2 == 1 }
        if (ys.isEmpty()) null else Rect((xs.min() - r) * d, (ys.min() - r) * d, (xs.max() + r) * d, (ys.max() + r) * d)
    }
    is DrawCmd.Backdrop -> Rect(cmd.x * d, cmd.y * d, (cmd.x + cmd.w) * d, (cmd.y + cmd.h) * d)
    else -> null
}

/**
 * `DrawCmd.Backdrop`: a frosted-glass surface. The commands before it that reach into the (grown) rect are replayed
 * into a GPU layer with a Gaussian `RenderEffect` (API 31+), the layer is drawn through the rounded rect, then the tint and the rim.
 * Below API 31 the fallback colour is painted instead. Same look as the iOS host (`ContentView.drawBackdrop`).
 */
private fun DrawScope.drawBackdrop(cmd: DrawCmd.Backdrop, cmds: List<DrawCmd>, upTo: Int, d: Float, images: Map<String, ImageBitmap>, paint: android.graphics.Paint, fonts: HostFonts?, layer: GraphicsLayer) {
    fun argb(v: UInt) = Color(v.toLong() and 0xFFFFFFFFL)
    val rect = Rect(cmd.x * d, cmd.y * d, (cmd.x + cmd.w) * d, (cmd.y + cmd.h) * d)
    val shape = Path().apply { addRoundRect(RoundRect(rect, CornerRadius(cmd.radius * d))) }
    if (Build.VERSION.SDK_INT < 31 || cmd.blur <= 0f) {
        drawPath(shape, argb(cmd.fallback))
    } else {
        val sigma = cmd.blur * d
        val area = rect.inflate(sigma * 3)
        layer.renderEffect = BlurEffect(sigma, sigma, TileMode.Clamp)
        layer.colorFilter = ColorFilter.colorMatrix(ColorMatrix().apply { setToSaturation(1.5f) })
        val unused = ArrayList<RustCanvasSlot>()
        layer.record(size = IntSize(size.width.toInt(), size.height.toInt())) {
            // Clips are replayed (they must stay balanced); only paints that reach the area are redrawn.
            for (i in 0 until upTo) {
                val c = cmds[i]
                if (c is DrawCmd.PushClip || c is DrawCmd.PopClip) { draw(c, d, images, paint, fonts, unused); continue }
                val b = bounds(c, d) ?: continue
                if (c is DrawCmd.Backdrop || !b.overlaps(area)) continue
                draw(c, d, images, paint, fonts, unused)
            }
        }
        clipPath(shape) { drawLayer(layer) }
        drawPath(shape, argb(cmd.tint))
    }
    if (cmd.edge shr 24 != 0u) {
        val inner = Path().apply { addRoundRect(RoundRect(rect.deflate(0.5f * d), CornerRadius(maxOf(cmd.radius - 0.5f, 0f) * d))) }
        drawPath(inner, argb(cmd.edge), style = Stroke(width = d))
    }
}

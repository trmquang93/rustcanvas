package io.github.trmquang93.rustcanvas.plugin

import android.app.Activity
import android.content.Context
import android.graphics.Outline
import android.graphics.Rect
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.widget.FrameLayout
import org.json.JSONObject

/** One native view the frame places (Rust `NativeSlot`, in dp): where it goes and what the user can see. */
data class RustCanvasSlot(
    val id: String, val ns: String, val kind: String,
    val x: Float, val y: Float, val w: Float, val h: Float,
    /** The part of the rectangle that is on screen (scroll clips applied); empty = hidden. */
    val vx: Float, val vy: Float, val vw: Float, val vh: Float,
    val radius: Float, val alpha: Float,
    /** False while the view must be hidden (an outgoing screen): the placeholder shows instead. */
    val live: Boolean,
    /** False: the canvas keeps the touches. */
    val interactive: Boolean,
)

/** The view half of a widget plugin: one platform view for one slot id. */
interface RustCanvasWidget {
    /** The real platform view. The layer positions and clips it; the widget never sets its frame. */
    val view: View

    /** Main thread: the props of the first `native.props` and after every change. */
    fun update(props: JSONObject)

    /** `native.cmd`: an imperative command (`fit`, `seek`). Unknown commands are ignored. */
    fun command(name: String, args: JSONObject) {}

    /** The slot is gone for good (`native.destroy`): stop work, drop listeners. */
    fun destroy() {}
}

/** Tells Rust what the view did: `emit("moved", JSONObject().put("lat", 1.0))` arrives as a `native.event`. Any thread. */
typealias RustCanvasWidgetEmit = (event: String, data: Any?) -> Unit

/** A plugin whose native half provides views. Implement it next to [RustCanvasPlugin] on the same class. */
interface RustCanvasWidgetProvider {
    /** Main thread. Null = this plugin has no such [kind] (Rust shows the placeholder and says why). */
    fun makeWidget(activity: Activity, kind: String, id: String, emit: RustCanvasWidgetEmit): RustCanvasWidget?
}

/**
 * The views of every widget plugin, above the canvas: a plain view group added over the Compose content and moved
 * imperatively, so a frame costs no recomposition. The host hands it each frame's slots ([RustCanvasPluginHost.place]) from
 * the canvas's own draw pass, so views follow what the canvas paints in the same frame: scroll, a navigation slide,
 * rotation and the keyboard all arrive as new slots, nothing animates here.
 */
class RustCanvasNativeLayer(context: Context) : ViewGroup(context) {
    internal var widgetFor: (String) -> RustCanvasWidget? = { null }
    private val cells = HashMap<String, Cell>()
    private var order = ""

    /** One slot's wrapper: the whole view, moved by translation, clipped to the visible part and to its corner radius. */
    private class Cell(context: Context, val widget: RustCanvasWidget) : FrameLayout(context) {
        var last: RustCanvasSlot? = null
        var density = 1f
        var pw = 0
        var ph = 0
        var interactive = true
        private var corner = 0f

        init {
            addView(widget.view, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
            outlineProvider = object : ViewOutlineProvider() {
                override fun getOutline(view: View, outline: Outline) {
                    outline.setRoundRect(0, 0, view.width, view.height, corner)
                }
            }
            clipToOutline = true
        }

        fun setCorner(px: Float) {
            if (px != corner) {
                corner = px
                invalidateOutline()
            }
        }

        /** The canvas keeps a touch the view does not own, or one that lands on the clipped-away part. */
        override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
            if (ev.actionMasked == MotionEvent.ACTION_DOWN) {
                val c = clipBounds
                touchOwned = interactive && (c == null || c.contains(ev.x.toInt(), ev.y.toInt()))
            }
            return touchOwned && super.dispatchTouchEvent(ev)
        }

        private var touchOwned = false
    }

    /** Empty space belongs to the canvas below: only the views themselves take touches. */
    override fun onTouchEvent(event: MotionEvent): Boolean = false

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        for (i in 0 until childCount) {
            val c = getChildAt(i) as Cell
            // A view may swap its own children later (a banner's refresh): they are measured only here.
            c.measure(MeasureSpec.makeMeasureSpec(c.pw, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(c.ph, MeasureSpec.EXACTLY))
            c.layout(0, 0, c.pw, c.ph)
        }
    }

    /** Puts every view at its slot. Slots whose widget is not created yet wait for the next frame. Main thread. */
    fun place(slots: List<RustCanvasSlot>, density: Float) {
        if (slots.isEmpty() && cells.isEmpty()) return
        val seen = HashSet<String>()
        val views = ArrayList<Cell>(slots.size)
        for (s in slots) {
            val w = widgetFor(s.id) ?: continue
            var cell = cells[s.id]
            if (cell != null && cell.widget !== w) { removeView(cell); cell = null }
            if (cell == null) {
                cell = Cell(context, w)
                cells[s.id] = cell
                addView(cell)
            }
            seen.add(s.id)
            views.add(cell)
            if (cell.last == s) continue
            cell.last = s
            val hidden = !s.live || s.vw <= 0f || s.vh <= 0f || s.alpha <= 0f
            cell.visibility = if (hidden) GONE else VISIBLE
            if (hidden) continue
            val pw = Math.round(s.w * density)
            val ph = Math.round(s.h * density)
            if (pw != cell.pw || ph != cell.ph) {
                cell.pw = pw
                cell.ph = ph
                cell.measure(MeasureSpec.makeMeasureSpec(pw, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(ph, MeasureSpec.EXACTLY))
                cell.layout(0, 0, pw, ph)
            }
            cell.translationX = s.x * density
            cell.translationY = s.y * density
            val clip = Rect(
                Math.round((s.vx - s.x) * density), Math.round((s.vy - s.y) * density),
                Math.round((s.vx + s.vw - s.x) * density), Math.round((s.vy + s.vh - s.y) * density),
            )
            cell.clipBounds = if (clip.left <= 0 && clip.top <= 0 && clip.right >= pw && clip.bottom >= ph) null else clip
            cell.setCorner(s.radius * density)
            cell.alpha = s.alpha
            cell.interactive = s.interactive
        }
        for ((id, c) in cells) if (id !in seen && c.visibility != GONE) { c.visibility = GONE; c.last = null }
        val key = slots.joinToString("\u0001") { it.id }
        if (key != order) {
            order = key
            for (c in views) c.bringToFront()
        }
    }

    internal fun remove(id: String) {
        cells.remove(id)?.let { removeView(it) }
    }
}

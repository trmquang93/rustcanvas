package io.github.trmquang93.rustcanvas.plugin

import android.view.View
import android.view.View.MeasureSpec
import android.widget.FrameLayout
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NativeLayerTest {
    /** A banner's refresh swaps the ad view inside the widget's view: the new one must get a size, or the banner is blank. */
    @Test fun aChildSwappedInLaterIsMeasured() {
        val context = RuntimeEnvironment.getApplication()
        val host = FrameLayout(context)
        host.addView(View(context))
        val layer = RustCanvasNativeLayer(context)
        layer.widgetFor = {
            object : RustCanvasWidget {
                override val view = host
                override fun update(props: JSONObject) {}
            }
        }
        fun traverse() {
            layer.measure(MeasureSpec.makeMeasureSpec(1080, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(1920, MeasureSpec.EXACTLY))
            layer.layout(0, 0, 1080, 1920)
        }
        layer.place(listOf(RustCanvasSlot("ad", "ads", "banner", 0f, 0f, 320f, 50f, 0f, 0f, 320f, 50f, 0f, 1f, true, true)), 1f)
        traverse()

        val refreshed = View(context)
        host.removeAllViews()
        host.addView(refreshed)
        traverse()

        assertEquals(320, refreshed.width)
        assertEquals(50, refreshed.height)
    }
}

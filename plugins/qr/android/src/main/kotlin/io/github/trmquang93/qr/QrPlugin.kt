package io.github.trmquang93.qr

import android.Manifest
import android.content.Intent
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.NotFoundException
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import io.github.trmquang93.rustcanvas.plugin.RustCanvasCall
import io.github.trmquang93.rustcanvas.plugin.RustCanvasEnv
import io.github.trmquang93.rustcanvas.plugin.RustCanvasPlugin
import java.util.concurrent.Executors

/** Kotlin half of the `qr` plugin: `scan {title, hints}` shows a full-screen camera and replies `{text}`, or fails with `cancelled`, `denied` or `no camera`. */
class QrPlugin : RustCanvasPlugin {
    override val ns = "qr"
    override val api = 1
    private lateinit var env: RustCanvasEnv

    override fun start(env: RustCanvasEnv) { this.env = env }

    override fun call(call: RustCanvasCall) {
        if (call.op != "scan") return env.ctx.fail(call.token, "unknown op '${call.op}'")
        if (QrScanActivity.done != null) return env.ctx.fail(call.token, "cancelled") // one scanner at a time
        QrScanActivity.done = { text, why -> if (text != null) env.ctx.reply(call.token, mapOf("text" to text)) else env.ctx.fail(call.token, why) }
        val hints = call.args.optJSONArray("hints")
        env.activity.startActivity(
            Intent(env.activity, QrScanActivity::class.java)
                .putExtra("title", call.args.optString("title"))
                .putExtra("hints", Array(hints?.length() ?: 0) { hints!!.optString(it) }),
        )
    }
}

/** Its own activity, so it can ask for the camera permission and owns the camera's lifecycle. */
class QrScanActivity : ComponentActivity() {
    private val reader = MultiFormatReader().apply { setHints(mapOf(DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE), DecodeHintType.TRY_HARDER to true)) }
    private val worker = Executors.newSingleThreadExecutor()
    private lateinit var preview: PreviewView
    private lateinit var torch: TextView
    private var camera: Camera? = null
    private var torchOn = false
    private val ask = registerForActivityResult(ActivityResultContracts.RequestPermission()) { ok -> if (ok) open() else finish(null, "denied") }

    private fun dp(v: Int) = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), resources.displayMetrics).toInt()

    private fun pill(label: String, description: String, action: () -> Unit) = TextView(this).apply {
        text = label
        contentDescription = description
        textSize = 18f
        gravity = Gravity.CENTER
        setTextColor(Color.WHITE)
        background = GradientDrawable().apply { setColor(0x80000000.toInt()); cornerRadius = dp(22).toFloat() }
        setOnClickListener { action() }
    }

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        preview = PreviewView(this)
        torch = pill("\u26A1", "Torch") {
            torchOn = !torchOn
            camera?.cameraControl?.enableTorch(torchOn)
        }.apply { visibility = View.GONE }
        val close = pill("\u2715", "Cancel") { finish(null, "cancelled") }
        val title = TextView(this).apply {
            text = intent.getStringExtra("title")
            setTextColor(Color.WHITE)
            textSize = 17f
            setShadowLayer(dp(4).toFloat(), 0f, 0f, Color.BLACK) // readable over a white wall or screen
            gravity = Gravity.CENTER
        }
        val hints = intent.getStringArrayExtra("hints").orEmpty()
        val list = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(10), dp(20), dp(10))
            background = GradientDrawable().apply { setColor(0x99000000.toInt()); cornerRadius = dp(18).toFloat() }
            visibility = if (hints.isEmpty()) View.GONE else View.VISIBLE
            hints.forEachIndexed { i, hint ->
                addView(TextView(context).apply { text = "${i + 1}.  $hint"; setTextColor(Color.WHITE); textSize = 15f; setPadding(0, dp(6), 0, dp(6)) })
            }
        }
        val wrap = FrameLayout.LayoutParams.WRAP_CONTENT
        val match = FrameLayout.LayoutParams.MATCH_PARENT
        val root = FrameLayout(this).apply {
            setBackgroundColor(Color.BLACK)
            addView(preview)
            addView(title, FrameLayout.LayoutParams(match, dp(44), Gravity.TOP).apply { setMargins(dp(72), dp(8), dp(72), 0) })
            addView(close, FrameLayout.LayoutParams(dp(44), dp(44), Gravity.TOP or Gravity.START).apply { setMargins(dp(16), dp(8), 0, 0) })
            addView(torch, FrameLayout.LayoutParams(dp(44), dp(44), Gravity.TOP or Gravity.END).apply { setMargins(0, dp(8), dp(16), 0) })
            addView(list, FrameLayout.LayoutParams(match, wrap, Gravity.BOTTOM).apply { setMargins(dp(16), 0, dp(16), dp(16)) })
            // Keep the controls clear of the status and navigation bars.
            setOnApplyWindowInsetsListener { v, insets ->
                @Suppress("DEPRECATION")
                v.setPadding(0, insets.systemWindowInsetTop, 0, insets.systemWindowInsetBottom)
                insets
            }
        }
        setContentView(root)
        ask.launch(Manifest.permission.CAMERA)
    }

    private fun open() {
        val pending = ProcessCameraProvider.getInstance(this)
        pending.addListener({
            try {
                val frames = ImageAnalysis.Builder().setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST).build()
                frames.setAnalyzer(worker, ::read)
                val shown = Preview.Builder().build().also { it.surfaceProvider = preview.surfaceProvider }
                val bound = pending.get().bindToLifecycle(this, CameraSelector.DEFAULT_BACK_CAMERA, shown, frames)
                camera = bound
                if (bound.cameraInfo.hasFlashUnit()) torch.visibility = View.VISIBLE
            } catch (e: Exception) {
                finish(null, "no camera")
            }
        }, ContextCompat.getMainExecutor(this))
    }

    /** One camera frame, on [worker]: a QR code is black on white, so the brightness plane is enough. */
    private fun read(frame: ImageProxy) = frame.use {
        val plane = it.planes[0]
        val data = ByteArray(plane.buffer.remaining()).also(plane.buffer::get)
        val source = PlanarYUVLuminanceSource(data, plane.rowStride, it.height, 0, 0, it.width, it.height, false)
        try {
            val text = reader.decodeWithState(BinaryBitmap(HybridBinarizer(source))).text
            runOnUiThread { finish(text, "") }
        } catch (_: NotFoundException) {
        } finally {
            reader.reset()
        }
    }

    private fun finish(text: String?, why: String) {
        done?.invoke(text, why)
        done = null
        finish()
    }

    override fun onDestroy() {
        super.onDestroy()
        worker.shutdown()
        if (isFinishing) { done?.invoke(null, "cancelled"); done = null } // the back gesture
    }

    companion object { var done: ((String?, String) -> Unit)? = null }
}

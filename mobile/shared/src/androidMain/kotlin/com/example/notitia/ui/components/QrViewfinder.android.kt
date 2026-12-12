package com.example.notitia.ui.components

import android.util.Size
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import java.util.concurrent.Executors

// The QR of a computer holds its address, its key and a secret: 720p reads it from a comfortable distance, where
// CameraX's 480p would want the phone close to the screen.
private val ANALYSED = Size(1280, 720)

// CameraX shows and analyses, ZXing reads: nothing leaves the phone, and no Google service sees the secret of the code.
@Composable
actual fun QrViewfinder(onRead: (String) -> Unit, modifier: Modifier) {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current
    val read by rememberUpdatedState(onRead)
    // TextureView, so the rounded corners of the frame clip it as any other view.
    val view = remember(context) {
        PreviewView(context).apply {
            implementationMode = PreviewView.ImplementationMode.COMPATIBLE
            scaleType = PreviewView.ScaleType.FILL_CENTER
        }
    }
    DisposableEffect(lifecycle, view) {
        val analysing = Executors.newSingleThreadExecutor()
        val preview = Preview.Builder().build().also { it.setSurfaceProvider(view.surfaceProvider) }
        val analysis = ImageAnalysis.Builder()
            .setResolutionSelector(
                ResolutionSelector.Builder()
                    .setResolutionStrategy(
                        ResolutionStrategy(ANALYSED, ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER),
                    )
                    .build(),
            )
            .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
            .build()
            .also { analysis -> analysis.setAnalyzer(analysing, QrReader { text -> view.post { read(text) } }) }
        val providing = ProcessCameraProvider.getInstance(context)
        var disposed = false
        providing.addListener(
            {
                // The screen may have gone while the camera was getting ready.
                if (disposed) return@addListener
                try {
                    providing.get().bindToLifecycle(lifecycle, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
                } catch (_: Exception) {
                    // No back camera, or one another app holds: the frame stays dark, and nothing is read.
                }
            },
            ContextCompat.getMainExecutor(context),
        )
        onDispose {
            disposed = true
            if (providing.isDone) runCatching { providing.get().unbind(preview, analysis) }
            analysis.clearAnalyzer()
            analysing.shutdown()
        }
    }
    AndroidView(factory = { view }, modifier = modifier)
}

// Reads the luminance of each frame, which is all a QR needs, in whatever way the camera is turned: ZXing finds a code
// at any angle. Each text is told once, until another comes into view.
private class QrReader(private val onText: (String) -> Unit) : ImageAnalysis.Analyzer {
    private val reader = QRCodeReader()
    private val hints = mapOf(DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE))
    private var last: String? = null

    override fun analyze(image: ImageProxy) {
        image.use {
            val luminance = it.planes[0]
            val bytes = ByteArray(luminance.buffer.remaining()).also { bytes -> luminance.buffer.get(bytes) }
            val source = PlanarYUVLuminanceSource(bytes, luminance.rowStride, it.height, 0, 0, it.width, it.height, false)
            val text = try {
                reader.decode(BinaryBitmap(HybridBinarizer(source)), hints).text
            } catch (_: Exception) {
                // No code in view, mostly: ReaderException. Anything else must not stop the analysis either.
                null
            } finally {
                reader.reset()
            }
            if (text != null && text != last) {
                last = text
                onText(text)
            }
        }
    }
}

package com.example.notitia.bridge

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.os.Build
import com.example.notitia.ai.ModelKind
import com.example.notitia.ai.OfferedModel
import java.io.File

// The models of whisper.cpp this app knows, the one it prefers first: each one this phone holds is offered, so that the
// core falls back on the next if it refuses one (docs/adr/0019-whisper.md).
private val whisper = listOf(
    "whisper-small-q8_0" to "ggml-small-q8_0.bin",
    "whisper-small-q5_1" to "ggml-small-q5_1.bin",
    "whisper-large-v3-turbo-q5_0" to "ggml-large-v3-turbo-q5_0.bin",
)

// The model files of the core on this phone, beside the meetings in the app's private folder, out of every backup. The
// store will deliver them (Play for On-device AI); in development, adb puts them there.
fun coreModels(context: Context): List<OfferedModel> {
    val folder = File(context.filesDir, "models")
    return whisper.mapNotNull { (name, file) ->
        File(folder, file).takeIf(File::isFile)?.let { OfferedModel(ModelKind.Speech, name, "whisper", it.path) }
    }
}

// How the previous process of the app ended, as Android tells it from Android 11 on: before, or when it cannot say,
// null, and the core counts a death during a call of its model as a crash.
fun lastExit(context: Context): ExitCause? {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return null
    val last = try {
        context.getSystemService(ActivityManager::class.java)?.getHistoricalProcessExitReasons(null, 0, 1)?.firstOrNull()
    } catch (_: RuntimeException) {
        null
    }
    return when (last?.reason) {
        null, ApplicationExitInfo.REASON_UNKNOWN -> null
        ApplicationExitInfo.REASON_CRASH_NATIVE -> ExitCause.Crash
        ApplicationExitInfo.REASON_LOW_MEMORY -> ExitCause.Memory
        else -> ExitCause.Other
    }
}

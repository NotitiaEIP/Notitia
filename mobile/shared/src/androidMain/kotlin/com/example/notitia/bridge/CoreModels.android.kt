package com.example.notitia.bridge

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.content.pm.PackageManager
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

// The modules of the team's workshop (training/), run by llama.cpp in the core: named by when they were trained
// (notitia-proto-20261209-1830-q8_0.gguf), so the latest comes first (docs/adr/0026-llama.md). Its name, without
// .gguf, is the engine's: 64 characters at most, as the core asks.
private val module = Regex("""notitia-[a-z0-9_-]{1,56}\.gguf""")

// The model files of the core on this phone, beside the meetings in the app's private folder, out of every backup. The
// store will deliver them (Play for On-device AI); in development, adb puts them there.
fun coreModels(context: Context): List<OfferedModel> = modelsIn(File(context.filesDir, "models"), build(context))

internal fun modelsIn(folder: File, build: String): List<OfferedModel> {
    val speech = whisper.mapNotNull { (name, file) ->
        File(folder, file).takeIf(File::isFile)?.let { OfferedModel(ModelKind.Speech, name, "whisper", it.path, build) }
    }
    val modules = folder.listFiles { file -> file.isFile && module.matches(file.name) }.orEmpty()
    val text = modules.sortedByDescending(File::getName).map {
        OfferedModel(ModelKind.Text, it.nameWithoutExtension, "llama", it.path, build)
    }
    return speech + text
}

// The version and the time of the last install: a debug build installed again keeps its version, not its time.
private fun build(context: Context): String = try {
    val installed = context.packageManager.getPackageInfo(context.packageName, 0)
    val version = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
        installed.longVersionCode
    } else {
        @Suppress("DEPRECATION")
        installed.versionCode.toLong()
    }
    "$version-${installed.lastUpdateTime}"
} catch (_: PackageManager.NameNotFoundException) {
    "unknown"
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
    return exitCause(last?.reason)
}

// Killed for the processor or the memory it took, the app was most likely running its model: counted as a crash, so the
// window is let go rather than taken up again for ever. An ANR is the main thread's, never the model's.
internal fun exitCause(reason: Int?): ExitCause? = when (reason) {
    null, ApplicationExitInfo.REASON_UNKNOWN -> null
    ApplicationExitInfo.REASON_CRASH_NATIVE, ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE -> ExitCause.Crash
    ApplicationExitInfo.REASON_LOW_MEMORY -> ExitCause.Memory
    else -> ExitCause.Other
}

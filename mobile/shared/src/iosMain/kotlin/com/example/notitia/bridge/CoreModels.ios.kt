package com.example.notitia.bridge

import com.example.notitia.ai.Engine
import com.example.notitia.ai.ModelKind
import com.example.notitia.ai.OfferedEngine
import com.example.notitia.ai.OfferedModel
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import platform.Foundation.NSBundle
import platform.Foundation.NSDate
import platform.Foundation.NSFileManager
import platform.Foundation.NSFileModificationDate
import platform.Foundation.NSNotificationCenter
import platform.Foundation.timeIntervalSince1970
import platform.UIKit.UIApplicationDidEnterBackgroundNotification
import platform.UIKit.UIApplicationWillEnterForegroundNotification

// The model of Whisper the app carries, put there by mobile/iosApp/build-core.sh: null in a build without it.
private val whisper: OfferedModel? by lazy {
    NSBundle.mainBundle.pathForResource("ggml-small-q8_0", ofType = "bin", inDirectory = "models")
        ?.let { OfferedModel(ModelKind.Speech, "whisper-small-q8_0", "whisper", it, build()) }
}

// What this iPhone runs for the core. The core hears with Whisper in the memory of the app, whose processor iOS watches
// once it is in the background: an app that works long there is ended, and a recording with it. So Whisper is offered
// in the foreground alone, and what was recorded with the screen locked is heard when the app comes back. Apple's own
// ear would hear it meanwhile, and a meeting would mix two models: it is lent only where Whisper cannot work.
internal class PhoneModels(private val apple: Flow<List<Engine>>) {
    private val foreground: StateFlow<Boolean> = followForeground()

    val engines: Flow<List<Engine>> = combine(apple, foreground) { engines, front ->
        if (front || whisper == null) engines else engines.filterNot { it.offered is OfferedEngine.Speech }
    }

    fun offered(): List<OfferedModel> = listOfNotNull(whisper.takeIf { foreground.value })
}

// The app is started by the user: in front until iOS says otherwise, whatever it says while it launches.
private fun followForeground(): StateFlow<Boolean> {
    val foreground = MutableStateFlow(true)
    val told = { name: String?, front: Boolean ->
        NSNotificationCenter.defaultCenter.addObserverForName(name, `object` = null, queue = null) { foreground.value = front }
    }
    told(UIApplicationDidEnterBackgroundNotification, false)
    told(UIApplicationWillEnterForegroundNotification, true)
    return foreground
}

// The version and the time of the build: a debug build installed again keeps its version, not its time.
@OptIn(ExperimentalForeignApi::class)
private fun build(): String {
    val version = NSBundle.mainBundle.objectForInfoDictionaryKey("CFBundleVersion") as? String
    val built = NSBundle.mainBundle.executablePath
        ?.let { NSFileManager.defaultManager.attributesOfItemAtPath(it, error = null) }
        ?.get(NSFileModificationDate) as? NSDate
    return "${version ?: "unknown"}-${built?.timeIntervalSince1970?.toLong() ?: 0}"
}

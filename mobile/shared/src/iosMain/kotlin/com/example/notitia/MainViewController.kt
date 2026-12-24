package com.example.notitia

import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.uikit.OnFocusBehavior
import androidx.compose.ui.window.ComposeUIViewController
import com.example.notitia.ai.Engine
import com.example.notitia.bridge.CoreSelfCheck
import com.example.notitia.bridge.NotitiaCore
import com.example.notitia.bridge.PhoneModels
import com.example.notitia.bridge.meetingsDirectory
import com.example.notitia.bridge.meetingsKey
import com.example.notitia.recording.IosMicrophone
import com.example.notitia.recording.resumeAfterCalls
import com.example.notitia.reminder.NotificationReminderScheduler
import com.example.notitia.reminder.reminderTaps
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flowOf

private var notitia: Notitia? = null

// Once per process, like the Android Application: SwiftUI may build the view controller again. Only the main
// thread comes here.
internal fun notitia(core: NotitiaCore, engines: Flow<List<Engine>> = flowOf(emptyList())): Notitia =
    notitia ?: make(core, PhoneModels(engines)).also {
        notitia = it
        resumeAfterCalls(it.recording)
    }

private fun make(core: NotitiaCore, models: PhoneModels) = Notitia(
    core = core,
    meetingsDirectory = meetingsDirectory(),
    meetingsKey = ::meetingsKey,
    microphone = IosMicrophone(),
    engines = models.engines,
    models = models::offered,
    reminderScheduler = NotificationReminderScheduler(),
)

// The core comes from Swift: only Swift can call the Rust library on the iPhone. Compose would slide the whole
// screen up to show a focused field. The search field places itself on the keyboard instead, with imePadding.
fun MainViewController(core: NotitiaCore) = ComposeUIViewController(configure = { onFocusBehavior = OnFocusBehavior.DoNothing }) {
    val reminderTap by reminderTaps.collectAsState()
    App(
        notitia = notitia(core),
        reminderTap = reminderTap,
    )
}

// For Swift, which sees neither the default arguments of CoreSelfCheck nor their types.
fun coreSelfCheckMarker(core: NotitiaCore): String = CoreSelfCheck(core).run()

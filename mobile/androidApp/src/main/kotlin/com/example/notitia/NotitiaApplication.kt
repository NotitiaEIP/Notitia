package com.example.notitia

import android.app.Application
import com.example.notitia.bridge.AndroidFileShelf
import com.example.notitia.bridge.AndroidLinkDialer
import com.example.notitia.bridge.AndroidLinkFinder
import com.example.notitia.bridge.MeetingsKey
import com.example.notitia.bridge.appInForeground
import com.example.notitia.bridge.RustCore
import com.example.notitia.bridge.coreModels
import com.example.notitia.bridge.lastExit
import com.example.notitia.bridge.meetingsDirectory
import com.example.notitia.recording.AndroidMicrophone
import com.example.notitia.reminder.AlarmReminderScheduler

class NotitiaApplication : Application() {
    // Created with the process rather than with an activity, which Back or a rotation can end. First asked by the
    // activity, on the main thread.
    val notitia: Notitia by lazy {
        Notitia(
            core = RustCore(),
            meetingsDirectory = meetingsDirectory(this),
            meetingsKey = MeetingsKey(this)::read,
            microphone = AndroidMicrophone(this),
            engines = enginesForBuild(),
            models = { coreModels(this) },
            exited = { lastExit(this) },
            linkDialer = AndroidLinkDialer(this),
            linkFinder = AndroidLinkFinder(this),
            fileShelf = AndroidFileShelf(this),
            foreground = appInForeground(),
            answerEngine = answerEngineForBuild(),
            reminderScheduler = AlarmReminderScheduler(this),
        )
    }
}

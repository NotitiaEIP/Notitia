package com.example.notitia

import com.example.notitia.ai.Engine
import com.example.notitia.ai.OfferedModel
import com.example.notitia.bridge.CoreAudioKeeping
import com.example.notitia.bridge.CoreDeviceLinks
import com.example.notitia.bridge.CoreFiles
import com.example.notitia.bridge.CoreMeetings
import com.example.notitia.bridge.CoreRecording
import com.example.notitia.bridge.CoreSearch
import com.example.notitia.bridge.CoreSession
import com.example.notitia.bridge.CoreSyncs
import com.example.notitia.bridge.ExitCause
import com.example.notitia.bridge.FileShelf
import com.example.notitia.bridge.LinkDialer
import com.example.notitia.bridge.LinkFinder
import com.example.notitia.bridge.NotitiaCore
import com.example.notitia.meeting.AudioKeeping
import com.example.notitia.meeting.DeviceLinks
import com.example.notitia.meeting.MeetingFiles
import com.example.notitia.meeting.Meetings
import com.example.notitia.meeting.PreviewAudioKeeping
import com.example.notitia.meeting.PreviewDeviceLinks
import com.example.notitia.meeting.PreviewMeetingFiles
import com.example.notitia.meeting.PreviewMeetings
import com.example.notitia.meeting.PreviewRecording
import com.example.notitia.meeting.Recording
import com.example.notitia.recording.Microphone
import com.example.notitia.reminder.NoReminderScheduler
import com.example.notitia.reminder.ReminderScheduler
import com.example.notitia.reminder.ReminderSync
import com.example.notitia.reminder.reminders
import com.example.notitia.ui.meetings.sampleMeetings
import com.example.notitia.ui.minutes.sampleBoard
import com.example.notitia.ui.minutes.samplePeople
import com.example.notitia.ui.search.PreviewSearch
import com.example.notitia.ui.search.Search
import kotlin.time.Clock
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.datetime.TimeZone
import kotlinx.datetime.toLocalDateTime
import notitia.shared.generated.resources.Res
import notitia.shared.generated.resources.meeting_file_name
import notitia.shared.generated.resources.reminder_message
import org.jetbrains.compose.resources.getPluralString
import org.jetbrains.compose.resources.getString

// Built once per process, by the platform: screens come and go, the meetings and what works on them stay. microphone
// is null on a platform that cannot record yet, core in a preview.
class Notitia(
    core: NotitiaCore? = null,
    // Chosen by the platform, which keeps it out of every backup (product rule 3).
    meetingsDirectory: String = "",
    // Kept by the platform, which alone can (Keystore, Keychain): null records nothing.
    meetingsKey: () -> ByteArray? = { null },
    microphone: Microphone? = null,
    // What this build can run for the core, which hears and sums up the meetings. Its first emission is the first offer,
    // with the models below: a build that lends nothing emits an empty list.
    engines: Flow<List<Engine>> = flowOf(emptyList()),
    // The model files the core runs itself, as this phone was given them, and how its last process ended.
    models: () -> List<OfferedModel> = { emptyList() },
    exited: () -> ExitCause? = { null },
    // How this device reaches the user's others on the local network: null where it cannot yet. It finds them by what
    // they announce there, and synchronises with them while foreground says the app is in front of the user: never
    // before the platform says so.
    linkDialer: LinkDialer? = null,
    linkFinder: LinkFinder = LinkFinder { flowOf(emptySet()) },
    foreground: StateFlow<Boolean> = MutableStateFlow(false),
    // Where this device keeps the files of meetings it sends and receives: null where it cannot share one yet.
    fileShelf: FileShelf? = null,
    reminderScheduler: ReminderScheduler = NoReminderScheduler,
    val clock: Clock = Clock.System,
) {
    // Tied to no screen: closing the app's window must not stop what runs for the meetings.
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    // Made-up meetings beside the user's, so the app has something to show before a first recording.
    private val samples = sampleMeetings(clock.now())
    private val session = core?.let {
        CoreSession(it, meetingsDirectory, meetingsKey, samples, engines, models = models, exited = exited)
    }

    // All the screens know of the meetings and of a recording: what holds them can change without touching a screen.
    val meetings: Meetings =
        session?.let(::CoreMeetings)
            ?: sampleBoard(clock.now()).let { PreviewMeetings(it.meetings, it, known = samplePeople) }

    val recording: Recording =
        session?.let { CoreRecording(it, microphone, clock) } ?: PreviewRecording

    // How long the audio stays, chosen by the user and kept by the core for every app.
    val audioKeeping: AudioKeeping = session?.let(::CoreAudioKeeping) ?: PreviewAudioKeeping()

    // The devices linked to this one, and the linking of a new one, which outlives the screen it starts from.
    val deviceLinks: DeviceLinks = session?.let { session ->
        val syncs = linkDialer?.let { CoreSyncs(session, it, linkFinder, foreground, scope) }
        CoreDeviceLinks(session, linkDialer, scope, syncs = syncs)
    } ?: PreviewDeviceLinks()

    // The words found and the questions answered in every meeting, by the core.
    val search: Search = session?.let(::CoreSearch) ?: PreviewSearch()

    // A meeting sent to another device as a file, and a file received.
    val meetingFiles: MeetingFiles = session?.let {
        CoreFiles(it, fileShelf, name = { getString(Res.string.meeting_file_name) }, scope = scope)
    } ?: PreviewMeetingFiles

    // The reminders follow the meetings: ticking, moving or removing an action moves its notification too. A new line
    // of a transcription changes no reminder, so it schedules nothing.
    init {
        val sync = ReminderSync(reminderScheduler) { count -> getPluralString(Res.plurals.reminder_message, count, count) }
        scope.launch {
            meetings.meetings.filterNotNull()
                .map { meetings ->
                    val zone = TimeZone.currentSystemDefault()
                    reminders(meetings, zone, clock.now().toLocalDateTime(zone).date)
                }
                .distinctUntilChanged()
                .collect { sync.sync(it, clock.now()) }
        }
    }
}

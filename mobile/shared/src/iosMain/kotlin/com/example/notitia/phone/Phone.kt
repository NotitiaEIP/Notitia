package com.example.notitia.phone

import com.example.notitia.ai.AppleOffer
import com.example.notitia.bridge.NotitiaCore
import com.example.notitia.meeting.ActionId
import com.example.notitia.meeting.KeepAudio
import com.example.notitia.meeting.People
import com.example.notitia.meeting.RecorderState
import com.example.notitia.notitia
import com.example.notitia.ui.components.today
import com.example.notitia.ui.search.ends
import com.example.notitia.ui.theme.PersonColors
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.datetime.LocalDate

// What the SwiftUI screens of the iPhone read and ask: plain values and callbacks on the main thread, since Swift
// neither collects a Flow nor sees a sealed class. Android keeps its Compose screens on Notitia directly.
class Phone(core: NotitiaCore, models: AppleOffer) {
    private val notitia = notitia(core, models.engines)
    private val scope = MainScope()

    init {
        showToday()
    }

    // The list, without the meeting being recorded: it joins once stopped. null until the files are read.
    fun watchMeetings(onChange: (List<MeetingRow>?) -> Unit): Watch {
        val recordingId = notitia.recording.state.map { (it as? RecorderState.Active)?.meetingId }.distinctUntilChanged()
        val rows = combine(notitia.meetings.meetings, notitia.meetings.board, recordingId) { meetings, board, recording ->
            meetings?.filterNot { it.id == recording }?.map { row(it, late = board?.lateByMeeting?.get(it.id) ?: 0) }
        }
        return Watch(scope.launch { rows.collect { onChange(it) } })
    }

    fun watchRecorder(onChange: (RecorderSnapshot) -> Unit): Watch =
        Watch(scope.launch { notitia.recording.state.map(::snapshot).distinctUntilChanged().collect { onChange(it) } })

    // The late actions are counted on a day: called at launch and each time the app comes back.
    fun showToday() = notitia.meetings.showBoard(today())

    fun startRecording() = notitia.recording.start()

    fun togglePause() = notitia.recording.togglePause()

    fun stopRecording() = notitia.recording.stop()

    fun dismissFailure() = notitia.recording.dismissFailure()

    // One meeting with its minutes, as it changes. null once it is gone.
    fun watchMeeting(id: String, onChange: (MeetingDetail?) -> Unit): Watch =
        Watch(scope.launch {
            notitia.meetings.meetings.map { meetings -> meetings?.firstOrNull { it.id == id }?.let(::detail) }
                .distinctUntilChanged()
                .collect { onChange(it) }
        })

    // Read when the Transcription tab opens: the list of meetings comes without its lines. null when unreadable. Each
    // speaker in their colour in the meeting, as the core gave it then.
    fun loadTranscript(id: String, onLoaded: (List<LineRow>?) -> Unit) {
        scope.launch {
            val people = PersonColors(notitia.meetings.people.value ?: People.None).inMeeting(id)
            onLoaded(notitia.meetings.transcript(id)?.map { lineRow(it, people) })
        }
    }

    fun watchActions(onChange: (ActionsBoard?) -> Unit): Watch =
        Watch(scope.launch { notitia.meetings.board.map { it?.let(::actionsBoard) }.collect { onChange(it) } })

    fun setDone(meetingId: String, actionId: String, done: Boolean) =
        notitia.meetings.setDone(ActionId(meetingId, actionId), done)

    // due is a day as yyyy-MM-dd, or null to remove it.
    fun setDue(meetingId: String, actionId: String, due: String?) =
        notitia.meetings.setDue(ActionId(meetingId, actionId), due?.let { LocalDate.parse(it) })

    fun setOwner(meetingId: String, actionId: String, owner: String?) =
        notitia.meetings.setOwner(ActionId(meetingId, actionId), owner?.takeIf { it.isNotBlank() })

    // Whether the core hears the meetings with its own model, Whisper, rather than one of the iPhone.
    fun watchOwnEar(onChange: (Boolean) -> Unit): Watch =
        Watch(scope.launch {
            notitia.hearing.map { it?.startsWith("whisper") == true }.distinctUntilChanged().collect { onChange(it) }
        })

    // As the core names the choices: untilHeard, day, week or month. null until the core has said.
    fun watchKeepAudio(onChange: (String?) -> Unit): Watch =
        Watch(scope.launch { notitia.audioKeeping.keepAudio.map { it?.wireName }.collect { onChange(it) } })

    fun keepAudio(choice: String) {
        KeepAudio.entries.firstOrNull { it.wireName == choice }?.let { notitia.audioKeeping.keep(it) }
    }

    // Asked of the core, which answers once it is done: a question from the models, a few words from the lines that say
    // them. Failed too when another search took its place.
    fun ask(question: String, onReply: (AskReply) -> Unit) {
        notitia.search.search(question)
        scope.launch {
            val searched = notitia.search.searched.first { it?.text != question || it.reply?.ends() == true }
            val titles = notitia.meetings.meetings.value.orEmpty().associate { it.id to it.title }
            onReply(askReply(searched?.takeIf { it.text == question }?.reply, titles))
        }
    }

    fun rename(id: String, title: String) = notitia.meetings.rename(id, title)

    // Minutes that failed, or were never written: the core writes them again.
    fun rewrite(id: String) = notitia.meetings.rewrite(id)

    fun delete(id: String) = notitia.meetings.delete(setOf(id))
}

class Watch internal constructor(private val job: Job) {
    fun cancel() = job.cancel()
}

enum class MeetingProgress { Transcribing, Writing, Waiting, Failed, Done }

// title is null until the user names it, summary until the minutes are written.
data class MeetingRow(
    val id: String,
    val title: String?,
    val startedAtMs: Long,
    val durationMs: Long,
    val summary: String?,
    val speakers: List<String>,
    val late: Int,
    val progress: MeetingProgress,
)

enum class RecorderPhase { Idle, Recording, Paused, Interrupted, Failed }

// problem is set only when Failed, as the core names it: denied, busy, unavailable or storage.
data class RecorderSnapshot(
    val phase: RecorderPhase,
    val startedAtMs: Long,
    val recordedMs: Long,
    val level: Float,
    val problem: String?,
)

private fun snapshot(state: RecorderState): RecorderSnapshot = when (state) {
    RecorderState.Idle -> RecorderSnapshot(RecorderPhase.Idle, 0, 0, 0f, null)
    is RecorderState.Failed -> RecorderSnapshot(RecorderPhase.Failed, 0, 0, 0f, state.problem.name.lowercase())
    is RecorderState.Recording -> state.snapshot(RecorderPhase.Recording, state.level)
    is RecorderState.Paused -> state.snapshot(RecorderPhase.Paused)
    is RecorderState.Interrupted -> state.snapshot(RecorderPhase.Interrupted)
}

private fun RecorderState.Active.snapshot(phase: RecorderPhase, level: Float = 0f) =
    RecorderSnapshot(phase, startedAt.toEpochMilliseconds(), recorded.inWholeMilliseconds, level, null)

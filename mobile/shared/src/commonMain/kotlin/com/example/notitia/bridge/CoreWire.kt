package com.example.notitia.bridge

import com.example.notitia.meeting.ActionBoard
import com.example.notitia.meeting.ActionId
import com.example.notitia.meeting.ConflictLine
import com.example.notitia.meeting.DueReminder
import com.example.notitia.meeting.Grouped
import com.example.notitia.meeting.KeepAudio
import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.Meeting
import com.example.notitia.meeting.MeetingStage
import com.example.notitia.meeting.Milliseconds
import com.example.notitia.meeting.Named
import com.example.notitia.meeting.ShownConflict
import com.example.notitia.meeting.Origin
import com.example.notitia.meeting.Placed
import com.example.notitia.meeting.PlacedPerson
import com.example.notitia.meeting.RecorderState
import com.example.notitia.meeting.RecordingProblem
import com.example.notitia.ui.search.Answer as Answered
import com.example.notitia.ui.search.AnswerPart
import com.example.notitia.ui.search.FoundMeeting
import com.example.notitia.ui.search.Passage
import com.example.notitia.ui.search.SearchReply
import kotlin.time.Duration
import kotlin.time.Instant
import kotlinx.datetime.LocalDate
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

// The text that crosses the bridge, as the core reads and writes it: Request and Event in core/src/session.rs. The
// examples of core/tests/fixtures/bridge are read by the tests of both sides, so a name that drifts breaks a test, not
// a phone. A field left out and a null field mean the same, and a field this app does not know is skipped: the core
// keeps it.
internal val CoreJson = Json {
    ignoreUnknownKeys = true
    explicitNulls = false
}

// An event this app cannot read is skipped, never thrown back into the core. Catching IllegalArgumentException covers
// SerializationException.
internal fun readEvent(event: String): CoreEvent? = try {
    CoreJson.decodeFromString<CoreEvent>(event)
} catch (_: IllegalArgumentException) {
    null
}

@Serializable
internal data class EngineAbout(val name: String, val remote: Boolean)

// An engine offered that the core does not use, and why: a model this phone cannot run (unsupported), a file not
// delivered (missing), damaged (unreadable), read but not opened, for lack of memory most likely (failed), or one that
// took the app down again and again (crashed).
@Serializable
internal data class RefusedEngine(val name: String, val why: String)

// What the app asks of the core: a change of the meetings, a command of the recorder, a choice of the user, or the
// board of a day.
@Serializable
internal sealed interface CoreRequest

// A choice left out stays as it is.
@Serializable
@SerialName("settings")
internal data class Choice(val keepAudio: KeepAudio? = null) : CoreRequest

// How the app's previous process ended, as the system tells it, sent once at launch before any offer: the core judges
// by it whether a model it runs took the app down (docs/adr/0018-modeles-du-coeur.md).
@Serializable
@SerialName("exited")
internal data class Exited(val cause: ExitCause) : CoreRequest

@Serializable
enum class ExitCause {
    @SerialName("crash")
    Crash,

    // Killed for lack of memory.
    @SerialName("memory")
    Memory,

    // Swiped away, updated, stopped: nobody's fault.
    @SerialName("other")
    Other,
}

// The user forgets a linked device: for good, on every device after the next synchronisation. The key is the one
// the devices event gave.
@Serializable
@SerialName("forgetDevice")
internal data class ForgetDevice(val key: String) : CoreRequest

// This app reached a linked device at this address, ip:port, by a connection that ended synced: the core keeps it,
// sealed and on this device only, and tells it back in the devices event for the next time this app dials it.
@Serializable
@SerialName("reached")
internal data class Reached(val key: String, val address: String) : CoreRequest

// The user turned the automatic sync with a linked device off, or on again: kept by the core on this phone only, and
// told back with that device in the devices event (docs/adr/0020, rule 41).
@Serializable
@SerialName("syncByHand")
internal data class SyncByHand(val key: String, val on: Boolean) : CoreRequest

// The user read the conflicts of a meeting, on this device only: the ones shown, so that one noted since stays unread,
// or all of them when none is named.
@Serializable
@SerialName("dismissConflicts")
internal data class DismissConflicts(val meeting: String, val conflicts: List<ShownConflict>? = null) : CoreRequest

// The user opened a meeting that came from elsewhere: the core no longer tells it as unopened.
@Serializable
@SerialName("opened")
internal data class Opened(val meeting: String) : CoreRequest

// The actions as the core places them on a day. The ones just ticked keep their place: the app gives them again each
// time. Answered by the board event, and nothing else changes.
@Serializable
@SerialName("board")
internal data class BoardAsk(val today: LocalDate, val lingering: List<ActionId> = emptyList()) : CoreRequest

// What the user typed in the search, in place of the search before: the core finds words at once and answers a
// question step by step, as events that name the search (docs/adr/0023-recherche.md). search is this app's, 1 to 64
// characters, and text at most 1,000.
@Serializable
@SerialName("search")
internal data class SearchAsk(val search: String, val text: String) : CoreRequest

// Nothing more is told of the question under way.
@Serializable
@SerialName("stopSearch")
internal data object StopSearch : CoreRequest

// The words to offer above the search field: the user's own, those that come back the most (docs/adr/0023-recherche.md).
@Serializable
@SerialName("suggest")
internal data object Suggest : CoreRequest

@Serializable
internal sealed interface Change : CoreRequest {
    @Serializable
    @SerialName("edit")
    data class Edit(val meeting: String, val edit: MeetingEdit) : Change

    @Serializable
    @SerialName("delete")
    data class Delete(val meetings: Set<String>) : Change

    // Minutes that failed or were never written: owed again, to the core's writer.
    @Serializable
    @SerialName("rewrite")
    data class Rewrite(val meeting: String) : Change

    // Samples: changed like the others for as long as the app runs, never written.
    @Serializable
    @SerialName("lend")
    data class Lend(val meetings: List<Meeting>) : Change

    // The audio of the meetings past what the user keeps erased, their text kept (product rule 5): the core alone
    // applies the choice.
    @Serializable
    @SerialName("tidy")
    data object Tidy : Change
}

@Serializable
internal sealed interface MeetingEdit {
    @Serializable
    @SerialName("rename")
    data class Rename(val title: String) : MeetingEdit

    @Serializable
    @SerialName("setDone")
    data class SetDone(val action: String, val done: Boolean) : MeetingEdit

    @Serializable
    @SerialName("setOwner")
    data class SetOwner(val action: String, val owner: String?) : MeetingEdit

    // today is the day of the board, whose bounds the screen offered: the core refuses a date out of them.
    @Serializable
    @SerialName("setDue")
    data class SetDue(val action: String, val due: LocalDate?, val today: LocalDate) : MeetingEdit

    @Serializable
    @SerialName("setReminder")
    data class SetReminder(val action: String, val on: Boolean) : MeetingEdit
}

// The state comes back as the recorder event, never as an answer.
@Serializable
internal sealed interface Command : CoreRequest {
    // One track on a phone. The offset is how far ahead of UTC the device is: the core never asks the system.
    @Serializable
    @SerialName("start")
    data class Start(val tracks: Int, val offsetMinutes: Int) : Command

    @Serializable
    @SerialName("pause")
    data object Pause : Command

    @Serializable
    @SerialName("resume")
    data object Resume : Command

    @Serializable
    @SerialName("stop")
    data object Stop : Command

    // The microphone gives no more sound.
    @Serializable
    @SerialName("cut")
    data class Cut(val problem: RecordingProblem) : Command

    // The failure was shown.
    @Serializable
    @SerialName("dismiss")
    data object Dismiss : Command
}

// Where a meeting new here came from: a linked device, by its key, or a file read.
@Serializable
internal sealed interface Arrival {
    @Serializable
    @SerialName("link")
    data class Link(val key: String) : Arrival

    @Serializable
    @SerialName("file")
    data object File : Arrival

    fun origin(): Origin = when (this) {
        is Link -> Origin.Device(key)
        File -> Origin.File
    }
}

// A meeting comes without its lines.
@Serializable
internal sealed interface CoreEvent {
    // Every meeting, the latest first, and the stage of each that is not ready.
    @Serializable
    @SerialName("listed")
    data class Listed(val meetings: List<Meeting>, val stages: Map<String, MeetingStage> = emptyMap()) : CoreEvent {
        fun staged() = meetings.map { it.copy(stage = stages[it.id] ?: MeetingStage.Ready) }
    }

    // New when the app does not know it yet. at is its place in the list once changed: the core alone sorts. arrived
    // once, when it came new from another device or a file. stage left out when it is ready.
    @Serializable
    @SerialName("changed")
    data class Changed(
        val meeting: Meeting,
        val at: Int,
        val arrived: Arrival? = null,
        val stage: MeetingStage = MeetingStage.Ready,
    ) : CoreEvent

    // The stage of every meeting that is not ready, once the engines of this device moved some: never at a change of
    // a meeting, which tells its own.
    @Serializable
    @SerialName("stages")
    data class Stages(val meetings: Map<String, MeetingStage>) : CoreEvent

    @Serializable
    @SerialName("removed")
    data class Removed(val meetings: Set<String>) : CoreEvent

    // The meetings whose file is behind what the app shows. Empty once every one is written.
    @Serializable
    @SerialName("unsaved")
    data class Unsaved(val meetings: Set<String>) : CoreEvent

    // Every choice of the user, as the core applies it: once the meetings are listed, then at each change. A choice
    // this app does not know makes the event unreadable, so it is skipped.
    @Serializable
    @SerialName("settings")
    data class Settings(val keepAudio: KeepAudio) : CoreEvent

    // The devices linked to this one, without this device: once the meetings are listed, then when one is linked,
    // renamed or forgotten. Empty while the list cannot be read: nobody is to be called then.
    @Serializable
    @SerialName("devices")
    data class Devices(val devices: List<LinkedDevice>) : CoreEvent

    // The values of meetings two devices wrote, of which this one kept one, until the user reads them, named by the
    // core: once the meetings are listed, then whenever a line changes.
    @Serializable
    @SerialName("conflicts")
    data class Conflicts(val meetings: List<MeetingConflicts>) : CoreEvent

    // The meetings that came from elsewhere and that the user has not opened here yet: once the meetings are listed,
    // then after the change that brought one or the request that opened it.
    @Serializable
    @SerialName("unopened")
    data class Unopened(val meetings: Set<String>) : CoreEvent

    // How the user files the meetings, at launch and at each change, made on the computer and received here. Only
    // what it changes is read: a meeting put in the trash leaves the board, and its reminders with it.
    @Serializable
    @SerialName("organisation")
    data object Organisation : CoreEvent

    // Who is who, as every app colours people: the whole table before the meetings at launch, then what moved, before a
    // change of the meetings that moves a name or a colour, after a removal, and once at the end of a sync, so that no
    // name shows without its colour. colours is told only when one moved.
    @Serializable
    @SerialName("people")
    data class People(
        val whole: Boolean = false,
        val colours: Map<String, Int>? = null,
        val meetings: Map<String, List<Named>>,
        val gone: List<String> = emptyList(),
    ) : CoreEvent {
        // The table once this is told over what the app held.
        fun over(held: com.example.notitia.meeting.People?): com.example.notitia.meeting.People {
            val base = if (whole || held == null) com.example.notitia.meeting.People.None else held
            return com.example.notitia.meeting.People(colours ?: base.colours, base.meetings - gone.toSet() + meetings)
        }
    }

    // The board of the day asked, told to the one who asked. A group this app does not know makes it unreadable, so
    // it is skipped and the board shown before stays.
    @Serializable
    @SerialName("board")
    data class Board(
        val today: LocalDate,
        val toComplete: List<Placed>,
        val groups: List<Grouped>,
        val done: List<Placed>,
        val open: Int,
        val late: Int,
        val people: List<PlacedPerson>,
        val lateByMeeting: Map<String, Int>,
        val reminders: List<DueReminder>,
        val dueFrom: Map<String, LocalDate>,
        val dueUntil: LocalDate,
    ) : CoreEvent {
        // With the meetings it is read in, which the screens take its actions from.
        fun among(meetings: List<Meeting>) = ActionBoard(
            today, toComplete, groups, done, open, late, people, lateByMeeting, reminders, dueFrom, dueUntil, meetings,
        )
    }

    // The lines that say every word searched, the most recent meeting first: told once, to the one who searched.
    @Serializable
    @SerialName("found")
    data class Found(val search: String, val count: Int, val meetings: List<FoundMeeting>) : CoreEvent {
        fun toReply() = SearchReply.Found(count, meetings)
    }

    // The words the user says most, the best first, at most eight: none until the user has meetings of their own.
    @Serializable
    @SerialName("suggestions")
    data class Suggestions(val words: List<String>) : CoreEvent

    // A question, told at each step, each time whole. state is read as a text: a step this app does not know is one it
    // cannot show, so it shows as failed rather than leave the screen waiting.
    @Serializable
    @SerialName("answer")
    data class Answer(
        val search: String,
        val state: String,
        val sources: List<Passage> = emptyList(),
        val parts: List<AnswerPart> = emptyList(),
        val followUps: List<String> = emptyList(),
        val waiting: Int = 0,
    ) : CoreEvent {
        fun toReply(): SearchReply = when (state) {
            "looking" -> SearchReply.Looking
            "writing" -> SearchReply.Writing(sources.size)
            "answered" -> SearchReply.Answered(Answered(parts, sources, followUps))
            "nothing" -> SearchReply.Unanswered(waiting)
            "unavailable" -> SearchReply.Unavailable
            else -> SearchReply.Failed
        }
    }

    // The engines the core knows, by kind, the one it chose first: once the meetings are listed, then at each offer.
    @Serializable
    @SerialName("engines")
    data class Engines(
        val speech: List<EngineAbout>,
        val text: List<EngineAbout>,
        val embedding: List<EngineAbout>,
        val refused: List<RefusedEngine> = emptyList(),
    ) : CoreEvent

    // The whole state of the recorder, told at each change and every 100 ms of sound. Each state has its own
    // fields: a problem when it failed, the rest while it is active, the level while it records. meeting is made at
    // the first sound.
    @Serializable
    @SerialName("recorder")
    data class Recorder(
        val state: Phase,
        val problem: RecordingProblem? = null,
        val meeting: String? = null,
        val startedAt: Instant? = null,
        @SerialName("recordedMs") @Serializable(Milliseconds::class) val recorded: Duration = Duration.ZERO,
        val level: Float = 0f,
    ) : CoreEvent {
        // As the screens read it. null for a state without the fields it needs, which the core never tells: skipped,
        // like any event this app cannot read.
        fun toState(): RecorderState? = when (state) {
            Phase.Idle -> RecorderState.Idle
            Phase.Failed -> problem?.let(RecorderState::Failed)
            Phase.Recording -> startedAt?.let { RecorderState.Recording(it, recorded, level, meeting) }
            Phase.Paused -> startedAt?.let { RecorderState.Paused(it, recorded, meeting) }
            Phase.Interrupted -> startedAt?.let { RecorderState.Interrupted(it, recorded, meeting) }
        }

        @Serializable
        enum class Phase {
            @SerialName("idle")
            Idle,

            @SerialName("failed")
            Failed,

            @SerialName("recording")
            Recording,

            @SerialName("paused")
            Paused,

            @SerialName("interrupted")
            Interrupted,
        }
    }
}

// How a connection ended, in the text of its last turn (core/tests/fixtures/bridge/connection.json).
@Serializable
internal sealed interface ConnectionEnd {
    // Both devices hold the same now. Only keys, counts and the names of values: never a word of a meeting.
    @Serializable
    @SerialName("synced")
    data class Synced(
        val peer: String,
        val documents: Int,
        val audios: Int,
        val conflicts: List<Conflict> = emptyList(),
    ) : ConnectionEnd

    // Nothing was synchronised. Newer: the other app is newer and this one is the one to update. Forgotten: by the
    // user, here or there. Unknown: the other is not linked to this device.
    @Serializable
    @SerialName("refused")
    data class Refused(val why: Why) : ConnectionEnd

    // The socket closed before the end. What was received stays. opened false: the devices had not proved their keys,
    // so the key aimed at may not be the one that answers, and the next of the known keys is to be tried.
    @Serializable
    @SerialName("cut")
    data class Cut(val opened: Boolean) : ConnectionEnd

    @Serializable
    enum class Why {
        @SerialName("newer")
        Newer,

        @SerialName("older")
        Older,

        @SerialName("forgotten")
        Forgotten,

        @SerialName("unknown")
        Unknown,

        @SerialName("expired")
        Expired,

        @SerialName("broken")
        Broken,

        @SerialName("locked")
        Locked,
    }
}

// A value two devices wrote and one lost, as a connection's end counts it: meeting is null for the settings and for the
// devices.
@Serializable
internal data class Conflict(val meeting: String? = null, val what: String, val kept: String, val lost: String)

@Serializable
internal data class MeetingConflicts(val meeting: String, val lines: List<ConflictLine>)

// null for a text this app cannot read, which the screens then show as any fault of the connection.
internal fun readConnectionEnd(text: String): ConnectionEnd? = try {
    CoreJson.decodeFromString<ConnectionEnd>(text)
} catch (_: IllegalArgumentException) {
    null
}

// How the writing or the reading of a file ended (core/tests/fixtures/bridge/file.json): a file is a connection with
// nobody on the other side (docs/adr/0020-lien-entre-appareils.md, rule 40), so its ends are its own.
@Serializable
internal sealed interface FileEnd {
    // Every byte is in the file: it can be shared.
    @Serializable
    @SerialName("written")
    data class Written(val meetings: Int, val audios: Int) : FileEnd

    // meetings: those of the file this device holds now, to open. deleted: those the user deleted here, which the file
    // does not bring back. The conflicts are noted on their meetings, as after a sync.
    @Serializable
    @SerialName("imported")
    data class Imported(
        val meetings: List<String>,
        val audios: Int,
        val conflicts: List<Conflict> = emptyList(),
        val deleted: List<String> = emptyList(),
    ) : FileEnd

    @Serializable
    @SerialName("refused")
    data class Refused(val why: Why) : FileEnd

    // The writing stopped before the end: the file is not to be shared.
    @Serializable
    @SerialName("cut")
    data object Cut : FileEnd

    // Code: not the code of this file. Foreign: not a file of a meeting sent. Newer: of a newer app, this one is to be
    // updated. Broken: damaged or incomplete. Locked: this device could not seal or open it now. Absent: the meeting
    // cannot leave, gone or being recorded.
    @Serializable
    enum class Why {
        @SerialName("code")
        Code,

        @SerialName("foreign")
        Foreign,

        @SerialName("newer")
        Newer,

        @SerialName("broken")
        Broken,

        @SerialName("locked")
        Locked,

        @SerialName("absent")
        Absent,
    }
}

// null for a text this app cannot read, which the screens then show as a fault of ours.
internal fun readFileEnd(text: String): FileEnd? = try {
    CoreJson.decodeFromString<FileEnd>(text)
} catch (_: IllegalArgumentException) {
    null
}

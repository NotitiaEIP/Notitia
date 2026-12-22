package com.example.notitia.phone

import com.example.notitia.meeting.ActionBoard
import com.example.notitia.meeting.KeepAudio
import com.example.notitia.meeting.Meeting
import com.example.notitia.meeting.MeetingStage
import com.example.notitia.meeting.MinutesState
import com.example.notitia.meeting.Placed
import com.example.notitia.meeting.TranscriptLine
import com.example.notitia.ui.theme.PersonColors
import com.example.notitia.ui.search.Answer
import com.example.notitia.ui.search.SearchReply

// The values Swift reads: no sealed class, no LocalDate, no nullable number. A day crosses as yyyy-MM-dd.

enum class MinutesPhase { Writing, Written, Failed, Unavailable }

data class MeetingDetail(
    val row: MeetingRow,
    val phase: MinutesPhase,
    val summary: String,
    val decisions: List<String>,
    val actions: List<ActionRow>,
    val audioErased: Boolean,
)

// daysLate is 0 for an action on time, done or without a due date.
data class ActionRow(
    val meetingId: String,
    val actionId: String,
    val meetingTitle: String?,
    val meetingStartedAtMs: Long,
    val text: String,
    val owner: String?,
    val due: String?,
    val done: Boolean,
    val daysLate: Int,
)

// kind as the core names the groups: late, today, tomorrow, nextDays or later.
data class ActionGroup(val kind: String, val actions: List<ActionRow>)

// name is null for the actions nobody owns.
data class PersonRow(val name: String?, val open: List<ActionRow>, val late: Int, val done: Int, val total: Int)

data class ActionsBoard(
    val toComplete: List<ActionRow>,
    val groups: List<ActionGroup>,
    val done: List<ActionRow>,
    val open: Int,
    val late: Int,
    val people: List<PersonRow>,
)

// colour is the speaker's place in the palette, in their meeting: NO_PLACE for a name the core has not told.
data class LineRow(val atMs: Long, val speaker: String?, val text: String?, val colour: Int)

const val NO_PLACE = -1

internal fun lineRow(line: TranscriptLine, people: PersonColors) =
    LineRow(line.at.inWholeMilliseconds, line.speaker, line.text, line.speaker?.let(people::of) ?: NO_PLACE)

// source is the index in sources, or -1 for the text after the last citation.
data class AnswerPartRow(val text: String, val source: Int)

data class SourceRow(val meetingId: String, val meetingTitle: String?, val atMs: Long, val speaker: String, val text: String)

data class AnswerRow(val parts: List<AnswerPartRow>, val sources: List<SourceRow>, val followUps: List<String>)

enum class AskKind { Answered, Found, Nothing, Unavailable, Failed }

// answer is set when Answered, and when Found with the lines as sources and no parts. count is every line found, or the
// meetings still being prepared when Nothing answers.
data class AskReply(val kind: AskKind, val answer: AnswerRow?, val count: Int)

internal val KeepAudio.wireName: String
    get() = when (this) {
        KeepAudio.UntilHeard -> "untilHeard"
        KeepAudio.Day -> "day"
        KeepAudio.Week -> "week"
        KeepAudio.Month -> "month"
    }

internal fun detail(meeting: Meeting): MeetingDetail {
    val written = (meeting.minutes as? MinutesState.Written)?.minutes
    return MeetingDetail(
        row = row(meeting, late = 0),
        phase = when (meeting.minutes) {
            MinutesState.Writing -> MinutesPhase.Writing
            is MinutesState.Written -> MinutesPhase.Written
            MinutesState.Failed -> MinutesPhase.Failed
            MinutesState.Unavailable -> MinutesPhase.Unavailable
        },
        summary = written?.summary.orEmpty(),
        decisions = written?.decisions.orEmpty(),
        actions = written?.actions.orEmpty().map { action ->
            ActionRow(
                meetingId = meeting.id,
                actionId = action.id,
                meetingTitle = meeting.title,
                meetingStartedAtMs = meeting.startedAt.toEpochMilliseconds(),
                text = action.text,
                owner = action.owner,
                due = action.due?.toString(),
                done = action.done,
                daysLate = 0,
            )
        },
        audioErased = meeting.audioErasedAt != null,
    )
}

internal fun row(meeting: Meeting, late: Int): MeetingRow {
    val written = meeting.minutes as? MinutesState.Written
    return MeetingRow(
        id = meeting.id,
        title = meeting.title,
        startedAtMs = meeting.startedAt.toEpochMilliseconds(),
        durationMs = meeting.duration.inWholeMilliseconds,
        summary = written?.minutes?.summary?.takeIf { it.isNotBlank() },
        speakers = meeting.speakers,
        late = late,
        // As the core says it: a copy the device that recorded it finishes waits here, as one without a model.
        progress = when (meeting.stage) {
            is MeetingStage.Hearing -> MeetingProgress.Transcribing
            MeetingStage.Writing -> MeetingProgress.Writing
            MeetingStage.WaitingToHear, MeetingStage.WaitingToWrite, is MeetingStage.Elsewhere -> MeetingProgress.Waiting
            MeetingStage.Failed -> MeetingProgress.Failed
            MeetingStage.NeverWritten, MeetingStage.NothingHeard, MeetingStage.Ready -> MeetingProgress.Done
        },
    )
}

// Read in the board's own meetings: the text of an action and its place are of one instant.
internal fun actionsBoard(board: ActionBoard): ActionsBoard {
    val meetings = board.meetings.associateBy { it.id }
    fun Placed.row(): ActionRow? {
        val placed = this
        val meeting = meetings[placed.meeting] ?: return null
        val action = (meeting.minutes as? MinutesState.Written)?.minutes?.actions?.firstOrNull { it.id == placed.action }
            ?: return null
        return ActionRow(
            meetingId = meeting.id,
            actionId = action.id,
            meetingTitle = meeting.title,
            meetingStartedAtMs = meeting.startedAt.toEpochMilliseconds(),
            text = action.text,
            owner = action.owner,
            due = action.due?.toString(),
            done = action.done,
            daysLate = placed.daysLate ?: 0,
        )
    }
    fun List<Placed>.rows() = mapNotNull { it.row() }
    return ActionsBoard(
        toComplete = board.toComplete.rows(),
        groups = board.groups.map { grouped ->
            ActionGroup(grouped.group.name.replaceFirstChar { it.lowercase() }, grouped.actions.rows())
        },
        done = board.done.rows(),
        open = board.open,
        late = board.late,
        people = board.people.map { PersonRow(it.name, it.open.rows(), it.late, it.done, it.total) },
    )
}

internal fun answerRow(answer: Answer, titles: Map<String, String?>) = AnswerRow(
    parts = answer.parts.map { AnswerPartRow(it.text, it.source ?: -1) },
    sources = answer.sources.map {
        SourceRow(it.meetingId, titles[it.meetingId], it.at.inWholeMilliseconds, it.speaker.orEmpty(), it.text)
    },
    followUps = answer.followUps,
)

internal fun askReply(reply: SearchReply?, titles: Map<String, String?>): AskReply = when (reply) {
    is SearchReply.Answered -> AskReply(AskKind.Answered, answerRow(reply.answer, titles), 0)
    is SearchReply.Found -> if (reply.count == 0) {
        AskReply(AskKind.Nothing, null, 0)
    } else {
        val lines = reply.meetings.flatMap { meeting ->
            meeting.lines.map { line ->
                SourceRow(
                    meetingId = meeting.meetingId,
                    meetingTitle = titles[meeting.meetingId],
                    atMs = line.at.inWholeMilliseconds,
                    speaker = line.speaker.orEmpty(),
                    text = line.said.joinToString("") { it.text },
                )
            }
        }
        AskReply(AskKind.Found, AnswerRow(emptyList(), lines, emptyList()), reply.count)
    }
    is SearchReply.Unanswered -> AskReply(AskKind.Nothing, null, reply.waiting)
    SearchReply.Unavailable -> AskReply(AskKind.Unavailable, null, 0)
    else -> AskReply(AskKind.Failed, null, 0)
}

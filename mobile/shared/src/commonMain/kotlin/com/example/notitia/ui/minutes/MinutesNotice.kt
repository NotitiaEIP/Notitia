package com.example.notitia.ui.minutes

import androidx.compose.runtime.Composable
import com.example.notitia.meeting.MeetingStage
import com.example.notitia.meeting.Owes
import notitia.shared.generated.resources.Res
import notitia.shared.generated.resources.minutes_elsewhere_minutes
import notitia.shared.generated.resources.minutes_elsewhere_minutes_unnamed
import notitia.shared.generated.resources.minutes_elsewhere_transcript
import notitia.shared.generated.resources.minutes_elsewhere_transcript_unnamed
import notitia.shared.generated.resources.minutes_failed
import notitia.shared.generated.resources.minutes_rewrite
import notitia.shared.generated.resources.minutes_transcribing
import notitia.shared.generated.resources.minutes_unavailable
import notitia.shared.generated.resources.minutes_unheard
import notitia.shared.generated.resources.minutes_waiting
import notitia.shared.generated.resources.minutes_waiting_transcription
import notitia.shared.generated.resources.minutes_write
import notitia.shared.generated.resources.minutes_writing
import org.jetbrains.compose.resources.StringResource
import org.jetbrains.compose.resources.stringResource

// What the minutes screen says in place of minutes there is nothing to read of, and the button that asks for them
// again, when there is one. unnamed for a meeting owed by a device no longer linked, whose name this one forgot.
enum class MinutesNotice(
    val text: StringResource,
    val rewrite: StringResource? = null,
    val unnamed: StringResource? = null,
) {
    Hearing(Res.string.minutes_transcribing),
    WaitingToHear(Res.string.minutes_waiting_transcription),
    Writing(Res.string.minutes_writing),
    WaitingToWrite(Res.string.minutes_waiting),
    HeardElsewhere(Res.string.minutes_elsewhere_transcript, unnamed = Res.string.minutes_elsewhere_transcript_unnamed),
    WrittenElsewhere(Res.string.minutes_elsewhere_minutes, unnamed = Res.string.minutes_elsewhere_minutes_unnamed),
    Failed(Res.string.minutes_failed, Res.string.minutes_rewrite),
    NeverWritten(Res.string.minutes_unavailable, Res.string.minutes_write),
    NothingHeard(Res.string.minutes_unheard),
}

// None for minutes there is something to read of.
fun MeetingStage.notice(): MinutesNotice? = when (this) {
    is MeetingStage.Hearing -> MinutesNotice.Hearing
    MeetingStage.WaitingToHear -> MinutesNotice.WaitingToHear
    MeetingStage.Writing -> MinutesNotice.Writing
    MeetingStage.WaitingToWrite -> MinutesNotice.WaitingToWrite
    is MeetingStage.Elsewhere -> when (owes) {
        Owes.Transcript -> MinutesNotice.HeardElsewhere
        Owes.Minutes -> MinutesNotice.WrittenElsewhere
    }
    MeetingStage.Failed -> MinutesNotice.Failed
    MeetingStage.NeverWritten -> MinutesNotice.NeverWritten
    MeetingStage.NothingHeard -> MinutesNotice.NothingHeard
    MeetingStage.Ready -> null
}

// owedBy: the name of the device the meeting waits for, when it is linked.
@Composable
fun MinutesNotice.said(owedBy: String?): String = when {
    unnamed == null -> stringResource(text)
    owedBy == null -> stringResource(unnamed)
    else -> stringResource(text, owedBy)
}

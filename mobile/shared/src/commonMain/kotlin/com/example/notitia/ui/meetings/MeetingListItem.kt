package com.example.notitia.ui.meetings

import androidx.compose.runtime.Composable
import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.Meeting
import com.example.notitia.meeting.MeetingStage
import com.example.notitia.meeting.MinutesState
import kotlin.time.Duration
import kotlin.time.Instant
import kotlinx.datetime.TimeZone
import kotlinx.datetime.toLocalDateTime
import notitia.shared.generated.resources.Res
import notitia.shared.generated.resources.recording_title
import org.jetbrains.compose.resources.stringResource

// What the list shows, not the stored meeting: that one is Meeting.
data class MeetingListItem(
    val id: String,
    val title: String,
    val startedAt: Instant,
    val duration: Duration,
    // In the order they first spoke, which gives each one its colour.
    val speakers: List<String>,
    // Where it stands, as the core says.
    val stage: MeetingStage = MeetingStage.Ready,
    // Opens the card, as a mail's first lines in Gmail.
    val summary: String? = null,
    // What the core's board counts late in it, said in red on its line.
    val late: Int = 0,
    // The name of the device that owes the rest of it, while it is linked to this one.
    val owedBy: String? = null,
    // A value of it this device and another both wrote, which the user has not read yet.
    val toCheck: Boolean = false,
    // Came from another device or a file, and not opened here yet.
    val unopened: Boolean = false,
) {
    // Whoever recorded, until the speakers are told apart (E2).
    val participants: Int get() = speakers.size.coerceAtLeast(1)
}

fun Meeting.listItem(
    title: String,
    late: Int = 0,
    owedBy: String? = null,
    toCheck: Boolean = false,
    unopened: Boolean = false,
) = MeetingListItem(
    id = id,
    title = title,
    startedAt = startedAt,
    duration = duration,
    speakers = speakers,
    stage = stage,
    summary = (minutes as? MinutesState.Written)?.minutes?.summary?.ifBlank { null },
    late = late,
    owedBy = owedBy,
    toCheck = toCheck,
    unopened = unopened,
)

// The name of the device a meeting waits for, while it is linked to this one.
fun MeetingStage.owedBy(devices: List<LinkedDevice>): String? =
    (this as? MeetingStage.Elsewhere)?.let { away -> devices.firstOrNull { it.device == away.device }?.name }

// A meeting the user has not named is called after the moment it was recorded.
@Composable
fun Meeting.listItem(
    late: Int = 0,
    owedBy: String? = null,
    toCheck: Boolean = false,
    unopened: Boolean = false,
): MeetingListItem {
    val start = startedAt.toLocalDateTime(TimeZone.currentSystemDefault())
    val shown = title ?: stringResource(Res.string.recording_title, shortDateLabel(start.date), clockTime(start.time))
    return listItem(shown, late, owedBy, toCheck, unopened)
}

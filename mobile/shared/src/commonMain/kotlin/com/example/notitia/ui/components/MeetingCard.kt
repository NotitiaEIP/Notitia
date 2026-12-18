package com.example.notitia.ui.components

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import com.example.notitia.meeting.MeetingStatus
import com.example.notitia.ui.meetings.MeetingDay
import com.example.notitia.ui.meetings.MeetingListItem
import com.example.notitia.ui.meetings.clockTime
import com.example.notitia.ui.meetings.lengthLabel
import com.example.notitia.ui.meetings.meetingDay
import com.example.notitia.ui.meetings.sampleItems
import com.example.notitia.ui.meetings.shortDateLabel
import com.example.notitia.ui.theme.NotitiaMotion
import com.example.notitia.ui.theme.NotitiaPreviews
import com.example.notitia.ui.theme.NotitiaTheme
import com.example.notitia.ui.theme.reducedMotion
import kotlin.math.roundToInt
import kotlin.time.Clock
import kotlin.time.Instant
import kotlinx.datetime.TimeZone
import notitia.shared.generated.resources.Res
import notitia.shared.generated.resources.actions_late
import notitia.shared.generated.resources.meeting_to_check
import notitia.shared.generated.resources.meeting_waiting
import notitia.shared.generated.resources.minutes_writing
import notitia.shared.generated.resources.transcription_progress
import notitia.shared.generated.resources.transcription_remaining
import notitia.shared.generated.resources.weekdays
import org.jetbrains.compose.resources.stringArrayResource
import org.jetbrains.compose.resources.stringResource

private const val SUMMARY_LINES = 2

// selected is null while the list is not choosing; then the circle slides in on the left, as in Mail, and a touch
// ticks the card instead of opening it. arrival: where the meeting came from, said for a moment instead of its day
// while the card glows, the first time it shows.
@Composable
fun MeetingCard(
    meeting: MeetingListItem,
    now: Instant,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    selected: Boolean? = null,
    onLongClick: (() -> Unit)? = null,
    longClickLabel: String? = null,
    arrival: String? = null,
) {
    val spacing = NotitiaTheme.spacing
    val reduced = reducedMotion()
    val glow = remember { Animatable(0f) }
    LaunchedEffect(arrival != null) {
        if (arrival == null) return@LaunchedEffect
        glow.animateTo(NotitiaMotion.ARRIVAL_GLOW_PEAK, NotitiaMotion.quick())
        glow.animateTo(0f, tween(NotitiaMotion.ARRIVAL_GLOW_MS, easing = NotitiaMotion.easeOut))
    }
    val details = listOf(
        dayLabel(meetingDay(meeting.startedAt, now, TimeZone.currentSystemDefault())),
        lengthLabel(meeting.duration),
    )
    val late = (meeting.status as? MeetingStatus.Ready)?.late?.takeIf { it > 0 }

    NotitiaCard(
        onClick = onClick,
        onLongClick = onLongClick,
        longClickLabel = longClickLabel,
        selected = selected == true,
        glow = { glow.value },
        // A card already on screen says it came, as a message would have.
        modifier = modifier.semantics {
            if (selected != null) this.selected = selected
            if (arrival != null) liveRegion = LiveRegionMode.Polite
        },
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            AnimatedVisibility(
                visible = selected != null,
                enter = if (reduced) fadeIn() else fadeIn() + expandHorizontally(expandFrom = Alignment.Start),
                exit = if (reduced) fadeOut() else fadeOut() + shrinkHorizontally(shrinkTowards = Alignment.Start),
            ) {
                SelectionCheck(selected == true, Modifier.padding(end = spacing.m))
            }
            Column(Modifier.weight(1f)) {
                CardTitle(meeting.title, opens = selected == null, unopened = meeting.unopened)
                AnimatedContent(
                    targetState = arrival,
                    transitionSpec = { if (reduced) fadeIn() togetherWith fadeOut() else NotitiaMotion.swap() },
                    contentAlignment = Alignment.TopStart,
                    modifier = Modifier.padding(top = spacing.xs),
                    label = "arrival",
                ) { from ->
                    if (from != null) {
                        Text(
                            text = from,
                            style = NotitiaTheme.typography.timestamp,
                            color = NotitiaTheme.colors.accentContent,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    } else {
                        DetailsLine(
                            parts = details,
                            alert = late?.let { stringResource(Res.string.actions_late, it) },
                            attention = stringResource(Res.string.meeting_to_check).takeIf { meeting.toCheck },
                        )
                    }
                }
                when (val status = meeting.status) {
                    is MeetingStatus.Ready -> ReadyContent(meeting.id, meeting.speakers, status.summary)
                    is MeetingStatus.Transcribing -> TranscriptionProgress(status, Modifier.padding(top = spacing.m))
                    MeetingStatus.WritingMinutes -> NotitiaBadge(
                        text = stringResource(Res.string.minutes_writing),
                        modifier = Modifier.padding(top = spacing.m),
                    )
                    MeetingStatus.Waiting -> NotitiaBadge(
                        text = stringResource(Res.string.meeting_waiting),
                        modifier = Modifier.padding(top = spacing.m),
                    )
                }
            }
        }
    }
}

// Being ready is the normal state, so it gets no badge. A meeting is told apart by what was said, as a note in Granola
// or a mail in Gmail, and its colour comes from who said it, as each row of Trade Republic from its own logo. Its
// actions stay in their tab.
@Composable
private fun ReadyContent(id: String, speakers: List<String>, summary: String?) {
    val spacing = NotitiaTheme.spacing
    if (summary != null) {
        Text(
            text = summary,
            style = NotitiaTheme.typography.callout,
            color = NotitiaTheme.colors.textSecondary,
            maxLines = SUMMARY_LINES,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(top = spacing.s),
        )
    }
    if (speakers.isNotEmpty()) SpeakerStack(id, speakers, Modifier.padding(top = spacing.m))
}

@Composable
private fun TranscriptionProgress(status: MeetingStatus.Transcribing, modifier: Modifier = Modifier) {
    val colors = NotitiaTheme.colors
    val shape = NotitiaTheme.shapes.full
    Column(modifier) {
        // Decorative: the line below already says the percentage.
        Box(
            Modifier
                .fillMaxWidth()
                .height(NotitiaTheme.sizes.progressBar)
                .clip(shape)
                .background(colors.divider)
                .clearAndSetSemantics {},
        ) {
            Box(
                Modifier
                    .fillMaxWidth(status.progress.coerceIn(0f, 1f))
                    .fillMaxHeight()
                    .clip(shape)
                    .background(colors.accent),
            )
        }
        DetailsLine(
            parts = listOfNotNull(
                stringResource(Res.string.transcription_progress, (status.progress * 100).roundToInt()),
                status.remaining?.let { stringResource(Res.string.transcription_remaining, lengthLabel(it)) },
            ),
            modifier = Modifier.padding(top = NotitiaTheme.spacing.s),
        )
    }
}

// Today and yesterday show the time: the group above already says the day.
@Composable
private fun dayLabel(day: MeetingDay): String = when (day) {
    is MeetingDay.Today -> clockTime(day.time)
    is MeetingDay.Yesterday -> clockTime(day.time)
    is MeetingDay.ThisWeek -> stringArrayResource(Res.array.weekdays)[day.dayOfWeek.ordinal]
    is MeetingDay.Earlier -> shortDateLabel(day.date)
}

@NotitiaPreviews
@Composable
private fun MeetingCardPreview() = NotitiaTheme {
    val now = Clock.System.now()
    Column(
        modifier = Modifier.background(NotitiaTheme.colors.background).padding(NotitiaTheme.spacing.l),
        verticalArrangement = Arrangement.spacedBy(NotitiaTheme.spacing.s),
    ) {
        sampleItems(now).take(2).forEach { MeetingCard(meeting = it, now = now, onClick = {}) }
        // Arrived from another device, its line said while it glows.
        MeetingCard(
            meeting = sampleItems(now)[2].copy(unopened = true),
            now = now,
            onClick = {},
            arrival = "De MacBook de Clément",
        )
    }
}

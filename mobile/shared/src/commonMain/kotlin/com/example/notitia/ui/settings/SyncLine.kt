package com.example.notitia.ui.settings

import com.example.notitia.ui.meetings.MeetingDay
import com.example.notitia.ui.meetings.meetingDay
import kotlin.time.Instant
import kotlinx.datetime.TimeZone

// What the row of a linked device says under its name.
sealed interface SyncLine {
    data object Syncing : SyncLine

    data object Never : SyncLine

    // On the calendar, as a meeting's day: « aujourd’hui à 14:32 », « hier à 14:32 », « lundi », « le 3 oct. ».
    data class Synced(val day: MeetingDay) : SyncLine
}

fun syncLine(syncedAt: Instant?, syncing: Boolean, now: Instant, timeZone: TimeZone): SyncLine = when {
    syncing -> SyncLine.Syncing
    syncedAt == null -> SyncLine.Never
    else -> SyncLine.Synced(meetingDay(syncedAt, now, timeZone))
}

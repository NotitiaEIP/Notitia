package com.example.notitia.ui.settings

import com.example.notitia.ui.meetings.MeetingDay
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlinx.datetime.DayOfWeek
import kotlinx.datetime.LocalDate
import kotlinx.datetime.LocalDateTime
import kotlinx.datetime.LocalTime
import kotlinx.datetime.TimeZone
import kotlinx.datetime.toInstant

class SyncLineTest {
    private val zone = TimeZone.of("Europe/Paris")
    private val now = LocalDateTime(2026, 12, 13, 15, 0).toInstant(zone)

    private fun at(day: Int, hour: Int, minute: Int, month: Int = 12) = LocalDateTime(2026, month, day, hour, minute).toInstant(zone)

    @Test
    fun theRowSaysWhenTheDeviceLastSyncedOnTheCalendar() {
        assertEquals(SyncLine.Synced(MeetingDay.Today(LocalTime(14, 32))), syncLine(at(13, 14, 32), syncing = false, now, zone))
        assertEquals(SyncLine.Synced(MeetingDay.Yesterday(LocalTime(23, 50))), syncLine(at(12, 23, 50), syncing = false, now, zone))
        assertEquals(SyncLine.Synced(MeetingDay.ThisWeek(DayOfWeek.WEDNESDAY)), syncLine(at(9, 10, 0), syncing = false, now, zone))
        assertEquals(
            SyncLine.Synced(MeetingDay.Earlier(LocalDate(2026, 10, 3), sameYear = true)),
            syncLine(at(3, 10, 0, month = 10), syncing = false, now, zone),
        )
        assertEquals(SyncLine.Never, syncLine(null, syncing = false, now, zone))
    }

    @Test
    fun aSynchronisationUnderWayIsSaidOverTheLastOne() {
        assertEquals(SyncLine.Syncing, syncLine(at(13, 14, 32), syncing = true, now, zone))
        assertEquals(SyncLine.Syncing, syncLine(null, syncing = true, now, zone))
    }
}

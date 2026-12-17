package com.example.notitia.reminder

import com.example.notitia.meeting.ActionBoard
import com.example.notitia.meeting.ActionId
import com.example.notitia.meeting.DueReminder
import com.example.notitia.ui.search.runNow
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.time.Instant
import kotlinx.coroutines.flow.flowOf
import kotlinx.datetime.LocalDate
import kotlinx.datetime.TimeZone

class RemindersTest {

    private val paris = TimeZone.of("Europe/Paris")
    private val now = Instant.parse("2026-11-11T10:00:00Z")

    @Test
    fun aReminderRingsAtNineTheDayBefore() {
        assertEquals(Instant.parse("2026-11-13T08:00:00Z"), reminderAt(LocalDate(2026, 11, 14), paris))
    }

    @Test
    fun aReminderReadBackFromItsKeyRingsAtNineInTheZoneOfTheMoment() {
        val key = reminderKey(LocalDate(2026, 11, 20))
        assertEquals(Instant.parse("2026-11-19T08:00:00Z"), reminderAt(key, paris))
        assertEquals(Instant.parse("2026-11-19T14:00:00Z"), reminderAt(key, TimeZone.of("America/New_York")))
    }

    @Test
    fun aKeyThisAppDidNotWriteGivesNoTime() {
        assertEquals(null, reminderAt("rappel", paris))
    }

    // Which actions ring on which day is the core's (core/src/actions.rs): the phone rings each day at its own hour.
    @Test
    fun eachDayTheCoreTellsRingsTheDayBeforeInThePhonesTimeZone() {
        val actions = listOf(ActionId("a", "0"), ActionId("b", "0"))
        val told = listOf(DueReminder(LocalDate(2026, 11, 14), actions), DueReminder(LocalDate(2026, 11, 20), actions.take(1)))
        assertEquals(
            listOf(
                Reminder("2026-11-14", Instant.parse("2026-11-13T08:00:00Z"), actions),
                Reminder("2026-11-20", Instant.parse("2026-11-19T08:00:00Z"), actions.take(1)),
            ),
            told.inZone(paris),
        )
    }

    private class FakeScheduler(private val left: Set<String> = emptySet()) : ReminderScheduler {
        val calls = mutableListOf<String>()
        override suspend fun pending() = left
        override fun schedule(reminder: Reminder, message: String) {
            calls += "schedule ${reminder.key}: $message"
        }
        override fun cancel(key: String) {
            calls += "cancel $key"
        }
    }

    private fun reminder(day: Int, vararg actions: Int) =
        Reminder("2026-11-$day", Instant.parse("2026-11-${day - 1}T08:00:00Z"), actions.map { ActionId("a", "$it") })

    private fun ReminderSync.syncNow(vararg wanted: Reminder) = runNow { sync(wanted.toList(), now) }

    @Test
    fun theFirstSyncTakesBackWhatAnEarlierRunLeft() {
        val scheduler = FakeScheduler(left = setOf("2026-11-14", "2026-11-20"))
        ReminderSync(scheduler) { "$it" }.syncNow(reminder(14, 0))
        assertEquals(listOf("cancel 2026-11-20", "schedule 2026-11-14: 1"), scheduler.calls)
    }

    @Test
    fun onlyWhatChangedIsScheduledAgain() {
        val scheduler = FakeScheduler()
        val sync = ReminderSync(scheduler) { "$it" }
        sync.syncNow(reminder(14, 0), reminder(20, 1))
        scheduler.calls.clear()

        sync.syncNow(reminder(14, 0, 2), reminder(20, 1))
        assertEquals(listOf("schedule 2026-11-14: 2"), scheduler.calls)
    }

    @Test
    fun aMovedActionMovesItsReminder() {
        val scheduler = FakeScheduler()
        val sync = ReminderSync(scheduler) { "$it" }
        sync.syncNow(reminder(14, 0))
        scheduler.calls.clear()

        sync.syncNow(reminder(20, 0))
        assertEquals(listOf("cancel 2026-11-14", "schedule 2026-11-20: 1"), scheduler.calls)
    }

    // Closed, or told what this app cannot read, the core gives no board: the one made in its place, so that the screens
    // open, must not take back the alarms an earlier run left.
    @Test
    fun aBoardTheCoreDidNotTellMovesNoAlarm() {
        val scheduler = FakeScheduler(left = setOf("2026-11-14"))
        val day = LocalDate(2026, 11, 11)
        val told = ActionBoard.empty(day).copy(
            reminders = listOf(14, 20).map { DueReminder(LocalDate(2026, 11, it), listOf(ActionId("a", "0"))) },
        )
        runNow { ReminderSync(scheduler) { "$it" }.follow(flowOf(null, ActionBoard.empty(day), told, told), { paris }, { now }) }
        assertEquals(listOf("schedule 2026-11-14: 1", "schedule 2026-11-20: 1"), scheduler.calls)
    }

    @Test
    fun aReminderPastItsTimeIsKeptButNeverScheduled() {
        val scheduler = FakeScheduler()
        val sync = ReminderSync(scheduler) { "$it" }
        sync.syncNow(reminder(12, 0))
        assertEquals(emptyList(), scheduler.calls)

        sync.syncNow()
        assertEquals(listOf("cancel 2026-11-12"), scheduler.calls)
    }
}

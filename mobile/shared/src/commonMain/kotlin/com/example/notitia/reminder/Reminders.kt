package com.example.notitia.reminder

import com.example.notitia.meeting.ActionBoard
import com.example.notitia.meeting.ActionId
import com.example.notitia.meeting.DueReminder
import kotlin.time.Instant
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.datetime.DatePeriod
import kotlinx.datetime.LocalDate
import kotlinx.datetime.LocalTime
import kotlinx.datetime.TimeZone
import kotlinx.datetime.atTime
import kotlinx.datetime.minus
import kotlinx.datetime.toInstant

// Early enough in the day to act on it, never in the middle of the night.
private val REMINDER_TIME = LocalTime(hour = 9, minute = 0)

// One notification per due day, however many actions fall on it: key is that day.
data class Reminder(val key: String, val at: Instant, val actions: List<ActionId>)

// A touch on a reminder's notification. A class rather than a data class: touching the same one twice opens it twice.
class ReminderTap(val actionKeys: List<String>)

fun reminderAt(due: LocalDate, zone: TimeZone): Instant = due.minus(DatePeriod(days = 1)).atTime(REMINDER_TIME).toInstant(zone)

fun reminderKey(due: LocalDate): String = due.toString()

// Read back from the key alone, so a phone that changed time zone can move an alarm the app is not there to move.
// null for a key this app did not write.
fun reminderAt(key: String, zone: TimeZone): Instant? =
    try {
        reminderAt(LocalDate.parse(key), zone)
    } catch (_: IllegalArgumentException) {
        null
    }

// Which actions ring and on which day is the core's (ActionBoard.reminders); the hour and the time zone are this phone's.
fun List<DueReminder>.inZone(zone: TimeZone): List<Reminder> =
    map { Reminder(reminderKey(it.due), reminderAt(it.due, zone), it.actions) }

// The phone's own notifications: no server is involved (product rule 1). message never holds an action's words, since
// a notification shows on the lock screen and on a watch.
interface ReminderScheduler {
    // What an earlier run left scheduled, or shown and still on screen: an action ticked after a restart takes
    // its notification back too.
    suspend fun pending(): Set<String>
    fun schedule(reminder: Reminder, message: String)
    // Also takes back a notification already shown.
    fun cancel(key: String)
}

// For previews: nothing rings.
object NoReminderScheduler : ReminderScheduler {
    override suspend fun pending() = emptySet<String>()
    override fun schedule(reminder: Reminder, message: String) = Unit
    override fun cancel(key: String) = Unit
}

// Brings the scheduled notifications in line with the reminders the meetings ask for, touching only what changed.
class ReminderSync(private val scheduler: ReminderScheduler, private val message: suspend (count: Int) -> String) {
    // null until the first sync, which starts from what an earlier run left: a sample meeting's reminder, say.
    private var scheduled: Map<String, Reminder?>? = null

    suspend fun sync(wanted: List<Reminder>, now: Instant) {
        val before = scheduled ?: scheduler.pending().associateWith { null }
        val after = wanted.associateBy { it.key }
        (before.keys - after.keys).forEach(scheduler::cancel)
        // A reminder whose time has passed was shown already, or is no use now: it stays, but nothing rings again.
        after.values
            .filter { before[it.key] != it && it.at > now }
            .forEach { scheduler.schedule(it, message(it.actions.size)) }
        scheduled = after
    }

    // Each board the core tells, at the hour of the moment: a new line of a transcription changes no reminder, so it
    // schedules nothing. A board made in place of the core's, closed or unreadable, moves no alarm.
    suspend fun follow(boards: Flow<ActionBoard?>, zone: () -> TimeZone, now: () -> Instant) = boards
        .mapNotNull { it?.reminders?.inZone(zone()) }
        .distinctUntilChanged()
        .collect { sync(it, now()) }
}

package com.example.notitia.bridge

import com.example.notitia.bridge.SyncPlan.Run
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

private val at = Duration.ZERO

class SyncPlanTest {

    // Opened at 0, its synchronisation over at once with nothing new.
    private fun quiet(): SyncPlan = SyncPlan().apply {
        assertEquals(Run.Moment, opened(at))
        assertNull(ended(at, news = false))
    }

    @Test
    fun theOpeningSynchronisesThenEveryMinuteFromTheLastOne() {
        val plan = quiet()
        assertEquals(1.minutes, plan.wake)
        assertNull(plan.due(59.seconds), "a wake-up that comes early starts nothing")
        assertEquals(Run.Moment, plan.due(1.minutes))
        assertNull(plan.ended(1.minutes, news = false))
        assertEquals(2.minutes, plan.wake)
    }

    @Test
    fun nothingStartsInTheBackgroundAndTheReturnSynchronises() {
        val plan = quiet()
        plan.closed()
        assertNull(plan.wake, "no time waits in the background")
        plan.changed(10.seconds)
        assertNull(plan.moment(10.seconds), "a recording that ends")
        assertNull(plan.due(5.minutes))
        assertNull(plan.wake)
        assertEquals(Run.Moment, plan.opened(6.minutes))
    }

    @Test
    fun aChangeMadeHereSynchronisesFiveSecondsAfterTheLastOfABurst() {
        val plan = quiet()
        plan.changed(10.seconds)
        plan.changed(12.seconds)
        assertEquals(17.seconds, plan.wake)
        assertNull(plan.due(16.seconds))
        assertEquals(Run.Moment, plan.due(17.seconds))
        assertNull(plan.ended(17.seconds, news = false))
        assertEquals(17.seconds + 1.minutes, plan.wake, "one synchronisation for the burst, and the minute from it")
    }

    @Test
    fun theMinuteBoundsChangesThatNeverStop() {
        val plan = quiet()
        var now = Duration.ZERO
        var started: Run? = null
        while (started == null) {
            check(now < 10.minutes) { "the minute never came" }
            now += 3.seconds
            plan.changed(now)
            started = plan.due(now)
        }
        assertEquals(Run.Moment to 1.minutes, started to now)
    }

    @Test
    fun aSynchronisationThatStartsCarriesWhatChangedBeforeIt() {
        val plan = quiet()
        plan.changed(10.seconds)
        assertEquals(Run.Moment, plan.moment(11.seconds), "a recording ended")
        assertNull(plan.ended(11.seconds, news = false))
        assertEquals(11.seconds + 1.minutes, plan.wake, "the five seconds went with it")
    }

    @Test
    fun oneAtATimeAndMomentsMeanwhileGiveOneMore() {
        val plan = SyncPlan()
        assertEquals(Run.Moment, plan.opened(at))
        assertNull(plan.moment(1.seconds))
        assertNull(plan.moment(2.seconds))
        assertNull(plan.due(2.minutes), "the minute came during a long one")
        assertEquals(Run.Moment, plan.ended(3.minutes, news = false))
        assertNull(plan.ended(3.minutes, news = false), "only one")
    }

    @Test
    fun aChangeMadeDuringASynchronisationIsLeftToItsEnd() {
        val plan = SyncPlan()
        plan.opened(at)
        plan.changed(1.seconds)
        assertEquals(1.minutes, plan.wake, "not five seconds after it")
        assertEquals(Run.FollowUp, plan.ended(2.seconds, news = true))
    }

    @Test
    fun newsAsksForOneFollowUpWhichNeverAsksForAnother() {
        val plan = SyncPlan()
        plan.opened(at)
        assertEquals(Run.FollowUp, plan.ended(1.seconds, news = true))
        assertNull(plan.ended(2.seconds, news = true), "a device that keeps changing makes no line of them")
        assertEquals(1.seconds + 1.minutes, plan.wake, "a minute from the start of the last one")
    }

    // A device on the other side that changes all the time, every synchronisation bringing news: each moment gives two,
    // a moment and its follow-up, over a whole hour.
    @Test
    fun aDeviceThatNeverStopsChangingGivesTwoSynchronisationsAMinute() {
        val plan = SyncPlan()
        var now = Duration.ZERO
        val runs = mutableListOf<Run>()
        var next = plan.opened(now)
        while (now < 60.minutes) {
            while (next != null) {
                runs += next
                check(runs.size < 1_000) { "a line of synchronisations" }
                now += 100.milliseconds
                next = plan.ended(now, news = true)
            }
            now = plan.wake?.takeIf { it > now } ?: error("the minute is always ahead while open")
            next = plan.due(now)
        }
        assertEquals(List(runs.size / 2) { listOf(Run.Moment, Run.FollowUp) }.flatten(), runs)
        assertEquals(60, runs.size / 2, "one moment a minute")
    }

    @Test
    fun aMomentThatComesDuringAFollowUpStillGivesOneMore() {
        val plan = SyncPlan()
        plan.opened(at)
        assertEquals(Run.FollowUp, plan.ended(1.seconds, news = true))
        assertNull(plan.moment(2.seconds))
        assertEquals(Run.Moment, plan.ended(3.seconds, news = true))
        assertEquals(Run.FollowUp, plan.ended(4.seconds, news = true), "a moment may ask for its own")
    }

    @Test
    fun aSynchronisationThatEndsInTheBackgroundStartsNothingAndTheOwedOneIsDropped() {
        val plan = SyncPlan()
        plan.opened(at)
        plan.moment(1.seconds)
        plan.closed()
        assertNull(plan.ended(2.seconds, news = true))
        assertEquals(Run.Moment, plan.opened(3.seconds))
    }

    @Test
    fun aReturnWhileTheLastOneRunsStartsOneOnceItEnds() {
        val plan = SyncPlan()
        plan.opened(at)
        plan.closed()
        assertNull(plan.opened(1.seconds), "one at a time")
        assertEquals(Run.Moment, plan.ended(2.seconds, news = false))
    }

    @Test
    fun anEndWithNothingRunningStartsNothing() {
        assertNull(SyncPlan().ended(at, news = true))
    }
}

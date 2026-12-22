package com.example.notitia.bridge

import com.example.notitia.meeting.ActionId
import com.example.notitia.meeting.Arrived
import com.example.notitia.meeting.ConflictLine
import com.example.notitia.meeting.ConflictSide
import com.example.notitia.meeting.ConflictSubject
import com.example.notitia.meeting.Meeting
import com.example.notitia.meeting.MeetingStage
import com.example.notitia.meeting.Named
import com.example.notitia.meeting.Origin
import com.example.notitia.meeting.People
import com.example.notitia.meeting.ShownConflict
import com.example.notitia.meeting.TranscriptLine
import com.example.notitia.meeting.UnreadConflicts
import com.example.notitia.meeting.meeting
import com.example.notitia.ui.search.runNow
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.days
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.datetime.LocalDate

class CoreMeetingsTest {

    // Unconfined makes each call to the core at once, so the list can be checked right after a change.
    private fun meetings(core: NotitiaCore, samples: List<Meeting> = emptyList()) =
        CoreMeetings(CoreSession(core, directory = "meetings", samples = samples, calls = Dispatchers.Unconfined))

    private fun CoreMeetings.ids() = meetings.value?.map { it.id }

    private fun later(id: String) = meeting(id).let { it.copy(startedAt = it.startedAt + 1.days) }

    @Test
    fun theMeetingsOfTheFolderAndTheSamplesAreShownTogether() {
        val core = FakeCore(meeting("recorded-1"))
        val kept = meetings(core, samples = listOf(later("sample-1")))
        assertEquals(listOf("sample-1", "recorded-1"), kept.ids())
        assertEquals(listOf<CoreRequest>(Change.Lend(listOf(later("sample-1")))), core.applied)
    }

    @Test
    fun aFolderThatCannotBeReadStillLetsTheAppOpen() {
        val core = FakeCore(opens = false)
        val kept = meetings(core, samples = listOf(meeting("sample-1")))
        kept.rename("sample-1", "Point produit")
        assertEquals(emptyList(), kept.meetings.value)
        assertTrue(core.applied.isEmpty())
    }

    // As the core tells it, and none for good when it could not open or told one this app cannot read: the screens,
    // which wait for it, open all the same.
    @Test
    fun whoIsWhoIsTheCoresAndNoneWhenItCannotBeHad() {
        val core = FakeCore(meeting("recorded-1"))
        val kept = meetings(core)
        assertEquals(People.None, kept.people.value)
        val told = People(mapOf("Zoé" to 0), mapOf("recorded-1" to listOf(Named("Zoé", 0))))
        core.tell(CoreEvent.People(whole = true, colours = told.colours, meetings = told.meetings))
        assertEquals(told, kept.people.value)
        // Then what moved alone: the colours stay as they were held.
        core.tell(CoreEvent.People(meetings = mapOf("recorded-2" to listOf(Named("Zoé", 0)))))
        assertEquals(told.copy(meetings = told.meetings + ("recorded-2" to listOf(Named("Zoé", 0)))), kept.people.value)
        assertEquals(People.None, meetings(FakeCore(opens = false)).people.value)
        val unreadable = FakeCore(meeting("recorded-1"), people = "{\"type\":\"people\",\"colours\":7}")
        assertEquals(People.None, meetings(unreadable).people.value)
    }

    @Test
    fun eachChangeGoesToTheCoreAsAValue() {
        val core = FakeCore(meeting("recorded-1"))
        val kept = meetings(core)
        val action = ActionId("recorded-1", "0")
        kept.rename("recorded-1", "Point produit")
        kept.setDone(action, true)
        kept.setOwner(action, "Nathan")
        kept.setReminder(action, true)
        kept.rewrite("recorded-1")
        kept.delete(setOf("recorded-1"))
        fun edit(edit: MeetingEdit) = Change.Edit("recorded-1", edit)
        assertEquals(
            listOf<CoreRequest>(
                edit(MeetingEdit.Rename("Point produit")),
                edit(MeetingEdit.SetDone("0", true)),
                edit(MeetingEdit.SetOwner("0", "Nathan")),
                edit(MeetingEdit.SetReminder("0", true)),
                Change.Rewrite("recorded-1"),
                Change.Delete(setOf("recorded-1")),
            ),
            core.applied,
        )
        assertEquals(emptyList(), kept.meetings.value)
    }

    // With the day of the board, whose bounds the sheet offered: the core counts the last day from it. Before a first
    // board no action is on screen, so none is dated.
    @Test
    fun aDueDateGoesWithTheDayOfTheBoard() {
        val core = FakeCore(meeting("recorded-1"))
        val kept = meetings(core)
        val action = ActionId("recorded-1", "0")
        val (today, due) = LocalDate(2026, 11, 11) to LocalDate(2026, 11, 20)
        kept.setDue(action, due)
        assertTrue(core.applied.none { it is Change.Edit })
        kept.showBoard(today)
        kept.setDue(action, due)
        kept.setDue(action, null)
        assertEquals(
            listOf(MeetingEdit.SetDue("0", due, today), MeetingEdit.SetDue("0", null, today)).map { Change.Edit("recorded-1", it) },
            core.applied.filterIsInstance<Change.Edit>(),
        )
    }

    // The lines are shown by meeting as the core names them: ✕ sends back the conflicts of the lines shown, so that one
    // noted since stays to be read.
    @Test
    fun theConflictsOfEachMeetingAreShownAndTheOnesReadAreSentBack() {
        val core = FakeCore(meeting("recorded-1"))
        val kept = meetings(core)
        assertEquals(UnreadConflicts.None, kept.conflicts.value)
        val title = ShownConflict("title", "computer-1", "phone-2")
        val others = listOf(ShownConflict("nickname", "phone-2", "phone-2"), ShownConflict("colour", "phone-2", "phone-2"))
        val lines = listOf(
            ConflictLine(ConflictSubject("title"), ConflictSide("linked", "MacBook"), ConflictSide("here"), listOf(title)),
            ConflictLine(ConflictSubject("other"), shown = others),
        )
        core.tell(CoreEvent.Conflicts(listOf(MeetingConflicts("recorded-1", lines))))
        assertEquals(UnreadConflicts(mapOf("recorded-1" to lines)), kept.conflicts.value)
        assertTrue("recorded-1" in kept.conflicts.value)
        assertTrue("recorded-2" !in kept.conflicts.value)
        kept.dismissConflicts("recorded-1", lines)
        assertEquals(listOf<CoreRequest>(DismissConflicts("recorded-1", listOf(title) + others)), core.applied)
    }

    // The core keeps the meetings unopened: the app shows what it tells, and says when one is opened.
    @Test
    fun theMeetingsUnopenedAreShownAsTheCoreTellsThemAndOpeningOneIsSaid() {
        val core = FakeCore(meeting("recorded-1"))
        val kept = meetings(core)
        assertEquals(emptySet(), kept.unopened.value)
        core.tell(CoreEvent.Changed(meeting("recorded-2"), at = 0, arrived = Arrival.File))
        core.tell(CoreEvent.Unopened(setOf("recorded-2")))
        assertEquals(setOf("recorded-2"), kept.unopened.value)
        kept.opened("recorded-2")
        assertEquals(listOf<CoreRequest>(Opened("recorded-2")), core.applied)
    }

    // Fresh until its card shows, or until it is gone; each arrival heard once, a meeting changed again never.
    @Test
    fun aMeetingThatArrivesIsHeardOnceAndStaysFreshUntilItsCardShows() {
        val core = FakeCore(meeting("recorded-1"))
        val kept = meetings(core)
        val heard = mutableListOf<Arrived>()
        val following = CoroutineScope(Dispatchers.Unconfined).launch { kept.arrivals.collect { heard += it } }
        core.tell(CoreEvent.Changed(meeting("recorded-2"), at = 0, arrived = Arrival.Link("d7")))
        core.tell(CoreEvent.Changed(meeting("recorded-3"), at = 0, arrived = Arrival.File))
        core.tell(CoreEvent.Changed(meeting("recorded-2").copy(title = "Point produit"), at = 0))
        core.tell(CoreEvent.Changed(meeting("recorded-1").copy(title = "Revue"), at = 0))
        following.cancel()
        assertEquals(listOf(Arrived("recorded-2", Origin.Device("d7")), Arrived("recorded-3", Origin.File)), heard)
        assertEquals(mapOf("recorded-2" to Origin.Device("d7"), "recorded-3" to Origin.File), kept.fresh.value)
        kept.seen(setOf("recorded-2"))
        assertEquals(mapOf("recorded-3" to Origin.File), kept.fresh.value)
        core.tell(CoreEvent.Removed(setOf("recorded-3")))
        assertEquals(emptyMap(), kept.fresh.value)
        assertTrue(core.applied.isEmpty())
    }

    @Test
    fun aChangedMeetingIsShownAsTheCoreTellsIt() {
        val kept = meetings(FakeCore(meeting("recorded-1")))
        kept.rename("recorded-1", "Point produit")
        assertEquals(listOf(meeting("recorded-1").copy(title = "Point produit")), kept.meetings.value)
    }

    // A stage comes with its meeting, in the same change of the list: never a card that shows one without the other.
    @Test
    fun eachMeetingHoldsTheStageTheCoreToldWithIt() {
        val core = FakeCore()
        val kept = meetings(core)
        fun stages() = kept.meetings.value?.associate { it.id to it.stage }
        val heard = MeetingStage.Hearing(Duration.ZERO)
        core.tell(CoreEvent.Listed(listOf(meeting("recorded-1"), meeting("recorded-2")), mapOf("recorded-2" to heard)))
        assertEquals(mapOf("recorded-1" to MeetingStage.Ready, "recorded-2" to heard), stages())
        core.tell(CoreEvent.Changed(meeting("recorded-1"), at = 0, stage = MeetingStage.Writing))
        core.tell(CoreEvent.Changed(meeting("recorded-2"), at = 1))
        assertEquals(mapOf("recorded-1" to MeetingStage.Writing, "recorded-2" to MeetingStage.Ready), stages())
        // The engines moved one: the other is kept as it is, and draws nothing again.
        val unmoved = kept.meetings.value?.last()
        core.tell(CoreEvent.Stages(mapOf("recorded-1" to MeetingStage.WaitingToWrite)))
        assertEquals(mapOf("recorded-1" to MeetingStage.WaitingToWrite, "recorded-2" to MeetingStage.Ready), stages())
        assertSame(unmoved, kept.meetings.value?.last())
        core.tell(CoreEvent.Stages(emptyMap()))
        assertEquals(mapOf("recorded-1" to MeetingStage.Ready, "recorded-2" to MeetingStage.Ready), stages())
    }

    @Test
    fun aMeetingTakesThePlaceTheCoreGivesIt() {
        val core = FakeCore(meeting("recorded-2"))
        val kept = meetings(core)
        core.tell(CoreEvent.Changed(meeting("recorded-3"), at = 1))
        core.tell(CoreEvent.Changed(meeting("recorded-1"), at = 0))
        core.tell(CoreEvent.Changed(later("recorded-4"), at = 0))
        assertEquals(listOf("recorded-4", "recorded-1", "recorded-2", "recorded-3"), kept.ids())
        // Known already: it leaves its place for the new one. A place past the end is the end.
        core.tell(CoreEvent.Changed(meeting("recorded-4"), at = 9))
        assertEquals(listOf("recorded-1", "recorded-2", "recorded-3", "recorded-4"), kept.ids())
        core.tell(CoreEvent.Changed(later("recorded-4"), at = 0))
        core.tell(CoreEvent.Removed(setOf("recorded-1", "recorded-3")))
        assertEquals(listOf("recorded-4", "recorded-2"), kept.ids())
    }

    @Test
    fun aFileLeftBehindIsToldUntilItIsWritten() {
        val core = FakeCore(meeting("recorded-1"))
        val kept = meetings(core)
        assertEquals(emptySet(), kept.unsaved.value)
        core.tell(CoreEvent.Unsaved(setOf("recorded-1")))
        assertEquals(setOf("recorded-1"), kept.unsaved.value)
        core.tell(CoreEvent.Unsaved(emptySet()))
        assertEquals(emptySet(), kept.unsaved.value)
    }

    @Test
    fun anEventThisAppCannotReadIsSkipped() {
        val core = FakeCore(meeting("recorded-1"))
        val kept = meetings(core)
        core.tell("{\"type\":\"merged\",\"meetings\":[]}")
        core.tell("{\"type\":\"changed\"")
        assertEquals(listOf("recorded-1"), kept.ids())
    }

    @Test
    fun theLinesOfAMeetingAreReadWhenAsked() {
        val heard = meeting("recorded-1").copy(transcript = listOf(TranscriptLine(Duration.ZERO, "Bonjour à tous.")))
        val kept = meetings(FakeCore(heard))
        assertEquals(emptyList(), kept.meetings.value?.single()?.transcript)
        assertEquals(heard.transcript, runNow { kept.transcript("recorded-1") })
        assertNull(runNow { kept.transcript("recorded-7") })
    }
}

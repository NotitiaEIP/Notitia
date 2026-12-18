package com.example.notitia.ui.search

import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.saveable.SaverScope
import com.example.notitia.bridge.ManualDispatcher
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertTrue
import kotlin.time.Clock
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

// Stands for the core's search, which lives for the whole process: what the core finds and answers is tested in Rust.
private class FakeSearch : Search {
    val asked = mutableListOf<String>()
    var stops = 0
    private val shown = MutableStateFlow<Searched?>(null)
    private var drawn = 0

    override val searched: StateFlow<Searched?> = shown.asStateFlow()

    override val suggestions: StateFlow<List<String>?> = MutableStateFlow(null)

    override fun search(text: String) {
        asked += text
        shown.value = Searched(++drawn, text, reply = null)
    }

    override fun stop() {
        stops++
        shown.value = null
    }

    override fun suggest() = Unit

    fun tell(reply: SearchReply) = shown.update { it?.copy(reply = reply) }

    // The core left the search, after the process was ended, say.
    fun forget() {
        shown.value = null
    }
}

private class TestClock(var now: Instant = Instant.fromEpochSeconds(1_793_000_000)) : Clock {
    override fun now(): Instant = now
}

class SearchStateTest {

    private val question = "Qui prépare la répétition ?"
    private val passage = Passage("sample-1", 12.minutes, speaker = "Clément", text = "Je prépare la répétition.")
    private val answer = Answer(listOf(AnswerPart("Clément", source = 0)), listOf(passage), followUps = emptyList())
    private val budget = FoundMeeting(
        "sample-1",
        count = 1,
        lines = listOf(FoundLine(Duration.ZERO, speaker = null, said = listOf(LinePart("budget", hit = true)))),
    )
    private val search = FakeSearch()

    // Follows the search as App does, for as long as the test runs.
    private fun SearchState.following() = apply { CoroutineScope(Dispatchers.Unconfined).launch { follow() } }

    private fun state(clock: Clock = Clock.System, history: List<HistoryEntry> = sampleHistory(clock.now())) =
        SearchState(search, clock, history).following()

    private fun roundTrip(state: SearchState, clock: Clock = Clock.System): SearchState {
        val saver = SearchState.saver(search, clock)
        val saved = assertNotNull(with(saver) { SaverScope { true }.save(state) })
        return assertNotNull(saver.restore(saved)).following()
    }

    private fun answered(): SearchState = state().apply {
        submit(question)
        search.tell(SearchReply.Looking)
        search.tell(SearchReply.Answered(answer))
    }

    @Test
    fun wordsFoundShowWithTheirCountAndStayInTheField() {
        val state = state()
        state.submit(" budget ")
        assertEquals(SearchStep.Searching("budget"), state.step)
        assertEquals(listOf("budget"), search.asked)
        search.tell(SearchReply.Found(count = 3, meetings = listOf(budget)))
        assertEquals(SearchStep.Words("budget", 3, listOf(budget)), state.step)
        assertEquals("budget", state.input.text.toString())
        assertFalse(state.revealing)
    }

    // On the phone the screen reads the search on its own thread, and misses the states that came and went meanwhile.
    @Test
    fun theSameSearchAgainIsFollowedEvenWhenItsFirstStateIsMissed() {
        val screen = ManualDispatcher()
        val state = SearchState(search, Clock.System, sampleHistory(Clock.System.now()))
        CoroutineScope(screen).launch { state.follow() }
        state.submit(question)
        search.tell(SearchReply.Unavailable)
        screen.runAll()
        assertEquals(SearchStep.Unavailable(question), state.step)

        state.submit(question)
        search.tell(SearchReply.Unavailable)
        screen.runAll()
        assertEquals(SearchStep.Unavailable(question), state.step)
    }

    @Test
    fun theSameTextAgainWhileTheCoreIsOnItIsNotSentAgain() {
        val state = state()
        state.submit("budget")
        state.submit("budget")
        state.submit(question)
        search.tell(SearchReply.Looking)
        state.input.setTextAndPlaceCursorAtEnd(question)
        state.submit(question)
        assertEquals(listOf("budget", question), search.asked)
        assertEquals(SearchStep.Asking(question, found = null), state.step)
        assertEquals("", state.input.text.toString())
        assertEquals(question, state.history.first().text)
    }

    @Test
    fun aSearchTheCoreDidNotTakeFailsAndStaysOutOfTheHistoryUntilItIsTaken() {
        val state = state(history = emptyList())
        state.submit("budget")
        search.tell(SearchReply.Unsent)
        assertEquals(SearchStep.Failed("budget"), state.step)
        assertEquals("budget", state.input.text.toString())
        assertEquals(emptyList(), state.history)
        state.retry()
        search.tell(SearchReply.Found(count = 1, meetings = listOf(budget)))
        assertEquals(listOf("budget" to QueryKind.Words), state.history.map { it.text to it.kind })
    }

    @Test
    fun noWordFoundSaysSo() {
        val state = state()
        state.submit("budgte")
        search.tell(SearchReply.Found(count = 0, meetings = emptyList()))
        assertEquals(SearchStep.NothingFound("budgte", QueryKind.Words), state.step)
    }

    @Test
    fun anEmptyQueryLaunchesNothing() {
        val state = state()
        state.submit("   ")
        assertEquals(SearchStep.Home, state.step)
        assertEquals(emptyList(), search.asked)
    }

    @Test
    fun aQuestionIsFollowedStepByStepAndEmptiesTheFieldOnce() {
        val state = state()
        state.input.setTextAndPlaceCursorAtEnd(question)
        state.submit(question)
        search.tell(SearchReply.Looking)
        assertEquals(SearchStep.Asking(question, found = null), state.step)
        assertEquals("", state.input.text.toString())

        // What the user types meanwhile is the next question: it stays.
        state.input.setTextAndPlaceCursorAtEnd("Et la démo")
        search.tell(SearchReply.Writing(sources = 2))
        assertEquals(SearchStep.Asking(question, found = 2), state.step)
        search.tell(SearchReply.Answered(answer))
        assertEquals(SearchStep.Answered(question, answer), state.step)
        assertEquals("Et la démo", state.input.text.toString())
        assertTrue(state.revealing)
    }

    @Test
    fun noAnswerSaysHowManyMeetingsMayStillHoldOne() {
        val state = state()
        state.submit(question)
        search.tell(SearchReply.Unanswered(waiting = 3))
        assertEquals(SearchStep.NothingFound(question, QueryKind.Question, waiting = 3), state.step)
    }

    @Test
    fun aFailureIsNotNothingFoundAndTheQuestionCanBeAskedAgain() {
        val state = state()
        state.submit(question)
        search.tell(SearchReply.Looking)
        search.tell(SearchReply.Failed)
        assertEquals(SearchStep.Failed(question), state.step)
        state.retry()
        assertEquals(SearchStep.Searching(question), state.step)
        assertEquals(listOf(question, question), search.asked)
        assertEquals(listOf(question), state.history.filter { it.text == question }.map { it.text })
    }

    @Test
    fun aDeviceThatCannotAnswerSaysSo() {
        val state = state()
        state.submit(question)
        search.tell(SearchReply.Unavailable)
        assertEquals(SearchStep.Unavailable(question), state.step)
    }

    @Test
    fun goingBackHomeStopsTheSearchAndEmptiesTheField() {
        val state = state()
        state.submit("budget")
        state.reset()
        assertEquals(SearchStep.Home, state.step)
        assertEquals("", state.input.text.toString())
        assertEquals(1, search.stops)
    }

    @Test
    fun aScreenMadeAgainFollowsTheQuestionUnderWayWithoutAskingItAgain() {
        val clock = TestClock()
        val state = state(clock)
        state.submit(question)
        search.tell(SearchReply.Looking)
        val restored = roundTrip(state, clock)
        assertEquals(SearchStep.Asking(question, found = null), restored.step)
        search.tell(SearchReply.Answered(answer))
        assertEquals(SearchStep.Answered(question, answer), restored.step)
        assertTrue(restored.revealing, "it arrived on this screen")
        assertEquals(listOf(question), search.asked)
        assertEquals(state.history, restored.history)
    }

    @Test
    fun anAnswerAlreadyThereIsNotPlayedAgainOnAScreenMadeAgain() {
        val state = answered()
        state.revealed()
        val restored = roundTrip(state)
        assertEquals(SearchStep.Answered(question, answer), restored.step)
        assertFalse(restored.revealing)
    }

    @Test
    fun aSearchTheCoreHasLeftIsAskedAgainOnceRestored() {
        val state = state()
        state.submit("budget")
        search.tell(SearchReply.Found(count = 1, meetings = listOf(budget)))
        search.forget()
        val restored = roundTrip(state)
        assertEquals(SearchStep.Searching("budget"), restored.step)
        assertEquals(listOf("budget", "budget"), search.asked)
    }

    @Test
    fun eachLaunchedSearchGoesToTheTopOfTheHistoryOnceWithTheKindTheCoreSaid() {
        val state = state(history = emptyList())
        state.submit("budget")
        search.tell(SearchReply.Found(count = 1, meetings = listOf(budget)))
        state.submit(question)
        search.tell(SearchReply.Looking)
        search.tell(SearchReply.Answered(answer))
        state.submit(" Budget ")
        search.tell(SearchReply.Found(count = 1, meetings = listOf(budget)))
        assertEquals(listOf("Budget", question), state.history.map { it.text })
        assertEquals(listOf(QueryKind.Words, QueryKind.Question), state.history.map { it.kind })
    }

    @Test
    fun anOpenedEntryIsSearchedAgainAndKeepsItsPlace() {
        val state = state()
        val before = state.history
        state.open(before.single { it.text == "registre RGPD" })
        search.tell(SearchReply.Found(count = 1, meetings = listOf(budget)))
        assertIs<SearchStep.Words>(state.step)
        assertEquals("registre RGPD", state.input.text.toString())
        assertEquals(before, state.history)
    }

    @Test
    fun aQuestionAnsweredInTheSessionOpensWithItsAnswerWithoutTheCore() {
        val state = answered()
        state.reset()
        state.open(state.history.first())
        assertEquals(SearchStep.Answered(question, answer), state.step)
        assertEquals(listOf(question), search.asked)
        assertFalse(state.revealing)
    }

    @Test
    fun anArrivingAnswerPlaysOnceAndAnOpenedOneDoesNot() {
        val state = answered()
        assertTrue(state.revealing)
        state.revealed()
        assertFalse(state.revealing)
        state.open(state.history.first())
        assertFalse(state.revealing)
    }

    @Test
    fun aClearedHistoryComesBackBehindTheNewSearches() {
        val state = state()
        val samples = state.history
        state.clearHistory()
        assertEquals(emptyList(), state.history)
        state.submit("registre rgpd")
        search.tell(SearchReply.Found(count = 1, meetings = listOf(budget)))
        state.undoClear()
        assertEquals(
            listOf("registre rgpd") + samples.map { it.text }.filterNot { it == "registre RGPD" },
            state.history.map { it.text },
        )
    }

    @Test
    fun aShortTripOutKeepsTheSearchAndALongOneStartsABlankOne() {
        val clock = TestClock()
        val state = state(clock)
        assertFalse(state.comeBack())
        state.submit("budget")
        search.tell(SearchReply.Found(count = 1, meetings = listOf(budget)))

        state.leave()
        clock.now += 9.minutes
        assertFalse(state.comeBack())
        assertIs<SearchStep.Words>(state.step)

        state.leave()
        clock.now += NEW_SEARCH_AFTER
        assertTrue(state.comeBack())
        assertEquals(SearchStep.Home, state.step)
        assertEquals("budget", state.history.first().text)
    }

    @Test
    fun theHistoryIsSavedWithItsKindsAndDates() {
        val clock = TestClock()
        val state = state(clock, history = emptyList())
        state.submit("budget")
        search.tell(SearchReply.Found(count = 1, meetings = listOf(budget)))
        clock.now += 1.minutes
        state.submit(question)
        search.tell(SearchReply.Looking)
        assertEquals(state.history, roundTrip(state, clock).history)
    }

    @Test
    fun aSearchSavedLongAgoComesBackBlankWithItsHistory() {
        val clock = TestClock()
        val state = state(clock)
        state.submit("budget")
        search.tell(SearchReply.Found(count = 1, meetings = listOf(budget)))
        val saver = SearchState.saver(search, clock)
        val saved = assertNotNull(with(saver) { SaverScope { true }.save(state) })

        clock.now += 1.minutes
        assertIs<SearchStep.Words>(assertNotNull(saver.restore(saved)).following().step)
        clock.now += NEW_SEARCH_AFTER
        val restored = assertNotNull(saver.restore(saved))
        assertEquals(SearchStep.Home, restored.step)
        assertEquals(state.history, restored.history)
    }

    @Test
    fun aNewSearchGoesHomeAndAsksForTheField() {
        val state = state()
        state.submit("budget")
        state.startNewSearch()
        assertEquals(SearchStep.Home, state.step)
        assertEquals("", state.input.text.toString())
        assertTrue(state.fieldRequested)
        state.fieldFocused()
        assertFalse(state.fieldRequested)
    }

    @Test
    fun clearingKeepsThePinnedSearches() {
        val state = state()
        val register = state.history.single { it.text == "registre RGPD" }
        state.pin(register, pinned = true)
        state.clearHistory()
        assertEquals(listOf("registre RGPD"), state.history.map { it.text })
        state.undoClear()
        assertEquals(sampleHistory(Clock.System.now()).size, state.history.size)
    }

    @Test
    fun aDeletedSearchComesBackAtItsPlace() {
        val state = state()
        val before = state.history
        state.delete(before[2])
        assertEquals(before.size - 1, state.history.size)
        state.undoDelete()
        assertEquals(before, state.history)
    }

    @Test
    fun aRenamedSearchStillLaunchesItsText() {
        val state = state()
        val budgetEntry = state.history.single { it.text == "budget" }
        state.rename(budgetEntry, "Tous les budgets")
        state.open(state.history.single { it.text == "budget" })
        assertEquals(listOf("budget"), search.asked)
        assertEquals("Tous les budgets", state.history.single { it.text == "budget" }.label)
    }

    @Test
    fun titlesAndPinsAreSaved() {
        val state = state()
        val budgetEntry = state.history.single { it.text == "budget" }
        state.rename(budgetEntry, "Tous les budgets")
        state.pin(budgetEntry, pinned = true)
        assertEquals(state.history, roundTrip(state).history)
    }
}

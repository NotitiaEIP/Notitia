package com.example.notitia.bridge

import com.example.notitia.ai.Engine
import com.example.notitia.ai.EngineReply
import com.example.notitia.ai.EngineRequest
import com.example.notitia.ai.OfferedEngine
import com.example.notitia.meeting.meeting
import com.example.notitia.ui.search.FoundLine
import com.example.notitia.ui.search.FoundMeeting
import com.example.notitia.ui.search.LinePart
import com.example.notitia.ui.search.SearchReply
import com.example.notitia.ui.search.Searched
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flowOf

private class Idle(override val offered: OfferedEngine) : Engine {
    override fun run(request: EngineRequest, sound: ByteArray): EngineReply = EngineReply.Failed
}

private val budget = FoundMeeting(
    "recorded-1",
    count = 1,
    lines = listOf(FoundLine(Duration.ZERO, speaker = null, said = listOf(LinePart("budget", hit = true)))),
)

class CoreSearchTest {

    private fun opened(core: FakeCore = FakeCore(), searches: CoroutineDispatcher = Dispatchers.Unconfined) =
        CoreSession(core, "meetings", calls = Dispatchers.Unconfined, searches = searches)

    private fun answer(search: String, state: String) =
        """{"type":"answer","search":"$search","question":"Qui ?","state":"$state"}"""

    @Test
    fun eachSearchIsNamedForTheProcessAndFollowedAsTheCoreTellsIt() {
        val core = FakeCore()
        val search = CoreSearch(opened(core))
        search.search("budget")
        assertEquals(Searched(1, "budget", reply = null), search.searched.value)
        core.tell(CoreEvent.Found("s-1", count = 1, meetings = listOf(budget)))
        assertEquals(Searched(1, "budget", SearchReply.Found(1, listOf(budget))), search.searched.value)

        search.search("Qui ?")
        core.tell(answer("s-2", "looking"))
        assertEquals(Searched(2, "Qui ?", SearchReply.Looking), search.searched.value)
        assertEquals(listOf<CoreRequest>(SearchAsk("s-1", "budget"), SearchAsk("s-2", "Qui ?")), core.applied)
    }

    @Test
    fun whatTheCoreTellsOfASearchReplacedIsDropped() {
        val core = FakeCore()
        val search = CoreSearch(opened(core))
        search.search("Qui ?")
        search.search("budget")
        core.tell(answer("s-1", "failed"))
        assertEquals(Searched(2, "budget", reply = null), search.searched.value)
    }

    @Test
    fun aSearchReplacedWhileItWaitedIsNeverSent() {
        val core = FakeCore()
        val searches = ManualDispatcher()
        val search = CoreSearch(opened(core, searches))
        search.search("budg")
        search.search("budget")
        searches.runAll()
        assertEquals(listOf<CoreRequest>(SearchAsk("s-2", "budget")), core.applied)
    }

    @Test
    fun aStoppedSearchIsForgottenAndTheCoreToldSo() {
        val core = FakeCore()
        val search = CoreSearch(opened(core))
        search.search("Qui ?")
        search.stop()
        core.tell(answer("s-1", "looking"))
        assertNull(search.searched.value)
        assertEquals(listOf(SearchAsk("s-1", "Qui ?"), StopSearch), core.applied)
    }

    @Test
    fun aCoreThatCouldNotOpenSaysTheSearchWasNotSentRatherThanLetItWait() {
        val search = CoreSearch(opened(FakeCore(opens = false)))
        search.search("Qui ?")
        assertEquals(Searched(1, "Qui ?", SearchReply.Unsent), search.searched.value)
    }

    // A search restored at launch, after the process was ended, comes before the core is open: it is sent once the
    // core holds the samples it may find and the engines it may answer with.
    @Test
    fun aSearchAskedBeforeTheCoreIsReadyIsSentOnceItIs() {
        val core = FakeCore()
        val calls = ManualDispatcher()
        val samples = listOf(meeting("sample-1"))
        val engines = flowOf(listOf(Idle(OfferedEngine.Embedding("vectors", remote = false))))
        val search = CoreSearch(
            CoreSession(core, "meetings", samples = samples, engines = engines, calls = calls, searches = Dispatchers.Unconfined),
        )
        search.search("budget")
        assertEquals(Searched(1, "budget", reply = null), search.searched.value)
        assertEquals(emptyList(), core.applied)
        calls.runAll()
        assertEquals(listOf(Change.Lend(samples), SearchAsk("s-1", "budget")), core.applied)
        assertEquals(1, core.offers.size, "offered before the search left")
    }

    @Test
    fun aStepThisAppDoesNotKnowShowsAsFailed() {
        val core = FakeCore()
        val search = CoreSearch(opened(core))
        search.search("Qui ?")
        core.tell(answer("s-1", "pondering"))
        assertEquals(Searched(1, "Qui ?", SearchReply.Failed), search.searched.value)
    }

    @Test
    fun aQuestionCanBeAskedWithAKeyAnEmbeddingEngineAndATextEngine() {
        val engines = listOf(
            Idle(OfferedEngine.Embedding("vectors", remote = false)),
            Idle(OfferedEngine.Text("pen", remote = false, contextTokens = 4_096, replyTokens = 512)),
        )
        fun asks(key: ByteArray?, lent: List<Engine>) = CoreSession(
            FakeCore(),
            "meetings",
            key = { key },
            engines = flowOf(lent),
            calls = Dispatchers.Unconfined,
        ).abilities.value.ask

        assertTrue(asks(ByteArray(KEY_BYTES), engines))
        assertFalse(asks(key = null, engines), "the core writes no index without a key")
        assertFalse(asks(ByteArray(KEY_BYTES), engines.take(1)))
        assertFalse(asks(ByteArray(KEY_BYTES), engines.drop(1)))
    }
}

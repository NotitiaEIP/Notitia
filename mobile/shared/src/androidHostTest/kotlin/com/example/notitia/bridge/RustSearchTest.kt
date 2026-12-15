package com.example.notitia.bridge

import com.example.notitia.ui.meetings.sampleMeetings
import com.example.notitia.ui.search.LinePart
import com.example.notitia.ui.search.SearchReply
import kotlin.io.path.createTempDirectory
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.time.Clock
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout

// The search of the real core through the bridge of the phone, with the samples the app lends it, each call on the
// threads it has in the app. What the fake core cannot prove: that the words found are the core's, cut where they are.
class RustSearchTest {
    private val folder = createTempDirectory("rust-search").toFile()

    @AfterTest
    fun clear() {
        folder.deleteRecursively()
    }

    private suspend fun opened(key: ByteArray? = null): Pair<CoreSession, CoreSearch> {
        val session = CoreSession(RustCore(), folder.path, key = { key }, samples = sampleMeetings(Clock.System.now()))
        session.meetings.filterNotNull().first()
        return session to CoreSearch(session)
    }

    @Test
    fun wordsAreFoundInTheSamplesTheAppLendsTheMostRecentFirst() = runBlocking {
        withTimeout(10.seconds) {
            val (_, search) = opened()
            search.search("BUDGET")
            val found = search.searched.mapNotNull { it?.reply as? SearchReply.Found }.first()
            assertEquals(4, found.count)
            assertEquals(listOf("sample-1", "sample-4", "sample-5"), found.meetings.map { it.meetingId })
            val line = found.meetings.first().lines.single()
            assertEquals("Lucas", line.speaker)
            assertEquals(
                listOf(LinePart("Sans "), LinePart("budget", hit = true), LinePart(" serveur, tout tourne sur le téléphone.")),
                line.said,
            )
        }
    }

    @Test
    fun aQuestionThisDeviceHasNoEngineForIsUnavailableNotNothingFound() = runBlocking {
        withTimeout(10.seconds) {
            val (_, search) = opened(key = ByteArray(KEY_BYTES) { 7 })
            search.search("Qui prépare la démo ?")
            assertEquals(SearchReply.Unavailable, search.searched.mapNotNull { it?.reply }.first())
        }
    }
}

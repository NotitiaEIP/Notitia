package com.example.notitia.bridge

import com.example.notitia.ai.Engine
import com.example.notitia.ai.EngineReply
import com.example.notitia.ai.EngineRequest
import com.example.notitia.ai.OfferedEngine
import com.example.notitia.ai.Said
import com.example.notitia.meeting.KeepAudio
import com.example.notitia.meeting.Meeting
import com.example.notitia.meeting.MeetingStage
import com.example.notitia.meeting.MinutesState
import com.example.notitia.meeting.RecorderState
import com.example.notitia.recording.audio
import com.example.notitia.ui.search.SearchReply
import com.example.notitia.ui.search.ends
import java.io.File
import java.util.Collections
import kotlin.io.path.createTempDirectory
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

// Engines of this app in its own types: an ear that hears the same sentence in every window, and a pen that writes it
// up as a model does, the time copied from the line it read.
private val ear = object : Engine {
    override val offered = OfferedEngine.Speech("ear", remote = false, longest = 30.seconds)

    override fun run(request: EngineRequest, sound: ByteArray) =
        EngineReply.Heard(listOf(Said(Duration.ZERO, 900.milliseconds, "Lucas prépare la démo.")))
}

private val pen = object : Engine {
    override val offered = OfferedEngine.Text("pen", remote = false, contextTokens = 4_096, replyTokens = 1_024)

    override fun run(request: EngineRequest, sound: ByteArray): EngineReply {
        val time = (request as EngineRequest.Complete).prompt.substringAfter("[").substringBefore("]")
        return EngineReply.Written("SUMMARY: Point sur la démo.\nACTION: Préparer la démo | Lucas | - | $time")
    }
}

// A model that sees every text alike, and a pen that also answers a question from the passage it is given.
private val vectors = EmbeddingEngine()

private class EmbeddingEngine : Engine {
    val asked: MutableList<List<String>> = Collections.synchronizedList(mutableListOf())

    override val offered = OfferedEngine.Embedding("vectors", remote = false)

    override fun run(request: EngineRequest, sound: ByteArray): EngineReply {
        val texts = (request as EngineRequest.Embed).texts.also { asked += it }
        return EngineReply.Embedded(texts.map { listOf(1f, 0f) })
    }
}

private val answering = object : Engine {
    override val offered = pen.offered

    override fun run(request: EngineRequest, sound: ByteArray): EngineReply {
        if (!(request as EngineRequest.Complete).system.startsWith("You answer questions")) return pen.run(request, sound)
        return EngineReply.Written("Lucas prépare la démo [1].\nFOLLOW-UP: Pour quand ?")
    }
}

// The engines of this app, offered to the real core through the bridge of the phone: what the fake core cannot prove,
// that the core reads the offer this app writes and tells the engines it chose. Which one it chooses is tested in
// Rust, where the rule lives.
class RustEnginesTest {
    private val folder = createTempDirectory("rust-engines").toFile()
    private val examples = CoreJson.parseToJsonElement(File("../../core/tests/fixtures/bridge/engines.json").readText())
    private val none = CoreEngines { _, _, _ -> ENGINE_FAILED }

    @AfterTest
    fun clear() {
        folder.deleteRecursively()
    }

    @Test
    fun anOfferCrossesAndTheCoreTellsTheEnginesItChose() {
        val told = Collections.synchronizedList(mutableListOf<JsonElement>())
        val core = RustCore()
        assertNull(core.open(folder.path, key = null) { told += CoreJson.parseToJsonElement(it) })
        val events = examples.jsonObject.getValue("events").jsonArray
        assertEquals(events[0], told.last())

        assertNull(core.offer(examples.jsonObject.getValue("offer").toString(), none))
        assertEquals(events[1], told.last())
        assertNull(core.offer("[]", none))
        assertEquals(events[0], told.last())
    }

    // The core calls the engine from a thread of its own, which JNA attaches to the JVM for the call: what no other
    // test reaches. Through RustCore alone, in the text of the bridge.
    @Test
    fun aMeetingRecordedIsHeardOnAThreadOfTheCoreByAnEngineOfThisApp() = runBlocking {
        val told = Collections.synchronizedList(mutableListOf<JsonObject>())
        val core = RustCore()
        assertNull(core.open(folder.path, ByteArray(KEY_BYTES) { 7 }) { told += CoreJson.parseToJsonElement(it).jsonObject })
        val asked = Collections.synchronizedList(mutableListOf<String>())
        val ear = CoreEngines { _, request, sound ->
            asked += request
            check(sound.size % 2 == 0 && sound.size <= 30 * 32_000)
            """{"type":"heard","segments":[{"fromMs":0,"toMs":900,"text":"Bonjour à tous."}]}"""
        }
        assertNull(core.offer("""[{"kind":"speech","name":"ear","remote":false,"longestMs":30000}]""", neverThrowing(ear)))
        assertNull(core.apply("""{"type":"start","tracks":1,"offsetMinutes":60}"""))
        // Two seconds said between two silences: heard as speech, against the noise learned from the silence.
        core.hear(0, audio(1_000, level = 0) + audio(2_000) + audio(2_500, level = 0))
        assertNull(core.apply("""{"type":"stop"}"""))
        val heard = withTimeout(20.seconds) {
            var meeting: String? = null
            while (meeting == null) {
                meeting = synchronized(told) { told.firstNotNullOfOrNull { it["meeting"]?.jsonPrimitive?.content } }
                if (meeting == null) delay(10)
            }
            // Told while it is recorded, the meeting reads only once the core has written it: whole once it no longer
            // says how far it is heard.
            var whole: JsonObject? = null
            while (whole == null || "transcribedMs" in whole) {
                delay(10)
                whole = core.meeting(meeting).text?.let { CoreJson.parseToJsonElement(it).jsonObject }
            }
            whole
        }
        val lines = heard.getValue("transcript").jsonArray.map { it.jsonObject.getValue("text").jsonPrimitive.content }
        assertEquals(listOf("Bonjour à tous."), lines)
        assertEquals("""{"type":"transcribe","language":"fr","previous":""}""", asked.single())
    }

    // The minutes as well, by a text engine of this app on the same thread of the core: the request this app reads, and
    // the reply the core reads back into the meeting.
    @Test
    fun theMinutesOfAMeetingRecordedAreWrittenOnAThreadOfTheCoreByAnEngineOfThisApp() = runBlocking {
        val core = RustCore()
        val told = Collections.synchronizedList(mutableListOf<JsonObject>())
        assertNull(core.open(folder.path, ByteArray(KEY_BYTES) { 7 }) { told += CoreJson.parseToJsonElement(it).jsonObject })
        val asked = Collections.synchronizedList(mutableListOf<JsonObject>())
        val engines = CoreEngines { engine, request, _ ->
            if (engine == "ear") {
                """{"type":"heard","segments":[{"fromMs":0,"toMs":900,"text":"Lucas prépare la démo."}]}"""
            } else {
                val read = CoreJson.parseToJsonElement(request).jsonObject.also { asked += it }
                // As a model does: the time copied from the line it read.
                val time = read.getValue("prompt").jsonPrimitive.content.substringAfter("[").substringBefore("]")
                """{"type":"written","text":"SUMMARY: Point sur la démo.\nACTION: Préparer la démo | Lucas | - | $time"}"""
            }
        }
        val offer = """[{"kind":"speech","name":"ear","remote":false,"longestMs":30000},""" +
            """{"kind":"text","name":"pen","remote":false,"contextTokens":4096,"replyTokens":1024}]"""
        assertNull(core.offer(offer, neverThrowing(engines)))
        assertNull(core.apply("""{"type":"start","tracks":1,"offsetMinutes":60}"""))
        core.hear(0, audio(1_000, level = 0) + audio(2_000) + audio(2_500, level = 0))
        assertNull(core.apply("""{"type":"stop"}"""))
        val written = withTimeout(20.seconds) {
            var meeting: String? = null
            while (meeting == null) {
                meeting = synchronized(told) { told.firstNotNullOfOrNull { it["meeting"]?.jsonPrimitive?.content } }
                if (meeting == null) delay(10)
            }
            // Told while it is recorded, the meeting reads only once the core has written it.
            var minutes: JsonObject? = null
            while (minutes?.getValue("type")?.jsonPrimitive?.content != "written") {
                delay(10)
                minutes = core.meeting(meeting).text?.let { CoreJson.parseToJsonElement(it).jsonObject.getValue("minutes").jsonObject }
            }
            checkNotNull(minutes).getValue("minutes").jsonObject
        }
        assertEquals("Point sur la démo.", written.getValue("summary").jsonPrimitive.content)
        val action = written.getValue("actions").jsonArray.single().jsonObject
        assertEquals("Lucas", action.getValue("owner").jsonPrimitive.content)
        assertEquals("Lucas prépare la démo.", action.getValue("source").jsonObject.getValue("quote").jsonPrimitive.content)
        val request = asked.single()
        assertEquals("complete", request.getValue("type").jsonPrimitive.content)
        assertEquals(1_024, request.getValue("replyTokens").jsonPrimitive.content.toInt())
        assertTrue("] Lucas prépare la démo." in request.getValue("prompt").jsonPrimitive.content)
    }

    // The whole of this app on the real core: its engines, in its own types, lent through the session, and a meeting
    // recorded that comes back heard and written up, its action pointing to the sentence heard.
    @Test
    fun aMeetingRecordedThroughTheSessionIsHeardAndWrittenUpByTheEnginesOfThisApp() = runBlocking {
        val session = CoreSession(RustCore(), folder.path, key = { ByteArray(KEY_BYTES) { 7 } }, engines = flowOf(listOf(ear, pen)))
        withTimeout(20.seconds) {
            val meeting = recordedAndWrittenUp(session)
            assertNull(meeting.transcribed)
            val action = (meeting.minutes as MinutesState.Written).minutes.actions.single()
            assertEquals(Triple("Préparer la démo", "Lucas", "Lucas prépare la démo."), Triple(action.text, action.owner, action.source?.quote))
            assertNull(meeting.audioErasedAt, "kept a month by default")
        }
    }

    // The choice of the user crosses to the real core, which keeps it and erases the audio once the meeting is heard
    // whole: its minutes are written all the same, from its lines.
    @Test
    fun untilTranscribedTheAudioGoesOnceTheMeetingIsHeardAndItsMinutesAreStillWritten() = runBlocking {
        val session = CoreSession(RustCore(), folder.path, key = { ByteArray(KEY_BYTES) { 7 } }, engines = flowOf(listOf(ear, pen)))
        val keeping = CoreAudioKeeping(session)
        withTimeout(20.seconds) {
            keeping.keepAudio.first { it == KeepAudio.Month }
            keeping.keep(KeepAudio.UntilHeard)
            keeping.keepAudio.first { it == KeepAudio.UntilHeard }
            val meeting = recordedAndWrittenUp(session)
            assertNotNull(meeting.audioErasedAt)
            assertEquals("Point sur la démo.", (meeting.minutes as MinutesState.Written).minutes.summary)
            val kept = folder.list().orEmpty().filter { it.endsWith(".notitia") || it.endsWith(".audio") }
            assertEquals(listOf("${meeting.id}.notitia"), kept)
        }
    }

    // A meeting recorded, indexed by an engine of this app, then a question answered from it through the search of the
    // screens: one vector made for the question, none again for the meeting (#180). Asked before the index is written,
    // the core says the meeting is still being prepared.
    @Test
    fun aQuestionIsAnsweredFromAMeetingRecordedByTheEnginesOfThisApp() = runBlocking {
        val session = CoreSession(
            RustCore(),
            folder.path,
            key = { ByteArray(KEY_BYTES) { 7 } },
            engines = flowOf(listOf(ear, answering, vectors)),
        )
        val search = CoreSearch(session)
        val question = "Qui prépare la démo ?"
        withTimeout(20.seconds) {
            val meeting = recordedAndWrittenUp(session)
            session.canAsk.first { it }
            var reply: SearchReply
            do {
                search.search(question)
                reply = search.searched.mapNotNull { it?.reply }.first { it.ends() }
                if (reply is SearchReply.Unanswered) {
                    assertTrue(reply.waiting > 0)
                    delay(10)
                }
            } while (reply is SearchReply.Unanswered)
            val answer = (reply as SearchReply.Answered).answer
            assertEquals(listOf(meeting.id to "Lucas prépare la démo."), answer.sources.map { it.meetingId to it.text })
            assertEquals(listOf("Pour quand ?"), answer.followUps)
            val asked = synchronized(vectors.asked) { vectors.asked.toList() }
            assertEquals(listOf(question), asked.last(), "one vector, the question's")
            assertTrue(asked.none { question in it && it.size > 1 }, "the passages are not made again")
        }
    }

    // Two seconds said between two silences, then stopped: the meeting once its minutes are written.
    private suspend fun recordedAndWrittenUp(session: CoreSession): Meeting {
        session.send(Command.Start(tracks = 1, offsetMinutes = 60))
        session.recorder.first { it is RecorderState.Recording }
        session.hear(audio(1_000, level = 0) + audio(2_000) + audio(2_500, level = 0))
        session.send(Command.Stop)
        val written = checkNotNull(session.meetings.map { it?.singleOrNull() }.first { it?.minutes is MinutesState.Written })
        // Told by the core with the minutes that settle it, never by this app.
        assertEquals(MeetingStage.Ready, written.stage)
        return written
    }

    @Test
    fun anOfferTheCoreWouldHaveToCorrectIsRefused() {
        val core = RustCore()
        assertNull(core.open(folder.path, key = null) {})
        val withoutRemote = """[{"kind":"speech","name":"s","longestMs":30000}]"""
        for (wrong in listOf("", "{}", withoutRemote)) assertEquals(CoreFailure.Invalid, core.offer(wrong, none))
    }

    // The core built for this host runs no model (whisper is the phone's build): each model offered is refused alone, and
    // the engine of the app beside it stays chosen.
    @Test
    fun aModelThisCoreDoesNotRunIsRefusedAndTheRestOfTheOfferStands() {
        val told = Collections.synchronizedList(mutableListOf<JsonElement>())
        val core = RustCore()
        assertNull(core.open(folder.path, key = null) { told += CoreJson.parseToJsonElement(it) })
        val models = CoreJson.parseToJsonElement(File("../../core/tests/fixtures/bridge/models.json").readText()).jsonObject
        assertNull(core.offer(models.getValue("offer").toString(), none))
        val engines = told.last().jsonObject
        assertEquals("gateway-transcribe", engines.getValue("speech").jsonArray.single().jsonObject.getValue("name").jsonPrimitive.content)
        val why = engines.getValue("refused").jsonArray.map { it.jsonObject.getValue("why").jsonPrimitive.content }
        assertEquals(listOf("unsupported", "unsupported"), why)
        assertNull(core.apply(models.getValue("requests").jsonArray.first().toString()))
    }
}

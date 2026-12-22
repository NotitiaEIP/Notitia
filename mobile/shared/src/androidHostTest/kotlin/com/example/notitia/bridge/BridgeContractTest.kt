package com.example.notitia.bridge

import com.example.notitia.ai.Engine
import com.example.notitia.ai.EngineReply
import com.example.notitia.ai.EngineRequest
import com.example.notitia.ai.ModelKind
import com.example.notitia.ai.OfferedEngine
import com.example.notitia.ai.OfferedModel
import com.example.notitia.ai.Said
import com.example.notitia.bridge.CoreEvent.Recorder.Phase
import com.example.notitia.meeting.ActionId
import com.example.notitia.meeting.ActionSource
import com.example.notitia.meeting.ConflictLine
import com.example.notitia.meeting.ConflictSide
import com.example.notitia.meeting.ConflictSubject
import com.example.notitia.meeting.DueGroup
import com.example.notitia.meeting.DueReminder
import com.example.notitia.meeting.Grouped
import com.example.notitia.meeting.KeepAudio
import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.Meeting
import com.example.notitia.meeting.MeetingStage
import com.example.notitia.meeting.MinutesAction
import com.example.notitia.meeting.MinutesState
import com.example.notitia.meeting.Named
import com.example.notitia.meeting.Owes
import com.example.notitia.meeting.People
import com.example.notitia.meeting.Placed
import com.example.notitia.meeting.PlacedPerson
import com.example.notitia.meeting.RecordingProblem
import com.example.notitia.meeting.ShownConflict
import com.example.notitia.meeting.TranscriptLine
import com.example.notitia.meeting.WrittenMinutes
import com.example.notitia.meeting.meeting
import com.example.notitia.ui.search.Answer
import com.example.notitia.ui.search.AnswerPart
import com.example.notitia.ui.search.FoundLine
import com.example.notitia.ui.search.LinePart
import com.example.notitia.ui.search.Passage
import com.example.notitia.ui.search.SearchReply
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant
import kotlinx.datetime.LocalDate
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

// The text of the bridge has one shape and two sides that write and read it, the Rust core and this app: both test
// themselves against the same examples, so neither can drift alone. On the host, because only there can a test read
// a file of the repo.
class BridgeContractTest {
    private val fixtures = File("../../core/tests/fixtures")
    private val examples = fixtures.resolve("bridge")

    @Test
    fun theChangesThisAppWritesAreTheOnesTheCoreReads() {
        fun edit(edit: MeetingEdit) = Change.Edit("recorded-1", edit)
        val hello = TranscriptLine(Duration.ZERO, "Bonjour à tous.")
        val changes = listOf(
            edit(MeetingEdit.Rename("Point produit")),
            edit(MeetingEdit.SetDone("0", done = true)),
            edit(MeetingEdit.SetOwner("0", "Nathan")),
            edit(MeetingEdit.SetOwner("0", owner = null)),
            edit(MeetingEdit.SetDue("0", LocalDate(2026, 11, 20), today = LocalDate(2026, 11, 11))),
            edit(MeetingEdit.SetDue("0", due = null, today = LocalDate(2026, 11, 11))),
            edit(MeetingEdit.SetReminder("0", on = true)),
            Change.Delete(setOf("recorded-1", "recorded-3")),
            Change.Rewrite("recorded-1"),
            Change.Lend(listOf(meeting("sample-1").copy(transcript = listOf(hello)))),
            Change.Tidy,
        )
        assertEquals(
            CoreJson.parseToJsonElement(examples.resolve("changes.json").readText()),
            CoreJson.encodeToJsonElement(ListSerializer(Change.serializer()), changes),
        )
    }

    @Test
    fun theEventsTheCoreWritesAreTheOnesThisAppReads() {
        val reviewed = meeting(
            "recorded-1",
            MinutesState.Written(
                WrittenMinutes(
                    summary = "Point sur la démo.",
                    decisions = listOf("La démo a lieu le 15 novembre."),
                    actions = listOf(
                        MinutesAction(
                            "0", "Préparer la démo", "Lucas", LocalDate(2026, 11, 14), done = true,
                            ActionSource("Je prépare la démo.", speaker = "Nathan", at = 12.minutes + 4.seconds),
                            reminder = true,
                        ),
                        MinutesAction("6f1c2d3e-4a5b-4c6d-8e7f-0a1b2c3d4e5f", "Rédiger le registre RGPD", owner = null, due = null, done = false),
                    ),
                ),
            ),
        ).copy(
            modifiedAt = Instant.parse("2026-11-11T08:00:00Z"),
            device = "phone-2",
            title = "Revue de sprint",
            speakers = listOf("Lucas", "Nathan"),
        )
        val events = listOf(
            CoreEvent.Listed(
                listOf(
                    meeting("recorded-2", MinutesState.Writing).copy(transcribed = 10.minutes),
                    meeting("recorded-3", MinutesState.Failed).copy(audioErasedAt = Instant.parse("2026-12-10T08:00:00Z")),
                    meeting("recorded-4", MinutesState.Unavailable),
                ),
                stages = mapOf(
                    "recorded-2" to MeetingStage.Hearing(10.minutes, left = 2.minutes),
                    "recorded-3" to MeetingStage.Failed,
                    "recorded-4" to MeetingStage.NeverWritten,
                ),
            ),
            CoreEvent.Changed(reviewed, at = 1),
            CoreEvent.Changed(
                meeting("recorded-5", MinutesState.Unavailable),
                at = 0,
                arrived = Arrival.Link("d7".repeat(32)),
                stage = MeetingStage.NeverWritten,
            ),
            CoreEvent.Changed(
                meeting("recorded-6", MinutesState.Unavailable),
                at = 0,
                arrived = Arrival.File,
                stage = MeetingStage.NeverWritten,
            ),
            CoreEvent.Removed(setOf("recorded-1", "recorded-3")),
            CoreEvent.Unsaved(setOf("recorded-1")),
            CoreEvent.Unsaved(emptySet()),
        )
        val read = CoreJson.decodeFromString(ListSerializer(CoreEvent.serializer()), examples.resolve("events.json").readText())
        assertEquals(events, read)
    }

    // An engine of this app is offered, asked and heard in the text the core writes and reads, and the core tells the
    // engines it chose in the same text.
    @Test
    fun theEnginesThisAppLendsAreOfferedAskedAndHeardAsTheCoreReadsAndWritesThem() {
        val fixture = CoreJson.parseToJsonElement(examples.resolve("engines.json").readText()).jsonObject
        val offer = listOf(
            OfferedEngine.Speech("gateway-transcribe", remote = true, longest = 30.seconds),
            OfferedEngine.Speech("speech-analyzer", remote = false, longest = 10.minutes),
            OfferedEngine.Text("gemini-nano", remote = false, contextTokens = 4_096, replyTokens = 1_024),
            OfferedEngine.Embedding("gateway-embed", remote = true),
        )
        assertEquals(fixture.getValue("offer"), CoreJson.encodeToJsonElement(ListSerializer(OfferedEngine.serializer()), offer))
        val requests = listOf(
            EngineRequest.Transcribe("fr", previous = "Bonjour à tous."),
            EngineRequest.Complete("Tu écris des comptes rendus.", "Bonjour à tous.", replyTokens = 1_024),
            EngineRequest.Embed(listOf("la démo", "le budget")),
        )
        assertEquals(requests, CoreJson.decodeFromJsonElement(ListSerializer(EngineRequest.serializer()), fixture.getValue("requests")))
        val replies = listOf(
            EngineReply.Heard(
                listOf(Said(Duration.ZERO, 1_200.milliseconds, "On commence."), Said(1_200.milliseconds, 1_900.milliseconds, "La démo d'abord.")),
            ),
            EngineReply.Written("SUMMARY: Point sur la démo."),
            EngineReply.Embedded(listOf(listOf(0.6f, 0.8f), listOf(1.0f, 0.0f))),
            EngineReply.Unavailable,
            EngineReply.Failed,
        )
        assertEquals(fixture.getValue("replies"), CoreJson.encodeToJsonElement(ListSerializer(EngineReply.serializer()), replies))
        val engines = CoreEvent.Engines(
            speech = listOf(EngineAbout("speech-analyzer", remote = false), EngineAbout("gateway-transcribe", remote = true)),
            text = listOf(EngineAbout("gemini-nano", remote = false)),
            embedding = listOf(EngineAbout("gateway-embed", remote = true)),
        )
        val none = CoreEvent.Engines(emptyList(), emptyList(), emptyList())
        assertEquals(listOf(none, engines), CoreJson.decodeFromJsonElement(ListSerializer(CoreEvent.serializer()), fixture.getValue("events")))
    }

    // The devices linked are told, forgotten and reached, and the sync by hand chosen, in the text the core writes and
    // reads.
    @Test
    fun theLinkedDevicesAreToldAndForgottenAsTheCoreReadsAndWritesThem() {
        val fixture = CoreJson.parseToJsonElement(examples.resolve("devices.json").readText()).jsonObject
        val key = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
        assertEquals(fixture.getValue("forget"), CoreJson.encodeToJsonElement(CoreRequest.serializer(), ForgetDevice(key)))
        assertEquals(fixture.getValue("reached"), CoreJson.encodeToJsonElement(CoreRequest.serializer(), Reached(key, "192.168.1.20:4242")))
        val told = CoreEvent.Devices(
            listOf(
                LinkedDevice(key, "computer-1", "Ordinateur de Clément", Instant.parse("2026-12-12T14:32:00Z"), "192.168.1.20:4242", syncByHand = true),
                LinkedDevice("2f4c1e9b7a3d58606c0b1d94e8a7f35b0d62c4e19a8b7d3f5e60a1c2b3d4e5f6", "phone-2", "Pixel de Lucas"),
            ),
        )
        assertEquals(told, CoreJson.decodeFromJsonElement(CoreEvent.serializer(), fixture.getValue("event")))
        assertEquals(CoreEvent.Devices(emptyList()), CoreJson.decodeFromJsonElement(CoreEvent.serializer(), fixture.getValue("none")))
        assertEquals(fixture.getValue("syncByHand"), CoreJson.encodeToJsonElement(CoreRequest.serializer(), SyncByHand(key, true)))
    }

    // The meetings that came from elsewhere are told unopened, and opened, in the text the core writes and reads.
    @Test
    fun theMeetingsUnopenedAreToldAndOpenedAsTheCoreReadsAndWritesThem() {
        val fixture = CoreJson.parseToJsonElement(examples.resolve("unopened.json").readText()).jsonObject
        val read = { name: String -> CoreJson.decodeFromJsonElement(CoreEvent.serializer(), fixture.getValue(name)) }
        assertEquals(CoreEvent.Unopened(setOf("recorded-5", "recorded-6")), read("event"))
        assertEquals(CoreEvent.Unopened(emptySet()), read("none"))
        assertEquals(fixture.getValue("opened"), CoreJson.encodeToJsonElement(CoreRequest.serializer(), Opened("recorded-5")))
    }

    // The conflicts of the meetings are told, and dismissed, in the text the core writes and reads.
    @Test
    fun theConflictsAreToldAndDismissedAsTheCoreReadsAndWritesThem() {
        val fixture = CoreJson.parseToJsonElement(examples.resolve("conflicts.json").readText()).jsonObject
        val asked = { request: CoreRequest -> CoreJson.encodeToJsonElement(CoreRequest.serializer(), request) }
        assertEquals(fixture.getValue("dismiss"), asked(DismissConflicts("recorded-1")))
        val shown = DismissConflicts("recorded-1", listOf(ShownConflict("actions/0/done", "tablet-9", "phone-2")))
        assertEquals(fixture.getValue("dismissShown"), asked(shown))
        val others = listOf(ShownConflict("nickname", "phone-2", "phone-2"), ShownConflict("colour", "phone-2", "phone-2"))
        val lines = listOf(
            ConflictLine(
                ConflictSubject("title"),
                ConflictSide("here"),
                ConflictSide("linked", "MacBook de Clément"),
                listOf(ShownConflict("title", "phone-2", "computer-1")),
            ),
            ConflictLine(
                ConflictSubject("done", "Envoyer le devis"),
                ConflictSide("another"),
                ConflictSide("here"),
                listOf(ShownConflict("actions/0/done", "tablet-9", "phone-2")),
            ),
            ConflictLine(ConflictSubject("other"), shown = others),
        )
        val told = CoreEvent.Conflicts(listOf(MeetingConflicts("recorded-1", lines)))
        assertEquals(told, CoreJson.decodeFromJsonElement(CoreEvent.serializer(), fixture.getValue("event")))
        assertEquals(CoreEvent.Conflicts(emptyList()), CoreJson.decodeFromJsonElement(CoreEvent.serializer(), fixture.getValue("none")))
    }

    // How a connection ends, in the text the core writes: each of the three, and every reason of a refusal.
    @Test
    fun theEndsOfAConnectionAreReadAsTheCoreWritesThem() {
        val fixture = CoreJson.parseToJsonElement(examples.resolve("connection.json").readText()).jsonObject
        val read = { element: JsonElement -> checkNotNull(readConnectionEnd(element.toString())) }
        val peer = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
        val conflicts = listOf(Conflict("recorded-1", "title", "phone-2", "computer-1"), Conflict(null, "devices", "computer-1", "phone-2"))
        assertEquals(ConnectionEnd.Synced(peer, documents = 3, audios = 1, conflicts), read(fixture.getValue("synced")))
        assertEquals(ConnectionEnd.Why.entries, fixture.getValue("refused").jsonArray.map { (read(it) as ConnectionEnd.Refused).why })
        assertEquals(listOf(false, true), fixture.getValue("cut").jsonArray.map { (read(it) as ConnectionEnd.Cut).opened })
        // The end of a pairing says so, for the computer, which listens all the time: the phone reads it as any other.
        val pairing = fixture.getValue("pairing").jsonArray.map(read)
        assertEquals(listOf(ConnectionEnd.Synced(peer, 0, 0, emptyList()), ConnectionEnd.Refused(ConnectionEnd.Why.Expired), ConnectionEnd.Cut(true)), pairing)
        // What the app says when the core could not: the same text as the core's own.
        assertEquals(fixture.getValue("broken"), CoreJson.parseToJsonElement(checkNotNull(brokenTurn().end)))
        assertEquals(null, readConnectionEnd("""{"type":"gone"}"""))
    }

    // How a file ends, in the text the core writes: each of the four, and every reason of a refusal in the order of the
    // core's own.
    @Test
    fun theEndsOfAFileAreReadAsTheCoreWritesThem() {
        val fixture = CoreJson.parseToJsonElement(examples.resolve("file.json").readText()).jsonObject
        val read = { element: JsonElement -> checkNotNull(readFileEnd(element.toString())) }
        assertEquals(FileEnd.Written(meetings = 1, audios = 1), read(fixture.getValue("written")))
        val imported = FileEnd.Imported(
            meetings = listOf("recorded-1"),
            audios = 1,
            conflicts = listOf(Conflict("recorded-1", "title", "phone-2", "computer-1")),
            deleted = listOf("recorded-2"),
        )
        assertEquals(imported, read(fixture.getValue("imported")))
        assertEquals(FileEnd.Why.entries, fixture.getValue("refused").jsonArray.map { (read(it) as FileEnd.Refused).why })
        assertEquals(FileEnd.Cut, read(fixture.getValue("cut")))
        // What the app says when the core could not, the same for a file as for a socket.
        assertEquals(FileEnd.Refused(FileEnd.Why.Broken), readFileEnd(checkNotNull(brokenTurn().end)))
        assertEquals(null, readFileEnd("""{"type":"synced","peer":"","documents":0,"audios":0}"""))
    }

    // The models the core runs itself are offered beside the engines, the core says which it refuses and why, and the
    // app says how its last process ended, in the text the core reads and writes.
    @Test
    fun theModelsOfTheCoreAndHowTheAppLastEndedCrossAsTheCoreReadsAndWritesThem() {
        val fixture = CoreJson.parseToJsonElement(examples.resolve("models.json").readText()).jsonObject
        val folder = "/data/user/0/com.example.notitia/files/models"
        val models = listOf(
            OfferedModel(ModelKind.Speech, "whisper-small-q5_1", "whisper", "$folder/ggml-small-q5_1.bin", "42-1764460800000"),
            OfferedModel(ModelKind.Text, "qwen-1.5b", "llama", "$folder/qwen-1.5b.gguf", "42-1764460800000"),
        )
        val gateway = object : Engine {
            override val offered = OfferedEngine.Speech("gateway-transcribe", remote = true, longest = 30.seconds)
            override fun run(request: EngineRequest, sound: ByteArray) = EngineReply.Failed
        }
        assertEquals(fixture.getValue("offer"), CoreJson.parseToJsonElement(Lending(listOf(gateway), models).offer))
        val exits = listOf(ExitCause.Crash, ExitCause.Memory, ExitCause.Other).map(::Exited)
        assertEquals(fixture.getValue("requests"), CoreJson.encodeToJsonElement(ListSerializer(CoreRequest.serializer()), exits))
        val refused = CoreEvent.Engines(
            speech = listOf(EngineAbout("gateway-transcribe", remote = true)),
            text = emptyList(),
            embedding = emptyList(),
            refused = listOf(RefusedEngine("whisper-small-q5_1", "missing"), RefusedEngine("qwen-1.5b", "unsupported")),
        )
        assertEquals(listOf(refused), CoreJson.decodeFromJsonElement(ListSerializer(CoreEvent.serializer()), fixture.getValue("events")))
    }

    @Test
    fun theRecorderIsCommandedAndFollowedAsTheCoreReadsAndWritesIt() {
        val fixture = CoreJson.parseToJsonElement(examples.resolve("recorder.json").readText()).jsonObject
        val commands = listOf(
            Command.Start(tracks = 1, offsetMinutes = 60),
            Command.Start(tracks = 2, offsetMinutes = -210),
            Command.Pause,
            Command.Resume,
            Command.Stop,
            Command.Cut(RecordingProblem.Denied),
            Command.Cut(RecordingProblem.Busy),
            Command.Cut(RecordingProblem.Unavailable),
            Command.Dismiss,
        )
        assertEquals(fixture.getValue("requests"), CoreJson.encodeToJsonElement(ListSerializer(Command.serializer()), commands))
        val started = Instant.parse("2026-11-18T09:00:00Z")
        val heard = CoreEvent.Recorder(Phase.Recording, meeting = "6f1c2d3e-4a5b-4c6d-8e7f-0a1b2c3d4e5f", startedAt = started, recorded = 61.seconds, level = 0.42f)
        val events = listOf(
            CoreEvent.Recorder(Phase.Idle),
            CoreEvent.Recorder(Phase.Failed, problem = RecordingProblem.Storage),
            CoreEvent.Recorder(Phase.Recording, startedAt = started),
            heard,
            heard.copy(state = Phase.Paused, level = 0f),
            heard.copy(state = Phase.Interrupted, level = 0f),
            CoreEvent.Removed(setOf("recorded-1")),
        )
        assertEquals(events, CoreJson.decodeFromJsonElement(ListSerializer(CoreEvent.serializer()), fixture.getValue("events")))
    }

    @Test
    fun theChoicesThisAppSendsAndFollowsAreTheOnesTheCoreReadsAndWrites() {
        val fixture = CoreJson.parseToJsonElement(examples.resolve("settings.json").readText()).jsonObject
        val choices = listOf(KeepAudio.UntilHeard, KeepAudio.Day, KeepAudio.Week, KeepAudio.Month)
        val requests = choices.map { Choice(it) } + Choice()
        assertEquals(fixture.getValue("requests"), CoreJson.encodeToJsonElement(ListSerializer(CoreRequest.serializer()), requests))
        val events = choices.map { CoreEvent.Settings(it) }
        assertEquals(events, CoreJson.decodeFromJsonElement(ListSerializer(CoreEvent.serializer()), fixture.getValue("events")))
    }

    // Written back, the boards read are the text the core wrote: no field is lost or misnamed. The keys of the people
    // are those the core gives, so their colours follow the board.
    @Test
    fun theBoardIsAskedAndReadAsTheCoreReadsAndWritesIt() {
        val fixture = CoreJson.parseToJsonElement(examples.resolve("board.json").readText()).jsonObject
        val day = LocalDate(2026, 10, 26)
        val requests = listOf(BoardAsk(day), BoardAsk(day, listOf(ActionId("recorded-1", "3"))), BoardAsk(LocalDate(2026, 10, 27)))
        assertEquals(fixture.getValue("requests"), CoreJson.encodeToJsonElement(ListSerializer(CoreRequest.serializer()), requests))
        val events = CoreJson.decodeFromJsonElement(ListSerializer(CoreEvent.serializer()), fixture.getValue("events"))
        assertEquals(fixture.getValue("events"), CoreJson.encodeToJsonElement(ListSerializer(CoreEvent.serializer()), events))
        val board = events.first() as CoreEvent.Board
        val late = Placed("recorded-1", "0", DueGroup.Late, daysLate = 2)
        assertEquals(Grouped(DueGroup.Late, listOf(late)), board.groups.first())
        assertEquals(PlacedPerson(open = listOf(Placed("recorded-1", "1")), late = 0, done = 0, total = 1), board.people.last())
        assertEquals(mapOf("recorded-1" to 1), board.lateByMeeting)
        val sendQuote = DueReminder(LocalDate(2026, 10, 27), listOf(ActionId("recorded-1", "2")))
        assertEquals(listOf(sendQuote, DueReminder(LocalDate(2026, 11, 2), listOf(ActionId("recorded-2", "0")))), board.reminders)
        val among = board.among(emptyList())
        assertEquals(LocalDate(2026, 10, 20)..LocalDate(2027, 10, 26), among.dueRange("recorded-1"))
        assertEquals(null, among.dueRange("recorded-3"))
    }

    // Only what it changes is read: the trash empties the board of a meeting, and its reminders with it.
    @Test
    fun theFilingOfTheMeetingsIsReadAsTheCoreWritesIt() {
        val fixture = CoreJson.parseToJsonElement(examples.resolve("organisation.json").readText()).jsonObject
        assertEquals(CoreEvent.Organisation, CoreJson.decodeFromJsonElement(CoreEvent.serializer(), fixture.getValue("event")))
    }

    // Each stage, read as the core writes it, and written back the same: none is lost to a name that drifted.
    @Test
    fun theStagesAreReadAsTheCoreWritesThem() {
        val fixture = CoreJson.parseToJsonElement(examples.resolve("stages.json").readText()).jsonObject
        for (example in listOf("event", "ready")) {
            val told = CoreJson.decodeFromJsonElement(CoreEvent.serializer(), fixture.getValue(example))
            assertEquals(fixture.getValue(example), CoreJson.encodeToJsonElement(CoreEvent.serializer(), told), example)
        }
        val told = CoreJson.decodeFromJsonElement(CoreEvent.serializer(), fixture.getValue("event")) as CoreEvent.Stages
        assertEquals(MeetingStage.Hearing(10.minutes, left = 2.minutes), told.meetings.getValue("recorded-1"))
        assertEquals(MeetingStage.Elsewhere("computer-1", Owes.Minutes), told.meetings.getValue("recorded-7"))
        assertEquals(MeetingStage.NothingHeard, told.meetings.getValue("recorded-10"))
    }

    // Who is who, read as the core writes it: each spelling with its place, each meeting with its people, and the other
    // spellings of one only where the meeting holds them.
    @Test
    fun whoIsWhoIsReadAsTheCoreWritesIt() {
        val fixture = CoreJson.parseToJsonElement(examples.resolve("people.json").readText()).jsonObject
        val told = { example: String -> CoreJson.decodeFromJsonElement(CoreEvent.serializer(), fixture.getValue(example)) as CoreEvent.People }
        for (example in listOf("event", "nobody", "change")) {
            assertEquals(fixture.getValue(example), CoreJson.encodeToJsonElement(CoreEvent.serializer(), told(example)), example)
        }
        val people = told("event").over(null)
        assertEquals(0, people.colours["clement"])
        assertEquals(Named("Clément", 0, otherSpellings = listOf("Clement")), people.meetings.getValue("recorded-1").first())
        assertEquals(listOf(Named("Lucas", 1), Named("clement", 0)), people.meetings.getValue("recorded-2"))
        // Then only what moved: the older meeting leaves the table, the newer is told again, and every colour.
        val changed = told("change").over(people)
        assertEquals(setOf("recorded-2"), changed.meetings.keys)
        assertEquals(listOf(Named("Lucas", 0), Named("Zoé", 1), Named("clement", 2)), changed.meetings.getValue("recorded-2"))
        assertEquals(mapOf("Lucas" to 0, "Zoé" to 1, "clement" to 2), changed.colours)
        assertEquals(People.None, told("nobody").over(changed), "a whole table replaces what was held")
    }

    // A search is asked, and what the core found or answered followed, in the text the core reads and writes: the words
    // found come cut where they are, each step of a question whole, and the words offered best first.
    @Test
    fun theSearchIsAskedAndFollowedAsTheCoreReadsAndWritesIt() {
        val fixture = CoreJson.parseToJsonElement(examples.resolve("search.json").readText()).jsonObject
        val requests = listOf(SearchAsk("s-1", "budget"), SearchAsk("s-2", "Où en est le budget ?"), StopSearch, Suggest)
        assertEquals(fixture.getValue("requests"), CoreJson.encodeToJsonElement(ListSerializer(CoreRequest.serializer()), requests))

        val found = CoreJson.decodeFromJsonElement(CoreEvent.serializer(), fixture.getValue("found")) as CoreEvent.Found
        assertEquals("s-1", found.search)
        val (recorded, sample) = found.toReply().meetings
        assertEquals(Triple(3, 2, 1), Triple(found.count, recorded.count, sample.count))
        val line = recorded.lines.first()
        assertEquals(FoundLine(Duration.ZERO, "1", listOf(LinePart("On garde le "), LinePart("budget", hit = true), LinePart(" pour le domaine."))), line)
        assertEquals(null, sample.lines.single().speaker)
        assertEquals(SearchReply.Found(0, emptyList()), (CoreJson.decodeFromJsonElement(CoreEvent.serializer(), fixture.getValue("nothingFound")) as CoreEvent.Found).toReply())
        assertEquals(CoreEvent.Suggestions(listOf("budget", "RGPD", "démo")), CoreJson.decodeFromJsonElement(CoreEvent.serializer(), fixture.getValue("suggestions")))
        assertEquals(CoreEvent.Suggestions(emptyList()), CoreJson.decodeFromJsonElement(CoreEvent.serializer(), fixture.getValue("noSuggestions")))

        val zero = Passage("recorded-1", 4.seconds, "2", "Le budget reste à zéro.")
        val answered = Answer(listOf(AnswerPart("Le budget reste à zéro", source = 0), AnswerPart(".")), listOf(zero), listOf("Et la démo ?"))
        val replies = CoreJson.decodeFromJsonElement(ListSerializer(CoreEvent.serializer()), fixture.getValue("answers"))
            .map { (it as CoreEvent.Answer).toReply() }
        assertEquals(
            listOf(
                SearchReply.Unavailable,
                SearchReply.Looking,
                SearchReply.Writing(sources = 2),
                SearchReply.Answered(answered),
                SearchReply.Looking,
                SearchReply.Writing(sources = 2),
                SearchReply.Unanswered(waiting = 0),
                SearchReply.Looking,
                SearchReply.Failed,
            ),
            replies,
        )
    }

    // The reference of the format (ADR 0003), which the core writes to the byte: a whole meeting crosses in that shape.
    @Test
    fun aWholeMeetingIsReadWithItsLines() {
        val file = CoreJson.parseToJsonElement(fixtures.resolve("meeting-v2.notitia").readText()).jsonObject
        val meeting = CoreJson.decodeFromJsonElement(Meeting.serializer(), file.getValue("meeting"))
        assertEquals(listOf(TranscriptLine(Duration.ZERO, "Bonjour à tous."), TranscriptLine(30.seconds, text = null)), meeting.transcript)
        assertEquals(Triple("recorded-1", 42.minutes, "Revue de sprint"), Triple(meeting.id, meeting.duration, meeting.title))
        val actions = (meeting.minutes as MinutesState.Written).minutes.actions
        assertEquals(listOf("0", "1"), actions.map { it.id })
        assertEquals(ActionSource("Je prépare la démo.", speaker = null, at = 12.minutes + 4.seconds), actions.first().source)
    }

    // The same meeting once each value carries its mark (ADR 0020): the app reads it as if they were not there.
    @Test
    fun aMeetingWhoseValuesAreMarkedIsReadAsTheSame() {
        val read = { name: String ->
            val file = CoreJson.parseToJsonElement(fixtures.resolve(name).readText()).jsonObject
            CoreJson.decodeFromJsonElement(Meeting.serializer(), file.getValue("meeting"))
        }
        assertEquals(read("meeting-v2.notitia"), read("meeting-v2-linked.notitia"))
    }

    // And once it says which device recorded it (ADR 0020, rule 15): a field the app does not read.
    @Test
    fun aMeetingThatSaysWhereItWasRecordedIsReadAsTheSame() {
        val read = { name: String ->
            val file = CoreJson.parseToJsonElement(fixtures.resolve(name).readText()).jsonObject
            CoreJson.decodeFromJsonElement(Meeting.serializer(), file.getValue("meeting"))
        }
        assertEquals(read("meeting-v2.notitia"), read("meeting-v2-recorded.notitia"))
    }
}

package com.example.notitia.bridge

import com.example.notitia.ai.Engine
import com.example.notitia.ai.OfferedModel
import com.example.notitia.meeting.ActionBoard
import com.example.notitia.meeting.ActionId
import com.example.notitia.meeting.Arrived
import com.example.notitia.meeting.KeepAudio
import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.Meeting
import com.example.notitia.meeting.MeetingConflict
import com.example.notitia.meeting.MeetingStage
import com.example.notitia.meeting.MinutesState
import com.example.notitia.meeting.Origin
import com.example.notitia.meeting.People
import com.example.notitia.meeting.RecorderState
import com.example.notitia.meeting.RecordingProblem
import com.example.notitia.meeting.UnreadConflicts
import com.example.notitia.ui.search.SearchReply
import com.example.notitia.ui.search.Searched
import kotlin.concurrent.Volatile
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.getAndUpdate
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.datetime.LocalDate

// An engine that said it was not available is offered again after this: the core waits for the next offer, and has
// no clock (ADR 0009). Out of reach, a gateway fails at once, so this costs two calls a minute.
private val RETRY_AFTER = 30.seconds

// The core erases an audio past what the user keeps only when asked, never on its own (ADR 0015): asked once it is open,
// then each hour the app lives, so a day kept is never two. With nothing to erase, a few milliseconds (ADR 0016).
private val TIDY_EVERY = 1.hours

// The core as this app holds it: opened once, its calls made one at a time and in order, its events read once into
// the state they tell, and the engines of this app lent to it. The screens reach it through facades that keep no state
// of their own, CoreMeetings and CoreRecording: a new kind of event changes only the facade that follows it. Nothing is
// changed here, where no rule lives: a tick shows at once because the core tells it before it writes the file.
internal class CoreSession(
    private val core: NotitiaCore,
    directory: String,
    // The key of the app, which only the platform can keep. Read once, off the main thread, and wiped once the core
    // holds it. null: the meetings open, but nothing is recorded.
    key: () -> ByteArray? = { null },
    // Shown and changed like the others, never written: they are not the user's meetings.
    samples: List<Meeting> = emptyList(),
    // The engines this app can run, offered to the core once it is open, then again at each emission: a model that
    // has come, say. Nothing is offered before its first emission, the models of the core neither.
    engines: Flow<List<Engine>> = flowOf(emptyList()),
    // The model files this app was given for the core to run, looked for again at each offer.
    private val models: () -> List<OfferedModel> = { emptyList() },
    // How the app's previous process ended, as the system tells it: null where it cannot.
    private val exited: () -> ExitCause? = { null },
    // One call at a time and in order, off the main thread: the core writes the file before it returns. Not tied to
    // a screen: closing the app must not cancel a write.
    private val calls: CoroutineDispatcher = Dispatchers.IO.limitedParallelism(1),
    // Before engines that said they were not available are offered again.
    private val beforeRetry: suspend () -> Unit = { delay(RETRY_AFTER) },
    // Between two tidy-ups of the audio.
    private val beforeTidy: suspend () -> Unit = { delay(TIDY_EVERY) },
    // Where a connection to another device is carried, a thread for each for as long as it lives: never the calls',
    // which a synchronisation would hold for minutes, a recording asked meanwhile included.
    private val connections: CoroutineDispatcher = Dispatchers.IO,
    // Where a search is sent, one at a time: words are found on the thread that asks, from every meeting, up to a
    // second on a phone. Never the calls', which a recording asked meanwhile would wait behind.
    searches: CoroutineDispatcher = Dispatchers.IO.limitedParallelism(1),
) {
    private val scope = CoroutineScope(SupervisorJob() + calls)
    private val searching = CoroutineScope(SupervisorJob() + searches)
    private val shown = MutableStateFlow<List<Meeting>?>(null)
    private val behind = MutableStateFlow(emptySet<String>())

    // The core tells the meetings one event at a time, from the thread of a call or from the recorder's: the list
    // changes by compare-and-set, so no change is lost between two threads.
    private val told = MutableStateFlow(emptyList<Meeting>())
    private val recording = MutableStateFlow<RecorderState>(RecorderState.Idle)
    private val asking = MutableStateFlow(false)
    private val keeping = MutableStateFlow<KeepAudio?>(null)
    private val linked = MutableStateFlow(emptyList<LinkedDevice>())
    private val noted = MutableStateFlow(UnreadConflicts.None)
    private val notOpened = MutableStateFlow(emptySet<String>())
    private val notSeen = MutableStateFlow(emptyMap<String, Origin>())
    private val arrivedSteps = MutableSharedFlow<Arrived>(extraBufferCapacity = Int.MAX_VALUE)
    private val changed = MutableStateFlow(0L)

    // What the board is asked with: the day the screens show, and the actions ticked there that keep their place.
    private val day = MutableStateFlow<LocalDate?>(null)
    private val lingered = MutableStateFlow(emptySet<ActionId>())
    private val placed = MutableStateFlow<ActionBoard?>(null)
    private val known = MutableStateFlow<People?>(null)

    // Set while a board waits to be asked: whatever changes before it leaves is in it, so one is enough.
    private val boardOwed = MutableStateFlow(false)

    // The engines offered last, touched by the calls alone, one at a time.
    private var lent: List<Engine> = emptyList()

    // The search under way, named for the core by its number: the events of a search replaced are dropped.
    private val shownSearch = MutableStateFlow<Searched?>(null)
    private val searchesDrawn = MutableStateFlow(0)

    // Set while the words wait to be asked: one ask brings the words of every change before it leaves.
    private val suggestionsOwed = MutableStateFlow(false)
    private val suggested = MutableStateFlow<List<String>?>(null)

    // Done once the core holds the samples and the first offer of engines, or could not open: a search waits for it,
    // or it would miss the samples, or find no engine to answer with.
    private val searchable = CompletableDeferred<Unit>()

    // Set from a thread of the core, by an engine that was not available: one retry waits at a time.
    private val retrying = MutableStateFlow(false)

    // Every state the recorder tells, in order: whoever drives the microphone acts on each step, which a StateFlow
    // could merge. Dropped while nobody follows.
    private val recorderSteps = MutableSharedFlow<RecorderState>(extraBufferCapacity = Int.MAX_VALUE)

    @Volatile
    private var opened = false

    @Volatile
    private var listed = false

    // The core answers no question without a key: nothing it could index is written.
    @Volatile
    private var keyed = false

    // null until the files are read, so the list never flashes empty at launch. Each meeting comes without its lines.
    val meetings: StateFlow<List<Meeting>?> = shown.asStateFlow()

    // The meetings whose file is behind what the screens show, after a write that failed.
    val unsaved: StateFlow<Set<String>> = behind.asStateFlow()

    val recorder: StateFlow<RecorderState> = recording.asStateFlow()

    val recorderChanges: Flow<RecorderState> = recorderSteps.asSharedFlow()

    val canAsk: StateFlow<Boolean> = asking.asStateFlow()

    // null until the core has said, and for good when it could not open.
    val keepAudio: StateFlow<KeepAudio?> = keeping.asStateFlow()

    // The devices linked to this one, as the core tells them: empty until it has, and while it cannot read the list.
    val linkedDevices: StateFlow<List<LinkedDevice>> = linked.asStateFlow()

    // The conflicts of the meetings the user has not read, as the core tells them: none until it has.
    val conflicts: StateFlow<UnreadConflicts> = noted.asStateFlow()

    // The meetings that came from elsewhere and that the user has not opened here, as the core tells them: none until
    // it has.
    val unopened: StateFlow<Set<String>> = notOpened.asStateFlow()

    // The meetings arrived since the session opened whose card the list has not shown yet. Kept while the process
    // lives, never told by the core: a meeting glows once, on this run.
    val fresh: StateFlow<Map<String, Origin>> = notSeen.asStateFlow()

    // Each meeting as it arrives, once. Dropped while nobody follows.
    val arrivals: Flow<Arrived> = arrivedSteps.asSharedFlow()

    // How many times the core told of a change to what a link carries: a meeting, but the one being recorded, which no
    // link sends; a removal; the settings; the devices linked, by key or name, never by the time or the address of a
    // sync, which each sync tells again. Counted on the thread of the event, before the call that made it returns: a
    // synchronisation reads it before and after, and knows what it brought.
    val changes: StateFlow<Long> = changed.asStateFlow()

    // The board of the day shown, with the meetings held when it came. null until it is there.
    val board: StateFlow<ActionBoard?> = placed.asStateFlow()

    // Who is who, as the core last told it: null until it has, none for good when it could not open.
    val people: StateFlow<People?> = known.asStateFlow()

    val lingering: StateFlow<Set<ActionId>> = lingered.asStateFlow()

    // The search under way, as the core last told it: null before the first and once stopped.
    val searched: StateFlow<Searched?> = shownSearch.asStateFlow()

    // The words the user says most, as the core last told them: null until it has. Kept while the process lives, so a
    // screen shows them at once rather than wait for the next count.
    val suggestions: StateFlow<List<String>?> = suggested.asStateFlow()

    init {
        scope.launch {
            // A key that cannot be read, or that is no key, must not hold the app on its splash screen either: the
            // meetings open, and nothing is recorded.
            val given = try {
                key()
            } catch (_: Exception) {
                null
            }
            keyed = given?.size == KEY_BYTES
            opened = core.open(directory, given?.takeIf { it.size == KEY_BYTES }) { follow(it) } == null
            given?.fill(0)
            if (opened && samples.isNotEmpty()) apply(Change.Lend(samples))
            // Shown once, the samples in: the list does not grow under the eye at launch. A folder that cannot be
            // read must not hold the app on its splash screen: it then starts with no meeting.
            listed = true
            // A core that could not open, or whose table this app could not read, must not hold the splash screen.
            if (known.value == null) known.value = People.None
            shown.update { told.value }
            if (opened) {
                // Before the first offer: the call of a model the app died in is judged by how it died.
                exited()?.let { apply(Exited(it)) }
                scope.launch { tidyEveryDay() }
                engines.collect(::lend)
            } else {
                searchable.complete(Unit)
            }
        }
    }

    // After every call asked before it. A core that could not open answers the recorder itself, so a button never
    // goes unanswered; anything else has nothing to change.
    fun send(request: CoreRequest) {
        scope.launch {
            when {
                opened -> apply(request)
                request is Command.Start -> tellRecorder(RecorderState.Failed(RecordingProblem.Unavailable))
                request is Command.Dismiss -> tellRecorder(RecorderState.Idle)
            }
        }
    }

    // In place of the search before. Numbered here, for the whole process: a screen made again finds the search under
    // way. Sent once the core holds the samples and the engines, which a search restored at launch may come before. One replaced while it
    // waited is never sent. The core tells nothing of a search it cannot take: the screen is told, rather than wait for
    // an answer that will not come.
    fun search(text: String) {
        val number = searchesDrawn.updateAndGet { it + 1 }
        shownSearch.value = Searched(number, text, reply = null)
        searching.launch {
            searchable.await()
            if (shownSearch.value?.number != number) return@launch
            val sent = opened && apply(SearchAsk(searchName(number), text)) == null
            if (!sent) tellSearch(searchName(number), SearchReply.Unsent)
        }
    }

    // Nothing was sent before the core opened: there is nothing to stop then.
    fun stopSearch() {
        shownSearch.value = null
        searching.launch { if (opened) apply(StopSearch) }
    }

    // Behind the searches: the first count after a launch or a change of the text reads every meeting, a third of a
    // second on a phone (docs/adr/0023-recherche.md, decision 33). The core tells the words before it returns: one
    // that could not open, refused the request or told what this app cannot read leaves the screens with none, rather
    // than waiting. The words shown before stay.
    fun suggest() {
        if (!suggestionsOwed.compareAndSet(expect = false, update = true)) return
        searching.launch {
            searchable.await()
            suggestionsOwed.value = false
            if (opened) apply(Suggest)
            if (suggested.value == null) suggested.value = emptyList()
        }
    }

    // The board is asked for this day, then again at each change of the actions.
    fun showBoard(today: LocalDate) {
        if (day.getAndUpdate { today } != today) askBoard()
    }

    // Kept in place before the tick is sent, the board asked once it is applied: no board made after the tick shows
    // the action leave and come back.
    fun seen(meetings: Set<String>) = notSeen.update { it - meetings }

    fun tick(id: ActionId, done: Boolean) {
        lingered.update { if (done) it + id else it - id }
        send(Change.Edit(id.meetingId, MeetingEdit.SetDone(id.actionId, done)))
        askBoard()
    }

    // They join the done ones.
    fun letGo(ids: Set<ActionId>) {
        if (lingered.getAndUpdate { it - ids }.any { it in ids }) askBoard()
    }

    // Sent with the day of the board, whose bounds the screens offered: the core counts the last day from it. Before a
    // first board, no action is on screen to date.
    fun setDue(id: ActionId, due: LocalDate?) {
        val today = day.value ?: return
        send(Change.Edit(id.meetingId, MeetingEdit.SetDue(id.actionId, due, today)))
    }

    // From the microphone's thread, straight to the core: never behind a call that waits for the disk.
    fun hear(pcm: ByteArray) {
        if (opened) core.hear(0, pcm)
    }

    // The linking, on this thread like every call to the core: a connection made here then lives on a thread of its own
    // and does not wait for the others (docs/adr/0004-pont-json.md, rule 5). All null while the core is not open.
    suspend fun invite(name: String, address: String): String? = linking { it.invite(name, address) }

    suspend fun scanned(text: String): String? = linking { it.scanned(text) }

    suspend fun dial(key: String): CoreConnection? = linking { it.dial(key) }

    suspend fun join(text: String, name: String): CoreConnection? = linking { it.join(text, name) }

    suspend fun answer(): CoreConnection? = linking { it.answer() }

    // To the device of the QR scanned, on a socket already open to it: no connection is made that has no socket to
    // end it. How it ended (core/tests/fixtures/bridge/connection.json), or null while the core is not open, the
    // socket closed either way.
    suspend fun link(text: String, name: String, socket: LinkSocket): String? = carried(join(text, name), socket)

    // The same, to a device linked already, by its key.
    suspend fun sync(key: String, socket: LinkSocket): String? = carried(dial(key), socket)

    // A meeting sent as a file: the code drawn here, then the file written into a socket that only writes, or read from
    // one that only reads (docs/adr/0020-lien-entre-appareils.md, rule 40). How it ended
    // (core/tests/fixtures/bridge/file.json), or null for a text that is no code or no meeting, or while the core is not
    // open, the file closed either way.
    suspend fun drawCode(): String? = linking { it.drawCode() }

    suspend fun exportFile(meeting: String, code: String, file: LinkSocket): String? =
        carried(linking { it.exportFile(meeting, code) }, file)

    suspend fun importFile(code: String, file: LinkSocket): String? = carried(linking { it.importFile(code) }, file)

    // On the connections' threads: the first turn of a file draws its key, a few tenths of a second.
    private suspend fun carried(connection: CoreConnection?, socket: LinkSocket): String? {
        if (connection == null) {
            socket.close()
            return null
        }
        return withContext(connections) { carry(connection, socket) }
    }

    private suspend fun <T> linking(call: (NotitiaCore) -> T?): T? = withContext(calls) { if (opened) call(core) else null }

    // The whole meeting, lines included. null when it cannot be read.
    suspend fun meeting(id: String): Meeting? = withContext(calls) {
        try {
            core.meeting(id).text?.let { CoreJson.decodeFromString<Meeting>(it) }
        } catch (_: IllegalArgumentException) {
            null
        }
    }

    // null when the core read the request.
    private fun apply(request: CoreRequest): CoreFailure? =
        core.apply(CoreJson.encodeToString(CoreRequest.serializer(), request))

    // Asked with the day and the actions kept in place as they are when it leaves. The core tells the board before it
    // returns: one that could not open, refused the request or told what this app cannot read leaves the screens
    // without one, and they open all the same rather than wait on the splash screen. A board shown before stays.
    private fun askBoard() {
        if (day.value == null || !boardOwed.compareAndSet(expect = false, update = true)) return
        scope.launch {
            boardOwed.value = false
            val today = day.value ?: return@launch
            if (opened) apply(BoardAsk(today, lingered.value.toList()))
            if (placed.value == null) placed.value = ActionBoard.empty(today)
        }
    }

    // After the list is shown, the first tidy-up of a phone may take seconds.
    private suspend fun tidyEveryDay() {
        while (scope.isActive) {
            apply(Change.Tidy)
            beforeTidy()
        }
    }

    // In place of those offered before.
    private fun lend(engines: List<Engine>) {
        lent = engines
        val lending = Lending(engines, models(), ::retryLater)
        core.offer(lending.offer, lending)
        searchable.complete(Unit)
    }

    // The core asks an engine away nothing more until the next offer: each kind of work says so once, and one retry
    // is enough for all.
    private fun retryLater() {
        if (!retrying.compareAndSet(expect = false, update = true)) return
        scope.launch {
            beforeRetry()
            retrying.value = false
            lend(lent)
        }
    }

    // Nothing here calls the core, which would wait for itself.
    private fun follow(event: String) {
        when (val read = readEvent(event)) {
            null -> Unit
            is CoreEvent.Listed -> {
                list { read.staged() }
                askBoard()
            }
            is CoreEvent.Changed -> {
                // The core tells the changes of a meeting one at a time: what it was is still the list's.
                val was = told.value.firstOrNull { it.id == read.meeting.id }
                list { told ->
                    told.filterNot { it.id == read.meeting.id }.toMutableList().apply {
                        // Bounded: after an event this app could not read, a place past the end must not throw into
                        // the core.
                        add(read.at.coerceIn(0, size), read.meeting.copy(stage = read.stage))
                    }
                }
                if (was?.holdsActions() == true || read.meeting.holdsActions()) askBoard()
                if (read.meeting.id != (recording.value as? RecorderState.Active)?.meetingId) count()
                read.arrived?.let { arrival ->
                    val arrived = Arrived(read.meeting.id, arrival.origin())
                    notSeen.update { it + (arrived.meeting to arrived.origin) }
                    arrivedSteps.tryEmit(arrived)
                }
            }
            // The same meetings, kept as they are when their stage is: a card moved by nothing is not drawn again.
            is CoreEvent.Stages -> list { told ->
                told.map { meeting ->
                    val stage = read.meetings[meeting.id] ?: MeetingStage.Ready
                    if (stage == meeting.stage) meeting else meeting.copy(stage = stage)
                }
            }
            is CoreEvent.Removed -> {
                list { told -> told.filterNot { it.id in read.meetings } }
                notSeen.update { it - read.meetings }
                askBoard()
                count()
            }
            // Made for a day the screens have left, at midnight say: the next one is on its way.
            is CoreEvent.Board -> if (read.today == day.value) placed.value = read.among(told.value)
            is CoreEvent.Unsaved -> behind.value = read.meetings
            is CoreEvent.Recorder -> read.toState()?.let(::tellRecorder)
            is CoreEvent.Engines -> asking.value = keyed && read.embedding.isNotEmpty() && read.text.isNotEmpty()
            is CoreEvent.Found -> tellSearch(read.search, read.toReply())
            is CoreEvent.Answer -> tellSearch(read.search, read.toReply())
            is CoreEvent.Suggestions -> suggested.value = read.words
            is CoreEvent.Settings -> if (keeping.getAndUpdate { read.keepAudio } != read.keepAudio) count()
            // By key and name only: the time, the address and the sync by hand are this phone's, which no link carries.
            is CoreEvent.Devices -> if (linked.getAndUpdate { read.devices }.named() != read.devices.named()) count()
            is CoreEvent.Conflicts -> noted.value = read.unread()
            is CoreEvent.Unopened -> notOpened.value = read.meetings
            is CoreEvent.People -> known.value = read.toPeople()
            is CoreEvent.Organisation -> askBoard()
        }
    }

    // Shown by compare-and-set as well, the list read inside it: whichever thread shows last shows the latest list.
    private fun list(change: (List<Meeting>) -> List<Meeting>) {
        told.update(change)
        if (listed) shown.update { told.value }
    }

    private fun count() = changed.update { it + 1 }

    // From the core's thread or the search's, by compare-and-set: a search launched meanwhile is not overwritten.
    private fun tellSearch(name: String, reply: SearchReply) = shownSearch.update { shown ->
        if (shown != null && searchName(shown.number) == name) shown.copy(reply = reply) else shown
    }

    private fun tellRecorder(state: RecorderState) {
        recording.value = state
        recorderSteps.tryEmit(state)
    }
}

// The name the core's events carry back.
private fun searchName(number: Int) = "s-$number"

// Only written minutes hold actions: a meeting recorded or heard meanwhile moves nothing on the board.
private fun Meeting.holdsActions() = (minutes as? MinutesState.Written)?.minutes?.actions?.isNotEmpty() == true

// By meeting, in the order the core told them. Those of the settings or of the devices name no meeting: no screen
// shows them.
private fun CoreEvent.Conflicts.unread() = UnreadConflicts(
    device = device,
    byMeeting = conflicts.mapNotNull { told ->
        told.meeting?.let { it to MeetingConflict(told.what, told.field ?: told.what, told.action, told.kept, told.lost) }
    }.groupBy({ it.first }, { it.second }),
)

// What the devices document says of each: the time and the address of a sync are this device's own notes.
private fun List<LinkedDevice>.named() = map { it.key to it.name }

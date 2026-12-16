package com.example.notitia.ui.search

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.setValue
import kotlin.time.Clock
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Instant
import kotlinx.coroutines.flow.StateFlow

sealed interface SearchStep {
    data object Home : SearchStep
    // Sent: the core has not said yet whether it finds words or asks a question.
    data class Searching(val query: String) : SearchStep
    // count is every line found, of which the meetings hold the first ones.
    data class Words(val query: String, val count: Int, val meetings: List<FoundMeeting>) : SearchStep
    // found is null while the meetings are searched, then counts the sources while the answer is written.
    data class Asking(val question: String, val found: Int?) : SearchStep
    data class Answered(val question: String, val answer: Answer) : SearchStep
    // waiting: the meetings not searchable yet, which may hold the answer.
    data class NothingFound(val query: String, val kind: QueryKind, val waiting: Int = 0) : SearchStep
    // An engine failed: asking again may answer.
    data class Failed(val question: String) : SearchStep
    // This device has nothing to answer a question with.
    data class Unavailable(val question: String) : SearchStep
}

val SearchStep.searched: String?
    get() = when (this) {
        SearchStep.Home -> null
        is SearchStep.Searching -> query
        is SearchStep.Words -> query
        is SearchStep.Asking -> question
        is SearchStep.Answered -> question
        is SearchStep.NothingFound -> query
        is SearchStep.Failed -> question
        is SearchStep.Unavailable -> question
    }

// A quick trip to another app (to paste the answer) keeps the search; a real absence opens a blank one, as in
// ChatGPT and Claude. The search left stays in the history.
val NEW_SEARCH_AFTER = 10.minutes

// Kept by App, so the search shown survives a change of tab and an opened meeting. What is searched is the core's: this
// state follows the search under way, and keeps the history.
@Stable
class SearchState(
    private val search: Search,
    private val clock: Clock = Clock.System,
    history: List<HistoryEntry> = sampleHistory(clock.now()),
) {
    val input = TextFieldState()

    var step: SearchStep by mutableStateOf(SearchStep.Home)
        private set

    var history: List<HistoryEntry> by mutableStateOf(history)
        private set

    // True from the moment an answer arrives until the screen has played it: back on the screen, it is already there.
    var revealing by mutableStateOf(false)
        private set

    // Asks the screen to put the cursor in the field, from wherever the new search was started.
    var fieldRequested by mutableStateOf(false)
        private set

    // Offered on the home, as the core counts them.
    val suggestions: StateFlow<List<String>?> = search.suggestions

    // The answers of this session, so a question opened from the history shows again without the engine.
    private val answers = mutableMapOf<String, Answer>()
    private var cleared: List<HistoryEntry> = emptyList()
    private var deleted: IndexedValue<HistoryEntry>? = null
    private var leftAt: Instant? = null

    // Whether the first reply puts the search on top of the history: one opened from there stays in its place.
    private var logging = false

    // A screen made again around an answer already there: it was played before.
    private var played = false

    fun submit(text: String) {
        val query = text.trim()
        if (query.isEmpty()) return
        launch(query, log = true)
    }

    // Left where it is in the history. A question answered in this session shows at once, without the engine.
    fun open(entry: HistoryEntry) {
        revealing = false
        val answer = answers[questionKey(entry.text)].takeIf { entry.kind == QueryKind.Question }
        if (answer == null) return launch(entry.text, log = false)
        search.stop()
        input.clearText()
        step = SearchStep.Answered(entry.text, answer)
    }

    // A search the core never took was never put in the history either.
    fun retry() {
        (step as? SearchStep.Failed)?.let { launch(it.question, log = logging) }
    }

    // Nothing more is awaited of the search left.
    fun reset() {
        search.stop()
        input.clearText()
        revealing = false
        step = SearchStep.Home
    }

    fun suggest() = search.suggest()

    fun startNewSearch() {
        reset()
        fieldRequested = true
    }

    fun fieldFocused() {
        fieldRequested = false
    }

    fun revealed() {
        revealing = false
    }

    // Pinned searches stay: pinning one says "keep it".
    fun clearHistory() {
        val (pinned, others) = history.partition { it.pinned }
        cleared = others
        history = pinned
    }

    // Behind the searches launched since, which are more recent.
    fun undoClear() {
        history = history + cleared.filterNot { old -> history.any { sameQuestion(it.text, old.text) } }
        cleared = emptyList()
    }

    fun pin(entry: HistoryEntry, pinned: Boolean) {
        history = history.pin(entry, pinned)
    }

    fun rename(entry: HistoryEntry, title: String) {
        history = history.rename(entry, title)
    }

    fun delete(entry: HistoryEntry) {
        val index = history.indexOfFirst { sameQuestion(it.text, entry.text) }
        if (index < 0) return
        deleted = IndexedValue(index, history[index])
        history = history.remove(entry)
    }

    // Back at its place, unless it was launched again since.
    fun undoDelete() {
        val (index, entry) = deleted ?: return
        deleted = null
        if (history.any { sameQuestion(it.text, entry.text) }) return
        history = history.toMutableList().apply { add(index.coerceAtMost(size), entry) }
    }

    fun leave() {
        leftAt = clock.now()
    }

    // True when the absence was long enough to start a blank search.
    fun comeBack(): Boolean {
        val away = leftAt?.let { clock.now() - it }
        leftAt = null
        if (away == null || away < NEW_SEARCH_AFTER) return false
        reset()
        return true
    }

    // For as long as the app shows: an answer arrives on whatever tab is open, and is there once back on this one.
    suspend fun follow() {
        search.searched.collect { searched -> searched?.let(::show) }
    }

    // A search the core is still on is followed, not asked again: that would interrupt and redo its step.
    private fun launch(query: String, log: Boolean, again: Boolean = true) {
        val was = step
        if (again && was.waits() && was.searched == query) {
            if (was is SearchStep.Asking) input.clearText()
            if (log && was is SearchStep.Asking) history = history.add(HistoryEntry(query, QueryKind.Question, clock.now()))
            return
        }
        logging = log
        input.setTextAndPlaceCursorAtEnd(query)
        step = SearchStep.Searching(query)
        if (again || search.searched.value?.text != query) search.search(query)
    }

    private fun show(searched: Searched) {
        val reply = searched.reply ?: return
        val query = searched.text
        val was = step
        if (was.searched != query) return
        val question = reply !is SearchReply.Found && reply !is SearchReply.Unsent
        if (was is SearchStep.Searching && reply !is SearchReply.Unsent) {
            val kind = if (question) QueryKind.Question else QueryKind.Words
            if (logging) history = history.add(HistoryEntry(query, kind, clock.now()))
            logging = false
            if (question) input.clearText()
        }
        step = when (reply) {
            is SearchReply.Found -> if (reply.count == 0) {
                SearchStep.NothingFound(query, QueryKind.Words)
            } else {
                SearchStep.Words(query, reply.count, reply.meetings)
            }
            SearchReply.Looking -> SearchStep.Asking(query, found = null)
            is SearchReply.Writing -> SearchStep.Asking(query, found = reply.sources)
            is SearchReply.Answered -> SearchStep.Answered(query, reply.answer)
                .also { answers[questionKey(query)] = reply.answer }
            is SearchReply.Unanswered -> SearchStep.NothingFound(query, QueryKind.Question, reply.waiting)
            SearchReply.Failed, SearchReply.Unsent -> SearchStep.Failed(query)
            SearchReply.Unavailable -> SearchStep.Unavailable(query)
        }
        // Played once, as it arrives: a screen made again finds it already there.
        if (question && was.waits() && !step.waits()) revealing = !played
        played = false
    }

    companion object {
        private const val FIELDS_PER_ENTRY = 5

        // The query shown, when it was saved, then the history: text, kind, date, title and pin of each search. The
        // search is followed again, or asked again if the core has left it, and only if the app was not left for too
        // long.
        fun saver(search: Search, clock: Clock = Clock.System): Saver<SearchState, Any> = listSaver(
            save = { state ->
                listOf(state.step.searched.orEmpty(), clock.now().toEpochMilliseconds()) +
                    state.history.flatMap {
                        listOf(it.text, it.kind.name, it.at.toEpochMilliseconds(), it.title.orEmpty(), it.pinned)
                    }
            },
            restore = { saved ->
                val searched = saved[0] as String
                val savedAt = Instant.fromEpochMilliseconds(saved[1] as Long)
                val history = saved.drop(2).chunked(FIELDS_PER_ENTRY).map { (text, kind, at, title, pinned) ->
                    HistoryEntry(
                        text = text as String,
                        kind = QueryKind.valueOf(kind as String),
                        at = Instant.fromEpochMilliseconds(at as Long),
                        title = (title as String).ifEmpty { null },
                        pinned = pinned as Boolean,
                    )
                }
                SearchState(search, clock, history).apply {
                    if (searched.isNotEmpty() && clock.now() - savedAt < NEW_SEARCH_AFTER) {
                        played = search.searched.value?.takeIf { it.text == searched }?.reply?.ends() == true
                        launch(searched, log = false, again = false)
                    }
                }
            },
        )
    }
}

// Still waiting for the core: the answer is played when it ends.
private fun SearchStep.waits() = this is SearchStep.Searching || this is SearchStep.Asking

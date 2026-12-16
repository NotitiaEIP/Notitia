package com.example.notitia.ui.search

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

// The search in all the meetings, held by the core for every app: words are found in the lines, a question is
// answered from the meetings' indexes (docs/adr/0023-recherche.md). One search at a time, for the whole process: a
// screen made again, after a rotation, finds the one under way rather than asking it again.
interface Search {
    // The search under way, and what the core last told of it. null before the first and once stopped.
    val searched: StateFlow<Searched?>

    // In place of the search before, whose answer is no longer awaited.
    fun search(text: String)

    fun stop()

    // The words said most in the user's meetings, the best first, as the core last told them: null until it has, empty
    // while none of them says one often enough. The samples never count.
    val suggestions: StateFlow<List<String>?>

    // Counted again only after the text of a meeting changed: asked whenever the words are about to show.
    fun suggest()
}

// reply is null until the core has said whether it found words or asks the question. number counts the searches of the
// process: the same text searched again is another search, whose replies a screen must not take for the last one's.
data class Searched(val number: Int, val text: String, val reply: SearchReply?)

// Each one is the whole state of the search: the latest replaces the one before.
sealed interface SearchReply {
    // Words, found or not.
    data class Found(val count: Int, val meetings: List<FoundMeeting>) : SearchReply

    // A question, in the order the core tells them.
    data object Looking : SearchReply

    data class Writing(val sources: Int) : SearchReply

    data class Answered(val answer: Answer) : SearchReply

    // waiting: the meetings not searchable yet, being heard or prepared, which may hold the answer.
    data class Unanswered(val waiting: Int) : SearchReply

    // An engine failed: asking again may answer.
    data object Failed : SearchReply

    // This device has nothing to answer a question with.
    data object Unavailable : SearchReply

    // The core did not take the search, not open or refusing the text: whether it was words or a question, it never said.
    data object Unsent : SearchReply
}

// Words found, an answer or none: nothing more is told of this search.
fun SearchReply.ends(): Boolean = this != SearchReply.Looking && this !is SearchReply.Writing

// For previews, and for a platform without the core: no meeting to search, nothing found.
class PreviewSearch : Search {
    private val shown = MutableStateFlow<Searched?>(null)
    private var drawn = 0

    override val searched: StateFlow<Searched?> = shown.asStateFlow()

    override val suggestions: StateFlow<List<String>?> = MutableStateFlow(emptyList())

    override fun search(text: String) {
        shown.value = Searched(++drawn, text, SearchReply.Found(count = 0, meetings = emptyList()))
    }

    override fun stop() {
        shown.value = null
    }

    override fun suggest() = Unit
}

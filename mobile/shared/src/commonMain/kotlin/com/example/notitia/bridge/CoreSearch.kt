package com.example.notitia.bridge

import com.example.notitia.ui.search.Search
import com.example.notitia.ui.search.Searched
import kotlinx.coroutines.flow.StateFlow

// The search of the screens, sent to the core, which finds the words, answers the questions and counts the words to
// offer. The search under way and the words offered are the session's, as the core tells them.
internal class CoreSearch(private val session: CoreSession) : Search {
    override val searched: StateFlow<Searched?> = session.searched

    override val suggestions: StateFlow<List<String>?> = session.suggestions

    override fun search(text: String) = session.search(text)

    override fun stop() = session.stopSearch()

    override fun suggest() = session.suggest()
}

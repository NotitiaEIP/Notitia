package com.example.notitia.bridge

import com.example.notitia.ui.search.Search
import com.example.notitia.ui.search.Searched
import kotlinx.coroutines.flow.StateFlow

// The search of the screens, sent to the core, which finds the words and answers the questions. The search under way
// is the session's, as the core tells it.
internal class CoreSearch(private val session: CoreSession) : Search {
    override val searched: StateFlow<Searched?> = session.searched

    override fun search(text: String) = session.search(text)

    override fun stop() = session.stopSearch()
}

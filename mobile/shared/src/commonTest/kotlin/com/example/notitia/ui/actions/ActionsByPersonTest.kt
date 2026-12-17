package com.example.notitia.ui.actions

import kotlin.test.Test
import kotlin.test.assertEquals

// Who has what, and in which order, is the core's rule, tested in Rust (core/src/actions.rs), as is who a name is
// (core/src/people.rs). What stays here is the order the cards keep on screen.
class ActionsByPersonTest {

    private fun person(key: String?, name: String? = key) =
        PersonActions(key, name, open = emptyList(), late = 0, done = 0, total = 0)

    @Test
    fun cardsKeepTheirPlaceWhileTheListIsOnScreen() {
        val before = listOf(person("nathan"), person("adam"), person(null))
        // Nathan's late action ticked, Zoé late since: the core now puts Zoé first and Adam before Nathan.
        val after = listOf(person("zoe"), person("adam"), person("nathan"), person(null))
        assertEquals(listOf("nathan", "adam", "zoe", null), after.keptInOrder(before.map { it.key }).map { it.key })
    }
}

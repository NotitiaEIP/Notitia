package com.example.notitia.ui.search

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class SearchQueryTest {

    @Test
    fun foldingDropsCaseAndAccentsButKeepsTheLength() {
        assertEquals("demo", fold("Démo"))
        assertEquals("ca a ete tres eleve", fold("Ça a été très élevé"))
        assertEquals("l'app", fold("l’app"))
        val text = "À Noël, l’équipe était là"
        assertEquals(text.length, fold(text).length)
    }

    @Test
    fun theSameQuestionWhateverTheTyping() {
        assertTrue(sameQuestion("Qu’a-t-on décidé pour la démo ?", "qu'a-t-on decide pour la demo"))
        assertTrue(sameQuestion("budget", " Budget "))
        assertFalse(sameQuestion("budget", "budgets"))
    }
}

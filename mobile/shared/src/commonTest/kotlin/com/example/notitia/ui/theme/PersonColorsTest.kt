package com.example.notitia.ui.theme

import com.example.notitia.meeting.Named
import com.example.notitia.meeting.People
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

// Who takes which colour is the core's rule, tested in Rust (core/src/people.rs). What stays here is reading its table.
class PersonColorsTest {

    // Past nine people, Zoé shares Clément's place: in m2, where both are, Clément takes the next one free.
    private val colors = PersonColors(
        People(
            colours = mapOf("Clément" to 0, "Clement" to 0, "Lucas" to 1, "Zoé" to 0),
            meetings = mapOf(
                "m1" to listOf(Named("Clément", 0), Named("Lucas", 1)),
                "m2" to listOf(Named("Zoé", 0), Named("Clément", 1, otherSpellings = listOf("Clement")), Named("Lucas", 2)),
            ),
        ),
    )

    @Test
    fun inAMeetingEachSpellingOfAPersonTakesTheirColourThere() {
        val inMeeting = colors.inMeeting("m2")
        assertEquals(listOf(0, 1, 1, 2), listOf("Zoé", "Clément", "Clement", "Lucas").map(inMeeting::of))
    }

    @Test
    fun someoneOutsideTheMeetingKeepsTheirOwnColour() {
        assertEquals(0, colors.inMeeting("m9").of("Clément"))
        assertEquals(0, colors.inMeeting("m1").of("Zoé"))
    }

    @Test
    fun aNameTheCoreHasNotToldHasNoPlace() {
        assertNull(colors.of("Sophie"))
        assertNull(colors.inMeeting("m1").of("Sophie"))
    }

    @Test
    fun theNamesOfferedAreThoseOfTheMeetingEachOnce() {
        assertEquals(listOf("Clément", "Lucas"), colors.named("m1"))
        assertEquals(emptyList(), colors.named("m9"))
    }

    @Test
    fun eachThemeHasOneSpeakerColourPerPlace() {
        assertEquals(PERSON_COLORS, DarkColors.speakers.size)
        assertEquals(PERSON_COLORS, LightColors.speakers.size)
    }
}

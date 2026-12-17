package com.example.notitia.meeting

import kotlinx.serialization.Serializable

// Who is who, as the core colours people for every app (docs/adr/0024-personnes.md): the place of each person in the
// speaker palette of the theme, never a colour, worked out again from the meetings and never stored.
@Serializable
data class People(
    // Each spelling the meetings hold, with the place of its person: for the views that mix the meetings.
    val colours: Map<String, Int> = emptyMap(),
    // The people of each meeting that names someone, in the order of its names, each once.
    val meetings: Map<String, List<Named>> = emptyMap(),
) {
    companion object {
        val None = People()
    }
}

// A person of one meeting, with the place no other person of the meeting has while there are places left, and the
// other ways the meeting writes them: "Clement" in the minutes beside "Clément" who spoke.
@Serializable
data class Named(val name: String, val colour: Int, val otherSpellings: List<String> = emptyList())

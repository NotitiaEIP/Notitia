package com.example.notitia.ui.theme

import com.example.notitia.meeting.People

// As many as the speaker palette of each theme holds: PERSON_COLOURS in the core, which gives each person a place.
const val PERSON_COLORS = 9

// The place of each person in the speaker palette, as the core gives it (docs/adr/0024-personnes.md): the same in every
// meeting, tab and app. A name the core has not told, one typed and not saved yet say, has none: it shows in the
// neutral colour of the actions nobody owns.
class PersonColors(private val people: People = People.None, private val here: Map<String, Int> = emptyMap()) {

    fun of(name: String): Int? = here[name] ?: people.colours[name]

    // Inside one meeting: no two of its people share a colour while there are colours left, whatever the spelling.
    fun inMeeting(meeting: String): PersonColors {
        val here = people.meetings[meeting].orEmpty().flatMap { person ->
            (person.otherSpellings + person.name).map { name -> name to person.colour }
        }
        return PersonColors(people, here.toMap())
    }

    // The first names of a meeting, each person once: speakers in the order they spoke, then the other owners. Those
    // offered as the owner of one of its actions.
    fun named(meeting: String): List<String> = people.meetings[meeting].orEmpty().map { it.name }
}

package com.example.notitia.ui.search

import com.example.notitia.ui.meetings.sampleMeetings
import kotlin.time.Instant

// For previews: single words the sample meetings say, as the core offers them. The app never shows them: the samples
// are not the user's meetings.
val sampleWords = listOf("budget", "démo", "RGPD", "répétition", "registre", "police")

const val SAMPLE_QUESTION = "Qu’a-t-on décidé pour la démo ?"

// For previews: the lines of the samples that say the word, cut where it is, as the core would find them.
fun sampleFound(word: String, now: Instant): List<FoundMeeting> = sampleMeetings(now).mapNotNull { meeting ->
    meeting.transcript
        .mapNotNull { line -> line.text?.takeIf { it.contains(word, ignoreCase = true) }?.let { line to it } }
        .map { (line, text) -> FoundLine(line.at, line.speaker, cut(text, word)) }
        .takeIf { it.isNotEmpty() }
        ?.let { FoundMeeting(meeting.id, it.size, it) }
}

private fun cut(text: String, word: String): List<LinePart> = buildList {
    var from = 0
    var at = text.indexOf(word, ignoreCase = true)
    while (at >= 0) {
        if (at > from) add(LinePart(text.substring(from, at)))
        add(LinePart(text.substring(at, at + word.length), hit = true))
        from = at + word.length
        at = text.indexOf(word, from, ignoreCase = true)
    }
    if (from < text.length) add(LinePart(text.substring(from)))
}

// For previews: what a model could answer to SAMPLE_QUESTION from the first sample meeting.
fun sampleAnswer(now: Instant): Answer {
    val meeting = sampleMeetings(now).first()
    fun said(words: String) = meeting.transcript.first { words in it.text.orEmpty() }
        .let { Passage(meeting.id, it.at, it.speaker, it.text.orEmpty()) }
    return Answer(
        parts = listOf(
            AnswerPart("Deux décisions cette semaine : la démo à Epitech a lieu le 15 novembre", source = 0),
            AnswerPart(", et Clément prépare une répétition la semaine d’avant", source = 1),
            AnswerPart("."),
        ),
        sources = listOf(said("15 novembre"), said("répétition")),
        followUps = listOf("Qui prépare la répétition ?", "Quand a lieu la soutenance ?"),
    )
}

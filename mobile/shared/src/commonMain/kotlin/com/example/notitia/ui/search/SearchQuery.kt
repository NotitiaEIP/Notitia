package com.example.notitia.ui.search

import com.example.notitia.meeting.Milliseconds
import kotlin.time.Duration
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// A word search is instant and stays out of the model; a question goes through the model. The core tells which it
// made of a text (docs/adr/0023-recherche.md).
enum class QueryKind { Words, Question }

// As the core tells it: speaker is the label of the line, null until the voices are told apart (E2), and named by the
// user in this meeting only: no voiceprint links speakers across meetings (product rule 4).
@Serializable
data class Passage(
    @SerialName("meeting") val meetingId: String,
    @SerialName("atMs") @Serializable(Milliseconds::class) val at: Duration,
    val speaker: String? = null,
    val text: String,
)

data class Answer(val parts: List<AnswerPart>, val sources: List<Passage>, val followUps: List<String>)

// source indexes Answer.sources, and is null for the text after the last citation.
@Serializable
data class AnswerPart(val text: String, val source: Int? = null)

// A line that says every word searched, cut where the words are, so each app highlights them without counting
// characters its own way.
@Serializable
data class FoundLine(
    @SerialName("atMs") @Serializable(Milliseconds::class) val at: Duration,
    val speaker: String? = null,
    val said: List<LinePart>,
)

@Serializable
data class LinePart(val text: String, val hit: Boolean = false)

// count is every line found in the meeting, of which the core gives the first ones.
@Serializable
data class FoundMeeting(@SerialName("meeting") val meetingId: String, val count: Int, val lines: List<FoundLine>)

// One character for one. The history alone still folds, to tell that two searches are the same, until it is kept by
// the core (T-129).
fun fold(text: String): String = buildString(text.length) {
    text.forEach { append(foldChar(it.lowercaseChar())) }
}

// Keyboards type a straight apostrophe, the samples and the transcription a curly one.
private fun foldChar(char: Char): Char = when (char) {
    'à', 'â', 'ä' -> 'a'
    'é', 'è', 'ê', 'ë' -> 'e'
    'î', 'ï' -> 'i'
    'ô', 'ö' -> 'o'
    'ù', 'û', 'ü' -> 'u'
    'ç' -> 'c'
    'ÿ' -> 'y'
    '’' -> '\''
    else -> char
}

// "Qu’a-t-on décidé pour la démo ?" and "qu'a-t-on decide pour la demo" ask the same thing.
fun sameQuestion(a: String, b: String): Boolean = questionKey(a) == questionKey(b)

internal fun questionKey(text: String): String = fold(text).trim().removeSuffix("?").trim()

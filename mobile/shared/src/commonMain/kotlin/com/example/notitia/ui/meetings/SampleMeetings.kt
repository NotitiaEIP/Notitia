package com.example.notitia.ui.meetings

import com.example.notitia.meeting.Meeting
import com.example.notitia.meeting.MeetingStage
import com.example.notitia.meeting.MinutesState
import com.example.notitia.meeting.TranscriptLine
import com.example.notitia.ui.minutes.Minutes
import com.example.notitia.ui.minutes.sampleBoard
import com.example.notitia.ui.minutes.sampleSpeakers
import com.example.notitia.ui.minutes.sampleWrittenMinutes
import com.example.notitia.ui.minutes.toMinutes
import kotlin.time.Duration
import kotlin.time.Duration.Companion.days
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant
import kotlinx.datetime.TimeZone
import kotlinx.datetime.atTime
import kotlinx.datetime.toInstant
import kotlinx.datetime.toLocalDateTime

// Made-up meetings, one per kind of group, shown beside the user's own and never written to the phone.
fun sampleMeetings(now: Instant, timeZone: TimeZone = TimeZone.currentSystemDefault()): List<Meeting> {
    val today = now.toLocalDateTime(timeZone).date
    fun todayAt(hour: Int, minute: Int) = today.atTime(hour, minute).toInstant(timeZone)
    fun sample(
        id: String,
        title: String,
        startedAt: Instant,
        duration: Duration,
        speakers: List<String>,
        writing: Boolean = false,
    ): Meeting {
        val written = sampleWrittenMinutes(id, today)
        return Meeting(
            id = id,
            startedAt = startedAt,
            duration = duration,
            modifiedAt = startedAt,
            device = "sample",
            title = title,
            speakers = speakers,
            // The sentences the actions quote, and what was said around them: the transcript tab and the search,
            // which the core runs on these lines too, have something to show.
            transcript = (written.actions.mapNotNull { it.source }.map { TranscriptLine(it.at, it.quote, it.speaker) } +
                sampleSaid(id)).sortedBy { it.at },
            minutes = if (writing) MinutesState.Writing else MinutesState.Written(written),
            // As the core tells it once lent, for the previews that have no core.
            stage = if (writing) MeetingStage.Writing else MeetingStage.Ready,
        )
    }
    val (lucas, clement, nathan) = sampleSpeakers
    // Each meeting has its own people, in the order they first spoke, so the faces on the cards differ.
    return listOf(
        sample("sample-1", "Point d’avancement Notitia", todayAt(14, 2), 42.minutes, sampleSpeakers),
        sample(
            "sample-2", "Entretien utilisateur, CHU", todayAt(10, 30), 28.minutes,
            listOf("Sophie", clement), writing = true,
        ),
        sample(
            "sample-3", "Atelier sur l’écran d’accueil", todayAt(16, 0) - 1.days, 55.minutes,
            listOf(nathan, clement, "Alexandre"),
        ),
        sample("sample-4", "Revue de sprint 1", todayAt(9, 30) - 3.days, 1.hours + 5.minutes, sampleSpeakers + "Amine"),
        sample(
            "sample-5", "Lancement du projet", todayAt(11, 0) - 40.days, 1.hours + 30.minutes,
            listOf(clement, lucas),
        ),
    )
}

// Each line by one of the people of its meeting. "Entretien utilisateur, CHU" has none: it is still being transcribed.
private fun sampleSaid(id: String): List<TranscriptLine> {
    val (lucas, clement, nathan, adam) = sampleSpeakers
    fun line(minutes: Int, seconds: Int, speaker: String, text: String) =
        TranscriptLine(minutes.minutes + seconds.seconds, text, speaker)
    return when (id) {
        "sample-1" -> listOf(
            line(8, 12, lucas, "Sans budget serveur, tout tourne sur le téléphone."),
            line(12, 24, lucas, "On garde le 15 novembre pour la démo."),
            line(12, 31, clement, "Je prépare la répétition la semaine d’avant."),
            line(18, 40, nathan, "Je rédige le registre RGPD avant la fin du mois."),
        )
        "sample-3" -> listOf(
            line(22, 10, nathan, "On garde le violet du logo, c’est notre seul accent."),
            line(35, 2, clement, "La police de l’app sera Schibsted Grotesk."),
        )
        "sample-4" -> listOf(
            line(12, 4, adam, "Le budget des tests utilisateurs reste à zéro, on recrute par l’école."),
            line(31, 40, clement, "On garde le budget pour le domaine notitia.fr."),
        )
        "sample-5" -> listOf(line(15, 30, clement, "On fera sans budget cloud : c’est notre argument."))
        else -> emptyList()
    }
}

// For previews and tests, which show the samples without the core: what is late is the sample board's.
fun sampleItems(now: Instant, timeZone: TimeZone = TimeZone.currentSystemDefault()): List<MeetingListItem> {
    val late = sampleBoard(now, timeZone).lateByMeeting
    return sampleMeetings(now, timeZone).map { meeting ->
        meeting.listItem(checkNotNull(meeting.title), late = late[meeting.id] ?: 0)
    }
}

fun sampleMinutes(now: Instant, timeZone: TimeZone = TimeZone.currentSystemDefault()): List<Minutes> =
    sampleMeetings(now, timeZone).zip(sampleItems(now, timeZone), Meeting::toMinutes)

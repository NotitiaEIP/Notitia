package com.example.notitia.meeting

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// One line of the banner of a meeting, as the core names it (docs/adr/0020-lien-entre-appareils.md, rule 38): what
// changed, whose version was kept and whose lost, absent both when the two versions were written under one device's
// name, and the conflicts it says, sent back once the user has read them.
@Serializable
data class ConflictLine(
    val subject: ConflictSubject,
    val kept: ConflictSide? = null,
    val lost: ConflictSide? = null,
    val shown: List<ShownConflict>,
)

// `of` is the core's name of the value: "title", "done"... text the action's, absent when the minutes no longer hold it.
@Serializable
data class ConflictSubject(val of: String, val text: String? = null)

// kind is "here", "linked" with the device's name, or "another".
@Serializable
data class ConflictSide(@SerialName("is") val kind: String, val name: String? = null)

// A conflict as the core noted it: what the app sends back, never reads.
@Serializable
data class ShownConflict(val what: String, val kept: String, val lost: String)

// The lines of the meetings the user has not read, by meeting.
data class UnreadConflicts(val byMeeting: Map<String, List<ConflictLine>>) {
    operator fun get(meeting: String): List<ConflictLine> = byMeeting[meeting].orEmpty()

    operator fun contains(meeting: String): Boolean = byMeeting[meeting].orEmpty().isNotEmpty()

    companion object {
        val None = UnreadConflicts(byMeeting = emptyMap())
    }
}

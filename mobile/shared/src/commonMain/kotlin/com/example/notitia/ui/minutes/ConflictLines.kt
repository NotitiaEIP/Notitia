package com.example.notitia.ui.minutes

import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.Meeting
import com.example.notitia.meeting.MeetingConflict
import com.example.notitia.meeting.MinutesState
import notitia.shared.generated.resources.Res
import notitia.shared.generated.resources.conflict_action_done
import notitia.shared.generated.resources.conflict_action_due
import notitia.shared.generated.resources.conflict_action_owner
import notitia.shared.generated.resources.conflict_edited
import notitia.shared.generated.resources.conflict_folder
import notitia.shared.generated.resources.conflict_minutes
import notitia.shared.generated.resources.conflict_other
import notitia.shared.generated.resources.conflict_pinned
import notitia.shared.generated.resources.conflict_some_action_done
import notitia.shared.generated.resources.conflict_some_action_due
import notitia.shared.generated.resources.conflict_some_action_owner
import notitia.shared.generated.resources.conflict_speakers
import notitia.shared.generated.resources.conflict_tags
import notitia.shared.generated.resources.conflict_title
import notitia.shared.generated.resources.conflict_transcript
import notitia.shared.generated.resources.conflict_trashed
import org.jetbrains.compose.resources.StringResource

// What a conflict changed, in the user's words: the action's text, when there is one, goes in the text's %1$s.
data class ConflictSubject(val text: StringResource, val action: String? = null)

// Whose version a side of a conflict is.
sealed interface ConflictSide {
    data object ThisDevice : ConflictSide

    data class Linked(val name: String) : ConflictSide

    // Forgotten since, or never linked to this one: a device that synced with one this device syncs with.
    data object Another : ConflictSide
}

sealed interface ConflictLine {
    val subject: ConflictSubject

    data class Kept(override val subject: ConflictSubject, val kept: ConflictSide, val lost: ConflictSide) : ConflictLine

    // Both versions were written under one device's name: a copy of an app's folder, say. Which side is lost then
    // says nothing.
    data class OneDevice(override val subject: ConflictSubject) : ConflictLine
}

// The value names the core gives field and the action fields: those of the core's `key` (core/src/meeting/stamp.rs).
// One this app does not know, a newer app's, is told as another change.
fun conflictLines(
    meeting: Meeting,
    conflicts: List<MeetingConflict>,
    thisDevice: String?,
    devices: List<LinkedDevice>,
): List<ConflictLine> {
    val actions = (meeting.minutes as? MinutesState.Written)?.minutes?.actions.orEmpty().associateBy { it.id }
    fun side(device: String): ConflictSide = when (device) {
        thisDevice -> ConflictSide.ThisDevice
        else -> devices.firstOrNull { it.device == device }?.let { ConflictSide.Linked(it.name) } ?: ConflictSide.Another
    }
    return conflicts.map { conflict ->
        val subject = subject(conflict, actions[conflict.action]?.text)
        if (conflict.kept == conflict.lost) {
            ConflictLine.OneDevice(subject)
        } else {
            ConflictLine.Kept(subject, side(conflict.kept), side(conflict.lost))
        }
    }.distinct()
}

// actionText is null when the minutes were written again since, without this action.
private fun subject(conflict: MeetingConflict, actionText: String?): ConflictSubject {
    if (conflict.action == null) {
        return when (conflict.field) {
            "title" -> ConflictSubject(Res.string.conflict_title)
            "minutes" -> ConflictSubject(Res.string.conflict_minutes)
            "recording" -> ConflictSubject(Res.string.conflict_transcript)
            "speakers" -> ConflictSubject(Res.string.conflict_speakers)
            "edited" -> ConflictSubject(Res.string.conflict_edited)
            // How the user filed it on a computer, which the core keeps apart and tells on the meeting.
            "pinned" -> ConflictSubject(Res.string.conflict_pinned)
            "folder" -> ConflictSubject(Res.string.conflict_folder)
            "tags" -> ConflictSubject(Res.string.conflict_tags)
            "trashed" -> ConflictSubject(Res.string.conflict_trashed)
            else -> ConflictSubject(Res.string.conflict_other)
        }
    }
    val (named, unnamed) = when (conflict.field) {
        "done" -> Res.string.conflict_action_done to Res.string.conflict_some_action_done
        "owner" -> Res.string.conflict_action_owner to Res.string.conflict_some_action_owner
        "due" -> Res.string.conflict_action_due to Res.string.conflict_some_action_due
        else -> return ConflictSubject(Res.string.conflict_other)
    }
    return if (actionText != null) ConflictSubject(named, actionText) else ConflictSubject(unnamed)
}

package com.example.notitia.ui.minutes

import com.example.notitia.meeting.ConflictSubject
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

// The words of what a conflict changed, as the core named it: the action's text, when there is one, goes in the
// text's %1$s. A name this app does not know is another change.
fun ConflictSubject.words(): Pair<StringResource, String?> {
    val (named, unnamed) = when (of) {
        "done" -> Res.string.conflict_action_done to Res.string.conflict_some_action_done
        "owner" -> Res.string.conflict_action_owner to Res.string.conflict_some_action_owner
        "due" -> Res.string.conflict_action_due to Res.string.conflict_some_action_due
        else -> return meetingWords(of) to null
    }
    return if (text != null) named to text else unnamed to null
}

private fun meetingWords(of: String): StringResource = when (of) {
    "title" -> Res.string.conflict_title
    "minutes" -> Res.string.conflict_minutes
    "transcript" -> Res.string.conflict_transcript
    "speakers" -> Res.string.conflict_speakers
    "edited" -> Res.string.conflict_edited
    "pinned" -> Res.string.conflict_pinned
    "folder" -> Res.string.conflict_folder
    "tags" -> Res.string.conflict_tags
    "trashed" -> Res.string.conflict_trashed
    else -> Res.string.conflict_other
}

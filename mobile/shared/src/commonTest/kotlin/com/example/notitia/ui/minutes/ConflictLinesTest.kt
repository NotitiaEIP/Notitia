package com.example.notitia.ui.minutes

import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.MeetingConflict
import com.example.notitia.meeting.MinutesState
import com.example.notitia.meeting.meeting
import com.example.notitia.meeting.written
import kotlin.test.Test
import kotlin.test.assertEquals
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
import notitia.shared.generated.resources.conflict_speakers
import notitia.shared.generated.resources.conflict_tags
import notitia.shared.generated.resources.conflict_title
import notitia.shared.generated.resources.conflict_transcript
import notitia.shared.generated.resources.conflict_trashed

class ConflictLinesTest {

    private val here = "phone-1"
    private val computer = LinkedDevice(key = "computer-key", device = "computer-1", name = "MacBook de Clément")
    private val meeting = meeting("recorded-1", minutes = written("Envoyer le devis", "Réserver la salle"))

    private fun conflict(what: String, field: String = what, action: String? = null, kept: String = "computer-1", lost: String = here) =
        MeetingConflict(what, field, action, kept, lost)

    private fun lines(vararg conflicts: MeetingConflict, devices: List<LinkedDevice> = listOf(computer)) =
        conflictLines(meeting, conflicts.toList(), thisDevice = here, devices = devices)

    private fun subjects(vararg conflicts: MeetingConflict) = lines(*conflicts).map { it.subject }

    @Test
    fun eachValueOfTheMeetingIsNamedAsTheUserKnowsIt() {
        assertEquals(
            listOf(
                ConflictSubject(Res.string.conflict_title),
                ConflictSubject(Res.string.conflict_minutes),
                ConflictSubject(Res.string.conflict_transcript),
                ConflictSubject(Res.string.conflict_speakers),
            ),
            subjects(conflict("title"), conflict("minutes"), conflict("recording"), conflict("speakers")),
        )
    }

    @Test
    fun howTheMeetingWasFiledAndWhatWasRetypedAreNamed() {
        assertEquals(
            listOf(
                ConflictSubject(Res.string.conflict_pinned),
                ConflictSubject(Res.string.conflict_folder),
                ConflictSubject(Res.string.conflict_tags),
                ConflictSubject(Res.string.conflict_trashed),
                ConflictSubject(Res.string.conflict_edited),
            ),
            subjects(conflict("pinned"), conflict("folder"), conflict("tags"), conflict("trashed"), conflict("edited/summary", "edited")),
        )
    }

    @Test
    fun aValueOfAnActionNamesTheActionByItsText() {
        assertEquals(
            listOf(
                ConflictSubject(Res.string.conflict_action_done, "Envoyer le devis"),
                ConflictSubject(Res.string.conflict_action_owner, "Réserver la salle"),
                ConflictSubject(Res.string.conflict_action_due, "Envoyer le devis"),
            ),
            subjects(
                conflict("actions/0/done", "done", "0"),
                conflict("actions/1/owner", "owner", "1"),
                conflict("actions/0/due", "due", "0"),
            ),
        )
    }

    // Minutes written again since, without the action, or never written: it has no text left to name it by.
    @Test
    fun anActionTheMinutesNoLongerHoldIsSomeAction() {
        val gone = conflict("actions/7/done", "done", "7")
        assertEquals(listOf(ConflictSubject(Res.string.conflict_some_action_done)), subjects(gone))
        val unwritten = meeting("recorded-1", minutes = MinutesState.Failed)
        assertEquals(
            listOf(ConflictSubject(Res.string.conflict_some_action_done)),
            conflictLines(unwritten, listOf(conflict("actions/0/done", "done", "0")), here, listOf(computer)).map { it.subject },
        )
    }

    // What a newer app writes, of the meeting or of an action, which this one cannot name.
    @Test
    fun aValueThisAppDoesNotKnowIsAnotherChange() {
        assertEquals(
            listOf(ConflictSubject(Res.string.conflict_other), ConflictSubject(Res.string.conflict_other)),
            lines(conflict("agenda"), conflict("actions/0/priority", "priority", "0", kept = here, lost = "computer-1")).map { it.subject },
        )
    }

    @Test
    fun eachSideIsThisDeviceALinkedDeviceByItsNameOrAnother() {
        val kept = lines(conflict("title", kept = "computer-1", lost = here)).single()
        assertEquals(ConflictLine.Kept(ConflictSubject(Res.string.conflict_title), ConflictSide.Linked(computer.name), ConflictSide.ThisDevice), kept)
        // Forgotten since, or one that synced with the computer and never with this phone.
        val stranger = lines(conflict("title", kept = here, lost = "tablet-3")).single()
        assertEquals(ConflictLine.Kept(ConflictSubject(Res.string.conflict_title), ConflictSide.ThisDevice, ConflictSide.Another), stranger)
        val forgotten = lines(conflict("title"), devices = emptyList()).single() as ConflictLine.Kept
        assertEquals(ConflictSide.Another, forgotten.kept)
    }

    @Test
    fun twoVersionsUnderOneDevicesNameSayNoSide() {
        assertEquals(
            listOf<ConflictLine>(ConflictLine.OneDevice(ConflictSubject(Res.string.conflict_title))),
            lines(conflict("title", kept = "computer-1", lost = "computer-1")),
        )
    }

    // Two values a newer app wrote read alike: one line says both.
    @Test
    fun linesThatReadAlikeAreSaidOnce() {
        assertEquals(1, lines(conflict("agenda"), conflict("place")).size)
    }
}

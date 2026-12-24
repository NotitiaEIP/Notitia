package com.example.notitia.ui.minutes

import com.example.notitia.meeting.ConflictSubject
import kotlin.test.Test
import kotlin.test.assertEquals
import notitia.shared.generated.resources.Res
import notitia.shared.generated.resources.conflict_action_done
import notitia.shared.generated.resources.conflict_other
import notitia.shared.generated.resources.conflict_some_action_owner
import notitia.shared.generated.resources.conflict_title
import notitia.shared.generated.resources.conflict_transcript

// The core names each conflict (core/src/library/conflicts.rs, with the tests of the rule): this app only puts it in
// words.
class ConflictLinesTest {

    @Test
    fun eachValueTheCoreNamesHasItsWords() {
        assertEquals(Res.string.conflict_title to null, ConflictSubject("title").words())
        assertEquals(Res.string.conflict_transcript to null, ConflictSubject("transcript").words())
    }

    @Test
    fun anActionIsSaidByItsTextOrAsAnActionWhenTheMinutesNoLongerHoldIt() {
        assertEquals(Res.string.conflict_action_done to "Envoyer le devis", ConflictSubject("done", "Envoyer le devis").words())
        assertEquals(Res.string.conflict_some_action_owner to null, ConflictSubject("owner").words())
    }

    @Test
    fun aNameThisAppDoesNotKnowIsAnotherChange() {
        assertEquals(Res.string.conflict_other to null, ConflictSubject("nickname").words())
        assertEquals(Res.string.conflict_other to null, ConflictSubject("other").words())
    }
}

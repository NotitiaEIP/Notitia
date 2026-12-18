package com.example.notitia.ui.minutes

import com.example.notitia.meeting.MeetingStage
import com.example.notitia.meeting.Owes
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.time.Duration

// Where a meeting stands is the core's (core/src/stage.rs): the screen only says it.
class MinutesNoticeTest {
    @Test
    fun eachStageHasItsNoticeAndOnlyThoseThatEndedUnwrittenCanBeAskedAgain() {
        val cases = listOf(
            MeetingStage.Hearing(Duration.ZERO) to MinutesNotice.Hearing,
            MeetingStage.WaitingToHear to MinutesNotice.WaitingToHear,
            MeetingStage.Writing to MinutesNotice.Writing,
            MeetingStage.WaitingToWrite to MinutesNotice.WaitingToWrite,
            MeetingStage.Elsewhere("computer-1", Owes.Transcript) to MinutesNotice.HeardElsewhere,
            MeetingStage.Elsewhere("computer-1", Owes.Minutes) to MinutesNotice.WrittenElsewhere,
            MeetingStage.Failed to MinutesNotice.Failed,
            MeetingStage.NeverWritten to MinutesNotice.NeverWritten,
            MeetingStage.NothingHeard to MinutesNotice.NothingHeard,
        )
        cases.forEach { (stage, expected) -> assertEquals(expected, stage.notice()) }
        assertNull(MeetingStage.Ready.notice())
        val askable = MinutesNotice.entries.filter { it.rewrite != null }
        assertEquals(listOf(MinutesNotice.Failed, MinutesNotice.NeverWritten), askable)
        // What another device owes is asked of it, never here.
        val elsewhere = MinutesNotice.entries.filter { it.unnamed != null }
        assertEquals(listOf(MinutesNotice.HeardElsewhere, MinutesNotice.WrittenElsewhere), elsewhere)
    }
}

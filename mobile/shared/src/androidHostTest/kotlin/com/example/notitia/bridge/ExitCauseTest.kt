package com.example.notitia.bridge

import android.app.ApplicationExitInfo
import kotlin.test.Test
import kotlin.test.assertEquals

class ExitCauseTest {
    // What Android says of the last process, as the core judges a death during a call of its model.
    @Test
    fun eachReasonAndroidGivesIsTheCauseTheCoreJudgesBy() {
        val causes = mapOf(
            null to null,
            ApplicationExitInfo.REASON_UNKNOWN to null,
            ApplicationExitInfo.REASON_CRASH_NATIVE to ExitCause.Crash,
            ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE to ExitCause.Crash,
            ApplicationExitInfo.REASON_LOW_MEMORY to ExitCause.Memory,
            ApplicationExitInfo.REASON_CRASH to ExitCause.Other,
            ApplicationExitInfo.REASON_ANR to ExitCause.Other,
            ApplicationExitInfo.REASON_USER_REQUESTED to ExitCause.Other,
            ApplicationExitInfo.REASON_SIGNALED to ExitCause.Other,
        )
        causes.forEach { (reason, cause) -> assertEquals(cause, exitCause(reason), "reason $reason") }
    }
}

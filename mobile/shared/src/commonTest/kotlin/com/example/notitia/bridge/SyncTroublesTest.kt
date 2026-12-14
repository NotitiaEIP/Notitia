package com.example.notitia.bridge

import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.SyncProblem
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.time.Duration.Companion.minutes

class SyncTroublesTest {

    private val computer = LinkedDevice("computer-key", "computer-1", "MacBook de Clément", syncedAt = fakeStart)

    // Linked through the computer, never synced with here: another phone, which never listens.
    private val phone = LinkedDevice("phone-key", "phone-2", "Pixel de Lucas")

    private val troubles = SyncTroubles()

    private fun heard(vararg said: Pair<LinkedDevice, Heard>, devices: List<LinkedDevice> = listOf(computer, phone)) =
        troubles.heard(said.associate { (device, heard) -> device.key to heard }, devices)

    @Test
    fun silenceIsSaidAfterTwoSynchronisationsInARowNotOne() {
        heard(computer to Heard.Nothing)
        assertEquals(emptyMap(), troubles.now)
        heard(computer to Heard.Nothing)
        assertEquals(mapOf(computer.key to SyncProblem.Unreachable), troubles.now)
    }

    @Test
    fun anAnswerClearsTheProblemAndTheSilenceCounted() {
        heard(computer to Heard.Nothing)
        heard(computer to Heard.Answered)
        heard(computer to Heard.Nothing)
        assertEquals(emptyMap(), troubles.now, "the count starts again")
        heard(computer to Heard.Nothing)
        heard(computer to Heard.Answered)
        assertEquals(emptyMap(), troubles.now)
    }

    // A synchronisation stopped before it reached the device says nothing of it.
    @Test
    fun aDeviceASynchronisationDidNotGoThroughKeepsItsCount() {
        heard(computer to Heard.Nothing)
        heard()
        heard(computer to Heard.Nothing)
        assertEquals(mapOf(computer.key to SyncProblem.Unreachable), troubles.now)
    }

    @Test
    fun aRefusalIsSaidAtOnceAndStaysThroughSilence() {
        heard(computer to Heard.Refused(SyncProblem.Removed))
        assertEquals(mapOf(computer.key to SyncProblem.Removed), troubles.now)
        repeat(3) { heard(computer to Heard.Nothing) }
        assertEquals(mapOf(computer.key to SyncProblem.Removed), troubles.now)
        heard(computer to Heard.Refused(SyncProblem.ThisAppOutdated))
        assertEquals(mapOf(computer.key to SyncProblem.ThisAppOutdated), troubles.now, "the last word")
    }

    @Test
    fun aDeviceNeverSyncedWithHereIsNeverUnreachable() {
        repeat(3) { heard(phone to Heard.Nothing) }
        assertEquals(emptyMap(), troubles.now)
        heard(phone to Heard.Refused(SyncProblem.Locked))
        assertEquals(mapOf(phone.key to SyncProblem.Locked), troubles.now, "what it says is said")
    }

    @Test
    fun theSilenceIsForgottenOnReturnToTheForegroundAndARefusalIsNot() {
        val laptop = computer.copy(key = "laptop-key", device = "laptop-1")
        heard(computer to Heard.Nothing, laptop to Heard.Refused(SyncProblem.Removed), devices = listOf(computer, laptop))
        heard(computer to Heard.Nothing, devices = listOf(computer, laptop))
        troubles.opened()
        assertEquals(mapOf(laptop.key to SyncProblem.Removed), troubles.now)
        heard(computer to Heard.Nothing, devices = listOf(computer, laptop))
        assertEquals(mapOf(laptop.key to SyncProblem.Removed), troubles.now, "the count starts again")
    }

    // A pairing is a sync this engine does not carry: the core tells it by the time of the last sync.
    @Test
    fun aDeviceWhoseLastSyncMovesOnIsNoLongerInTrouble() {
        troubles.listed(listOf(computer, phone))
        heard(computer to Heard.Refused(SyncProblem.Removed))
        heard(computer to Heard.Nothing)
        troubles.listed(listOf(computer, phone.copy(name = "Pixel 9")))
        assertEquals(mapOf(computer.key to SyncProblem.Removed), troubles.now, "nothing moved")
        troubles.listed(listOf(computer.copy(syncedAt = fakeStart + 1.minutes), phone))
        assertEquals(emptyMap(), troubles.now)
        heard(computer to Heard.Nothing)
        assertEquals(emptyMap(), troubles.now, "the silence counted before went too")
    }

    @Test
    fun aDeviceForgottenLeavesTheTable() {
        heard(computer to Heard.Refused(SyncProblem.Removed))
        heard(devices = listOf(phone))
        assertEquals(emptyMap(), troubles.now)
        heard(computer to Heard.Nothing, devices = listOf(phone))
        assertEquals(emptyMap(), troubles.now, "a device no longer linked is not counted")
    }
}

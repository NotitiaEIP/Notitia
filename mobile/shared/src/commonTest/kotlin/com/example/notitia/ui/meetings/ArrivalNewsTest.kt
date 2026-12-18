package com.example.notitia.ui.meetings

import com.example.notitia.meeting.Arrived
import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.Origin
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class ArrivalNewsTest {

    private val mac = LinkedDevice(key = "d7", device = "computer-1", name = "MacBook de Clément")
    private val pc = LinkedDevice(key = "e8", device = "computer-2", name = "PC du bureau")

    @Test
    fun theMeetingsOfOneSyncAreHeardOfTogetherWithTheNameOfTheDeviceThatSentThem() {
        val batch = listOf(Arrived("recorded-1", Origin.Device("d7")), Arrived("recorded-2", Origin.Device("d7")))
        assertEquals(ArrivalNews(listOf("recorded-1", "recorded-2"), "MacBook de Clément"), arrivalNews(batch, listOf(pc, mac)))
    }

    // The user opened the file: the meeting it brought glows on the list, and nothing else says it came.
    @Test
    fun aMeetingAFileBroughtIsNotHeardOf() {
        assertNull(arrivalNews(listOf(Arrived("recorded-1", Origin.File)), listOf(mac)))
        val mixed = listOf(Arrived("recorded-1", Origin.File), Arrived("recorded-2", Origin.Device("d7")))
        assertEquals(ArrivalNews(listOf("recorded-2"), "MacBook de Clément"), arrivalNews(mixed, listOf(mac)))
    }

    @Test
    fun noDeviceIsNamedWhenItIsNoLongerLinkedOrWhenSeveralSent() {
        assertEquals(ArrivalNews(listOf("recorded-1"), null), arrivalNews(listOf(Arrived("recorded-1", Origin.Device("f9"))), listOf(mac)))
        val two = listOf(Arrived("recorded-1", Origin.Device("d7")), Arrived("recorded-2", Origin.Device("e8")))
        assertEquals(ArrivalNews(listOf("recorded-1", "recorded-2"), null), arrivalNews(two, listOf(mac, pc)))
    }

    @Test
    fun aMeetingToldTwiceInOneBatchCountsOnce() {
        val twice = listOf(Arrived("recorded-1", Origin.Device("d7")), Arrived("recorded-1", Origin.Device("d7")))
        assertEquals(ArrivalNews(listOf("recorded-1"), "MacBook de Clément"), arrivalNews(twice, listOf(mac)))
    }
}

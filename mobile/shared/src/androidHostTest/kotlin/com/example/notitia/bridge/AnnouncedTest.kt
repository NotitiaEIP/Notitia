package com.example.notitia.bridge

import java.net.InetAddress
import kotlin.test.Test
import kotlin.test.assertEquals

private const val HOME = "192.168.1.20:4242"
private const val MOVED = "192.168.1.30:4242"

// What the search keeps of the system's callbacks, with no Android under it.
class AnnouncedTest {

    @Test
    fun fromAndroid14EachServiceIsResolvedAtOnceAndFollowed() {
        val found = Announced(oneAtATime = false)
        assertEquals(listOf("door-1"), found.found("door-1"))
        assertEquals(listOf("door-2"), found.found("door-2"))
        assertEquals(emptyList(), found.found("door-1"), "the same door, seen on another network")
        assertEquals(emptySet(), found.now, "nothing until it is resolved")
        found.resolved("door-1", HOME)
        assertEquals(setOf(Announcement("door-1", HOME)), found.now)
        found.resolved("door-1", MOVED)
        assertEquals(setOf(Announcement("door-1", MOVED)), found.now, "its address changed")
        found.resolved("door-1", null)
        assertEquals(emptySet(), found.now, "no IPv4 left")
        found.lost("door-2")
        found.resolved("door-2", HOME)
        assertEquals(emptySet(), found.now, "a door lost is not brought back by a late answer")
    }

    @Test
    fun beforeAndroid14OneServiceIsResolvedAtATimeAndTheOthersWait() {
        val found = Announced(oneAtATime = true)
        assertEquals(listOf("a"), found.found("a"))
        assertEquals(emptyList(), found.found("b"))
        assertEquals(emptyList(), found.found("c"))
        assertEquals(listOf("b"), found.resolved("a", HOME))
        found.lost("c")
        assertEquals(emptyList(), found.resolved("b", null), "b failed, and c is gone")
        assertEquals(setOf(Announcement("a", HOME)), found.now)
        assertEquals(listOf("d"), found.found("d"))
        assertEquals(emptyList(), found.found("e"))
        found.lost("d")
        assertEquals(listOf("e"), found.resolved("d", MOVED), "a door lost while resolved still lets the next go")
        assertEquals(emptyList(), found.resolved("a", MOVED), "an answer that is not the one awaited moves no turn")
        assertEquals(setOf(Announcement("a", MOVED)), found.now)
    }

    @Test
    fun onlyAnIpv4IsKeptWrittenInNumbersAsAQrGivesIt() {
        val ipv4 = InetAddress.getByAddress(byteArrayOf(192.toByte(), 168.toByte(), 1, 20))
        val ipv6 = InetAddress.getByAddress(ByteArray(16) { if (it == 0) 0xfe.toByte() else 1 })
        assertEquals(HOME, linkAddress(listOf(ipv6, ipv4), 4242))
        assertEquals(null, linkAddress(listOf(ipv6), 4242))
        assertEquals(null, linkAddress(listOf(ipv4), 0))
        assertEquals(null, linkAddress(emptyList(), 4242))
    }
}

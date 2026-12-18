package com.example.notitia.bridge

import java.net.InetAddress
import java.net.ServerSocket
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.seconds
import kotlin.time.measureTime

// The socket of the phone on a socket of this machine: the quiet of rule 35 in both directions, and only an address
// written in numbers is dialled.
class AndroidLinkTest {

    @Test
    fun anAddressOfAQrIsAnIpAndAPortAndNeverANameToLookUp() {
        val address = assertNotNull(socketAddress("192.168.1.20:4242"))
        assertEquals("192.168.1.20", address.address.hostAddress)
        assertEquals(4242, address.port)
        assertNull(socketAddress("computer.local:4242"))
        assertNull(socketAddress("999.1.1.1:4242"))
        assertNull(socketAddress("1.2.3:4242"))
        assertNull(socketAddress("[fe80::1]:4242"))
        assertNull(socketAddress("192.168.1.20:+42"))
        assertNull(socketAddress("192.168.1.20"))
        assertNull(socketAddress("192.168.1.20:0"))
        assertNull(socketAddress("192.168.1.20:70000"))
        assertNull(socketAddress(":4242"))
    }

    @Test
    fun nothingListeningAtTheAddressIsNoSocket() {
        val port = ServerSocket(0, 1, InetAddress.getLoopbackAddress()).use { it.localPort }
        assertNull(connectLink("127.0.0.1:$port"))
    }

    @Test
    fun aComputerThatSaysNothingIsQuietAndReadsNothing() {
        ServerSocket(0, 1, InetAddress.getLoopbackAddress()).use { server ->
            val socket = assertNotNull(connectLink("127.0.0.1:${server.localPort}", quietMs = 200))
            server.accept().use {
                assertEquals(-1, socket.read(ByteArray(16)))
            }
        }
    }

    // A computer gone from the Wi-Fi reads nothing more: the buffers of TCP fill, and the write would wait for a
    // quarter of an hour.
    @Test
    fun aWriteThatCannotGoOutFailsPastTheQuiet() {
        ServerSocket(0, 1, InetAddress.getLoopbackAddress()).use { server ->
            val socket = assertNotNull(connectLink("127.0.0.1:${server.localPort}", quietMs = 200))
            server.accept().use {
                var wrote = true
                val took = measureTime { wrote = socket.write(ByteArray(64 * 1024 * 1024)) }
                assertFalse(wrote)
                assertTrue(took < 10.seconds, "$took")
            }
        }
    }

    @Test
    fun theLastBytesWrittenReachTheOtherSideBeforeItEnds() {
        ServerSocket(0, 1, InetAddress.getLoopbackAddress()).use { server ->
            val socket = assertNotNull(connectLink("127.0.0.1:${server.localPort}"))
            server.accept().use { computer ->
                assertTrue(socket.write("bye".encodeToByteArray()))
                socket.close()
                socket.close()
                assertEquals("bye", computer.getInputStream().readBytes().decodeToString())
                assertEquals(-1, socket.read(ByteArray(16)))
            }
        }
    }
}

package com.example.notitia.bridge

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

// The loop of rule 35, on a socket and a core that say what the test wants: what two real cores do with it is
// RustLinkTest's.
class LinkSocketTest {

    @Test
    fun theFirstTurnIsWrittenThenWhatTheSocketReadsGoesToTheCoreUntilItSaysTheEnd() {
        val connection = ScriptedConnection(turn("hello"), turn("bye", end = SYNCED))
        val socket = FakeSocket("answer")
        assertEquals(SYNCED, carry(connection, socket))
        assertEquals(listOf("", "answer"), connection.received)
        assertEquals(listOf("hello", "bye"), socket.written)
        assertTrue(socket.closed)
    }

    @Test
    fun whileTheCoreHasMoreToSendItIsPulledBeforeTheSocketIsRead() {
        val connection = ScriptedConnection(turn("part 1", more = true), turn("part 2"), turn(end = SYNCED))
        val socket = FakeSocket("answer")
        assertEquals(SYNCED, carry(connection, socket))
        assertEquals(listOf("", "", "answer"), connection.received)
        assertEquals(listOf("part 1", "part 2"), socket.written)
    }

    @Test
    fun aWriteThatFailsIsASocketClosedForTheCore() {
        val connection = ScriptedConnection(turn("hello"))
        val socket = FakeSocket("never read", writes = false)
        assertEquals(CUT, carry(connection, socket))
        assertEquals(1, connection.closed)
        assertEquals(listOf(""), connection.received)
        assertTrue(socket.closed)
    }

    // The 30 seconds of quiet are the platform socket's, which then reads nothing: the same end as a socket that ends.
    @Test
    fun aSocketThatEndsOrStaysQuietIsClosedForTheCore() {
        val connection = ScriptedConnection(turn("hello"))
        val socket = FakeSocket()
        assertEquals(CUT, carry(connection, socket))
        assertEquals(1, connection.closed)
        assertTrue(socket.closed)
    }

    @Test
    fun aRefusalAtTheFirstTurnEndsWithNothingWritten() {
        val refused = """{"type":"refused","why":"expired"}"""
        val socket = FakeSocket()
        assertEquals(refused, carry(ScriptedConnection(turn(end = refused)), socket))
        assertEquals(emptyList(), socket.written)
        assertTrue(socket.closed)
    }

    @Test
    fun aSocketThatThrowsAgainstItsWordStillEndsTheConnection() {
        val connection = ScriptedConnection(turn("hello"))
        val socket = object : LinkSocket by FakeSocket() {
            override fun read(buffer: ByteArray): Int = error("a socket that throws")
        }
        assertEquals(CUT, carry(connection, socket))
        assertEquals(1, connection.closed)
    }

    @Test
    fun aCoreThatWouldNotEndAClosedSocketIsBrokenRatherThanALoop() {
        val connection = ScriptedConnection(turn("hello"), whenClosed = turn())
        assertEquals(CONNECTION_BROKEN, carry(connection, FakeSocket()))
    }
}

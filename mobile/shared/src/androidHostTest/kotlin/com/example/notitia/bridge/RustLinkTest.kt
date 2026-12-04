package com.example.notitia.bridge

import com.example.notitia.meeting.KeepAudio
import java.io.File
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import kotlin.io.path.createTempDirectory
import kotlin.random.Random
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

// Two real cores, each in a folder of its own, linked and synchronised through the bridge of the phone, over a pipe of
// memory cut at random: what no fake can prove, that the loop of an app written once in the ADR is enough, and that
// the events and the ends of a connection are read as the core writes them.
class RustLinkTest {
    private val folder = createTempDirectory("rust-link").toFile()

    @AfterTest
    fun clear() {
        folder.deleteRecursively()
    }

    // A device of the user: what its core told it last.
    private class Device(val core: NotitiaCore) {
        val devices = AtomicReference(emptyList<LinkedDevice>())
        val keepAudio = AtomicReference<KeepAudio?>(null)

        val listener = CoreListener { text ->
            when (val event = readEvent(text)) {
                is CoreEvent.Devices -> devices.set(event.devices)
                is CoreEvent.Settings -> keepAudio.set(event.keepAudio)
                else -> Unit
            }
        }
    }

    private fun device(name: String): Device {
        val device = Device(RustCore())
        val key = ByteArray(KEY_BYTES) { name.length.toByte() }
        assertEquals(null, device.core.open(File(folder, name).path, key, device.listener))
        return device
    }

    // One end of a socket, driven as an app drives it from one thread.
    private class End(val connection: CoreConnection) {
        var inbox = ByteArray(0)
        var more = false
        var began = false
        var end: ConnectionEnd? = null
    }

    // Each end writes what it was handed, pulls what is left, and reads a few bytes at a time otherwise: how both ended.
    private fun between(opens: CoreConnection, answers: CoreConnection, random: Random = Random(7)): List<ConnectionEnd> {
        val ends = listOf(End(opens), End(answers))
        repeat(100_000) {
            if (ends.all { it.end != null }) return ends.map { checkNotNull(it.end) }
            for (at in 0..1) {
                val me = ends[at]
                val other = ends[1 - at]
                if (me.end != null) continue
                val gone = other.end != null
                val turn = when {
                    me.inbox.isEmpty() && gone -> me.connection.closed()
                    !me.began || me.more -> me.connection.receive(ByteArray(0)).also { me.began = true }
                    me.inbox.isEmpty() -> continue
                    else -> {
                        val size = minOf(me.inbox.size, 1 + random.nextInt(4_096))
                        val bytes = me.inbox.copyOfRange(0, size)
                        me.inbox = me.inbox.copyOfRange(size, me.inbox.size)
                        me.connection.receive(bytes)
                    }
                }
                me.more = turn.more
                me.end = turn.end?.let { checkNotNull(readConnectionEnd(it)) { "an end the app cannot read: $it" } }
                if (!gone) other.inbox += turn.send
            }
        }
        error("the two apps wait for each other")
    }

    // The two are linked: A shows a QR, B scans it and joins.
    private fun linked(): Pair<Device, Device> {
        val (computer, phone) = device("computer") to device("phone")
        val qr = assertNotNull(computer.core.invite("Ordinateur", "192.168.1.20:4242"))
        assertEquals("192.168.1.20:4242", phone.core.scanned(qr))
        val ends = between(assertNotNull(phone.core.join(qr, "Téléphone")), assertNotNull(computer.core.answer()))
        assertTrue(ends.all { it is ConnectionEnd.Synced }, "$ends")
        return computer to phone
    }

    @Test
    fun aDeviceThatScansTheQrIsLinkedAndEachOfThemListsTheOther() {
        val (computer, phone) = linked()
        assertEquals(listOf("Téléphone"), computer.devices.get().map { it.name })
        assertEquals(listOf("Ordinateur"), phone.devices.get().map { it.name })
    }

    @Test
    fun aChoiceMadeOnOneDeviceReachesTheOtherWhenItIsCalledByItsKey() {
        val (computer, phone) = linked()
        assertEquals(null, phone.core.apply("""{"type":"settings","keepAudio":"week"}"""))
        val ends = between(assertNotNull(phone.core.dial(phone.devices.get().single().key)), assertNotNull(computer.core.answer()))
        assertTrue(ends.all { it is ConnectionEnd.Synced }, "$ends")
        assertEquals(KeepAudio.Week, computer.keepAudio.get())
    }

    @Test
    fun aDeviceForgottenIsRefusedAtTheFirstTurnWhenItCallsAgain() {
        val (computer, phone) = linked()
        val key = computer.devices.get().single().key
        assertEquals(null, computer.core.apply(CoreJson.encodeToString(CoreRequest.serializer(), ForgetDevice(key))))
        assertEquals(emptyList(), computer.devices.get())
        val ends = between(assertNotNull(phone.core.dial(phone.devices.get().single().key)), assertNotNull(computer.core.answer()))
        assertEquals(ConnectionEnd.Refused(ConnectionEnd.Why.Forgotten), ends.first())
    }

    @Test
    fun aTextThatIsNoKeyNorQrIsNothingToCallAndANewKeyIsToldByTheFirstTurn() {
        val (computer, _) = linked()
        assertEquals(null, computer.core.dial("not a key"))
        assertEquals(null, computer.core.join("not a qr", "Téléphone"))
        assertEquals(null, computer.core.scanned("not a qr"))
        val stranger = assertNotNull(computer.core.dial("7".repeat(64))).receive(ByteArray(0))
        assertEquals(ConnectionEnd.Refused(ConnectionEnd.Why.Unknown), stranger.end?.let(::readConnectionEnd))
        assertTrue(stranger.send.isEmpty() && !stranger.more)
    }

    @Test
    fun aConnectionOnItsThreadDoesNotBlockTheChangesOfTheOtherThread() {
        val (computer, phone) = linked()
        val key = phone.devices.get().single().key
        val ends = AtomicReference<List<ConnectionEnd>>()
        val running = thread {
            ends.set(between(assertNotNull(phone.core.dial(key)), assertNotNull(computer.core.answer())))
        }
        repeat(50) {
            val keep = if (it % 2 == 0) "day" else "month"
            assertEquals(null, phone.core.apply("""{"type":"settings","keepAudio":"$keep"}"""))
        }
        running.join(30_000)
        assertTrue(!running.isAlive, "the connection waits for the changes")
        assertTrue(ends.get().all { it is ConnectionEnd.Synced }, "${ends.get()}")
    }
}

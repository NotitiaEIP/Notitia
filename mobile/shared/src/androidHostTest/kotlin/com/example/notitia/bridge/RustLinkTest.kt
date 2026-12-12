package com.example.notitia.bridge

import com.example.notitia.meeting.KeepAudio
import com.example.notitia.meeting.LinkedDevice
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import kotlin.io.path.createTempDirectory
import kotlin.random.Random
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

// Two real cores, each in a folder of its own, linked and synchronised through the bridge of the phone, by the loop of
// the app and the socket of Android: what no fake can prove, that the loop written once is enough, and that the events
// and the ends of a connection are read as the core writes them.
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

    // Each connection carried by the loop of the app, on a thread of its own, over a socket of this machine: how both
    // ended. The one that opens reads a few bytes at a time, cut anywhere, as a Wi-Fi may: on this machine, TCP would
    // hand each write whole.
    private fun between(opens: CoreConnection, answers: CoreConnection): List<ConnectionEnd> =
        ServerSocket(0, 1, InetAddress.getLoopbackAddress()).use { server ->
            val answered = AtomicReference<String>()
            val computer = thread { answered.set(carry(answers, AndroidLinkSocket(server.accept()))) }
            val socket = Cutting(assertNotNull(connectLink("127.0.0.1:${server.localPort}")))
            val opened = carry(opens, socket)
            computer.join(30_000)
            assertTrue(!computer.isAlive, "the two apps wait for each other")
            listOf(opened, answered.get()).map { checkNotNull(readConnectionEnd(it)) { "an end the app cannot read: $it" } }
        }

    private class Cutting(private val socket: LinkSocket, private val random: Random = Random(7)) : LinkSocket by socket {
        override fun read(buffer: ByteArray): Int {
            val part = ByteArray(minOf(buffer.size, 1 + random.nextInt(4_096)))
            return socket.read(part).also { read -> if (read > 0) part.copyInto(buffer, endIndex = read) }
        }
    }

    // The two are linked: A shows a QR, B scans it and joins.
    private fun linked(): Pair<Device, Device> {
        val (computer, phone) = device("computer") to device("phone")
        pair(computer, phone)
        return computer to phone
    }

    private fun pair(computer: Device, phone: Device) {
        val qr = assertNotNull(computer.core.invite("Ordinateur", "192.168.1.20:4242"))
        assertEquals("192.168.1.20:4242", phone.core.scanned(qr))
        val ends = between(assertNotNull(phone.core.join(qr, "Téléphone")), assertNotNull(computer.core.answer()))
        assertTrue(ends.all { it is ConnectionEnd.Synced }, "$ends")
    }

    private fun Device.forget(key: String) {
        assertEquals(null, core.apply(CoreJson.encodeToString(CoreRequest.serializer(), ForgetDevice(key))))
    }

    // The key of the one device each lists.
    private fun keys(computer: Device, phone: Device) =
        computer.devices.get().single().key to phone.devices.get().single().key

    @Test
    fun aDeviceThatScansTheQrIsLinkedAndEachOfThemListsTheOther() {
        val (computer, phone) = linked()
        assertEquals(listOf("Téléphone"), computer.devices.get().map { it.name })
        assertEquals(listOf("Ordinateur"), phone.devices.get().map { it.name })
        // Each knows when the other last synced with it, the pairing being the first sync.
        assertNotNull(computer.devices.get().single().syncedAt)
        assertNotNull(phone.devices.get().single().syncedAt)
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
        computer.forget(computer.devices.get().single().key)
        assertEquals(emptyList(), computer.devices.get())
        val ends = between(assertNotNull(phone.core.dial(phone.devices.get().single().key)), assertNotNull(computer.core.answer()))
        assertEquals(ConnectionEnd.Refused(ConnectionEnd.Why.Forgotten), ends.first())
    }

    // A removal is for good, but a new QR links the two again in one scan, each key the other forgot renewed.
    @Test
    fun devicesRemovedFromEachOtherAreLinkedAgainByANewQrWithNewKeys() {
        val (computer, phone) = linked()
        val (phoneKey, computerKey) = keys(computer, phone)
        computer.forget(phoneKey)
        phone.forget(computerKey)
        pair(computer, phone)
        val (newPhoneKey, newComputerKey) = keys(computer, phone)
        assertTrue(newPhoneKey != phoneKey && newComputerKey != computerKey, "both keys are renewed")
        val ends = between(assertNotNull(phone.core.dial(newComputerKey)), assertNotNull(computer.core.answer()))
        assertTrue(ends.all { it is ConnectionEnd.Synced }, "$ends")
    }

    @Test
    fun aPhoneRemovedByTheComputerAloneIsLinkedAgainByANewQrAndTheComputerKeepsItsKey() {
        val (computer, phone) = linked()
        val (phoneKey, computerKey) = keys(computer, phone)
        computer.forget(phoneKey)
        pair(computer, phone)
        assertEquals(computerKey, phone.devices.get().single().key)
        assertTrue(computer.devices.get().single().key != phoneKey, "only the key forgotten is renewed")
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

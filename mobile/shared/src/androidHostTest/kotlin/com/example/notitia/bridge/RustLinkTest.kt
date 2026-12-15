package com.example.notitia.bridge

import com.example.notitia.meeting.KeepAudio
import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.Linking
import com.example.notitia.meeting.SyncProblem
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import kotlin.io.path.createTempDirectory
import kotlin.random.Random
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking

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

    // A computer's door on this machine: each connection answered by its core, on a thread of its own, until closed.
    private class Door(core: NotitiaCore) : AutoCloseable {
        private val server = ServerSocket(0, 8, InetAddress.getLoopbackAddress())
        val address = "127.0.0.1:${server.localPort}"

        init {
            thread(isDaemon = true) {
                while (true) {
                    val socket = try {
                        server.accept()
                    } catch (_: Exception) {
                        break
                    }
                    thread(isDaemon = true) { carry(checkNotNull(core.answer()), AndroidLinkSocket(socket)) }
                }
            }
        }

        override fun close() = server.close()
    }

    // The phone's own socket, on this machine's network, every address it dials kept in order.
    private class Loopback : LinkDialer {
        val dialed = CopyOnWriteArrayList<String>()

        override val deviceName = "Téléphone"

        override val allowed = true

        override fun connect(address: String): LinkSocket? {
            dialed += address
            return connectLink(address)?.let(::Cutting)
        }

        override fun subnets() = listOf(Subnet(byteArrayOf(127, 0, 0, 1), 8))
    }

    private fun eventually(what: String, condition: () -> Boolean) {
        val until = System.nanoTime() + 20_000_000_000
        while (!condition()) {
            assertTrue(System.nanoTime() < until, what)
            Thread.sleep(20)
        }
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

    // Unlike the settings, the sync by hand is the phone's alone (docs/adr/0020, rule 41): a sync never carries it.
    @Test
    fun syncingByHandIsToldBackWithTheDeviceAndStaysOnThePhoneThroughASync() {
        val (computer, phone) = linked()
        val key = phone.devices.get().single().key
        assertEquals(null, phone.core.apply(CoreJson.encodeToString(CoreRequest.serializer(), SyncByHand(key, true))))
        assertEquals(true, phone.devices.get().single().syncByHand)
        val ends = between(assertNotNull(phone.core.dial(key)), assertNotNull(computer.core.answer()))
        assertTrue(ends.all { it is ConnectionEnd.Synced }, "$ends")
        assertEquals(true, phone.devices.get().single().syncByHand)
        assertEquals(false, computer.devices.get().single().syncByHand)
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

    // Removed by the computer, the phone hears it at its next synchronisation and says so, rather than a silence that
    // lasts: a new QR is the way back.
    @Test
    fun aPhoneTheComputerRemovedSaysSoAtItsNextSynchronisation() {
        val computer = device("computer")
        val session = CoreSession(RustCore(), File(folder, "phone").path, key = { ByteArray(KEY_BYTES) { 9 } })
        val dialer = Loopback()
        val foreground = MutableStateFlow(false)
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val links = CoreDeviceLinks(session, dialer, scope, syncs = CoreSyncs(session, dialer, { MutableStateFlow(emptySet()) }, foreground, scope))
            Door(computer.core).use { door ->
                runBlocking { assertTrue(links.link(assertNotNull(computer.core.invite("Ordinateur", door.address)))) }
                eventually("linked") { links.linking.value is Linking.Linked && computer.devices.get().isNotEmpty() }
                eventually("the address of the QR is kept") { session.linkedDevices.value.singleOrNull()?.address == door.address }
                computer.forget(computer.devices.get().single().key)
                foreground.value = true
                val key = session.linkedDevices.value.single().key
                eventually("said removed") { links.problems.value == mapOf(key to SyncProblem.Removed) }
                // Its QR scanned again: the note goes once the linking is read, the page left.
                runBlocking { assertTrue(links.link(assertNotNull(computer.core.invite("Ordinateur", door.address)))) }
                eventually("linked again") { links.linking.value is Linking.Linked }
                links.dismiss()
                eventually("no longer said removed") { links.problems.value.isEmpty() }
            }
        } finally {
            scope.cancel()
        }
    }

    // The app of the phone as it runs, its session, its syncs and its devices over the real core: linked by the QR, then
    // synchronised by the key alone, wherever the computer is found.
    @Test
    fun thePhoneFindsTheComputerWhereverItIsAndSynchronisesOnItsOwn() {
        val (computer, stranger) = device("computer") to device("stranger")
        val session = CoreSession(RustCore(), File(folder, "phone").path, key = { ByteArray(KEY_BYTES) { 9 } })
        val dialer = Loopback()
        val found = MutableStateFlow(emptySet<Announcement>())
        val foreground = MutableStateFlow(false)
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val links = CoreDeviceLinks(session, dialer, scope, syncs = CoreSyncs(session, dialer, { found }, foreground, scope))
            val first = Door(computer.core).use { door ->
                runBlocking { assertTrue(links.link(assertNotNull(computer.core.invite("Ordinateur", door.address)))) }
                eventually("linked") { links.linking.value is Linking.Linked }
                eventually("the address of the QR is kept") { session.linkedDevices.value.singleOrNull()?.address == door.address }
                assertEquals(null, computer.core.apply("""{"type":"settings","keepAudio":"week"}"""))
                foreground.value = true
                eventually("synchronised by the key alone") { session.keepAudio.value == KeepAudio.Week }
                foreground.value = false
                door.address
            }
            // On another Wi-Fi: nothing answers where it was reached, and it is announced behind a stranger's computer.
            Door(stranger.core).use { strangers ->
                Door(computer.core).use { moved ->
                    assertEquals(null, computer.core.apply("""{"type":"settings","keepAudio":"day"}"""))
                    dialer.dialed.clear()
                    found.value = linkedSetOf(Announcement("door-x", strangers.address), Announcement("door-c", moved.address))
                    foreground.value = true
                    eventually("found where it is announced") { session.keepAudio.value == KeepAudio.Day }
                    eventually("the new address is kept") { session.linkedDevices.value.single().address == moved.address }
                    val dialed = dialer.dialed.toList()
                    assertTrue(dialed.indexOf(strangers.address) in 0..<dialed.indexOf(moved.address), "$dialed")
                    assertTrue(dialed.all { it in setOf(first, strangers.address, moved.address) }, "$dialed")
                    assertEquals(emptyList(), stranger.devices.get(), "the stranger learnt nothing")
                }
            }
        } finally {
            scope.cancel()
        }
    }
}

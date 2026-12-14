package com.example.notitia.bridge

import com.example.notitia.bridge.CoreEvent.Recorder.Phase
import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.SyncProblem
import com.example.notitia.meeting.meeting
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.onCompletion
import kotlinx.coroutines.flow.onStart

private const val COMPUTER = "computer-key"
private const val LAPTOP = "laptop-key"
private const val TABLET = "tablet-key"
private const val HOME = "192.168.1.20:4242"
private const val MOVED = "192.168.1.30:4242"
private const val STRANGER = "192.168.1.40:4242"
private val REFUSALS = setOf("newer", "older", "forgotten", "unknown", "locked")

private fun address(vararg numbers: Int) = ByteArray(4) { numbers[it].toByte() }

private val wifi = listOf(Subnet(address(192, 168, 1, 7), 24))
private val carrier = listOf(Subnet(address(10, 64, 3, 9), 8))

// synced: this phone synced with it before, so its silence can be said.
private fun device(key: String, address: String? = null, synced: Boolean = false) =
    LinkedDevice(key, "$key-id", key, syncedAt = fakeStart.takeIf { synced }, address = address)

// A clock the test moves, and the waits it ends as it goes.
private class FakeTime {
    var now = Duration.ZERO
        private set
    private val waiting = mutableListOf<Pair<Duration, CompletableDeferred<Unit>>>()

    suspend fun wait(duration: Duration) {
        if (duration <= Duration.ZERO) return
        val done = CompletableDeferred<Unit>()
        val waits = now + duration to done
        waiting += waits
        try {
            done.await()
        } finally {
            waiting -= waits
        }
    }

    fun advance(by: Duration) {
        now += by
        waiting.filter { it.first <= now }.forEach { it.second.complete(Unit) }
    }
}

// The Wi-Fi: what answers at each address. A door says the key of the device behind it, or why it refuses this one:
// "newer" or "older" by its header, "forgotten", "unknown" or "locked" once the keys are proved.
private class Network(doors: Map<String, String>) : LinkDialer {
    val doors = doors.toMutableMap()
    val dialed = mutableListOf<String>()
    var permitted = true
    var networks = wifi
    var onConnect: (String) -> Unit = {}

    override val deviceName = "Pixel 9"

    override val allowed: Boolean
        get() = permitted

    override fun connect(address: String): LinkSocket? {
        dialed += address
        onConnect(address)
        return doors[address]?.let { FakeSocket(it) }
    }

    override fun subnets() = networks
}

// Finds only what the test announces while it searches: a search that starts again finds nothing until it does, as on
// a phone, where the search takes longer than the first synchronisation of an opening.
private class FakeFinder : LinkFinder {
    private val found = MutableSharedFlow<Set<Announcement>>(extraBufferCapacity = 16)
    var searches = 0
        private set
    var searching = false
        private set

    fun announce(doors: Set<Announcement>) = check(found.tryEmit(doors))

    override fun announced(): Flow<Set<Announcement>> =
        found.onStart { searches++; searching = true }.onCompletion { searching = false }
}

// A core linked to devices, whose connection to a key syncs only at that key's door: elsewhere it is cut before the
// keys are proved, as the real one is by a door that cannot read it.
private class SyncingCore(private var devices: List<LinkedDevice>) : FakeCore(meeting("recorded-1")) {
    var documents: (String) -> Int = { 0 }
    var onReceived: (String) -> Unit = {}

    override fun open(directory: String, key: ByteArray?, listener: CoreListener): CoreFailure? =
        super.open(directory, key, listener).also { tell(CoreEvent.Devices(devices)) }

    // As the core keeps it, and tells it back with the devices.
    override fun apply(request: String): CoreFailure? = super.apply(request).also {
        val reached = CoreJson.decodeFromString<CoreRequest>(request) as? Reached ?: return@also
        devices = devices.map { if (it.key == reached.key) it.copy(address = reached.address) else it }
        tell(CoreEvent.Devices(devices))
    }

    override fun dial(key: String): CoreConnection = object : CoreConnection {
        override fun receive(bytes: ByteArray): CoreTurn = when (val door = bytes.decodeToString()) {
            "" -> turn("hello")
            key -> {
                onReceived(key)
                turn(end = """{"type":"synced","peer":"$key","documents":${documents(key)},"audios":0}""")
            }
            in REFUSALS -> turn(end = """{"type":"refused","why":"$door"}""")
            else -> turn(end = """{"type":"cut","opened":false}""")
        }

        override fun closed() = turn(end = CUT)
    }

    fun reached() = applied.filterIsInstance<Reached>()
}

private class Syncs(devices: List<LinkedDevice>, doors: Map<String, String>) {
    private val dispatcher = ManualDispatcher()
    private val sockets = ManualDispatcher()
    val core = SyncingCore(devices)
    val session = CoreSession(core, "meetings", key = { ByteArray(32) }, calls = Dispatchers.Unconfined, connections = Dispatchers.Unconfined)
    val network = Network(doors)
    val finder = FakeFinder()
    val foreground = MutableStateFlow(false)
    private val time = FakeTime()
    val syncs = CoreSyncs(
        session,
        network,
        finder,
        foreground,
        CoroutineScope(dispatcher),
        // As on a phone, where the socket has a thread of its own: what comes while a connection runs is read meanwhile.
        io = sockets,
        clock = time::now,
        wait = time::wait,
    )
    val dialed get() = network.dialed

    init {
        settle()
    }

    fun open() = run { foreground.value = true }

    fun close() = run { foreground.value = false }

    fun advance(by: Duration) = run { time.advance(by) }

    fun change() = run(::edit)

    // Without running what follows: from inside a connection, which runs already.
    fun edit() = session.send(Change.Edit("recorded-1", MeetingEdit.Rename("Revue ${time.now}")))

    fun announce(vararg announcements: Announcement) = run { finder.announce(announcements.toSet()) }

    // Then everything that follows from it.
    fun run(step: () -> Unit = {}) {
        step()
        settle()
    }

    // Synchronisations that never stop fail the test rather than hang it.
    private fun settle() {
        var rounds = 0
        while (dispatcher.runAll() or sockets.runAll()) check(++rounds < 1_000) { "synchronisations that never stop" }
    }

    // How many syncs were made since the last call, by how many times the computer was dialled.
    private var counted = 0

    fun newSyncs(address: String = HOME): Int {
        val now = dialed.count { it == address }
        return (now - counted).also { counted = now }
    }
}

class CoreSyncsTest {

    @Test
    fun theOpeningSynchronisesWhereTheComputerWasReachedThenEveryMinute() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to COMPUTER))
        syncs.open()
        assertEquals(1, syncs.newSyncs())
        assertEquals(emptyList(), syncs.core.reached(), "the same address is not told again")
        syncs.advance(59.seconds)
        assertEquals(0, syncs.newSyncs())
        syncs.advance(1.seconds)
        assertEquals(1, syncs.newSyncs())
        assertEquals(null, syncs.syncs.syncing.value)
    }

    @Test
    fun nothingIsDialledNorSearchedInTheBackgroundAndTheReturnSynchronises() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to COMPUTER))
        syncs.change()
        syncs.advance(5.minutes)
        assertEquals(emptyList(), syncs.dialed)
        assertEquals(0, syncs.finder.searches)
        syncs.open()
        assertEquals(1, syncs.newSyncs())
        assertEquals(true, syncs.finder.searching)
        syncs.close()
        assertEquals(false, syncs.finder.searching)
        syncs.change()
        syncs.advance(5.minutes)
        assertEquals(0, syncs.newSyncs())
    }

    // The connection under way ends on its own: only the next one does not start.
    @Test
    fun leavingTheForegroundDuringASynchronisationStartsNoOtherConnection() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME), device(LAPTOP, MOVED)), mapOf(HOME to COMPUTER, MOVED to LAPTOP))
        val synced = mutableListOf<String>()
        syncs.core.onReceived = { synced += it }
        syncs.network.onConnect = { syncs.foreground.value = false }
        syncs.open()
        assertEquals(listOf(HOME), syncs.dialed)
        assertEquals(listOf(COMPUTER), synced)
    }

    @Test
    fun theDeviceASynchronisationIsCarriedWithIsShownWhileItIs() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to COMPUTER))
        val shown = mutableListOf<String?>()
        syncs.core.onReceived = { shown += syncs.syncs.syncing.value }
        syncs.open()
        assertEquals(listOf<String?>(COMPUTER), shown)
        assertEquals(null, syncs.syncs.syncing.value)
    }

    // Each sync brings something, as from a computer whose user never stops typing: two per moment, never a line.
    @Test
    fun aSynchronisationThatReceivesAsksForOneMoreWhichNeverAsksForAnother() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to COMPUTER))
        syncs.core.documents = { 1 }
        syncs.open()
        assertEquals(2, syncs.newSyncs())
        syncs.advance(5.seconds)
        assertEquals(0, syncs.newSyncs())
        syncs.advance(55.seconds)
        assertEquals(2, syncs.newSyncs())
    }

    // What a synchronisation writes here is its own: it never starts the five seconds of a change made here.
    @Test
    fun whatASynchronisationReceivesIsNoChangeMadeHere() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to COMPUTER))
        var sent = 1
        syncs.core.documents = { sent.also { sent = 0 } }
        syncs.core.onReceived = { syncs.core.tell(CoreEvent.Changed(meeting("recorded-1"), at = 0)) }
        syncs.open()
        assertEquals(2, syncs.newSyncs(), "the one that received, and the one after it")
        syncs.advance(5.seconds)
        assertEquals(0, syncs.newSyncs())
        syncs.core.onReceived = {}
        syncs.advance(10.seconds)
        syncs.change()
        syncs.advance(4.seconds)
        assertEquals(0, syncs.newSyncs())
        syncs.advance(1.seconds)
        assertEquals(1, syncs.newSyncs(), "five seconds after the change made here")
    }

    @Test
    fun aChangeMadeHereDuringASynchronisationGoesInTheOneAfterIt() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to COMPUTER))
        syncs.network.onConnect = { syncs.edit() }
        syncs.open()
        assertEquals(2, syncs.newSyncs())
        syncs.network.onConnect = {}
        syncs.advance(5.seconds)
        assertEquals(0, syncs.newSyncs(), "the one after carried it")
    }

    @Test
    fun aBurstOfChangesGivesOneSynchronisationFiveSecondsAfterTheLast() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to COMPUTER))
        syncs.open()
        syncs.newSyncs()
        syncs.change()
        syncs.advance(3.seconds)
        syncs.change()
        syncs.advance(4.seconds)
        assertEquals(0, syncs.newSyncs())
        syncs.advance(1.seconds)
        assertEquals(1, syncs.newSyncs())
    }

    @Test
    fun theEndOfARecordingSynchronises() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to COMPUTER))
        syncs.open()
        syncs.newSyncs()
        syncs.run { syncs.core.tell(CoreEvent.Recorder(Phase.Recording, startedAt = fakeStart, meeting = "recorded-2")) }
        syncs.run { syncs.core.tell(CoreEvent.Changed(meeting("recorded-2"), at = 0)) }
        syncs.advance(10.seconds)
        assertEquals(0, syncs.newSyncs(), "the meeting recorded is not the link's until it stops")
        syncs.run { syncs.core.tell(CoreEvent.Recorder(Phase.Idle)) }
        assertEquals(1, syncs.newSyncs())
    }

    @Test
    fun aDeviceThatComesOnTheNetworkSynchronisesAndOneSeenAlreadyDoesNot() {
        val syncs = Syncs(listOf(device(COMPUTER)), mapOf(HOME to COMPUTER))
        syncs.open()
        assertEquals(emptyList(), syncs.dialed, "nowhere to go yet")
        syncs.announce(Announcement("door-1", HOME))
        assertEquals(1, syncs.newSyncs())
        assertEquals(listOf(Reached(COMPUTER, HOME)), syncs.core.reached())
        syncs.announce()
        syncs.announce(Announcement("door-1", HOME))
        assertEquals(0, syncs.newSyncs())
        syncs.close()
        syncs.open()
        syncs.announce(Announcement("door-1", HOME))
        assertEquals(1, syncs.newSyncs(), "the return, and no second one for the door found after it")
        // Notitia quit on the computer, then opened after the phone: its door draws a new name.
        syncs.network.doors -= HOME
        syncs.advance(1.minutes)
        assertEquals(1, syncs.newSyncs(), "nothing answers")
        syncs.network.doors[HOME] = COMPUTER
        syncs.announce(Announcement("door-2", HOME))
        assertEquals(1, syncs.newSyncs(), "at once, not at the next minute")
    }

    @Test
    fun aDoorFoundRightAfterTheSynchronisationThatReachedItGivesNoOther() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to COMPUTER))
        syncs.open()
        syncs.announce(Announcement("door-c", HOME))
        assertEquals(1, syncs.newSyncs())
    }

    // The computer went to another Wi-Fi, and the laptop now has its address: each finds its own door, and keeps it.
    @Test
    fun aDoorThatIsAnotherDevicesIsLeftForTheNextAddressAndStaysForTheOthers() {
        val syncs = Syncs(listOf(device(LAPTOP), device(COMPUTER, HOME)), mapOf(HOME to LAPTOP, MOVED to COMPUTER))
        syncs.open()
        assertEquals(listOf(HOME), syncs.dialed)
        syncs.announce(Announcement("door-l", HOME), Announcement("door-c", MOVED))
        assertEquals(listOf(HOME, HOME, MOVED, HOME), syncs.dialed, "the device reached before first, then the others")
        assertEquals(listOf(Reached(COMPUTER, MOVED), Reached(LAPTOP, HOME)), syncs.core.reached())
        syncs.advance(1.minutes)
        assertEquals(listOf(HOME, MOVED), syncs.dialed.drop(4), "each where it was reached, in the order of the core")
    }

    @Test
    fun anAddressThatStaysSilentIsNotDialledAgainDuringTheSynchronisation() {
        val syncs = Syncs(listOf(device(COMPUTER, STRANGER), device(LAPTOP)), mapOf(HOME to LAPTOP))
        syncs.open()
        syncs.announce(Announcement("door-l", HOME), Announcement("gone", STRANGER))
        assertEquals(listOf(STRANGER, STRANGER, HOME, HOME), syncs.dialed)
    }

    // Found while the opening's synchronisation runs, as the search goes slower: one more only for a door it missed.
    @Test
    fun aDoorFoundDuringASynchronisationGivesOneMoreOnlyIfItWasMissed() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to COMPUTER, MOVED to LAPTOP))
        syncs.network.onConnect = { syncs.finder.announce(setOf(Announcement("door-c", HOME))) }
        syncs.open()
        assertEquals(1, syncs.newSyncs(), "it reached that door")
        syncs.network.onConnect = { syncs.finder.announce(setOf(Announcement("door-c", HOME), Announcement("door-l", MOVED))) }
        syncs.advance(1.minutes)
        assertEquals(2, syncs.newSyncs(), "the laptop's door, which it did not reach")
    }

    // Another phone of the user listed, which never listens, and a stranger's computer on the same Wi-Fi: the stranger's
    // door is knocked on once, then left alone.
    @Test
    fun aDoorThatRefusedAKeyIsNotKnockedOnWithItEveryMinute() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME), device(TABLET)), mapOf(HOME to COMPUTER, STRANGER to "stranger-key"))
        syncs.open()
        syncs.announce(Announcement("door-c", HOME), Announcement("door-x", STRANGER))
        assertEquals(listOf(HOME, HOME, STRANGER), syncs.dialed)
        syncs.advance(1.minutes)
        assertEquals(listOf(HOME), syncs.dialed.drop(3))
    }

    @Test
    fun aDoorThatRefusedIsKnockedOnAgainOnceGoneOnReturnAndAfterTenMinutes() {
        val stranger = Announcement("door-x", STRANGER)
        val syncs = Syncs(listOf(device(TABLET)), mapOf(STRANGER to "stranger-key"))
        syncs.open()
        syncs.announce(stranger)
        assertEquals(1, syncs.newSyncs(STRANGER))
        syncs.announce()
        syncs.announce(stranger)
        syncs.advance(1.minutes)
        assertEquals(1, syncs.newSyncs(STRANGER), "gone and back")
        syncs.close()
        syncs.open()
        syncs.announce(stranger)
        syncs.advance(1.minutes)
        assertEquals(1, syncs.newSyncs(STRANGER), "the return")
        syncs.advance(9.minutes)
        assertEquals(0, syncs.newSyncs(STRANGER))
        syncs.advance(1.minutes)
        assertEquals(1, syncs.newSyncs(STRANGER), "ten minutes")
    }

    @Test
    fun whereTheDeviceWasReachedIsNeverLeftForARefusal() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to "newer"))
        syncs.open()
        syncs.announce(Announcement("door-c", HOME))
        assertEquals(2, syncs.newSyncs())
        syncs.advance(1.minutes)
        assertEquals(1, syncs.newSyncs())
    }

    // On the carrier's network, or another Wi-Fi: no packet goes to an address of this one, unless it is announced here.
    @Test
    fun whereTheDeviceWasReachedIsDialledOnlyOnItsOwnNetwork() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to COMPUTER))
        syncs.network.networks = carrier
        syncs.open()
        assertEquals(emptyList(), syncs.dialed)
        syncs.announce(Announcement("door-c", HOME))
        assertEquals(1, syncs.newSyncs())
    }

    @Test
    fun withTheLocalNetworkRefusedNothingIsDialledNorSearchedUntilItIsGiven() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to COMPUTER))
        syncs.network.permitted = false
        syncs.open()
        syncs.advance(30.seconds)
        assertEquals(emptyList(), syncs.dialed)
        assertEquals(0, syncs.finder.searches)
        syncs.network.permitted = true
        syncs.advance(30.seconds)
        assertEquals(1, syncs.newSyncs())
        assertEquals(1, syncs.finder.searches)
    }

    @Test
    fun aDialerThatThrowsEndsTheSynchronisationAndTheNextOneTriesAgain() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to COMPUTER))
        syncs.network.onConnect = { error("no network") }
        syncs.open()
        assertEquals(1, syncs.newSyncs())
        syncs.network.onConnect = {}
        syncs.advance(1.minutes)
        assertEquals(1, syncs.newSyncs())
    }

    // The search finds a computer that moved a few seconds after the opening's synchronisation missed it: one missed
    // synchronisation says nothing, two do. Never of a device this phone never synced with, which may never listen.
    @Test
    fun aDeviceIsSaidUnreachableAfterTwoSynchronisationsMissedItAndNoLongerOnceItAnswers() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME, synced = true), device(TABLET, MOVED)), emptyMap())
        syncs.open()
        assertEquals(emptyMap(), syncs.syncs.problems.value)
        syncs.advance(1.minutes)
        assertEquals(mapOf(COMPUTER to SyncProblem.Unreachable), syncs.syncs.problems.value)
        syncs.network.doors[HOME] = COMPUTER
        syncs.advance(1.minutes)
        assertEquals(emptyMap(), syncs.syncs.problems.value)
    }

    // Another Wi-Fi, maybe: what was missed before says nothing of it, and the count starts again.
    @Test
    fun theSilenceIsForgottenOnReturnToTheForeground() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME, synced = true)), emptyMap())
        syncs.open()
        syncs.advance(1.minutes)
        syncs.close()
        assertEquals(mapOf(COMPUTER to SyncProblem.Unreachable), syncs.syncs.problems.value, "kept while away")
        syncs.open()
        assertEquals(emptyMap(), syncs.syncs.problems.value)
    }

    // On the carrier's network, its last address is not tried, and nothing announces it: missed all the same.
    @Test
    fun aDeviceWithNoAddressToTryIsMissed() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME, synced = true)), mapOf(HOME to COMPUTER))
        syncs.network.networks = carrier
        syncs.open()
        syncs.advance(1.minutes)
        assertEquals(emptyList(), syncs.dialed)
        assertEquals(mapOf(COMPUTER to SyncProblem.Unreachable), syncs.syncs.problems.value)
    }

    @Test
    fun aRefusalOfTheDeviceIsSaidAtOnce() {
        for ((door, problem) in listOf(
            "forgotten" to SyncProblem.Removed,
            "unknown" to SyncProblem.NotRecognised,
            "locked" to SyncProblem.Locked,
            "newer" to SyncProblem.ThisAppOutdated,
            "older" to SyncProblem.OtherAppOutdated,
        )) {
            val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(HOME to door))
            syncs.open()
            assertEquals(mapOf(COMPUTER to problem), syncs.syncs.problems.value, door)
        }
    }

    // A computer that removed its last device closes its door: its silence then does not hide what it said, nor does
    // a return to the foreground. Its next answer does.
    @Test
    fun aRefusalStaysThroughTheSilenceThatFollowsItUntilTheDeviceAnswers() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME, synced = true)), mapOf(HOME to "forgotten"))
        syncs.open()
        syncs.network.doors.remove(HOME)
        syncs.advance(2.minutes)
        syncs.close()
        syncs.open()
        assertEquals(mapOf(COMPUTER to SyncProblem.Removed), syncs.syncs.problems.value)
        syncs.network.doors[HOME] = COMPUTER
        syncs.advance(1.minutes)
        assertEquals(emptyMap(), syncs.syncs.problems.value)
    }

    // An announced door has no name: an app of another version behind one, in an office, is no linked device's.
    @Test
    fun anAppOfAnotherVersionIsTheDevicesOnlyAtItsOwnAddress() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME)), mapOf(STRANGER to "newer"))
        syncs.open()
        syncs.announce(Announcement("door-x", STRANGER))
        assertEquals(1, syncs.newSyncs(STRANGER))
        assertEquals(emptyMap(), syncs.syncs.problems.value)
    }

    @Test
    fun withTheLocalNetworkRefusedNoDeviceIsSaidUnreachable() {
        val syncs = Syncs(listOf(device(COMPUTER, HOME, synced = true)), emptyMap())
        syncs.network.permitted = false
        syncs.open()
        syncs.advance(3.minutes)
        assertEquals(emptyMap(), syncs.syncs.problems.value)
    }

    @Test
    fun theAddressesOfADeviceComeInTheOrderMostLikelyToAnswer() {
        val home = Announcement("door-c", HOME)
        val moved = Announcement("door-m", MOVED)
        assertEquals(listOf(HOME), candidates(HOME, emptyList(), emptySet(), emptySet(), wifi))
        assertEquals(listOf(MOVED, HOME), candidates(HOME, listOf(moved), setOf(moved), emptySet(), wifi), "it may have moved")
        assertEquals(listOf(HOME, MOVED), candidates(HOME, listOf(home, moved), setOf(home, moved), emptySet(), wifi))
        assertEquals(listOf(MOVED), candidates(null, listOf(moved, Announcement("door-n", MOVED)), setOf(moved), emptySet(), wifi))
        assertEquals(listOf(MOVED), candidates(HOME, listOf(moved), setOf(moved), setOf(HOME), wifi), "silent, or another's")
        assertEquals(emptyList(), candidates(null, listOf(moved), setOf(moved), setOf(MOVED), wifi))
        assertEquals(listOf(MOVED), candidates(HOME, listOf(moved), setOf(moved), emptySet(), carrier), "off its network")
        assertEquals(listOf(HOME), candidates(HOME, emptyList(), setOf(home), emptySet(), carrier), "announced here, refused or not")
        assertEquals(emptyList(), candidates("computer.local:4242", emptyList(), emptySet(), emptySet(), wifi))
    }

    @Test
    fun aSubnetHoldsTheAddressesOfItsNetworkOnly() {
        val home = checkNotNull(LinkAddress.read(HOME))
        assertEquals(true, Subnet(address(192, 168, 1, 7), 24).holds(home))
        assertEquals(false, Subnet(address(192, 168, 2, 7), 24).holds(home))
        assertEquals(true, Subnet(address(192, 168, 2, 7), 16).holds(home))
        assertEquals(false, Subnet(address(10, 0, 0, 1), 0).holds(home), "a default route is no network")
        assertEquals(false, Subnet(byteArrayOf(1, 2, 3), 24).holds(home), "no IPv4")
        assertEquals(listOf(192, 168, 1, 20), home.bytes().map { it.toInt() and 0xFF })
        assertEquals(4242, home.port)
    }
}

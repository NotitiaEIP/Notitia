package com.example.notitia.bridge

import com.example.notitia.meeting.KeepAudio
import com.example.notitia.meeting.LinkProblem
import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.Linking
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking

private const val QR = "notitia-qr"
private const val ADDRESS = "192.168.1.20:4242"
private val computer = LinkedDevice(key = "computer-key", device = "computer-1", name = "Ordinateur de Clément")

// A core that knows one QR, and links through the connection it is given: the devices it lists once linked.
private class LinkingCore(private val connection: CoreConnection = ScriptedConnection(turn("hello"), turn(end = SYNCED))) :
    FakeCore() {
    val joined = mutableListOf<String>()

    override fun scanned(text: String) = ADDRESS.takeIf { text == QR }

    override fun join(text: String, name: String): CoreConnection? {
        if (text != QR) return null
        joined += name
        tell(CoreEvent.Devices(listOf(computer)))
        return connection
    }
}

private class FakeDialer(private val socket: () -> LinkSocket? = { FakeSocket("answer") }) : LinkDialer {
    val dialed = mutableListOf<String>()

    override val deviceName = "Pixel 9"

    override val allowed = true

    override fun connect(address: String): LinkSocket? {
        dialed += address
        return socket()
    }

    override fun subnets() = emptyList<Subnet>()
}

class CoreDeviceLinksTest {

    // Unconfined makes each step at once, so the linking has ended when link returns, unless the test holds the scope.
    private fun links(
        core: NotitiaCore,
        dialer: LinkDialer?,
        scope: CoroutineDispatcher = Dispatchers.Unconfined,
    ): CoreDeviceLinks {
        val session = CoreSession(core, directory = "meetings", calls = Dispatchers.Unconfined, connections = Dispatchers.Unconfined)
        return CoreDeviceLinks(session, dialer, CoroutineScope(scope), io = Dispatchers.Unconfined)
    }

    @Test
    fun aQrOfNotitiaIsLinkedOnTheLocalNetworkAndShowsTheComputerOnceSynced() = runBlocking {
        val core = LinkingCore()
        val socket = FakeSocket("answer")
        val dialer = FakeDialer { socket }
        val links = links(core, dialer)
        assertTrue(links.link(QR))
        assertEquals(listOf(ADDRESS), dialer.dialed)
        assertEquals(listOf("Pixel 9"), core.joined)
        assertEquals(Linking.Linked(computer), links.linking.value)
        assertEquals(listOf(computer), links.devices.value)
        assertTrue(socket.closed)
        assertEquals(listOf<CoreRequest>(Reached("computer-key", ADDRESS)), core.applied, "the first sync without a QR goes there")
    }

    @Test
    fun aLinkingThatFailsKeepsNoAddress() = runBlocking {
        val core = LinkingCore(ScriptedConnection(turn("hello"), turn(end = CUT)))
        val links = links(core, FakeDialer())
        assertTrue(links.link(QR))
        assertEquals(Linking.Failed(LinkProblem.Cut), links.linking.value)
        assertEquals(emptyList(), core.applied)
    }

    @Test
    fun aTextThatIsNoQrOfNotitiaStartsNothing() = runBlocking {
        val dialer = FakeDialer()
        val links = links(LinkingCore(), dialer)
        assertFalse(links.link("https://example.com"))
        assertEquals(Linking.Idle, links.linking.value)
        assertEquals(emptyList(), dialer.dialed)
    }

    @Test
    fun nothingAnsweringAtTheAddressIsUnreachableAndMakesNoConnection() = runBlocking {
        val core = LinkingCore()
        val links = links(core, FakeDialer { null })
        assertTrue(links.link(QR))
        assertEquals(Linking.Failed(LinkProblem.Unreachable), links.linking.value)
        assertEquals(emptyList(), core.joined)
    }

    @Test
    fun aSecondQrReadWhileOneLinksChangesNothing() = runBlocking {
        val scope = ManualDispatcher()
        val dialer = FakeDialer()
        val links = links(LinkingCore(), dialer, scope)
        assertTrue(links.link(QR))
        assertTrue(links.link(QR))
        assertEquals(Linking.Connecting, links.linking.value)
        scope.runAll()
        assertEquals(listOf(ADDRESS), dialer.dialed)
        assertEquals(Linking.Linked(computer), links.linking.value)
    }

    @Test
    fun anEndShownIsDismissedButALinkingUnderWayGoesOn() = runBlocking {
        val scope = ManualDispatcher()
        val links = links(LinkingCore(), FakeDialer { null }, scope)
        links.link(QR)
        links.dismiss()
        assertEquals(Linking.Connecting, links.linking.value)
        scope.runAll()
        assertEquals(Linking.Failed(LinkProblem.Unreachable), links.linking.value)
        links.dismiss()
        assertEquals(Linking.Idle, links.linking.value)
    }

    @Test
    fun aDialerThatThrowsFailsTheLinkingWithoutTakingTheAppDown() = runBlocking {
        val links = links(LinkingCore(), FakeDialer { error("no network") })
        assertTrue(links.link(QR))
        assertEquals(Linking.Failed(LinkProblem.Broken), links.linking.value)
    }

    @Test
    fun whereThisAppCannotReachAnotherDeviceNothingIsLinked() = runBlocking {
        val links = links(LinkingCore(), dialer = null)
        assertFalse(links.canLink)
        assertFalse(links.link(QR))
        assertEquals(Linking.Idle, links.linking.value)
    }

    @Test
    fun aDeviceForgottenIsSentToTheCoreByItsKey() {
        val core = LinkingCore()
        links(core, FakeDialer()).forget(computer)
        assertEquals(listOf<CoreRequest>(ForgetDevice("computer-key")), core.applied)
    }

    // The twin of RustLinkTest's on two real cores: a synchronisation can take minutes, audio included.
    @Test
    fun aChoiceMadeWhileAConnectionIsCarriedIsNotHeldBehindIt() {
        val core = LinkingCore()
        val connections = ManualDispatcher()
        val session = CoreSession(core, directory = "meetings", calls = Dispatchers.Unconfined, connections = connections)
        CoroutineScope(Dispatchers.Unconfined).launch { session.link(QR, "Pixel 9", FakeSocket("answer")) }
        session.send(Choice(keepAudio = KeepAudio.Day))
        assertEquals(listOf<CoreRequest>(Choice(KeepAudio.Day)), core.applied)
        assertTrue(connections.runAll())
    }

    @Test
    fun eachEndOfTheCoreIsShownAsTheUserCanActOnIt() {
        val devices = listOf(computer)
        fun refused(why: ConnectionEnd.Why) = ConnectionEnd.Refused(why).toLinking(devices)
        assertEquals(Linking.Linked(computer), ConnectionEnd.Synced("computer-key", 3, 1).toLinking(devices))
        assertEquals(Linking.Linked(null), ConnectionEnd.Synced("someone-else", 0, 0).toLinking(devices))
        assertEquals(Linking.Failed(LinkProblem.Cut), ConnectionEnd.Cut(opened = false).toLinking(devices))
        assertEquals(Linking.Failed(LinkProblem.Expired), refused(ConnectionEnd.Why.Expired))
        assertEquals(Linking.Failed(LinkProblem.ThisAppOutdated), refused(ConnectionEnd.Why.Newer))
        assertEquals(Linking.Failed(LinkProblem.OtherAppOutdated), refused(ConnectionEnd.Why.Older))
        assertEquals(Linking.Failed(LinkProblem.Removed), refused(ConnectionEnd.Why.Forgotten))
        assertEquals(Linking.Failed(LinkProblem.NotRecognised), refused(ConnectionEnd.Why.Unknown))
        assertEquals(Linking.Failed(LinkProblem.Locked), refused(ConnectionEnd.Why.Locked))
        assertEquals(Linking.Failed(LinkProblem.Broken), refused(ConnectionEnd.Why.Broken))
        assertEquals(Linking.Failed(LinkProblem.Broken), null.toLinking(devices))
    }
}

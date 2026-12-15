package com.example.notitia.bridge

import com.example.notitia.meeting.DeviceLinks
import com.example.notitia.meeting.LinkProblem
import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.Linking
import com.example.notitia.meeting.SyncProblem
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.getAndUpdate
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// This phone linked to a computer by the QR it shows: the core says if a text is one, then makes and ends the
// connection; this only opens the socket and tells the screens where it stands. One linking at a time, run in scope,
// which no screen holds: the first synchronisation goes on when the user leaves the page. The devices are the
// session's, as the core tells them. The syncs that follow are CoreSyncs', apart: a scan never waits for an audio.
internal class CoreDeviceLinks(
    private val session: CoreSession,
    // null where this app cannot reach another device yet.
    private val dialer: LinkDialer?,
    private val scope: CoroutineScope,
    // The socket blocks while it connects.
    private val io: CoroutineDispatcher = Dispatchers.IO,
    // Made by the caller from the same dialer: null when there is none.
    private val syncs: CoreSyncs? = null,
) : DeviceLinks {
    private val state = MutableStateFlow<Linking>(Linking.Idle)

    override val devices: StateFlow<List<LinkedDevice>> = session.linkedDevices

    override val linking: StateFlow<Linking> = state.asStateFlow()

    override val syncing: StateFlow<String?> = syncs?.syncing ?: MutableStateFlow(null)

    override val problems: StateFlow<Map<String, SyncProblem>> = syncs?.problems ?: MutableStateFlow(emptyMap())

    override val canLink = dialer != null

    override val asking: StateFlow<Set<String>> = syncs?.asking ?: MutableStateFlow(emptySet())

    override fun chooseSyncByHand(device: LinkedDevice, on: Boolean) = session.send(SyncByHand(device.key, on))

    override fun syncNow(device: LinkedDevice) {
        syncs?.syncNow(device.key)
    }

    override suspend fun link(text: String): Boolean {
        val dialer = dialer ?: return false
        val address = session.scanned(text) ?: return false
        if (state.getAndUpdate { Linking.Connecting } != Linking.Connecting) {
            scope.launch { state.value = linked(dialer, address, text) }
        }
        return true
    }

    override fun dismiss() {
        state.update { if (it == Linking.Connecting) it else Linking.Idle }
    }

    override fun forget(device: LinkedDevice) = session.send(ForgetDevice(device.key))

    // Never thrown out of the scope, which would take the app down: a dialer that throws fails the linking.
    private suspend fun linked(dialer: LinkDialer, address: String, text: String): Linking = try {
        val socket = withContext(io) { dialer.connect(address) }
        val end = socket?.let { session.link(text, dialer.deviceName, it) }
        when {
            socket == null -> Linking.Failed(LinkProblem.Unreachable)
            end == null -> Linking.Failed(LinkProblem.Broken)
            else -> readConnectionEnd(end).also { linked ->
                // The first synchronisation without a QR goes where this one went.
                if (linked is ConnectionEnd.Synced) session.send(Reached(linked.peer, address))
            }.toLinking(devices.value)
        }
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: Exception) {
        Linking.Failed(LinkProblem.Broken)
    }
}

// The core lists the device it linked before it ends the connection: a peer missing from the list is shown unnamed.
internal fun ConnectionEnd?.toLinking(devices: List<LinkedDevice>): Linking = when (this) {
    is ConnectionEnd.Synced -> Linking.Linked(devices.firstOrNull { it.key == peer })
    is ConnectionEnd.Cut -> Linking.Failed(LinkProblem.Cut)
    is ConnectionEnd.Refused -> Linking.Failed(
        when (why) {
            ConnectionEnd.Why.Expired -> LinkProblem.Expired
            ConnectionEnd.Why.Newer -> LinkProblem.ThisAppOutdated
            ConnectionEnd.Why.Older -> LinkProblem.OtherAppOutdated
            ConnectionEnd.Why.Forgotten -> LinkProblem.Removed
            ConnectionEnd.Why.Unknown -> LinkProblem.NotRecognised
            ConnectionEnd.Why.Locked -> LinkProblem.Locked
            ConnectionEnd.Why.Broken -> LinkProblem.Broken
        },
    )
    null -> Linking.Failed(LinkProblem.Broken)
}

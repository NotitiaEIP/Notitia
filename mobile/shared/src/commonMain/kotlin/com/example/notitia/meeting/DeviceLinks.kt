package com.example.notitia.meeting

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlin.time.Instant
import kotlinx.serialization.Serializable

// A device the user linked to this one, as the core names it in its devices event: key says which to call or forget,
// device is its id in the marks of a meeting, name what the user reads, syncedAt when it last synced with this one,
// address where this app reached it then, ip:port, and syncByHand whether this phone syncs with it only when asked.
@Serializable
data class LinkedDevice(
    val key: String,
    val device: String,
    val name: String,
    val syncedAt: Instant? = null,
    val address: String? = null,
    val syncByHand: Boolean = false,
)

// Where the linking of this phone to a computer stands, from the QR scanned to how it ended.
sealed interface Linking {
    data object Idle : Linking

    // The QR is read: this phone connects, the two prove their keys, then take their first synchronisation.
    data object Connecting : Linking

    // Both hold the same meetings now. device is null while the core has not listed it yet.
    data class Linked(val device: LinkedDevice?) : Linking

    data class Failed(val problem: LinkProblem) : Linking
}

// Why a linking failed, as the user can act on it.
enum class LinkProblem {
    // Nothing answered at the address of the QR: another Wi-Fi, a firewall, or the computer closed the code.
    Unreachable,

    // The code is past its 5 minutes, or already used: the computer shows a new one.
    Expired,

    // This app is older than the computer's, which is the one to keep: update this one.
    ThisAppOutdated,

    // The computer's app is older: update it.
    OtherAppOutdated,

    // The computer removed this phone, and this phone, linked to others, does not know the computer: a stranger's word
    // is not taken, so the two cannot link.
    Removed,

    // The computer does not know this phone: scan a new code.
    NotRecognised,

    // One of the two cannot link now: no key for the meetings, or a file of a newer app.
    Locked,

    // The connection closed before the end: what was received stays.
    Cut,

    // Ours, never the user's: a fault of the core or of this app.
    Broken,
}

// What keeps this phone from syncing with a linked device, as the user can act on it.
enum class SyncProblem {
    // Nothing of it answered, twice in a row: off, on another Wi-Fi, or kept apart by this one.
    Unreachable,

    // Its app is newer than this one: update this one.
    ThisAppOutdated,

    // Its app is older: update it.
    OtherAppOutdated,

    // It removed this phone: its QR, scanned again, links the two anew.
    Removed,

    // It no longer knows this phone, its list of devices lost: the same.
    NotRecognised,

    // One of the two cannot sync now: no key for the meetings, or a file of a newer app.
    Locked,
}

// What the screens know of the devices linked to this one, which the Rust core keeps for every app.
interface DeviceLinks {
    // As the core tells them: empty until it has, and while it cannot read the list.
    val devices: StateFlow<List<LinkedDevice>>

    val linking: StateFlow<Linking>

    // The key of the device a synchronisation is carried with, while it is: this app syncs on its own in the foreground.
    val syncing: StateFlow<String?>

    // By the key of the device, what keeps the synchronisations from it, until it answers: a silence is forgotten at
    // each return to the foreground.
    val problems: StateFlow<Map<String, SyncProblem>>

    // false where this app cannot link yet: the iPhone (T-128), a preview.
    val canLink: Boolean

    // The keys of the devices the user asked to sync with, while it runs: what it finds shows once it ends, 30 s at most
    // after the touch unless a synchronisation still carries.
    val asking: StateFlow<Set<String>>

    // On this phone only, kept by the core and told back with the device.
    fun chooseSyncByHand(device: LinkedDevice, on: Boolean)

    // One synchronisation now with a device synced by hand.
    fun syncNow(device: LinkedDevice)

    // The text of a QR the camera read. false for one that is no QR of Notitia: nothing starts, and the camera goes on
    // looking. true once the linking runs, on its own: leaving the screen does not stop it. A second QR while one
    // runs is taken and changes nothing.
    suspend fun link(text: String): Boolean

    // The end of a linking was shown: back to Idle. A linking under way goes on.
    fun dismiss()

    // For good, on every device after the next synchronisation.
    fun forget(device: LinkedDevice)
}

// For previews, which have no core: a computer already linked, kept in memory.
class PreviewDeviceLinks(
    linked: List<LinkedDevice> = listOf(LinkedDevice(key = "preview", device = "computer-1", name = "MacBook de Clément")),
    state: Linking = Linking.Idle,
    syncingWith: String? = null,
    troubles: Map<String, SyncProblem> = emptyMap(),
) : DeviceLinks {
    private val held = MutableStateFlow(linked)
    private val shown = MutableStateFlow(state)

    override val devices: StateFlow<List<LinkedDevice>> = held.asStateFlow()

    override val linking: StateFlow<Linking> = shown.asStateFlow()

    override val syncing: StateFlow<String?> = MutableStateFlow(syncingWith).asStateFlow()

    override val problems: StateFlow<Map<String, SyncProblem>> = MutableStateFlow(troubles).asStateFlow()

    override val canLink = true

    override val asking: StateFlow<Set<String>> = MutableStateFlow(emptySet<String>()).asStateFlow()

    override fun chooseSyncByHand(device: LinkedDevice, on: Boolean) {
        held.value = held.value.map { if (it.key == device.key) it.copy(syncByHand = on) else it }
    }

    override fun syncNow(device: LinkedDevice) = Unit

    override suspend fun link(text: String) = false

    override fun dismiss() {
        if (shown.value != Linking.Connecting) shown.value = Linking.Idle
    }

    override fun forget(device: LinkedDevice) {
        held.value -= device
    }
}

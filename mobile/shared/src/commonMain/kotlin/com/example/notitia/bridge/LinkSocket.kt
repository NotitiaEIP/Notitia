package com.example.notitia.bridge

import kotlinx.coroutines.flow.Flow

// A socket to another device of the user, driven from the one thread of its connection. It never throws, so the loop
// always reaches an end the core reads: a socket that failed, was closed or stayed quiet reads -1 and writes false.
// The quiet is the platform's to keep, as the computer's own socket does (rule 35): a read with nothing for 30
// seconds, or a write that cannot go out for as long, fails.
interface LinkSocket {
    // Bytes read into buffer, at least one, or -1.
    fun read(buffer: ByteArray): Int

    // Every byte written, or false.
    fun write(bytes: ByteArray): Boolean

    // Shuts the output, so the last bytes written reach the other side before it ends, then closes. From any thread,
    // and more than once: a read or a write blocked on another thread returns at once.
    fun close()
}

// How this device reaches another on the local network, and the name the other shows for it.
interface LinkDialer {
    val deviceName: String

    // Whether the system lets this app reach the local network now: Android 17 asks the user. Read again at each use.
    val allowed: Boolean

    // To an address, ip:port, of a QR (NotitiaCore.scanned), an announcement, or where a device was reached before.
    // Blocks; null when nothing answered in time.
    fun connect(address: String): LinkSocket?

    // The IPv4 networks this device is on now: an address remembered is dialled only on its own network, never through
    // a carrier's (docs/adr/0020-lien-entre-appareils.md, rule 37). Blocks a little.
    fun subnets(): List<Subnet>
}

// A device of the user announced on the local network (DNS-SD _notitia._tcp): the name its door draws each time it
// opens, and where it listens, ip:port.
data class Announcement(val name: String, val address: String)

// How this device finds the user's others on the local network.
fun interface LinkFinder {
    // Every announcement resolved, as they come and go, for as long as it is collected: the search stops with the
    // collection.
    fun announced(): Flow<Set<Announcement>>
}

// One read: the largest frame of the core and its length (rule 26).
private const val READ_BYTES = 65_537

// The loop of an app, written once (rule 35), the twin of the computer's in desktop/host/src/link.rs: what the core
// gives is written, what the socket gives is handed to the core, until the core says the end, which it returns
// (core/tests/fixtures/bridge/connection.json). Blocks its thread for the life of the connection, and closes the
// socket on the way out. A failure of either side ends in closed(): the core lets go of the connection only at an end.
internal fun carry(connection: CoreConnection, socket: LinkSocket): String = try {
    pump(connection, socket)
} catch (_: Exception) {
    ended(connection.closed())
} finally {
    socket.close()
}

private fun pump(connection: CoreConnection, socket: LinkSocket): String {
    val buffer = ByteArray(READ_BYTES)
    var turn = connection.receive(ByteArray(0))
    while (true) {
        if (turn.send.isNotEmpty() && !socket.write(turn.send)) return ended(connection.closed())
        turn.end?.let { return it }
        turn = if (turn.more) {
            connection.receive(ByteArray(0))
        } else {
            val read = socket.read(buffer)
            if (read <= 0) return ended(connection.closed())
            connection.receive(buffer.copyOf(read))
        }
    }
}

// The core ends every connection whose socket ended: one that would not is a fault of ours, which must not loop.
private fun ended(turn: CoreTurn): String = turn.end ?: CONNECTION_BROKEN

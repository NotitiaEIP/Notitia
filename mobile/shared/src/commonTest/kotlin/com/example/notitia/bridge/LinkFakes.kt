package com.example.notitia.bridge

internal const val SYNCED = """{"type":"synced","peer":"computer-key","documents":3,"audios":1}"""
internal const val CUT = """{"type":"cut","opened":true}"""

internal fun turn(send: String = "", more: Boolean = false, end: String? = null) =
    CoreTurn(send.encodeToByteArray(), more, end)

// A connection of the core that answers the turns it is given, in order, and keeps what the loop handed it. Its end
// when the socket ends is a cut, as the core's after the handshake.
internal class ScriptedConnection(vararg turns: CoreTurn, private val whenClosed: CoreTurn = turn(end = CUT)) : CoreConnection {
    private val turns = ArrayDeque(turns.toList())
    val received = mutableListOf<String>()
    var closed = 0
        private set

    override fun receive(bytes: ByteArray): CoreTurn {
        received += bytes.decodeToString()
        return turns.removeFirst()
    }

    override fun closed(): CoreTurn {
        closed++
        return whenClosed
    }
}

// A socket whose reads are given: a text, or null for one that ends, fails or stays quiet past its timeout.
internal class FakeSocket(vararg reads: String?, private val writes: Boolean = true) : LinkSocket {
    private val reads = ArrayDeque(reads.toList())
    val written = mutableListOf<String>()
    var closed = false
        private set

    override fun read(buffer: ByteArray): Int {
        val bytes = reads.removeFirstOrNull()?.encodeToByteArray() ?: return -1
        bytes.copyInto(buffer)
        return bytes.size
    }

    override fun write(bytes: ByteArray): Boolean {
        if (writes) written += bytes.decodeToString()
        return writes
    }

    override fun close() {
        closed = true
    }
}

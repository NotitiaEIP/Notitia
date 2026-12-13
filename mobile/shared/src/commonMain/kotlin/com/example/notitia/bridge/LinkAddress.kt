package com.example.notitia.bridge

// ip:port, the IPv4 another device gives in its QR (desktop/host/src/link.rs) or its announcement: read from its four
// numbers here, once for every platform, and never looked up, which would ask the network's resolver for a text that is
// no address.
internal class LinkAddress private constructor(val ip: Int, val port: Int) {
    // The four numbers, the first one first, as a socket takes them.
    fun bytes(): ByteArray = ByteArray(4) { (ip ushr (24 - 8 * it)).toByte() }

    companion object {
        fun read(address: String): LinkAddress? {
            val (host, port) = address.split(':').takeIf { it.size == 2 } ?: return null
            val numbers = host.split('.').map { part ->
                part.takeIf { it.length in 1..3 && it.all(Char::isDigit) }?.toInt()?.takeIf { it <= 255 } ?: return null
            }
            val number = port.takeIf { it.length in 1..5 && it.all(Char::isDigit) }?.toInt()?.takeIf { it in 1..65_535 }
            if (numbers.size != 4 || number == null) return null
            return LinkAddress(numbers.fold(0) { ip, part -> (ip shl 8) or part }, number)
        }
    }
}

// An IPv4 network this device is on: one of its own addresses, its four numbers in one, and the length of its prefix.
class Subnet(private val ip: Int, private val prefix: Int) {
    // The four numbers as a socket gives them, the first one first.
    constructor(address: ByteArray, prefix: Int) : this(
        if (address.size == 4) address.fold(0) { ip, byte -> (ip shl 8) or (byte.toInt() and 0xFF) } else 0,
        if (address.size == 4) prefix else 0,
    )

    internal fun holds(address: LinkAddress): Boolean {
        if (prefix !in 1..32) return false
        val mask = -1 shl (32 - prefix)
        return ip and mask == address.ip and mask
    }
}

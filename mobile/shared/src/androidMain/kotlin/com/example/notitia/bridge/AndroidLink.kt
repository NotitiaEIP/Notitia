package com.example.notitia.bridge

import android.content.Context
import android.os.Build
import android.provider.Settings
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit

// A computer on the same Wi-Fi answers within milliseconds: past this, the address is not reachable from here.
private const val CONNECT_MS = 10_000

// With nothing to read, or a write that cannot go out, for as long, the other device is gone (rule 35).
private const val QUIET_MS = 30_000

// The phone reaches the computer of a QR, on the local network: the bytes past the handshake are sealed by the core
// (product rule 1).
class AndroidLinkDialer(private val context: Context) : LinkDialer {
    // Read at each linking: the user may have renamed the phone meanwhile. Android names it from 7.1 only.
    override val deviceName: String
        get() {
            val named = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N_MR1) {
                Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)
            } else {
                null
            }
            return named?.takeIf { it.isNotBlank() } ?: Build.MODEL
        }

    override fun connect(address: String): LinkSocket? = connectLink(address)
}

internal fun connectLink(address: String, quietMs: Int = QUIET_MS): LinkSocket? {
    val at = socketAddress(address) ?: return null
    val socket = Socket()
    return try {
        socket.connect(at, CONNECT_MS)
        AndroidLinkSocket(socket, quietMs)
    } catch (_: Exception) {
        socket.close()
        null
    }
}

// ip:port, the IPv4 address the computer gives (desktop/host/src/link.rs). Built from its four numbers, never looked
// up: InetAddress.getByName would ask the network's resolver for a text that is no address.
internal fun socketAddress(address: String): InetSocketAddress? {
    val (host, port) = address.split(':').takeIf { it.size == 2 } ?: return null
    val bytes = host.split('.').map { part ->
        part.takeIf { it.length in 1..3 && it.all(Char::isDigit) }?.toInt()?.takeIf { it <= 255 } ?: return null
    }
    val number = port.takeIf { it.length in 1..5 && it.all(Char::isDigit) }?.toInt()?.takeIf { it in 1..65_535 }
    if (bytes.size != 4 || number == null) return null
    return InetSocketAddress(InetAddress.getByAddress(ByteArray(4) { bytes[it].toByte() }), number)
}

// Java's sockets keep no time for a write, which waits as long as TCP retries, a quarter of an hour, for a computer
// gone from the Wi-Fi: each write closes its socket past the quiet. Cancelled tasks leave the queue at once, so the
// thousands of writes of an audio keep none.
private val deadlines = ScheduledThreadPoolExecutor(1) { Thread(it, "link-deadlines").apply { isDaemon = true } }
    .apply { removeOnCancelPolicy = true }

// Throws while it is made, on a socket that is not connected: never once made.
internal class AndroidLinkSocket(private val socket: Socket, private val quietMs: Int = QUIET_MS) : LinkSocket {
    private val input = socket.getInputStream()
    private val output = socket.getOutputStream()

    init {
        socket.soTimeout = quietMs
        socket.tcpNoDelay = true
    }

    // A read past soTimeout throws SocketTimeoutException: the quiet.
    override fun read(buffer: ByteArray): Int = try {
        input.read(buffer)
    } catch (_: Exception) {
        -1
    }

    override fun write(bytes: ByteArray): Boolean {
        val deadline = deadlines.schedule(::close, quietMs.toLong(), TimeUnit.MILLISECONDS)
        return try {
            output.write(bytes)
            output.flush()
            true
        } catch (_: Exception) {
            false
        } finally {
            deadline.cancel(false)
        }
    }

    override fun close() {
        try {
            if (!socket.isClosed) socket.shutdownOutput()
        } catch (_: Exception) {
        }
        try {
            socket.close()
        } catch (_: Exception) {
        }
    }
}

package com.example.notitia.bridge

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import androidx.annotation.RequiresApi
import java.net.Inet4Address
import java.net.InetAddress
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged

// What a computer of the user announces while Notitia runs on it (desktop/host/src/link/announce.rs).
private const val SERVICE = "_notitia._tcp"

// The phone finds the user's computers on the Wi-Fi by DNS-SD, through the system's own daemon: no multicast lock and
// no permission but the local network's (Android 17). The search lasts as long as the flow is collected.
class AndroidLinkFinder(private val context: Context) : LinkFinder {
    override fun announced(): Flow<Set<Announcement>> = callbackFlow {
        val thread = Executors.newSingleThreadExecutor { Thread(it, "link-search").apply { isDaemon = true } }
        // The system may still call once the search has stopped: what it says then is dropped, never thrown back at it.
        val onSearch = Executor { block ->
            try {
                thread.execute(block)
            } catch (_: RejectedExecutionException) {
            }
        }
        val search = Search(context.getSystemService(NsdManager::class.java), onSearch, tell = { trySend(it) }, end = { close() })
        search.start()
        awaitClose {
            onSearch.execute {
                search.stop()
                thread.shutdown()
            }
        }
    }.conflate().distinctUntilChanged()
}

// Every callback of the system goes through onSearch, one thread: the only one that touches what is found, which so
// needs no lock.
private class Search(
    private val nsd: NsdManager,
    private val onSearch: Executor,
    private val tell: (Set<Announcement>) -> Unit,
    private val end: () -> Unit,
) {
    private val found = Announced(oneAtATime = Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private val following = mutableMapOf<String, NsdManager.ServiceInfoCallback>()

    private val discovery = object : NsdManager.DiscoveryListener {
        override fun onServiceFound(service: NsdServiceInfo) = onSearch.execute { resolve(found.found(service.serviceName)) }

        override fun onServiceLost(service: NsdServiceInfo) = onSearch.execute {
            following.remove(service.serviceName)?.let(::unfollow)
            found.lost(service.serviceName)
            tell(found.now)
        }

        // The search ends here: the last addresses alone, until the next return to the foreground.
        override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) = end()

        override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) = Unit

        override fun onDiscoveryStarted(serviceType: String) = Unit

        override fun onDiscoveryStopped(serviceType: String) = Unit
    }

    fun start() = nsd.discoverServices(SERVICE, NsdManager.PROTOCOL_DNS_SD, discovery)

    fun stop() {
        try {
            nsd.stopServiceDiscovery(discovery)
        } catch (_: IllegalArgumentException) {
            // It never started.
        }
        following.values.forEach(::unfollow)
        following.clear()
    }

    fun resolved(name: String, address: String?) {
        val next = found.resolved(name, address)
        tell(found.now)
        resolve(next)
    }

    private fun resolve(names: List<String>) {
        for (name in names) {
            val service = NsdServiceInfo().apply {
                serviceName = name
                serviceType = SERVICE
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                follow(name, service)
            } else {
                @Suppress("DEPRECATION")
                nsd.resolveService(service, Resolving(this, onSearch))
            }
        }
    }

    @RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private fun follow(name: String, service: NsdServiceInfo) {
        val callback = Following(name, this)
        try {
            nsd.registerServiceInfoCallback(service, onSearch, callback)
            following[name] = callback
        } catch (_: IllegalArgumentException) {
            // The system follows no more services: this one stays unresolved.
        }
    }

    // Only Android 14 and later follow any.
    private fun unfollow(callback: NsdManager.ServiceInfoCallback) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return
        try {
            nsd.unregisterServiceInfoCallback(callback)
        } catch (_: IllegalArgumentException) {
            // Its registration failed.
        }
    }
}

// From Android 14: the system follows each service, and says when its address changes, through the search's thread.
@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
private class Following(private val name: String, private val search: Search) : NsdManager.ServiceInfoCallback {
    override fun onServiceUpdated(service: NsdServiceInfo) = search.resolved(name, linkAddress(service.hostAddresses, service.port))

    override fun onServiceLost() = search.resolved(name, null)

    override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) = Unit

    override fun onServiceInfoCallbackUnregistered() = Unit
}

// Before Android 14: one resolution at a time, the others waiting their turn. The system calls on a thread of its own.
private class Resolving(private val search: Search, private val onSearch: Executor) : NsdManager.ResolveListener {
    override fun onServiceResolved(service: NsdServiceInfo) = onSearch.execute {
        @Suppress("DEPRECATION")
        search.resolved(service.serviceName, linkAddress(listOfNotNull(service.host), service.port))
    }

    override fun onResolveFailed(service: NsdServiceInfo, errorCode: Int) = onSearch.execute {
        search.resolved(service.serviceName, null)
    }
}

// The first IPv4 of a service, in numbers as a QR gives it: the computer announces no other (T-153).
internal fun linkAddress(addresses: List<InetAddress>, port: Int): String? = addresses
    .filterIsInstance<Inet4Address>()
    .firstNotNullOfOrNull { ip -> "${ip.hostAddress}:$port".takeIf { LinkAddress.read(it) != null } }

// What the search knows: each service found, by its name, and the address it resolved to. Before Android 14 the system
// resolves one service at a time: the others wait. Each change returns the names to resolve now.
internal class Announced(private val oneAtATime: Boolean) {
    private val found = LinkedHashMap<String, String?>()
    private val waiting = ArrayDeque<String>()
    private var resolving: String? = null

    val now: Set<Announcement>
        get() = found.mapNotNullTo(mutableSetOf()) { (name, address) -> address?.let { Announcement(name, it) } }

    // A service is found once for each network it is seen on: one name is one door.
    fun found(name: String): List<String> {
        if (name in found) return emptyList()
        found[name] = null
        if (!oneAtATime) return listOf(name)
        waiting.addLast(name)
        return next()
    }

    // A resolution under way still ends, and lets the next one go.
    fun lost(name: String) {
        found.remove(name)
        waiting.remove(name)
    }

    // address null: no IPv4, or the system could not resolve it.
    fun resolved(name: String, address: String?): List<String> {
        if (name in found) found[name] = address
        if (resolving != name) return emptyList()
        resolving = null
        return next()
    }

    private fun next(): List<String> {
        if (resolving != null) return emptyList()
        return listOfNotNull(waiting.removeFirstOrNull()?.also { resolving = it })
    }
}

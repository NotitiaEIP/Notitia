package com.example.notitia.bridge

import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.RecorderState
import com.example.notitia.meeting.SyncProblem
import kotlin.coroutines.cancellation.CancellationException
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// A door that would not take a key is tried again with it past this: a handshake the Wi-Fi cut hides no computer long.
private val REMEMBERED = 10.minutes

// The announcements this app has seen, so that one seen again is no moment: a few hundred bytes at most.
private const val MOST_SEEN = 64

// How long a synchronisation the user asked for may wait for its devices (rule 41): the search finds a computer that
// moved within seconds, and a last address that stays silent costs 10 s. Never closed while a synchronisation runs.
internal val ASKED = 30.seconds

// This phone synchronises on its own with the devices it is linked to, in the foreground (docs/adr/0020, rule 37):
// SyncPlan says when, this carries each synchronisation, one at a time. Every input goes through one coroutine, the
// only one that touches the plan and what is remembered between two synchronisations, so neither needs a lock. The user
// may sync by hand with a device instead (rule 41): a synchronisation then takes it only while they asked for it, and
// the plan stops while every device is synced by hand and none is asked for.
internal class CoreSyncs(
    private val session: CoreSession,
    private val dialer: LinkDialer,
    private val finder: LinkFinder,
    private val foreground: StateFlow<Boolean>,
    private val scope: CoroutineScope,
    // The socket blocks while it connects, and the networks of the phone are read from the system.
    private val io: CoroutineDispatcher = Dispatchers.IO,
    // A clock that never goes back: the plan only compares its times.
    private val clock: () -> Duration = TimeSource.Monotonic.markNow()::elapsedNow,
    private val wait: suspend (Duration) -> Unit = { delay(it) },
) {
    private sealed interface Input {
        data class Foreground(val now: Boolean) : Input

        // The user asked to sync with a device synced by hand.
        data class Asked(val key: String) : Input

        // The change counter of the session, as it was told.
        data class Changes(val count: Long) : Input

        data object Recorded : Input

        data class Announced(val now: Set<Announcement>) : Input

        data object Due : Input

        data class Ended(val pass: Pass) : Input

        data class Listed(val devices: List<LinkedDevice>) : Input
    }

    private val inputs = Channel<Input>(Channel.UNLIMITED)
    private val plan = SyncPlan()
    private val carrying = MutableStateFlow<String?>(null)
    private val troubled = MutableStateFlow(emptyMap<String, SyncProblem>())

    // What the plan and the search follow: the foreground, unless every device is synced by hand and none asked for.
    private val acting = MutableStateFlow(false)

    // The devices synced by hand the user asked for, while the window is open: read by a synchronisation as it goes.
    private val askedFor = MutableStateFlow(emptySet<String>())

    // Each live announcement, read by every synchronisation as it goes.
    private val announced = MutableStateFlow(emptySet<Announcement>())

    // What only the coroutine of the inputs touches.
    private val seen = LinkedHashSet<Announcement>()
    private val foundMeanwhile = mutableSetOf<Announcement>()
    private var lastAnswered = emptySet<String>()
    private val refused = mutableMapOf<Refusal, Duration>()
    private val troubles = SyncTroubles()
    private var running = false
    private var accounted = 0L
    private var timer: Job? = null
    private var timerAt: Duration? = null
    private var shown = false
    private var byHand = emptySet<String>()

    // When the window of the devices asked for stops waiting, while it is open.
    private var askedUntil: Duration? = null

    // The key of the device a connection is carried with, while it is.
    val syncing: StateFlow<String?> = carrying.asStateFlow()

    // Published once each synchronisation ended, as the devices change, and at each return to the foreground, which
    // forgets the silence.
    val problems: StateFlow<Map<String, SyncProblem>> = troubled.asStateFlow()

    // The devices the user asked to sync with, while the window is open: what was found is not told yet.
    val asking: StateFlow<Set<String>> = askedFor.asStateFlow()

    init {
        scope.launch {
            // Once the meetings are listed, the devices are, with the choice to sync by hand with each: the core tells
            // them as it opens.
            session.meetings.first { it != null }
            accounted = session.changes.value
            follow()
            for (input in inputs) take(input)
        }
    }

    // Taken only in the foreground, for a device synced by hand: anything else is a touch the screen no longer shows.
    fun syncNow(key: String) {
        inputs.trySend(Input.Asked(key))
    }

    private fun follow() {
        scope.launch(start = CoroutineStart.UNDISPATCHED) { foreground.collect { inputs.send(Input.Foreground(it)) } }
        scope.launch(start = CoroutineStart.UNDISPATCHED) { session.changes.collect { inputs.send(Input.Changes(it)) } }
        scope.launch(start = CoroutineStart.UNDISPATCHED) { session.linkedDevices.collect { inputs.send(Input.Listed(it)) } }
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            var was: RecorderState = session.recorder.value
            session.recorderChanges.collect { now ->
                // The core says Idle once the audio is sealed and the duration written.
                if (was is RecorderState.Active && now == RecorderState.Idle) inputs.send(Input.Recorded)
                was = now
            }
        }
        // The search runs while it can find anything: while the plan runs, linked to a device, and let reach the network.
        scope.launch {
            combine(acting, session.linkedDevices) { open, devices -> open && devices.isNotEmpty() }
                .distinctUntilChanged()
                .collectLatest { searching ->
                    try {
                        if (searching) {
                            // Asked again each minute: a permission given from the app's own question is no return.
                            while (!dialer.allowed) wait(EVERY)
                            finder.announced().collect { inputs.send(Input.Announced(it)) }
                        }
                    } catch (cancelled: CancellationException) {
                        throw cancelled
                    } catch (_: Exception) {
                        // A search the system failed leaves the last addresses alone until the next return.
                    } finally {
                        withContext(NonCancellable) { inputs.send(Input.Announced(emptySet())) }
                    }
                }
        }
    }

    private fun take(input: Input) {
        val now = clock()
        val run = when (input) {
            // A return forgets the silence even with the sync by hand: the note would speak of another network.
            is Input.Foreground -> {
                if (input.now && !shown) {
                    troubles.opened()
                    troubled.value = troubles.now
                }
                shown = input.now
                null
            }
            // Never taken where turn would drop it at once: the button would flash « Synchronisation… ». A device asked
            // for while a synchronisation runs goes in the one after it, and the window waits for it from the touch.
            is Input.Asked -> {
                val byHand = session.linkedDevices.value.any { it.key == input.key && it.syncByHand }
                if (shown && byHand && input.key !in askedFor.value) {
                    askedFor.value += input.key
                    askedUntil = now + ASKED
                    troubles.asked(input.key)
                    if (acting.value) plan.moment(now) else null
                } else {
                    null
                }
            }
            // A change counted by a synchronisation, or told while one runs, is the synchronisation's.
            is Input.Changes -> {
                if (!running && input.count > accounted) {
                    accounted = input.count
                    plan.changed(now)
                }
                null
            }
            Input.Recorded -> plan.moment(now)
            is Input.Announced -> announce(input.now, now)
            Input.Due -> {
                timerAt = null
                plan.due(now)
            }
            is Input.Ended -> end(input.pass, now)
            // A device turned back to automatic is synchronised at once, as the switch says; the plan opened by turn
            // does when no other kept it running.
            is Input.Listed -> {
                troubles.listed(input.devices)
                troubled.value = troubles.now
                val freed = input.devices.any { !it.syncByHand && it.key in byHand }
                byHand = input.devices.filter { it.syncByHand }.map { it.key }.toSet()
                if (freed && acting.value) plan.moment(now) else null
            }
        }
        run?.let { start(now) }
        turn(now)?.let { start(now) }
        rearm(now)
    }

    // The plan opens and closes as the foreground, the switches and the window say. The window closes only once no
    // synchronisation runs or is owed, so that none is said silent while it still carries, and none owed is lost.
    private fun turn(now: Duration): SyncPlan.Run? {
        val devices = session.linkedDevices.value
        // Out of the window without a word: the app left, or the device went back to automatic, or was forgotten.
        drop(askedFor.value.filter { key -> !shown || devices.none { it.key == key && it.syncByHand } })
        askedUntil?.let { until ->
            if (plan.idle && (now >= until || troubles.askedAnswered)) {
                troubles.askedEnded(devices)
                troubled.value = troubles.now
                drop(askedFor.value)
            }
        }
        val wanted = shown && (devices.isEmpty() || devices.any { !it.syncByHand } || askedFor.value.isNotEmpty())
        if (wanted == acting.value) return null
        acting.value = wanted
        return if (wanted) {
            troubles.opened()
            troubled.value = troubles.now
            plan.opened(now)
        } else {
            plan.closed()
            null
        }
    }

    private fun drop(keys: Collection<String>) {
        if (keys.isEmpty()) return
        troubles.dropAsked(keys)
        askedFor.value -= keys.toSet()
        if (askedFor.value.isEmpty()) askedUntil = null
    }

    // A device a synchronisation takes, read at its sources as it goes, so that a switch turned off holds at once: the
    // coroutine of the inputs may not have taken it yet.
    private fun takes(key: String) =
        session.linkedDevices.value.any { it.key == key && (!it.syncByHand || key in askedFor.value) }

    // A door seen for the first time is a moment, unless the synchronisation under way, or the last one, reached its
    // address: the search finds the computer a second after the opening's synchronisation has.
    private fun announce(now: Set<Announcement>, at: Duration): SyncPlan.Run? {
        announced.value = now
        refused.keys.retainAll { it.announcement in now }
        val fresh = now.filter { seen.add(it) }
        while (seen.size > MOST_SEEN) seen.remove(seen.first())
        return when {
            running -> {
                foundMeanwhile += fresh
                null
            }
            fresh.any { it.address !in lastAnswered } -> plan.moment(at)
            else -> null
        }
    }

    private fun end(pass: Pass, now: Duration): SyncPlan.Run? {
        running = false
        val count = session.changes.value
        val news = pass.documents > 0 || count > accounted
        accounted = count
        pass.refused.forEach { refused[it] = now }
        troubles.heard(pass.heard, session.linkedDevices.value)
        troubled.value = troubles.now
        lastAnswered = pass.answered.toSet()
        val missed = foundMeanwhile.any { it.address !in lastAnswered }
        foundMeanwhile.clear()
        return plan.ended(now, news) ?: if (missed) plan.moment(now) else null
    }

    private fun start(now: Duration) {
        running = true
        accounted = session.changes.value
        refused.entries.removeAll { (_, at) -> now - at >= REMEMBERED }
        val pass = Pass(refused.keys.toSet())
        scope.launch {
            try {
                carry(pass)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                // A dialer that throws ends this synchronisation, never the app: the next one tries again.
            } finally {
                carrying.value = null
                inputs.trySend(Input.Ended(pass))
            }
        }
    }

    // One timer, for the time the plan says or the window asked for ends: early or late, due reads the time again. A
    // window past its time waits for the end of its synchronisation, with no timer.
    private fun rearm(now: Duration) {
        val at = listOfNotNull(plan.wake, askedUntil?.takeIf { it > now }).minOrNull()
        if (at == timerAt) return
        timer?.cancel()
        timerAt = at
        timer = at?.let {
            scope.launch {
                wait(it - clock())
                inputs.send(Input.Due)
            }
        }
    }

    // Each linked device it takes in turn, the ones reached before first, while the app stays in the foreground: a
    // connection under way ends on its own, bounded by the quiet of its socket, and no other starts. A device turned to
    // sync by hand meanwhile is left, and nothing is said of it.
    private suspend fun carry(pass: Pass) {
        if (!dialer.allowed) return
        val subnets = withContext(io) { dialer.subnets() }
        devices@ for (device in session.linkedDevices.value.filter { takes(it.key) }.sortedBy { it.address == null }) {
            for (address in pass.candidates(device, announced.value, subnets)) {
                if (!foreground.value) return
                if (!takes(device.key)) continue@devices
                val tried = attempt(device, address) ?: return
                pass.tried(device, address, tried, announced.value)
                if (tried !is Attempt.Elsewhere && tried != Attempt.Silent) break
            }
            pass.concluded(device)
        }
    }

    // null when the core is not open: nothing more can be carried.
    private suspend fun attempt(device: LinkedDevice, address: String): Attempt? {
        val socket = withContext(io) { dialer.connect(address) } ?: return Attempt.Silent
        carrying.value = device.key
        val told = try {
            session.sync(device.key, socket)
        } finally {
            carrying.value = null
        } ?: return null
        return when (val end = readConnectionEnd(told)) {
            is ConnectionEnd.Synced -> {
                if (address != device.address) session.send(Reached(device.key, address))
                Attempt.Synced(end.documents)
            }
            // Before the keys are proved, the answer says this door is not this device's: another may be behind it.
            is ConnectionEnd.Cut if !end.opened -> Attempt.Elsewhere()
            is ConnectionEnd.Refused if end.why == ConnectionEnd.Why.Newer || end.why == ConnectionEnd.Why.Older ->
                Attempt.Elsewhere(end.why.problem())
            is ConnectionEnd.Refused -> Attempt.Ended(end.why.problem())
            // Cut once open, or an end this app cannot read: the device answered.
            is ConnectionEnd.Cut, null -> Attempt.Ended()
        }
    }
}

// Expired is a pairing's, and broken ours: neither is the user's to act on.
private fun ConnectionEnd.Why.problem(): SyncProblem? = when (this) {
    ConnectionEnd.Why.Newer -> SyncProblem.ThisAppOutdated
    ConnectionEnd.Why.Older -> SyncProblem.OtherAppOutdated
    ConnectionEnd.Why.Forgotten -> SyncProblem.Removed
    ConnectionEnd.Why.Unknown -> SyncProblem.NotRecognised
    ConnectionEnd.Why.Locked -> SyncProblem.Locked
    ConnectionEnd.Why.Expired, ConnectionEnd.Why.Broken -> null
}

// How a try at an address ended.
internal sealed interface Attempt {
    // Nothing answered in time.
    data object Silent : Attempt

    // Something answered that is not this device, or not one this app can talk to: outdated says which app is the
    // older, when it is that.
    data class Elsewhere(val outdated: SyncProblem? = null) : Attempt

    data class Synced(val documents: Int) : Attempt

    // The device answered, and the connection ended otherwise: refused, or cut once open. problem is null when the
    // user has nothing to do.
    data class Ended(val problem: SyncProblem? = null) : Attempt
}

// An announcement that would not take a key, remembered so that it is not knocked on again with it every minute.
internal data class Refusal(val announcement: Announcement, val key: String)

// One synchronisation: what it was given, and what it learnt on its way, touched by its own coroutine only until it ends.
internal class Pass(private val remembered: Set<Refusal>) {
    private val silent = mutableSetOf<String>()

    // Where a device answered, and which: the door of one device is no other's.
    private val answeredBy = mutableMapOf<String, String>()

    val answered: Set<String>
        get() = answeredBy.keys

    var documents = 0
        private set

    // Learnt on the way, for the next synchronisations.
    val refused = mutableSetOf<Refusal>()

    // What each device said, by its key: nothing for one this synchronisation stopped before.
    private val said = mutableMapOf<String, Heard>()

    val heard: Map<String, Heard>
        get() = said

    fun candidates(device: LinkedDevice, announced: Set<Announcement>, subnets: List<Subnet>): List<String> {
        val hidden = (remembered + refused).filter { it.key == device.key }.map { it.announcement }.toSet()
        val taken = silent + answeredBy.filterValues { it != device.key }.keys
        return candidates(device.address, announced.filter { it !in hidden }, announced, taken, subnets)
    }

    fun tried(device: LinkedDevice, address: String, attempt: Attempt, announced: Set<Announcement>) {
        when (attempt) {
            Attempt.Silent -> silent += address
            is Attempt.Elsewhere -> {
                refused += announced.filter { it.address == address }.map { Refusal(it, device.key) }
                // An announced door has no name: an app of another version is this device's only at its own address.
                if (attempt.outdated != null && address == device.address) said[device.key] = Heard.Refused(attempt.outdated)
            }
            is Attempt.Synced -> {
                answeredBy[address] = device.key
                documents += attempt.documents
                said[device.key] = Heard.Answered
            }
            is Attempt.Ended -> {
                answeredBy[address] = device.key
                said[device.key] = attempt.problem?.let(Heard::Refused) ?: Heard.Answered
            }
        }
    }

    // Every address of the device was tried, or there was none.
    fun concluded(device: LinkedDevice) {
        said.getOrPut(device.key) { Heard.Nothing }
    }
}

// The addresses to try for a device, in order. The last one that worked comes first while it is still announced, or
// while nothing else is; else after those announced, for the device may have moved to another network. It is tried only
// on a network of this phone, never through a carrier's, and announced it needs no such check: it is on this one.
// open: the announcements that may take this device's key; all: every one, to tell if the last address is announced.
internal fun candidates(
    last: String?,
    open: List<Announcement>,
    all: Set<Announcement>,
    taken: Set<String>,
    subnets: List<Subnet>,
): List<String> {
    val lastAnnounced = last != null && all.any { it.address == last }
    val reachable = last?.takeIf { it !in taken }?.takeIf { address ->
        lastAnnounced || LinkAddress.read(address)?.let { read -> subnets.any { it.holds(read) } } == true
    }
    val others = open.map { it.address }.filter { it != last && it !in taken }.distinct()
    return when {
        reachable == null -> others
        lastAnnounced || others.isEmpty() -> listOf(reachable) + others
        else -> others + reachable
    }
}

package com.example.notitia.bridge

import com.example.notitia.meeting.LinkedDevice
import com.example.notitia.meeting.SyncProblem
import kotlin.time.Instant

// What a synchronisation heard of one linked device, once it went through all it could try for it.
internal sealed interface Heard {
    // It synced, or answered and ended otherwise: whatever kept it away is no more.
    data object Answered : Heard

    data class Refused(val problem: SyncProblem) : Heard

    // Nothing of it answered, or there was no address to try.
    data object Nothing : Heard
}

// Two synchronisations, the one of the opening and the next, a minute later at most: the search finds a computer
// that moved a few seconds after the first, and a computer closed for a second is no news.
private const val MISSED_TO_TELL = 2

// What keeps this phone from syncing with each linked device (docs/adr/0020, rule 38). A refusal is said at once,
// silence only after it lasts. Only a device this phone has synced with can be silent: the others, phones linked to the
// same computer, never listen. Touched by one coroutine only.
internal class SyncTroubles {
    private val problems = mutableMapOf<String, SyncProblem>()
    private val missed = mutableMapOf<String, Int>()
    private val lastSynced = mutableMapOf<String, Instant?>()

    // The devices the user asked to sync with (rule 41), while the window is open: whether each answered a pass of it.
    private val asked = mutableMapOf<String, Boolean>()

    val now: Map<String, SyncProblem>
        get() = problems.toMap()

    // Back to the foreground: the network may be another, and the silence counted before says nothing of it. What a
    // device said is its own, whatever the network: it stays until it answers otherwise, which the synchronisation of
    // the return tells at once, rather than a note that goes and comes back a second later.
    fun opened() {
        problems.values.removeAll { it == SyncProblem.Unreachable }
        missed.clear()
    }

    // As the core tells them. A device whose last sync moved on answered, by a pairing too, which no synchronisation
    // of this engine carries: a phone linked again by a scan is no longer said removed. One forgotten leaves the table.
    fun listed(devices: List<LinkedDevice>) {
        val linked = devices.associateBy { it.key }
        lastSynced.keys.retainAll(linked.keys)
        problems.keys.retainAll(linked.keys)
        missed.keys.retainAll(linked.keys)
        for (device in devices) {
            val known = device.key in lastSynced
            if (known && lastSynced[device.key] != device.syncedAt) {
                problems.remove(device.key)
                missed.remove(device.key)
            }
            lastSynced[device.key] = device.syncedAt
        }
    }

    // The user asked to sync with this device: what it says until the window closes is told at its end.
    fun asked(key: String) {
        asked.getOrPut(key) { false }
    }

    // Each device asked for answered a pass of the window, or refused it: nothing is left to wait for.
    val askedAnswered: Boolean
        get() = asked.isNotEmpty() && asked.values.all { it }

    // Out of the window, judged on nothing: turned back to automatic, forgotten, or the app left the foreground.
    fun dropAsked(keys: Collection<String>) {
        asked.keys.removeAll(keys.toSet())
    }

    // The window closed with its passes over: a device asked for, synced with before, that answered none is silent now,
    // without two missed synchronisations, for the user asked.
    fun askedEnded(devices: List<LinkedDevice>) {
        val linked = devices.associateBy { it.key }
        for ((key, answered) in asked) {
            if (!answered && linked[key]?.syncedAt != null) problems.getOrPut(key) { SyncProblem.Unreachable }
        }
        asked.clear()
    }

    // devices: those linked as the synchronisation ended. One forgotten meanwhile leaves the table.
    fun heard(heard: Map<String, Heard>, devices: List<LinkedDevice>) {
        for ((key, said) in heard) asked[key]?.let { answered -> asked[key] = answered || said != Heard.Nothing }
        val linked = devices.associateBy { it.key }
        problems.keys.retainAll(linked.keys)
        missed.keys.retainAll(linked.keys)
        for ((key, said) in heard) {
            val device = linked[key] ?: continue
            when (said) {
                Heard.Answered -> {
                    problems.remove(key)
                    missed.remove(key)
                }
                is Heard.Refused -> {
                    problems[key] = said.problem
                    missed.remove(key)
                }
                // A refusal said stays: a computer that removed its last device closes its door, and is then silent.
                Heard.Nothing -> {
                    val count = (missed[key] ?: 0) + 1
                    missed[key] = count
                    if (count >= MISSED_TO_TELL && device.syncedAt != null) problems.getOrPut(key) { SyncProblem.Unreachable }
                }
            }
        }
    }
}

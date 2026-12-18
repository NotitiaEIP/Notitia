package com.example.notitia.bridge

import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

// After a change made here, the wait for the next one: a burst of edits goes in one synchronisation.
internal val SETTLE = 5.seconds

// The longest the app stays open without one: what the other device changed comes within it.
internal val EVERY = 1.minutes

// When this phone synchronises with the devices it is linked to (docs/adr/0020-lien-entre-appareils.md, rule 37): at
// the opening and each return to the foreground, at the end of a recording, when a device comes on the network, 5 s
// after a change made here, and every minute. Written once, with no clock of its own, as the core has none: each input
// says the time on a clock that never goes back, and returns the synchronisation to start now, if any. wake says when
// due is next to be called.
internal class SyncPlan(private val settle: Duration = SETTLE, private val every: Duration = EVERY) {
    // A follow-up is the one more that a synchronisation which brought news asks for: it never asks for another, so
    // that no line of them goes on, whatever the other device keeps changing.
    enum class Run { Moment, FollowUp }

    private var open = false
    private var running: Run? = null

    // A moment came while a synchronisation ran: one more starts once it ends.
    private var owed = false
    private var settleAt: Duration? = null
    private var tickAt: Duration? = null

    // null while nothing waits: in the background, nothing ever does.
    val wake: Duration?
        get() = listOfNotNull(settleAt, tickAt).minOrNull()

    // No synchronisation runs and none is owed: one the user asked for has said all it will.
    val idle: Boolean
        get() = running == null && !owed

    fun opened(now: Duration): Run? {
        open = true
        return moment(now)
    }

    // A synchronisation under way ends on its own; nothing starts after it.
    fun closed() {
        open = false
        owed = false
        settleAt = null
        tickAt = null
    }

    // The end of a recording, a device that comes on the network, or a time that came.
    fun moment(now: Duration): Run? = when {
        !open -> null
        running != null -> {
            owed = true
            null
        }
        else -> start(Run.Moment, now)
    }

    // A change made here. During a synchronisation, the one that runs tells what changed meanwhile, in ended.
    fun changed(now: Duration) {
        if (open && running == null) settleAt = now + settle
    }

    // Early or late, it reads the time again: a wake-up that comes early starts nothing.
    fun due(now: Duration): Run? {
        val settled = settleAt?.let { it <= now } == true
        val ticked = tickAt?.let { it <= now } == true
        if (settled) settleAt = null
        if (ticked) tickAt = now + every
        return if (settled || ticked) moment(now) else null
    }

    // news: it received documents, or something changed while it ran.
    fun ended(now: Duration, news: Boolean): Run? {
        val ended = running ?: return null
        running = null
        return when {
            !open -> null
            owed -> {
                owed = false
                start(Run.Moment, now)
            }
            news && ended == Run.Moment -> start(Run.FollowUp, now)
            else -> null
        }
    }

    // It carries all that changed before it, and the minute starts again from it.
    private fun start(run: Run, now: Duration): Run {
        running = run
        settleAt = null
        tickAt = now + every
        return run
    }
}

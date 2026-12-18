package com.example.notitia.bridge

import kotlin.coroutines.CoroutineContext
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Runnable

private const val MOST_STEPS = 100_000

// Runs what is dispatched to it only when the test says so, on the test's thread. As on a real dispatcher, nothing
// runs inside the call that dispatched it: a listener of the core never finds itself calling the core back.
internal class ManualDispatcher : CoroutineDispatcher() {
    private val queue = ArrayDeque<Runnable>()

    override fun dispatch(context: CoroutineContext, block: Runnable) {
        queue.addLast(block)
    }

    // true when anything ran, what it dispatched in turn included. Work that keeps dispatching more fails the test
    // rather than hang it.
    fun runAll(): Boolean {
        var ran = 0
        while (queue.isNotEmpty()) {
            check(ran++ < MOST_STEPS) { "what was dispatched never settles" }
            queue.removeFirst().run()
        }
        return ran > 0
    }
}

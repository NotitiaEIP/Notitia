package com.example.notitia.bridge

import kotlin.test.Test
import kotlin.test.assertEquals

// The bridge of the phone, on the machine that builds: the Kotlin that UniFFI generates calls the core itself, built
// for this machine, and the self-check sends a made-up meeting through it and back. What the fake core of the other
// tests cannot prove: that the app and the core agree.
class RustCoreTest {

    @Test
    fun theCoreItselfAnswersThroughTheBridge() {
        assertEquals("core bridge: ok", CoreSelfCheck(RustCore()).run())
    }

    @Test
    fun aCoreThatIsNotOpenedSaysSoWithoutBeingCalled() {
        val closed = RustCore()
        assertEquals(CoreFailure.Broken, closed.meeting("recorded-1").failure)
        assertEquals(CoreFailure.Broken, closed.apply("{}"))
        assertEquals(CoreFailure.Broken, closed.sound("recorded-1", fromMs = 0, lengthMs = 1_000).failure)
        assertEquals(CoreFailure.Broken, closed.offer("[]") { _, _, _ -> ENGINE_FAILED })
        assertEquals(null, closed.invite("Ordinateur", "192.168.1.20:4242"))
        assertEquals(null, closed.dial("7".repeat(64)))
        assertEquals(null, closed.join("qr", "Téléphone"))
        assertEquals(null, closed.answer())
        // The microphone's thread gets nothing back, not even an exception.
        closed.hear(0, ByteArray(3_200))
    }
}

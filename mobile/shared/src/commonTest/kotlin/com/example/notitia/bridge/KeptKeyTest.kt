package com.example.notitia.bridge

import kotlin.random.Random
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

private const val NOW = 1_700_000_000_000

class KeptKeyTest {
    private class Memory(
        val kept: MutableMap<String, ByteArray> = mutableMapOf(),
        var refuses: Boolean = false,
        var forgets: String? = null,
    ) : KeyVault {
        override fun read(account: String): ByteArray? = answering { kept[account] }

        override fun write(account: String, secret: ByteArray) = answering {
            if (forgets?.let(account::startsWith) != true) kept[account] = secret
        }

        override fun random(bytes: Int): ByteArray = answering { Random.nextBytes(bytes) }

        private fun <T> answering(reply: () -> T): T = if (refuses) throw KeyVaultException() else reply()
    }

    @Test
    fun aKeyIsDrawnOnceThenReadBackTheSame() {
        val vault = Memory()
        val drawn = assertNotNull(keptKey(vault, NOW))
        assertEquals(32, drawn.size)
        assertContentEquals(drawn, keptKey(vault, NOW + 1))
        assertEquals(setOf("meetings-key"), vault.kept.keys)
    }

    @Test
    fun aVaultThatDoesNotAnswerNeverCostsTheKey() {
        val vault = Memory()
        val drawn = keptKey(vault, NOW)
        vault.refuses = true
        assertNull(keptKey(vault, NOW))
        vault.refuses = false
        assertContentEquals(drawn, keptKey(vault, NOW))
    }

    @Test
    fun aSecretThatIsNoKeyIsSetAsideBeforeANewOneIsDrawn() {
        val damaged = ByteArray(31) { 7 }
        val vault = Memory(mutableMapOf("meetings-key" to damaged))
        val drawn = keptKey(vault, NOW)
        assertContentEquals(vault.kept["meetings-key"], drawn)
        assertContentEquals(damaged, vault.kept["meetings-key.lost-$NOW"])
    }

    @Test
    fun aSecretThatCannotBeSetAsideStaysWhereItIs() {
        val damaged = ByteArray(31) { 7 }
        val vault = Memory(mutableMapOf("meetings-key" to damaged), forgets = "meetings-key.lost")
        assertNull(keptKey(vault, NOW))
        assertContentEquals(damaged, vault.kept["meetings-key"])
    }

    // It would seal audios nobody could open.
    @Test
    fun aKeyTheVaultDidNotKeepIsNotUsed() {
        assertNull(keptKey(Memory(forgets = "meetings-key"), NOW))
    }
}
